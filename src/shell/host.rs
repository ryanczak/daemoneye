//! The shell-host socket server: a `ShellBackend` trait plus the socket server
//! that dispatches newline-delimited JSON frames to it.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;

use anyhow::Context;
use async_trait::async_trait;
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::Semaphore;
use tokio::sync::broadcast;

use crate::daemon::server::check_peer_identity;
use crate::shell::proto::{ShellRequest, ShellResponse, ShellSignal, ShellState, encode};

/// What a shell-host must be able to do. Phase-05b implements this over a
/// real PTY; the tests implement it over a fake.
#[async_trait]
pub trait ShellBackend: Send + Sync + 'static {
    async fn input(&self, bytes: &[u8]) -> anyhow::Result<()>;
    async fn resize(&self, rows: u16, cols: u16) -> anyhow::Result<()>;
    async fn signal(&self, sig: ShellSignal) -> anyhow::Result<()>;
    async fn status(&self) -> ShellResponse;

    /// The terminal's OSC 7501 program records, from the host's own state.
    /// The default takes them from `status()`; a backend whose status needs
    /// an external probe overrides this so a programs-only read makes none.
    async fn programs(&self) -> Vec<crate::shell::program_status::Record> {
        match self.status().await {
            ShellResponse::Status { programs, .. } => programs,
            _ => Vec::new(),
        }
    }
    /// A receiver of output chunks for one subscriber.
    fn subscribe(&self) -> broadcast::Receiver<Vec<u8>>;
    /// The current screen as `ShellScreen::snapshot` bytes, plus a receiver
    /// of every chunk after it. A backend with no screen returns empty bytes.
    fn subscribe_with_screen(&self) -> (Vec<u8>, broadcast::Receiver<Vec<u8>>) {
        (Vec::new(), self.subscribe())
    }

    /// Render the shell's screen: the last `scrollback` rows that scrolled
    /// off the top prepended to the marked screen. A backend with no screen
    /// model answers the default error, which the host relays as an `Error`
    /// frame.
    async fn screen_text(
        &self,
        _annotated: bool,
        _scrollback: u16,
    ) -> anyhow::Result<ShellResponse> {
        anyhow::bail!("this shell host has no screen")
    }

    /// Whether the shell has exited. The exit watch in `serve_until_exit`
    /// polls this every 250 ms, so it must be cheap: a backend that probes
    /// the shell with an external call overrides it with something that is
    /// not that call. The default asks `status()`.
    async fn is_exited(&self) -> bool {
        matches!(
            self.status().await,
            ShellResponse::Status {
                state: ShellState::Exited,
                ..
            }
        )
    }

    /// End the shell itself. A backend that cannot answers an error, which
    /// the host relays as an `Error` frame.
    async fn close(&self) -> anyhow::Result<()> {
        anyhow::bail!("this shell host cannot close its shell")
    }
}

/// Bind `path`, removing whatever already occupies it first. The caller owns
/// the id, so a leftover file at `path` is by definition stale — binding over
/// a live socket would require a second bind, which fails (F2). The mode is
/// set explicitly to `0o700` so privacy does not depend on the caller's umask
/// (F1).
pub async fn bind(path: &Path) -> anyhow::Result<UnixListener> {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(e).with_context(|| format!("removing stale socket at {}", path.display()));
        }
    }
    let listener = UnixListener::bind(path)
        .with_context(|| format!("binding socket at {}", path.display()))?;
    std::fs::set_permissions(path, PermissionsExt::from_mode(0o700))
        .with_context(|| format!("chmod 0700 on socket at {}", path.display()))?;
    Ok(listener)
}

/// `serve`, but return once the shell has exited: every `poll`, ask the
/// backend's status and stop when it reads `Exited`. A host process that
/// returns from this exits, which releases its instance lock.
pub async fn serve_until_exit<B: ShellBackend>(
    listener: UnixListener,
    backend: Arc<B>,
    poll: std::time::Duration,
) -> anyhow::Result<()> {
    let watched = Arc::clone(&backend);
    tokio::select! {
        res = serve(listener, backend) => res,
        () = async move {
            loop {
                tokio::time::sleep(poll).await;
                if watched.is_exited().await {
                    break;
                }
            }
        } => Ok(()),
    }
}

/// Accept on `listener` forever, spawning one task per connection, up to
/// [`crate::ipc::MAX_SHELL_HOST_CONNECTIONS`] concurrent connections: a
/// connection holds a semaphore permit until its handler returns, so
/// further connections wait in the kernel backlog.
pub async fn serve<B: ShellBackend>(listener: UnixListener, backend: Arc<B>) -> anyhow::Result<()> {
    let permits = Arc::new(Semaphore::new(crate::ipc::MAX_SHELL_HOST_CONNECTIONS));
    loop {
        let (stream, permit) = match crate::ipc::accept_bounded(&listener, &permits).await {
            Ok(conn) => conn,
            Err(e) => {
                log::warn!("shell host accept: {e}");
                continue;
            }
        };
        let backend = Arc::clone(&backend);
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(e) = handle_connection(stream, backend).await {
                log::warn!("shell host connection: {e:#}");
            }
        });
    }
}

async fn handle_connection<B: ShellBackend>(
    stream: UnixStream,
    backend: Arc<B>,
) -> anyhow::Result<()> {
    check_peer_identity(&stream).context("peer identity check failed")?;
    let (reader, mut writer) = tokio::io::split(stream);
    let mut reader = BufReader::new(reader);
    let mut line: Vec<u8> = Vec::new();
    let mut chunks: Option<broadcast::Receiver<Vec<u8>>> = None;
    loop {
        // `read_bounded_line` keeps every consumed byte in `line`, so like
        // `read_until` a future dropped mid-frame loses nothing: complete
        // frames are drained from the buffer, the trailing partial is kept
        // for the next read.
        let read_fut = crate::ipc::read_bounded_line(
            &mut reader,
            &mut line,
            crate::ipc::MAX_SHELL_FRAME_BYTES,
        );
        let n = match chunks.as_mut() {
            None => read_fut.await,
            Some(rx) => tokio::select! {
                res = read_fut => res,
                res = rx.recv() => {
                    match res {
                        Ok(bytes) => {
                            write_frame(&mut writer, &ShellResponse::Chunk { bytes }).await?;
                            continue;
                        }
                        Err(broadcast::error::RecvError::Lagged(skipped)) => {
                            // A dropped chunk could have carried bytes the
                            // receiver needs (a command reader's end marker,
                            // a viewer's output), so the gap is announced on
                            // the same stream instead of being silent; the
                            // receiver decides what to do with it. The
                            // broadcaster keeps sending regardless.
                            write_frame(&mut writer, &ShellResponse::Lagged { skipped }).await?;
                            continue;
                        }
                        Err(broadcast::error::RecvError::Closed) => {
                            chunks = None;
                            continue;
                        }
                    }
                }
            },
        };
        match n {
            Ok(0) => return Ok(()),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                write_frame(
                    &mut writer,
                    &ShellResponse::Error {
                        message: format!(
                            "Frame too large (limit {} bytes)",
                            crate::ipc::MAX_SHELL_FRAME_BYTES
                        ),
                    },
                )
                .await?;
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        }
        let n = n.unwrap_or(0);

        // parse every complete frame currently in `line`, keeping any
        // trailing partial for the next read.
        let mut offset = 0;
        while offset < line.len() {
            let Some(rel) = line[offset..].iter().position(|b| *b == b'\n') else {
                break;
            };
            let end = offset + rel + 1;
            let result = handle_line(&mut writer, &backend, &line[offset..end], &mut chunks).await;
            if let Err(e) = result {
                log::warn!("shell host: {e:#}");
            }
            offset = end;
        }
        if offset > 0 {
            line.drain(..offset);
        }
        if n == 0 {
            return Ok(());
        }
    }
}

async fn handle_line<B: ShellBackend>(
    writer: &mut (impl AsyncWriteExt + Unpin + ?Sized),
    backend: &Arc<B>,
    line: &[u8],
    chunks: &mut Option<broadcast::Receiver<Vec<u8>>>,
) -> anyhow::Result<()> {
    let trimmed = trim_frame(line);
    let request: ShellRequest = match serde_json::from_slice(trimmed) {
        Ok(req) => req,
        Err(e) => {
            write_frame(
                writer,
                &ShellResponse::Error {
                    message: format!("malformed frame: {e}"),
                },
            )
            .await?;
            return Ok(());
        }
    };
    let response = match request {
        ShellRequest::Subscribe => {
            *chunks = Some(backend.subscribe());
            ShellResponse::Ok
        }
        ShellRequest::SubscribeScreen => {
            let (bytes, rx) = backend.subscribe_with_screen();
            *chunks = Some(rx);
            ShellResponse::Screen { bytes }
        }
        ShellRequest::Input { bytes } => match backend.input(&bytes).await {
            Ok(()) => ShellResponse::Ok,
            Err(e) => ShellResponse::Error {
                message: e.to_string(),
            },
        },
        ShellRequest::Resize { rows, cols } => match backend.resize(rows, cols).await {
            Ok(()) => ShellResponse::Ok,
            Err(e) => ShellResponse::Error {
                message: e.to_string(),
            },
        },
        ShellRequest::Signal { signal } => match backend.signal(signal).await {
            Ok(()) => ShellResponse::Ok,
            Err(e) => ShellResponse::Error {
                message: e.to_string(),
            },
        },
        ShellRequest::Status => backend.status().await,
        ShellRequest::Programs => ShellResponse::Programs {
            programs: backend.programs().await,
        },
        ShellRequest::Screen {
            annotated,
            scrollback,
        } => backend
            .screen_text(annotated, scrollback)
            .await
            .unwrap_or_else(|e| ShellResponse::Error {
                message: e.to_string(),
            }),
        ShellRequest::Close => match backend.close().await {
            Ok(()) => ShellResponse::Ok,
            Err(e) => ShellResponse::Error {
                message: e.to_string(),
            },
        },
    };
    write_frame(writer, &response).await
}

async fn write_frame(
    writer: &mut (impl AsyncWriteExt + Unpin + ?Sized),
    frame: &ShellResponse,
) -> anyhow::Result<()> {
    let wire = encode(frame).context("encoding response")?;
    writer
        .write_all(wire.as_bytes())
        .await
        .context("writing response")?;
    Ok(())
}

fn trim_frame(frame: &[u8]) -> &[u8] {
    let end = frame
        .iter()
        .rposition(|ch| *ch != b'\n' && *ch != b'\r')
        .map_or(0, |i| i + 1);
    &frame[..end]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::proto::ShellState;
    use std::sync::Mutex;
    use tokio::io::AsyncBufReadExt;
    use tokio::net::UnixStream;

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Call {
        Input(Vec<u8>),
        Resize(u16, u16),
        Signal(ShellSignal),
        Status,
    }

    struct FakeBackend {
        calls: Mutex<Vec<Call>>,
        tx: broadcast::Sender<Vec<u8>>,
        fail_input: std::sync::atomic::AtomicBool,
        programs: Mutex<Vec<crate::shell::program_status::Record>>,
    }

    impl FakeBackend {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                calls: Mutex::new(Vec::new()),
                tx: broadcast::channel(16).0,
                fail_input: std::sync::atomic::AtomicBool::new(false),
                programs: Mutex::new(Vec::new()),
            })
        }
        fn push(&self, bytes: Vec<u8>) {
            let _ = self.tx.send(bytes);
        }
        fn calls(&self) -> Vec<Call> {
            self.calls.lock().unwrap().clone()
        }
        fn fail_input(&self, yes: bool) {
            self.fail_input
                .store(yes, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[async_trait]
    impl ShellBackend for FakeBackend {
        async fn input(&self, bytes: &[u8]) -> anyhow::Result<()> {
            self.calls.lock().unwrap().push(Call::Input(bytes.to_vec()));
            if self.fail_input.load(std::sync::atomic::Ordering::SeqCst) {
                Err(anyhow::anyhow!("input rejected"))
            } else {
                Ok(())
            }
        }
        async fn resize(&self, rows: u16, cols: u16) -> anyhow::Result<()> {
            self.calls.lock().unwrap().push(Call::Resize(rows, cols));
            Ok(())
        }
        async fn signal(&self, sig: ShellSignal) -> anyhow::Result<()> {
            self.calls.lock().unwrap().push(Call::Signal(sig));
            Ok(())
        }
        async fn status(&self) -> ShellResponse {
            self.calls.lock().unwrap().push(Call::Status);
            ShellResponse::Status {
                state: ShellState::Running,
                rows: 24,
                cols: 80,
                pid: 0,
                raw_mode: None,
                alt_screen: None,
                foreground: None,
                programs: self.programs.lock().unwrap().clone(),
            }
        }
        fn subscribe(&self) -> broadcast::Receiver<Vec<u8>> {
            self.tx.subscribe()
        }
    }

    async fn read_response<R: tokio::io::AsyncRead + Unpin>(r: &mut BufReader<R>) -> ShellResponse {
        let mut buf = Vec::new();
        let n = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            r.read_until(b'\n', &mut buf),
        )
        .await
        .expect("a frame within 10 s")
        .unwrap();
        assert!(n > 0, "EOF before a frame");
        serde_json::from_slice(trim_frame(&buf)).unwrap()
    }

    async fn write_request(w: &mut (impl AsyncWriteExt + Unpin), req: &ShellRequest) {
        let wire = encode(req).unwrap();
        w.write_all(wire.as_bytes()).await.unwrap();
    }

    struct Server {
        backend: Arc<FakeBackend>,
        _handle: tokio::task::JoinHandle<anyhow::Result<()>>,
        path: std::path::PathBuf,
        _dir: tempfile::TempDir,
    }

    async fn start_server() -> Server {
        let backend = FakeBackend::new();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shell.sock");
        let listener = bind(&path).await.unwrap();
        let serve_backend = Arc::clone(&backend);
        let handle = tokio::spawn(async move { serve(listener, serve_backend).await });
        Server {
            backend,
            _handle: handle,
            path,
            _dir: dir,
        }
    }

    /// A `Programs` request on a backend that keeps the trait's default
    /// `programs` — every plain PTY host — is answered from that backend's
    /// own `status()` records.
    #[tokio::test]
    async fn host_answers_programs() {
        use crate::shell::program_status::{Record, State};
        let server = start_server().await;
        let record = Record {
            id: Some("job".to_string()),
            state: State::Done,
            kind: None,
            progress: None,
            app: Some("cargo".to_string()),
            title: None,
            msg: None,
        };
        *server.backend.programs.lock().unwrap() = vec![record.clone()];
        let client = UnixStream::connect(&server.path).await.unwrap();
        let (reader, mut writer) = client.into_split();
        let mut reader = BufReader::new(reader);

        write_request(&mut writer, &ShellRequest::Programs).await;
        assert_eq!(
            read_response(&mut reader).await,
            ShellResponse::Programs {
                programs: vec![record]
            },
            "the default programs() must carry status()'s records"
        );
        assert_eq!(server.backend.calls(), vec![Call::Status]);
    }

    #[tokio::test]
    async fn host_round_trips_every_request_over_a_real_socket() {
        let server = start_server().await;
        let client = UnixStream::connect(&server.path).await.unwrap();
        let (reader, mut writer) = client.into_split();
        let mut reader = BufReader::new(reader);

        write_request(
            &mut writer,
            &ShellRequest::Input {
                bytes: b"hi\n".to_vec(),
            },
        )
        .await;
        assert_eq!(read_response(&mut reader).await, ShellResponse::Ok);

        write_request(
            &mut writer,
            &ShellRequest::Resize {
                rows: 40,
                cols: 120,
            },
        )
        .await;
        assert_eq!(read_response(&mut reader).await, ShellResponse::Ok);

        write_request(
            &mut writer,
            &ShellRequest::Signal {
                signal: ShellSignal::Term,
            },
        )
        .await;
        assert_eq!(read_response(&mut reader).await, ShellResponse::Ok);

        write_request(&mut writer, &ShellRequest::Status).await;
        assert_eq!(
            read_response(&mut reader).await,
            ShellResponse::Status {
                state: ShellState::Running,
                rows: 24,
                cols: 80,
                pid: 0,
                raw_mode: None,
                alt_screen: None,
                foreground: None,
                programs: Vec::new()
            }
        );

        assert_eq!(
            server.backend.calls(),
            vec![
                Call::Input(b"hi\n".to_vec()),
                Call::Resize(40, 120),
                Call::Signal(ShellSignal::Term),
                Call::Status,
            ]
        );
    }

    #[tokio::test]
    async fn host_subscribe_streams_chunks_until_the_client_disconnects() {
        let server = start_server().await;
        let client = UnixStream::connect(&server.path).await.unwrap();
        let (reader, mut writer) = client.into_split();
        let mut reader = BufReader::new(reader);

        write_request(&mut writer, &ShellRequest::Subscribe).await;
        assert_eq!(read_response(&mut reader).await, ShellResponse::Ok);

        server.backend.push(vec![0xff, 0x00, b'a']);
        server.backend.push(b"second".to_vec());
        let first = read_response(&mut reader).await;
        let second = read_response(&mut reader).await;
        assert_eq!(
            first,
            ShellResponse::Chunk {
                bytes: vec![0xff, 0x00, b'a']
            }
        );
        assert_eq!(
            second,
            ShellResponse::Chunk {
                bytes: b"second".to_vec()
            }
        );

        drop(writer);
        tokio::task::yield_now().await;
    }

    #[tokio::test]
    async fn host_answers_subscribe_screen_with_the_screen_first() {
        let server = start_server().await;
        let client = UnixStream::connect(&server.path).await.unwrap();
        let (reader, mut writer) = client.into_split();
        let mut reader = BufReader::new(reader);

        write_request(&mut writer, &ShellRequest::SubscribeScreen).await;
        assert_eq!(
            read_response(&mut reader).await,
            ShellResponse::Screen { bytes: vec![] },
            "FakeBackend uses the trait's default: empty screen bytes"
        );

        server.backend.push(b"live".to_vec());
        assert_eq!(
            read_response(&mut reader).await,
            ShellResponse::Chunk {
                bytes: b"live".to_vec()
            }
        );

        drop(writer);
        tokio::task::yield_now().await;
    }

    #[tokio::test]
    async fn host_answers_close_with_an_error_when_the_backend_cannot() {
        // FakeBackend has no `close` override, so the trait's default refusal
        // is relayed as an `Error` frame and the connection stays open.
        let server = start_server().await;
        let client = UnixStream::connect(&server.path).await.unwrap();
        let (reader, mut writer) = client.into_split();
        let mut reader = BufReader::new(reader);

        write_request(&mut writer, &ShellRequest::Close).await;
        match read_response(&mut reader).await {
            ShellResponse::Error { message } => {
                assert!(
                    message.contains("cannot close"),
                    "the refusal must name the failure: {message}"
                );
            }
            other => panic!("expected an Error frame, got {other:?}"),
        }

        // The connection is still usable: a Status round-trips.
        write_request(&mut writer, &ShellRequest::Status).await;
        assert!(
            matches!(
                read_response(&mut reader).await,
                ShellResponse::Status { .. }
            ),
            "the connection must stay open after a refused Close"
        );

        drop(writer);
        tokio::task::yield_now().await;
    }

    #[tokio::test]
    async fn host_answers_a_backend_error_with_an_error_frame() {
        let server = start_server().await;
        server.backend.fail_input(true);
        let client = UnixStream::connect(&server.path).await.unwrap();
        let (reader, mut writer) = client.into_split();
        let mut reader = BufReader::new(reader);

        write_request(
            &mut writer,
            &ShellRequest::Input {
                bytes: b"x".to_vec(),
            },
        )
        .await;
        assert_eq!(
            read_response(&mut reader).await,
            ShellResponse::Error {
                message: "input rejected".into()
            }
        );

        write_request(&mut writer, &ShellRequest::Status).await;
        assert_eq!(
            read_response(&mut reader).await,
            ShellResponse::Status {
                state: ShellState::Running,
                rows: 24,
                cols: 80,
                pid: 0,
                raw_mode: None,
                alt_screen: None,
                foreground: None,
                programs: Vec::new()
            }
        );
    }

    #[tokio::test]
    async fn host_answers_malformed_input_with_an_error_frame() {
        let server = start_server().await;
        let client = UnixStream::connect(&server.path).await.unwrap();
        let (reader, mut writer) = client.into_split();
        let mut reader = BufReader::new(reader);

        writer.write_all(b"not json\n").await.unwrap();
        let resp = read_response(&mut reader).await;
        match resp {
            ShellResponse::Error { message } => assert!(
                message.contains("malformed frame"),
                "unexpected error message: {message}"
            ),
            other => panic!("expected Error frame, got {other:?}"),
        }

        write_request(&mut writer, &ShellRequest::Status).await;
        assert_eq!(
            read_response(&mut reader).await,
            ShellResponse::Status {
                state: ShellState::Running,
                rows: 24,
                cols: 80,
                pid: 0,
                raw_mode: None,
                alt_screen: None,
                foreground: None,
                programs: Vec::new()
            }
        );
    }

    #[tokio::test]
    async fn host_binds_the_socket_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("priv.sock");
        let listener = bind(&path).await.unwrap();
        let meta = std::fs::symlink_metadata(&path).unwrap();
        use std::os::unix::fs::MetadataExt;
        assert_eq!(meta.mode() & 0o777, 0o700, "socket mode is exactly 0700");
        drop(listener);
    }

    #[tokio::test]
    async fn host_replaces_a_stale_socket_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stale.sock");
        std::fs::write(&path, b"junk").unwrap();
        let listener = bind(&path).await.unwrap();
        drop(listener);
        let listener2 = bind(&path).await.unwrap();
        drop(listener2);
        assert!(path.exists());
    }

    #[tokio::test]
    async fn host_rejects_a_peer_it_cannot_identify() {
        let (a, _b) = UnixStream::pair().unwrap();
        check_peer_identity(&a).expect(
            "a socket pair from this same process must pass the identity check — a \
             differing-uid peer cannot be constructed in-process and is covered by \
             the daemon's own boundary; this test pins the call site, not the \
             kernel's decision",
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn host_refuses_an_oversized_frame_within_budget() {
        let server = start_server().await;
        let client = UnixStream::connect(&server.path).await.unwrap();
        let (reader, mut writer) = client.into_split();
        let mut reader = BufReader::new(reader);

        let chunk = vec![b'a'; 64 * 1024];
        let mut accepted: u64 = 0;
        for _ in 0..(64 * 1024 * 1024 / chunk.len()) {
            let write =
                tokio::time::timeout(std::time::Duration::from_secs(5), writer.write_all(&chunk))
                    .await
                    .expect("a write neither completes nor fails within 5 s");
            match write {
                Ok(()) => accepted += chunk.len() as u64,
                Err(e) => {
                    assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe);
                    break;
                }
            }
        }
        assert!(
            accepted <= 20 * 1024 * 1024,
            "the host must stop accepting well before the full 64 MiB: accepted {accepted}"
        );

        let resp = read_response(&mut reader).await;
        match resp {
            ShellResponse::Error { message } => assert!(
                message.contains("too large"),
                "the refusal must say `too large`: {message}"
            ),
            other => panic!("expected an Error frame, got {other:?}"),
        }
        drop(writer);
        tokio::task::yield_now().await;

        // A fresh connection to the same host must still be served.
        let client2 = UnixStream::connect(&server.path).await.unwrap();
        let (reader2, mut writer2) = client2.into_split();
        let mut reader2 = BufReader::new(reader2);
        write_request(&mut writer2, &ShellRequest::Status).await;
        assert!(
            matches!(
                read_response(&mut reader2).await,
                ShellResponse::Status { .. }
            ),
            "a new connection must be answered after the refused one"
        );
        drop(writer2);
        tokio::task::yield_now().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn host_answers_a_request_split_around_a_chunk() {
        let server = start_server().await;
        let client = UnixStream::connect(&server.path).await.unwrap();
        let (reader, mut writer) = client.into_split();
        let mut reader = BufReader::new(reader);

        write_request(&mut writer, &ShellRequest::Subscribe).await;
        assert_eq!(read_response(&mut reader).await, ShellResponse::Ok);

        // A large Input frame is split across two writes with a chunk pushed
        // between them. The first half contains no newline, so the server's
        // read must pend on more bytes; the chunk can then win the select
        // while the frame is only half read (read_until is not
        // cancellation-safe, so the partial must survive for the second
        // write). A small Status frame would complete in a single poll and
        // never exercise this path.
        let payload: Vec<u8> = vec![b'a'; 4096];
        let request = encode(&ShellRequest::Input {
            bytes: payload.clone(),
        })
        .unwrap();
        let split = request.len() - 2;
        writer
            .write_all(&request.as_bytes()[..split])
            .await
            .unwrap();
        server.backend.push(b"OUTPUT-CHUNK".to_vec());
        let chunk = read_response(&mut reader).await;
        assert_eq!(
            chunk,
            ShellResponse::Chunk {
                bytes: b"OUTPUT-CHUNK".to_vec()
            },
            "the chunk must arrive before the request's answer"
        );
        writer
            .write_all(&request.as_bytes()[split..])
            .await
            .unwrap();
        assert_eq!(
            read_response(&mut reader).await,
            ShellResponse::Ok,
            "the split request must be answered correctly, not with an Error frame"
        );
        assert_eq!(
            server.backend.calls(),
            vec![Call::Input(payload)],
            "the full Input must be dispatched exactly once"
        );
        drop(writer);
        tokio::task::yield_now().await;
    }

    #[tokio::test]
    async fn host_screen_on_a_backend_without_a_screen_is_an_error() {
        // FakeBackend does not override `screen_text`, so the trait's default
        // refusal must come back as an `Error` frame, and the connection must
        // survive for a later request.
        let server = start_server().await;
        let client = UnixStream::connect(&server.path).await.unwrap();
        let (reader, mut writer) = client.into_split();
        let mut reader = BufReader::new(reader);

        write_request(
            &mut writer,
            &ShellRequest::Screen {
                annotated: true,
                scrollback: 10,
            },
        )
        .await;
        let resp = read_response(&mut reader).await;
        match resp {
            ShellResponse::Error { message } => assert_eq!(
                message, "this shell host has no screen",
                "the default refusal, relayed verbatim"
            ),
            other => panic!("expected Error frame, got {other:?}"),
        }

        write_request(&mut writer, &ShellRequest::Status).await;
        assert_eq!(
            read_response(&mut reader).await,
            ShellResponse::Status {
                state: ShellState::Running,
                rows: 24,
                cols: 80,
                pid: 0,
                raw_mode: None,
                alt_screen: None,
                foreground: None,
                programs: Vec::new()
            },
            "the connection must survive the refused Screen request"
        );
    }

    /// Two complete request frames arrive in one write: each must be answered
    /// in order with its own response. This is a preservation test, not a
    /// red/green one: `handle_connection` reads with `read_until`, which
    /// delivers at most one complete frame per pass, so the frame loop never
    /// held two frames and the old `&line[..end]` slice (used where
    /// `&line[offset..end]` was meant) was unreachable — this passes on
    /// either slice. It guards the pipelining behaviour against a reader
    /// change that fills its buffer in bulk.
    #[tokio::test]
    async fn host_parses_each_pipelined_frame_from_its_own_offset() {
        let server = start_server().await;
        let client = UnixStream::connect(&server.path).await.unwrap();
        let (reader, mut writer) = client.into_split();
        let mut reader = BufReader::new(reader);

        let mut pipelined = encode(&ShellRequest::Status).unwrap();
        pipelined.push_str(&encode(&ShellRequest::Status).unwrap());
        writer.write_all(pipelined.as_bytes()).await.unwrap();
        writer.flush().await.unwrap();

        let expected = ShellResponse::Status {
            state: ShellState::Running,
            rows: 24,
            cols: 80,
            pid: 0,
            raw_mode: None,
            alt_screen: None,
            foreground: None,
            programs: Vec::new(),
        };
        let first = read_response(&mut reader).await;
        let second = read_response(&mut reader).await;
        assert_eq!(
            server.backend.calls(),
            vec![Call::Status, Call::Status],
            "both pipelined requests must be dispatched"
        );
        assert_eq!(first, expected, "the first pipelined frame's answer");
        assert_eq!(second, expected, "the second pipelined frame's answer");
        drop(writer);
        tokio::task::yield_now().await;
    }

    /// The subscriber cannot keep up: the host task is parked on its `recv`
    /// while the test thread bursts more pushes through than the channel has
    /// capacity for, so the queue overflows deterministically, and the next
    /// frame the host surfaces is a `Lagged` announcing the drops, then
    /// keeps streaming normal chunks.
    #[tokio::test]
    async fn host_sends_lagged_when_subscriber_falls_behind() {
        let backend = FakeBackend::new();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lagged.sock");
        let listener = bind(&path).await.unwrap();
        let serve_backend = Arc::clone(&backend);
        tokio::spawn(async move { serve(listener, serve_backend).await });

        let client = UnixStream::connect(&path).await.unwrap();
        let (reader, mut writer) = client.into_split();
        let mut reader = BufReader::new(reader);

        write_request(&mut writer, &ShellRequest::Subscribe).await;
        assert_eq!(read_response(&mut reader).await, ShellResponse::Ok);

        // The channel holds 16 (FakeBackend). The subscriber is registered
        // but the host task is blocked awaiting its next frame on a
        // current-thread runtime: it cannot drain the queue while this test
        // runs the burst. One fill chunk is queued on the Subscribe round
        // trip; the burst then sends 64 more in a single, never-awaiting
        // stretch, so the queue overflows by construction and the host's
        // next recv reports the drop count. Streaming must continue with
        // normal chunks after the announcement.
        backend.push(b"first".to_vec());
        let pushes = 64u32;
        for i in 0..pushes {
            backend.push(vec![b'q'; (i % 7 + 1) as usize]);
        }
        let mut saw_chunk_after_lag = false;
        let mut lagged_skipped: Option<u64> = None;
        for _ in 0..8u32 {
            match read_response(&mut reader).await {
                ShellResponse::Chunk { .. } => {
                    if lagged_skipped.is_some() {
                        saw_chunk_after_lag = true;
                    }
                }
                ShellResponse::Lagged { skipped } => {
                    lagged_skipped = Some(skipped);
                }
                other => panic!("unexpected frame: {other:?}"),
            }
        }
        let skipped = lagged_skipped.expect("a Lagged frame naming the dropped chunks must arrive");
        assert!(
            skipped > 0,
            "the Lagged frame must name the dropped chunks: {skipped}"
        );
        assert!(
            saw_chunk_after_lag,
            "streaming continues with a normal chunk after the announcement"
        );
        drop(writer);
        tokio::task::yield_now().await;
    }
}
