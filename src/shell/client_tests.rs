use super::*;
use crate::shell::PtyBackend;
use crate::shell::host;
use crate::shell::proto::{ShellRequest, encode};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::AsyncBufReadExt;
use tokio::net::UnixStream;

/// A real PTY-backed shell host on a temp socket — exactly the shape F1's
/// probe used. Avoids `launch::run_host` because that owns the per-id
/// instance-lock bookkeeping this client does not need.
struct Host {
    path: PathBuf,
    _dir: tempfile::TempDir,
}

/// Hold the home guard across the PTY spawn (bug-05c-1): no
/// `PtyShell::spawn` may overlap another thread's `set_var`.
async fn spawn_host() -> Host {
    let _home = crate::test_home_guard();
    let dir = tempfile::tempdir().unwrap();
    let cast = dir.path().join("e2e.cast");
    let backend = PtyBackend::spawn("bash", &[], 24, 80, 100, &cast, 0).expect("bash available");
    let path = dir.path().join("shell.sock");
    let listener = host::bind(&path).await.expect("bind the shell socket");
    tokio::spawn(host::serve(listener, Arc::clone(&backend)));
    Host { path, _dir: dir }
}

/// The same host shape with `program`/`args` as the shell's program — the
/// seam the exit tests use to put a program that dies immediately behind
/// an otherwise-live socket.
async fn spawn_host_running(program: &str, args: &[String]) -> Host {
    let _home = crate::test_home_guard();
    let dir = tempfile::tempdir().unwrap();
    let cast = dir.path().join("e2e.cast");
    let backend = PtyBackend::spawn(program, args, 24, 80, 100, &cast, 0)
        .expect("the shell program is spawnable");
    let path = dir.path().join("shell.sock");
    let listener = host::bind(&path).await.expect("bind the shell socket");
    tokio::spawn(host::serve(listener, Arc::clone(&backend)));
    Host { path, _dir: dir }
}

/// A host whose program has already exited, leaving the socket bound and
/// the host process alive but the PTY child gone.
async fn spawn_host_exited() -> Host {
    spawn_host_running("sh", &["-c".to_string(), "exit 0".to_string()]).await
}

#[tokio::test]
async fn client_run_command_returns_the_real_exit_code() {
    let host = spawn_host().await;
    let outcome = run_command(
        &host.path,
        "printf 'CLIENT_OK\\n'; sh -c 'exit 5'",
        "bash",
        Duration::from_secs(10),
    )
    .await
    .expect("the command completes inside the timeout");
    assert_eq!(outcome.exit_code, 5, "real exit code must surface");
    let text = String::from_utf8_lossy(&outcome.output);
    assert!(
        text.contains("CLIENT_OK"),
        "output must contain the command's bytes: {text:?}"
    );
}

#[tokio::test]
async fn client_run_command_output_excludes_the_markers() {
    let host = spawn_host().await;
    let outcome = run_command(
        &host.path,
        "printf 'MARK\\n'; sh -c 'exit 3'",
        "bash",
        Duration::from_secs(10),
    )
    .await
    .expect("the command completes inside the timeout");
    let text = String::from_utf8_lossy(&outcome.output);
    assert!(
        !text.contains("DE_BEG"),
        "the begin marker must be stripped: {text:?}"
    );
    assert!(
        !text.contains("DE_END"),
        "the end marker must be stripped: {text:?}"
    );
    assert!(
        !text.contains('\u{1f}'),
        "marker framing must be stripped: {text:?}"
    );
    assert_eq!(outcome.exit_code, 3);
}

#[tokio::test]
async fn client_run_command_survives_a_chunk_split_mid_marker() {
    let host = spawn_host().await;
    // 20 KB of output forces the PTY reads (≤4 KiB each) to split the
    // stream — and the end marker — across several chunks.
    let outcome = run_command(
        &host.path,
        "head -c 20000 /dev/zero | tr '\\0' 'x'; printf 'TAIL\\n'; sh -c 'exit 2'",
        "bash",
        Duration::from_secs(20),
    )
    .await
    .expect("a large command resolves through accumulation");
    assert_eq!(outcome.exit_code, 2, "exit code survives chunk splits");
    let text = String::from_utf8_lossy(&outcome.output);
    assert!(
        text.contains("TAIL"),
        "the distinct tail must survive: ...{text:?}"
    );
    let x_count = text.chars().filter(|c| *c == 'x').count();
    assert!(
        x_count >= 20000,
        "the streamed bytes must accumulate, not be dropped: {x_count} x's"
    );
}

#[tokio::test]
async fn client_run_command_times_out_on_a_silent_command() {
    let host = spawn_host().await;
    let started = std::time::Instant::now();
    let result = run_command(&host.path, "sleep 30", "bash", Duration::from_millis(500)).await;
    let elapsed = started.elapsed();
    assert!(result.is_err(), "a silent command must Err");
    assert!(
        elapsed < Duration::from_secs(8),
        "the client must fail at the deadline, not wait out the command: elapsed={elapsed:?}"
    );
    let msg = format!("{result:?}");
    assert!(
        msg.contains("timed out") && msg.contains("sleep 30"),
        "the error must name the timeout and the command: {msg}"
    );
}

#[tokio::test]
async fn client_run_command_ignores_interleaved_non_chunk_frames() {
    let host = spawn_host().await;
    // Fire a Status request on a peer connection while the command runs on
    // the command connection: the host answers Status on the peer socket
    // while Chunk frames stream to the command socket, and neither
    // connection's traffic may corrupt the other. The command connection
    // itself also receives — and must ignore — the two `Ok`
    // acknowledgements for its Subscribe and Input frames before any
    // chunk arrives (bug-05a-1 shape from the client side).
    let stream = UnixStream::connect(&host.path)
        .await
        .expect("second connection");
    let (peer_reader, mut peer_writer) = stream.into_split();
    let mut peer_reader = BufReader::new(peer_reader);
    let status_task = tokio::spawn(async move {
        let wire = encode(ShellRequest::Status).expect("encode Status");
        peer_writer
            .write_all(wire.as_bytes())
            .await
            .expect("send Status");
        let mut buf = Vec::new();
        let _ = tokio::time::timeout(
            Duration::from_secs(5),
            peer_reader.read_until(b'\n', &mut buf),
        )
        .await;
    });

    let outcome = run_command(
        &host.path,
        "printf 'INTERLEAVE\\n'; sh -c 'exit 9'",
        "bash",
        Duration::from_secs(15),
    )
    .await
    .expect("the command resolves despite concurrent Status traffic");
    assert_eq!(outcome.exit_code, 9);
    let text = String::from_utf8_lossy(&outcome.output);
    assert!(
        text.contains("INTERLEAVE"),
        "the command's own bytes must be intact: {text:?}"
    );
    let _ = status_task.await;
}

#[tokio::test]
async fn client_run_command_errors_when_the_socket_is_absent() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("missing.sock");
    let started = std::time::Instant::now();
    let result = run_command(&sock, "echo hi", "bash", Duration::from_secs(10)).await;
    let elapsed = started.elapsed();
    assert!(result.is_err(), "an absent socket must Err, not hang");
    assert!(
        elapsed < Duration::from_secs(3),
        "failure must be prompt, not wait out the deadline: elapsed={elapsed:?}"
    );
}

#[tokio::test]
async fn client_spawn_command_returns_before_the_command_finishes() {
    let host = spawn_host().await;
    let mut handle = spawn_command(
        &host.path,
        "sleep 1; printf 'LATE\\n'",
        "bash",
        Duration::from_secs(10),
    )
    .await
    .expect("the handshake completes and the command starts");

    let pending = handle
        .outcome
        .try_recv()
        .expect_err("a still-running command must not have resolved yet");
    assert!(
        matches!(pending, tokio::sync::oneshot::error::TryRecvError::Empty),
        "the call must return while the command still runs: {pending:?}"
    );

    let outcome = handle
        .outcome
        .await
        .expect("the reader task stays alive to deliver")
        .expect("the command finishes inside the timeout");
    let text = String::from_utf8_lossy(&outcome.output);
    assert!(
        text.contains("LATE"),
        "the late bytes must still arrive: {text:?}"
    );
}

#[tokio::test]
async fn client_spawn_command_delivers_the_real_exit_code() {
    let host = spawn_host().await;
    let handle = spawn_command(
        &host.path,
        "sh -c 'exit 7'",
        "bash",
        Duration::from_secs(10),
    )
    .await
    .expect("the command starts");
    let outcome = handle
        .outcome
        .await
        .expect("the reader task delivers")
        .expect("exit 7 is a normal completion");
    assert_eq!(
        outcome.exit_code, 7,
        "the real exit code must survive the detached round-trip, not 0 and not 1"
    );
}

#[tokio::test]
async fn client_spawn_command_delivers_the_output_between_markers() {
    let host = spawn_host().await;
    let handle = spawn_command(
        &host.path,
        "printf 'BG_OK\\n'",
        "bash",
        Duration::from_secs(10),
    )
    .await
    .expect("the command starts");
    let outcome = handle
        .outcome
        .await
        .expect("the reader task delivers")
        .expect("printf cannot fail");
    let text = String::from_utf8_lossy(&outcome.output);
    assert!(
        text.contains("BG_OK"),
        "the command's own bytes must arrive: {text:?}"
    );
    assert!(
        !text.contains("DE_END") && !text.contains("DE_BEG"),
        "the marker literal must be stripped from the delivered output: {text:?}"
    );
}

#[tokio::test]
async fn client_spawn_command_errors_when_the_shell_socket_is_absent() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("missing.sock");
    let result = spawn_command(&sock, "echo hi", "bash", Duration::from_secs(10)).await;
    let err = result.expect_err("a start failure must be an Err from the call itself");
    assert!(
        err.to_string().contains("missing.sock"),
        "the error must name the socket it could not reach: {err:#}"
    );
}

#[tokio::test]
async fn client_spawn_command_timeout_resolves_the_receiver_with_an_error() {
    let host = spawn_host().await;
    let handle = spawn_command(&host.path, "sleep 30", "bash", Duration::from_millis(500))
        .await
        .expect("a silent command still starts");
    let result = handle
        .outcome
        .await
        .expect("the reader task delivers its outcome, including failure")
        .expect_err("a command outliving the timeout must resolve to Err");
    let msg = format!("{result:#}");
    assert!(
        msg.contains("timed out") && msg.contains("sleep 30"),
        "the detached timeout must name the timeout and the command like run_command's: {msg}"
    );
}

#[tokio::test]
async fn client_run_command_and_spawn_command_agree_on_one_command() {
    let host = spawn_host().await;
    let cmd = "printf 'PARITY\\n'; sh -c 'exit 3'";

    let awaited = run_command(&host.path, cmd, "bash", Duration::from_secs(10))
        .await
        .expect("the awaited path completes");
    let detached = spawn_command(&host.path, cmd, "bash", Duration::from_secs(10))
        .await
        .expect("the detached path starts")
        .outcome
        .await
        .expect("the reader task delivers")
        .expect("the detached path completes");

    assert_eq!(
        awaited.exit_code, detached.exit_code,
        "both paths must report the same real exit code"
    );
    assert_eq!(
        String::from_utf8_lossy(&awaited.output),
        String::from_utf8_lossy(&detached.output),
        "both paths must deliver the same output bytes: awaited={:?} detached={:?}",
        String::from_utf8_lossy(&awaited.output),
        String::from_utf8_lossy(&detached.output),
    );
}

/// A fake `ShellBackend` over a real socket, on the `shell::host` tests'
/// pattern — no PTY needed to exercise the client's one-shot round-trips.
mod oneshot {
    use super::*;
    use crate::shell::host::{ShellBackend, bind, serve};
    use crate::shell::proto::ShellState;
    use std::sync::Mutex;

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Call {
        Signal(ShellSignal),
        Input(Vec<u8>),
        Status,
        Screen { annotated: bool, scrollback: u16 },
    }

    struct SignalBackend {
        calls: Mutex<Vec<Call>>,
        status: ShellResponse,
        fail_input: std::sync::atomic::AtomicBool,
    }

    impl SignalBackend {
        fn new(status: ShellResponse) -> Arc<Self> {
            Arc::new(Self {
                calls: Mutex::new(Vec::new()),
                status,
                fail_input: std::sync::atomic::AtomicBool::new(false),
            })
        }
        fn calls(&self) -> Vec<Call> {
            self.calls.lock().unwrap().clone()
        }
        fn fail_input(&self, yes: bool) {
            self.fail_input
                .store(yes, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[async_trait::async_trait]
    impl ShellBackend for SignalBackend {
        async fn input(&self, bytes: &[u8]) -> anyhow::Result<()> {
            self.calls.lock().unwrap().push(Call::Input(bytes.to_vec()));
            if self.fail_input.load(std::sync::atomic::Ordering::SeqCst) {
                Err(anyhow::anyhow!("input rejected"))
            } else {
                Ok(())
            }
        }
        async fn resize(&self, _rows: u16, _cols: u16) -> anyhow::Result<()> {
            Ok(())
        }
        async fn signal(&self, sig: ShellSignal) -> anyhow::Result<()> {
            self.calls.lock().unwrap().push(Call::Signal(sig));
            Ok(())
        }
        async fn status(&self) -> ShellResponse {
            self.calls.lock().unwrap().push(Call::Status);
            self.status.clone()
        }
        async fn screen_text(
            &self,
            annotated: bool,
            scrollback: u16,
        ) -> anyhow::Result<ShellResponse> {
            self.calls.lock().unwrap().push(Call::Screen {
                annotated,
                scrollback,
            });
            Ok(self.status.clone())
        }
        fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Vec<u8>> {
            tokio::sync::broadcast::channel(1).0.subscribe()
        }
    }

    struct Server {
        backend: Arc<SignalBackend>,
        path: PathBuf,
        _dir: tempfile::TempDir,
    }

    async fn start_server(status: ShellResponse) -> Server {
        let backend = SignalBackend::new(status);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("one-shot.sock");
        let listener = bind(&path).await.unwrap();
        let serve_backend = Arc::clone(&backend);
        tokio::spawn(async move { serve(listener, serve_backend).await });
        Server {
            backend,
            path,
            _dir: dir,
        }
    }

    #[tokio::test]
    async fn client_send_signal_round_trips() {
        let server = start_server(ShellResponse::Ok).await;
        send_signal(&server.path, ShellSignal::Stop, Duration::from_secs(5))
            .await
            .expect("the host acknowledges the signal");
        send_signal(&server.path, ShellSignal::Cont, Duration::from_secs(5))
            .await
            .expect("the host acknowledges the second signal");
        assert_eq!(
            server.backend.calls(),
            vec![
                Call::Signal(ShellSignal::Stop),
                Call::Signal(ShellSignal::Cont)
            ],
            "both signals must reach the backend in order"
        );
    }

    #[tokio::test]
    async fn close_falls_back_to_term_on_a_host_without_close() {
        // SignalBackend has no `close` override, so it uses the trait's
        // default refusal: the frame must fall back to a TERM signal.
        let server = start_server(ShellResponse::Ok).await;
        close_or_term(&server.path, Duration::from_secs(5))
            .await
            .expect("the fallback must close");
        assert_eq!(
            server.backend.calls(),
            vec![Call::Signal(ShellSignal::Term)],
            "the refusal must fall back to a TERM signal"
        );
    }

    #[tokio::test]
    async fn client_send_signal_carries_the_host_error_back() {
        // A host that refuses the signal: the Error frame must surface as
        // an `Err` carrying the host's message.
        struct Refusing;
        #[async_trait::async_trait]
        impl ShellBackend for Refusing {
            async fn input(&self, _bytes: &[u8]) -> anyhow::Result<()> {
                Ok(())
            }
            async fn resize(&self, _rows: u16, _cols: u16) -> anyhow::Result<()> {
                Ok(())
            }
            async fn signal(&self, _sig: ShellSignal) -> anyhow::Result<()> {
                Err(anyhow::anyhow!("no such group"))
            }
            async fn status(&self) -> ShellResponse {
                ShellResponse::Ok
            }
            fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Vec<u8>> {
                tokio::sync::broadcast::channel(1).0.subscribe()
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("refusing.sock");
        let listener = bind(&path).await.unwrap();
        tokio::spawn(async move { serve(listener, Arc::new(Refusing)).await });
        let err = send_signal(&path, ShellSignal::Int, Duration::from_secs(5))
            .await
            .expect_err("a refusing host must surface an Err");
        assert!(
            err.to_string().contains("no such group"),
            "the error must carry the host's message: {err:#}"
        );
    }

    #[tokio::test]
    async fn client_status_reports_state() {
        let expected = ShellResponse::Status {
            state: ShellState::Paused,
            rows: 31,
            cols: 100,
            pid: 4711,
            raw_mode: None,
            alt_screen: None,
            foreground: None,
            programs: Vec::new(),
        };
        let server = start_server(expected.clone()).await;
        let answered = status(&server.path, Duration::from_secs(5))
            .await
            .expect("the one-shot Status round-trip answers");
        assert_eq!(answered, expected, "the frame must survive");
        match answered {
            ShellResponse::Status {
                state: ShellState::Paused,
                rows,
                cols,
                pid,
                ..
            } => {
                assert_eq!(rows, 31, "rows round-trip");
                assert_eq!(cols, 100, "cols round-trip");
                assert_eq!(pid, 4711, "pid round-trip");
            }
            other => panic!("expected a Status frame, got {other:?}"),
        }
        assert_eq!(
            server.backend.calls(),
            vec![Call::Status],
            "exactly one Status dispatch"
        );
    }

    #[tokio::test]
    async fn client_screen_round_trip() {
        let expected = ShellResponse::ScreenText {
            text: "line1\n[SEL: picked]\n$ ".into(),
            rows: 24,
            cols: 80,
            cursor: (12, 34),
            alt_screen: true,
            bracketed_paste: false,
            application_cursor: false,
        };
        let server = start_server(expected.clone()).await;
        let answered = screen(&server.path, true, 40, Duration::from_secs(5))
            .await
            .expect("the one-shot Screen round-trip answers");
        assert_eq!(answered, expected, "the frame must survive");
        assert_eq!(
            server.backend.calls(),
            vec![Call::Screen {
                annotated: true,
                scrollback: 40
            }],
            "the request's two fields must reach the backend"
        );
    }

    #[tokio::test]
    async fn send_input_frame_is_acked_by_the_host() {
        let server = start_server(ShellResponse::Ok).await;
        send_input(&server.path, b"hello\n", Duration::from_secs(5))
            .await
            .expect("the host acknowledges the input write");
        send_input(&server.path, b"", Duration::from_secs(5))
            .await
            .expect("an empty write is still acknowledged");
    }

    #[tokio::test]
    async fn send_input_frame_reports_a_host_error() {
        let server = start_server(ShellResponse::Ok).await;
        server.backend.fail_input(true);
        let err = send_input(&server.path, b"hello\n", Duration::from_secs(5)).await;
        assert!(
            err.is_err(),
            "an Error frame surfaces as an Err, not an ack: {err:?}"
        );
        assert!(
            format!("{:#}", err.unwrap_err()).contains("rejected"),
            "the host's message reaches the caller"
        );
    }
}

/// A streaming fake host: a real socket (the `oneshot` module's pattern)
/// whose backend plays a scripted sequence of chunks onto its broadcast
/// channel while the client's read loop runs, and records every byte the
/// client writes on the same connection. This is what lets a test put a
/// sudo-shaped prompt in front of `run_command_with_prompts` and watch
/// the answer arrive as an `Input` frame.
pub(super) mod scripted {
    use super::*;
    use crate::shell::host::{ShellBackend, bind, serve};
    use std::sync::Mutex;

    pub(in crate::shell::client) struct ScriptedBackend {
        /// Every write the client made, byte-exact, in order.
        writes: Mutex<Vec<Vec<u8>>>,
        /// Every signal the client asked the host to raise, in order.
        signals: Mutex<Vec<ShellSignal>>,
        /// The broadcast every connection's subscriber reads from.
        pub(in crate::shell::client) tx: tokio::sync::broadcast::Sender<Vec<u8>>,
    }

    impl ScriptedBackend {
        fn new() -> (Arc<Self>, tokio::sync::broadcast::Sender<Vec<u8>>) {
            let (tx, _) = tokio::sync::broadcast::channel(64);
            let backend = Arc::new(Self {
                writes: Mutex::new(Vec::new()),
                signals: Mutex::new(Vec::new()),
                tx: tx.clone(),
            });
            (backend, tx)
        }

        pub(in crate::shell::client) fn writes(&self) -> Vec<Vec<u8>> {
            self.writes.lock().unwrap().clone()
        }

        fn signals(&self) -> Vec<ShellSignal> {
            self.signals.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl ShellBackend for ScriptedBackend {
        async fn input(&self, bytes: &[u8]) -> anyhow::Result<()> {
            self.writes.lock().unwrap().push(bytes.to_vec());
            Ok(())
        }
        async fn resize(&self, _rows: u16, _cols: u16) -> anyhow::Result<()> {
            Ok(())
        }
        async fn signal(&self, sig: ShellSignal) -> anyhow::Result<()> {
            self.signals.lock().unwrap().push(sig);
            Ok(())
        }
        async fn status(&self) -> ShellResponse {
            ShellResponse::Ok
        }
        fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Vec<u8>> {
            self.tx.subscribe()
        }
    }

    pub(in crate::shell::client) struct ScriptedHost {
        pub(in crate::shell::client) backend: Arc<ScriptedBackend>,
        pub(in crate::shell::client) path: PathBuf,
        _dir: tempfile::TempDir,
    }

    /// Wait until the client's wrapped command arrives in the recorded
    /// writes, so the scripted chunks are published strictly after the
    /// client subscribed to the broadcast.
    pub(in crate::shell::client) async fn await_input(server: &ScriptedHost) -> Vec<u8> {
        for _ in 0..500 {
            {
                let writes = server.backend.writes();
                if let Some(bytes) = writes.first() {
                    return bytes.clone();
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the client never wrote its command to the fake host");
    }

    /// Wait until the host has received `n` inputs: the command, then answers.
    pub(in crate::shell::client) async fn await_writes(backend: &ScriptedBackend, n: usize) {
        for _ in 0..500 {
            if backend.writes().len() >= n {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the host never received {n} inputs");
    }

    /// Wait until the client's wrapped command arrives in a backend's
    /// recorded writes, for hosts whose backend is not a `ScriptedHost`'s.
    /// Generic over the recorded-write getter so a stream host with its own
    /// backend shape can use the same wait.
    pub(crate) async fn await_input_with(read_writes: impl Fn() -> Vec<Vec<u8>>) -> Vec<u8> {
        for _ in 0..500 {
            {
                if let Some(bytes) = read_writes().first() {
                    return bytes.clone();
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the client never wrote its command to the fake host");
    }

    pub(in crate::shell::client) async fn spawn_scripted() -> ScriptedHost {
        let (backend, _) = ScriptedBackend::new();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scripted.sock");
        let listener = bind(&path).await.unwrap();
        let serve_backend = Arc::clone(&backend);
        tokio::spawn(async move { serve(listener, serve_backend).await });
        ScriptedHost {
            backend,
            path,
            _dir: dir,
        }
    }

    /// The marker pair the client's own wrapped command will resolve to,
    /// as a real bash session emits them: the shell executes the wrapped
    /// text's `printf`s, so the raw `\x1f`-framed markers reach the
    /// stream. The nonce is recovered from the recorded command text (the
    /// quoted `DE_''BEG` spelling), keeping it test-private.
    pub(in crate::shell::client) fn markers_for_sent_command(wrapped: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let nonce = nonce_of(wrapped);
        (test_begin_marker(&nonce), test_end_marker(&nonce, 0))
    }

    /// The nonce the client's wrapped command carries, recovered from the
    /// quoted `DE_''BEG` spelling in the recorded command text, keeping it
    /// test-private. Public to this module: the stream host builds markers
    /// from it directly.
    pub(crate) fn nonce_of(wrapped: &[u8]) -> Nonce {
        let text = String::from_utf8_lossy(wrapped);
        let nonce = text
            .split("DE_''BEG ")
            .nth(1)
            .and_then(|rest| rest.split('\\').next())
            .expect("the wrapped command carries its begin marker");
        Nonce(nonce.to_string())
    }

    #[tokio::test]
    async fn run_command_with_prompts_answers_a_prompt() {
        let host = spawn_scripted().await;
        let tx = host.backend.tx.clone();
        let path = host.path.clone();
        let client = tokio::spawn(async move {
            run_command_with_prompts(
                &path,
                "sudo true",
                "bash",
                Duration::from_secs(10),
                |output: &str| {
                    if output.contains("[de-sudo-prompt-0]") {
                        std::future::ready(PromptReply::Send(b"let-me-through\n".to_vec().into()))
                    } else {
                        std::future::ready(PromptReply::Wait)
                    }
                },
            )
            .await
        });
        let sent = await_input(&host).await;
        let (begin, end) = markers_for_sent_command(&sent);
        let backend = Arc::clone(&host.backend);
        let publisher = tokio::spawn(async move {
            tx.send(begin).unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            tx.send(b"\r\n[de-sudo-prompt-0] ".to_vec()).unwrap();
            await_writes(&backend, 2).await;
            tx.send(end).unwrap();
        });
        let outcome = client
            .await
            .expect("the client task joins")
            .expect("the answered prompt completes the command");
        publisher.await.expect("the script task finishes");

        assert_eq!(outcome.exit_code, 0, "the scripted exit code surfaces");
        let writes = host.backend.writes();
        assert_eq!(
            writes.len(),
            2,
            "exactly the command plus the answer crosses the socket: {writes:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&writes[1]),
            "let-me-through\n",
            "the answer reaches the shell byte-exact: {:?}",
            writes[1]
        );
    }

    #[tokio::test]
    async fn run_command_with_prompts_offers_only_output_after_the_last_answer() {
        let host = spawn_scripted().await;
        let tx = host.backend.tx.clone();
        let path = host.path.clone();
        let client = tokio::spawn(async move {
            run_command_with_prompts(
                &path,
                "sudo true",
                "bash",
                Duration::from_secs(10),
                |output: &str| {
                    if output.contains("[de-sudo-prompt-0]") {
                        std::future::ready(PromptReply::Send(b"let-me-through\n".to_vec().into()))
                    } else {
                        std::future::ready(PromptReply::Wait)
                    }
                },
            )
            .await
        });
        let sent = await_input(&host).await;
        let (begin, end) = markers_for_sent_command(&sent);
        let backend = Arc::clone(&host.backend);
        let publisher = tokio::spawn(async move {
            tx.send(begin).unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            tx.send(b"\r\n[de-sudo-prompt-0] ".to_vec()).unwrap();
            await_writes(&backend, 2).await;
            tx.send(b"\r\nROOT_OK\r\n".to_vec()).unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            tx.send(end).unwrap();
        });
        let outcome = client
            .await
            .expect("the client task joins")
            .expect("the command completes");
        let _ = publisher.await;
        assert_eq!(outcome.exit_code, 0, "the scripted outcome is exit 0");

        let writes = host.backend.writes();
        assert_eq!(
            writes.len(),
            2,
            "exactly the command plus one answer crosses the socket; the \
                 ordinary output after the answer must not re-offer the \
                 already-answered prompt: {writes:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&writes[1]),
            "let-me-through\n",
            "the answer reaches the shell byte-exact: {:?}",
            writes[1]
        );
    }

    #[tokio::test]
    async fn run_command_with_prompts_gives_up_without_an_answer() {
        let host = spawn_scripted().await;
        let tx = host.backend.tx.clone();
        let path = host.path.clone();
        let client = tokio::spawn(async move {
            run_command_with_prompts(
                &path,
                "sudo true",
                "bash",
                Duration::from_secs(10),
                |output: &str| {
                    if output.contains("[de-sudo-prompt-1]") {
                        std::future::ready(PromptReply::GiveUp("cannot answer here".to_string()))
                    } else {
                        std::future::ready(PromptReply::Wait)
                    }
                },
            )
            .await
        });
        let sent = await_input(&host).await;
        let (begin, _end) = markers_for_sent_command(&sent);
        tx.send(begin).unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        tx.send(b"\r\n[de-sudo-prompt-1] ".to_vec()).unwrap();
        let err = client
            .await
            .expect("the client task joins")
            .expect_err("a give-up abandons the command with its reason");

        assert!(
            err.to_string().contains("cannot answer here"),
            "the give-up reason is the error: {err:#}"
        );
        assert!(
            err.chain()
                .any(|c| c.downcast_ref::<PromptGivenUp>().is_some()),
            "the give-up is the typed PromptGivenUp, so callers and the \
                 model-facing text can name it: {err:#}"
        );
        // The write races the host's recording task: poll until the
        // cancel write lands (bounded, like `await_input`). Mutation B
        // removes that write, so this test must then fail on the missing
        // byte rather than pass with one write fewer.
        let mut writes = Vec::new();
        for _ in 0..500 {
            writes = host.backend.writes();
            if writes.len() >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_ne!(
            writes.len(),
            1,
            "mutation B guard: the give-up path must still cancel the \
                 prompt with its own write — exactly one write here means the \
                 Ctrl-C byte was dropped"
        );
        assert_eq!(
            writes.len(),
            2,
            "the command plus exactly one cancel write: {writes:?}"
        );
        assert_eq!(
            writes[1],
            b"\x03".to_vec(),
            "the cancel write is the single Ctrl-C byte, never the \
                 credential, never a newline a real sudo would treat as a \
                 wrong password"
        );
    }

    #[tokio::test]
    async fn run_command_is_unchanged_without_prompts() {
        let host = spawn_scripted().await;
        let tx = host.backend.tx.clone();
        let path = host.path.clone();
        let client = tokio::spawn(async move {
            run_command(&path, "echo plain", "bash", Duration::from_secs(10)).await
        });
        let sent = await_input(&host).await;
        let (begin, end) = markers_for_sent_command(&sent);
        tx.send(begin).unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        tx.send(b"plain output\r\n".to_vec()).unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        tx.send(end).unwrap();

        let awaited = client
            .await
            .expect("the client task joins")
            .expect("the plain path completes");

        let writes = host.backend.writes();
        assert_eq!(
            writes.len(),
            1,
            "the always-Wait path never writes beyond the command: {writes:?}"
        );
        assert_eq!(
            awaited.exit_code, 0,
            "the scripted exit code surfaces through the plain path"
        );
        let out = String::from_utf8_lossy(&awaited.output);
        assert!(
            out.contains("plain output") && !out.contains("DE_"),
            "the output is the command's own bytes without marker framing: {out:?}"
        );
    }

    /// Task 5's "identically through both entry points" half: the same
    /// plain command through `run_command_with_prompts` with an always-
    /// `Wait` callback produces the same outcome shape — the exit code,
    /// the exact output, and no write beyond the command itself.
    #[tokio::test]
    async fn run_command_with_prompts_without_a_prompt_matches_run_command() {
        let host = spawn_scripted().await;
        let tx = host.backend.tx.clone();
        let path = host.path.clone();
        let client = tokio::spawn(async move {
            run_command_with_prompts(
                &path,
                "echo plain",
                "bash",
                Duration::from_secs(10),
                |_: &str| async { PromptReply::Wait },
            )
            .await
        });
        let sent = await_input(&host).await;
        let (begin, end) = markers_for_sent_command(&sent);
        tx.send(begin).unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        tx.send(b"plain output\r\n".to_vec()).unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        tx.send(end).unwrap();

        let awaited = client
            .await
            .expect("the client task joins")
            .expect("the always-Wait path completes like run_command");

        let writes = host.backend.writes();
        assert_eq!(
            writes.len(),
            1,
            "the always-Wait callback never writes beyond the command: {writes:?}"
        );
        assert_eq!(
            awaited.exit_code, 0,
            "the scripted exit code surfaces through the always-Wait path"
        );
        let out = String::from_utf8_lossy(&awaited.output);
        assert_eq!(
            out, "plain output",
            "the output is the command's own bytes, identical to run_command's shape"
        );
    }

    /// A command whose output never arrives past its deadline: the timeout
    /// types Ctrl-C into the shell (an `Input` write, never a signal frame)
    /// and, when the shell still answers with its end marker — because the
    /// command handled SIGINT and exited (here, the script emits the markers
    /// after seeing the 0x03) — the error carries that real outcome.
    #[tokio::test]
    async fn timeout_types_ctrl_c_and_returns_the_interrupted_outcome() {
        let host = spawn_scripted().await;
        let tx = host.backend.tx.clone();
        let path = host.path.clone();
        let client =
            tokio::spawn(
                async move { run_command(&path, "cat", "bash", Duration::from_secs(1)).await },
            );
        let wrapped = await_input(&host).await;
        let nonce = nonce_of(&wrapped);
        let begin = test_begin_marker(&nonce);
        let end = test_end_marker(&nonce, 130);
        let publisher = tokio::spawn(async move {
            // Wait past the deadline so the Ctrl-C lands first, then answer
            // it the way a SIGINT-handling command does: with both markers.
            tokio::time::sleep(Duration::from_millis(1400)).await;
            let _ = tx.send(begin);
            tokio::time::sleep(Duration::from_millis(50)).await;
            let _ = tx.send(end);
        });
        let err = client
            .await
            .expect("the client task joins")
            .expect_err("a command past its deadline must be an error");
        publisher.await.expect("the script task finishes");

        let timed_out = err
            .downcast_ref::<CommandTimedOut>()
            .expect("the timeout is a typed CommandTimedOut");
        assert_eq!(
            timed_out.timeout,
            Duration::from_secs(1),
            "the error carries the caller's original timeout: {timed_out:?}"
        );
        let outcome = timed_out
            .interrupted
            .as_ref()
            .expect("the Ctrl-C was answered with a real outcome");
        assert_eq!(
            outcome.exit_code, 130,
            "the interrupted outcome carries the real exit code: {outcome:?}"
        );

        let writes = host.backend.writes();
        assert!(
            writes.iter().skip(1).any(|w| w == &vec![0x03]),
            "the timeout typed \\x03 into the shell as input: {writes:?}"
        );
    }

    /// A command that ignores Ctrl-C: the markers never print, so within the
    /// interrupt grace the read gives up and reports the command as still
    /// running — with no invented outcome.
    #[tokio::test]
    async fn timeout_reports_still_running_when_ctrl_c_is_ignored() {
        let host = spawn_scripted().await;
        let path = host.path.clone();
        let started = tokio::time::Instant::now();
        let result = run_command(&path, "sleep 30", "bash", Duration::from_secs(1)).await;
        let elapsed = started.elapsed();
        let err = result.expect_err("a command past its deadline must be an error");
        // The 1 s deadline plus the 5 s interrupt grace, with slack.
        assert!(
            elapsed < Duration::from_secs(8),
            "the read returns within the timeout plus the grace: {elapsed:?}"
        );
        let timed_out = err
            .downcast_ref::<CommandTimedOut>()
            .expect("the timeout is a typed CommandTimedOut");
        assert!(
            timed_out.interrupted.is_none(),
            "no outcome is invented when Ctrl-C was ignored: {timed_out:?}"
        );
    }

    /// The interrupt is input bytes, never a process-group signal: on a
    /// remote shell the signal would end the ssh connection instead.
    #[tokio::test]
    async fn timeout_never_signals_the_process_group() {
        let host = spawn_scripted().await;
        let tx = host.backend.tx.clone();
        let path = host.path.clone();
        let client =
            tokio::spawn(
                async move { run_command(&path, "cat", "bash", Duration::from_secs(1)).await },
            );
        let wrapped = await_input(&host).await;
        let nonce = nonce_of(&wrapped);
        let begin = test_begin_marker(&nonce);
        let end = test_end_marker(&nonce, 130);
        let publisher = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(1400)).await;
            let _ = tx.send(begin);
            tokio::time::sleep(Duration::from_millis(50)).await;
            let _ = tx.send(end);
        });
        let _ = client
            .await
            .expect("the client task joins")
            .expect_err("a command past its deadline must be an error");
        publisher.await.expect("the script task finishes");
        assert!(
            host.backend.signals().is_empty(),
            "the timeout must never raise a shell signal: {:?}",
            host.backend.signals()
        );
    }

    /// C3: a command that never stops printing must still hit its deadline.
    /// Output keeps flowing every 100 ms — well inside the 500 ms slice —
    /// so no read ever times out on its own; the deadline checks must run
    /// anyway. The command never answers the Ctrl-C, so once the interrupt
    /// grace passes the error is a bare `CommandTimedOut` with no outcome.
    #[tokio::test]
    async fn continuous_output_still_times_out() {
        let host = spawn_scripted().await;
        let tx = host.backend.tx.clone();
        let path = host.path.clone();
        let client =
            tokio::spawn(
                async move { run_command(&path, "yes", "bash", Duration::from_secs(1)).await },
            );
        let wrapped = await_input(&host).await;
        let nonce = nonce_of(&wrapped);
        let begin = test_begin_marker(&nonce);
        let publisher = tokio::spawn(async move {
            let _ = tx.send(begin);
            loop {
                tokio::time::sleep(Duration::from_millis(100)).await;
                let _ = tx.send(b"y\r\n".to_vec());
            }
        });
        let started = tokio::time::Instant::now();
        let err = tokio::time::timeout(Duration::from_secs(15), client)
            .await
            .expect("the deadline must end the read instead of hanging")
            .expect("the client task joins")
            .expect_err("a command past its deadline must be an error");
        publisher.abort();
        let elapsed = started.elapsed();
        let timed_out = err
            .downcast_ref::<CommandTimedOut>()
            .expect("the deadline is a typed CommandTimedOut");
        assert!(
            timed_out.interrupted.is_none(),
            "the command never answered the Ctrl-C, so no outcome is invented: {timed_out:?}"
        );
        assert!(
            elapsed < Duration::from_secs(10),
            "the read ends at the deadline plus the grace, well inside 15 s: {elapsed:?}"
        );
        let writes = host.backend.writes();
        assert!(
            writes
                .iter()
                .skip(1)
                .any(|w| w.as_slice() == [0x03u8].as_slice()),
            "the deadline typed \\x03 into the shell as input: {writes:?}"
        );
    }

    /// C3: output that keeps flowing past the deadline does not stop the
    /// Ctrl-C from being typed, and a command that answers it with its end
    /// marker still delivers that real outcome — exit 130 here.
    #[tokio::test]
    async fn continuous_output_answered_ctrl_c_returns_the_outcome() {
        let host = spawn_scripted().await;
        let tx = host.backend.tx.clone();
        let path = host.path.clone();
        let client =
            tokio::spawn(
                async move { run_command(&path, "yes", "bash", Duration::from_secs(1)).await },
            );
        let wrapped = await_input(&host).await;
        let nonce = nonce_of(&wrapped);
        let begin = test_begin_marker(&nonce);
        let end = test_end_marker(&nonce, 130);
        let tx2 = tx.clone();
        let publisher = tokio::spawn(async move {
            let _ = tx.send(begin);
            // Keep printing until the client aborts this task: the deadline
            // must hold while output flows, unlike a quiet stream.
            loop {
                tokio::time::sleep(Duration::from_millis(100)).await;
                let _ = tx.send(b"y\r\n".to_vec());
            }
        });
        // The Ctrl-C lands at the deadline; once its write is recorded, the
        // script answers it the way a SIGINT-handling command does: with both
        // markers, inside the interrupt grace.
        let mut answered = false;
        for _ in 0..500 {
            if host
                .backend
                .writes()
                .iter()
                .skip(1)
                .any(|w| w.as_slice() == [0x03u8].as_slice())
            {
                let _ = tx2.send(end);
                answered = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(answered, "the deadline typed \\x03 into the shell");
        let err = tokio::time::timeout(Duration::from_secs(15), client)
            .await
            .expect("the deadline must end the read instead of hanging")
            .expect("the client task joins")
            .expect_err("a command past its deadline must be an error");
        publisher.abort();
        let timed_out = err
            .downcast_ref::<CommandTimedOut>()
            .expect("the deadline is a typed CommandTimedOut");
        let outcome = timed_out
            .interrupted
            .as_ref()
            .expect("the command answered the Ctrl-C with a real outcome");
        assert_eq!(
            outcome.exit_code, 130,
            "the interrupted outcome carries the real exit code: {outcome:?}"
        );
    }
}

// ── P1: the linear reader, the bounded offer, the lag gap (M36 phase-15) ──

mod streaming {
    use super::scripted::{await_input_with, markers_for_sent_command, nonce_of};
    use super::*;
    use crate::shell::client::client_read::OutputCutter;

    /// `the_reader_publishes_the_output_so_far` (M52 03a): over a socket pair,
    /// the `watch` receiver sees the command's first line before the command
    /// ends — the read loop publishes the tail as chunks arrive, not only at
    /// the end.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_reader_publishes_the_output_so_far() {
        let (host, tx) = spawn_stream().await;
        let path = host.path.clone();
        let (live_tx, live_rx) = tokio::sync::watch::channel(Vec::new());
        let client = tokio::spawn(async move {
            run_command_with_prompts_and_live(
                &path,
                "echo publish",
                "bash",
                Duration::from_secs(30),
                |_: &str| std::future::ready(PromptReply::Wait),
                Some(&live_tx),
            )
            .await
        });
        let sent = await_input_with(|| host.backend.writes()).await;
        let (begin, end) = markers_for_sent_command(&sent);
        let publisher = tokio::spawn(async move {
            let _ = tx.send(begin);
            tokio::time::sleep(Duration::from_millis(50)).await;
            let _ = tx.send(b"first line\r\n".to_vec());
            // Wait until the receiver has seen the first line, then end the
            // command: the observation must be possible before the end.
            for _ in 0..500 {
                let window = live_rx.borrow().clone();
                if String::from_utf8_lossy(&window).contains("first line") {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let window = live_rx.borrow().clone();
            let seen = String::from_utf8_lossy(&window);
            assert!(
                seen.contains("first line"),
                "the receiver saw the first line before the command ended: {seen:?}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
            let _ = tx.send(end);
        });
        let outcome = client
            .await
            .expect("the client task joins")
            .expect("the command completes");
        publisher.await.expect("the publisher task joins");
        assert_eq!(outcome.exit_code, 0, "the scripted exit code is real");
        let text = String::from_utf8_lossy(&outcome.output);
        assert!(
            text.contains("first line"),
            "the final outcome still carries the full output: {text:?}"
        );
    }
    use crate::shell::host::{ShellBackend, bind, serve};
    use std::sync::Mutex;

    /// A fake host one script controls: a channel of outbound chunk frames,
    /// closed by setting `done`. The frames behind `tx` reach the client
    /// exactly as a PTY reader's would — whole byte vectors in order on a
    /// broadcast the connection subscribes to.
    struct StreamBackend {
        /// The outbound frames: whatever the test queues, the host streams.
        tx: tokio::sync::broadcast::Sender<Vec<u8>>,
        /// Every Input write the client made, so the stream's pacing knows
        /// the client subscribed before the first frame was published.
        writes: Mutex<Vec<Vec<u8>>>,
    }

    impl StreamBackend {
        fn new() -> (Arc<Self>, tokio::sync::broadcast::Sender<Vec<u8>>) {
            let (tx, _) = tokio::sync::broadcast::channel(4096);
            let backend = Arc::new(Self {
                tx: tx.clone(),
                writes: Mutex::new(Vec::new()),
            });
            (backend, tx)
        }

        fn writes(&self) -> Vec<Vec<u8>> {
            self.writes.lock().unwrap().clone()
        }

        fn clear_writes(&self) {
            self.writes.lock().unwrap().clear();
        }
    }

    #[async_trait::async_trait]
    impl ShellBackend for StreamBackend {
        async fn input(&self, bytes: &[u8]) -> anyhow::Result<()> {
            self.writes.lock().unwrap().push(bytes.to_vec());
            Ok(())
        }
        async fn resize(&self, _rows: u16, _cols: u16) -> anyhow::Result<()> {
            Ok(())
        }
        async fn signal(&self, _sig: ShellSignal) -> anyhow::Result<()> {
            Ok(())
        }
        async fn status(&self) -> ShellResponse {
            ShellResponse::Ok
        }
        fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Vec<u8>> {
            self.tx.subscribe()
        }
    }

    struct StreamHost {
        backend: Arc<StreamBackend>,
        path: PathBuf,
        _dir: tempfile::TempDir,
    }

    async fn spawn_stream() -> (StreamHost, tokio::sync::broadcast::Sender<Vec<u8>>) {
        let (backend, tx) = StreamBackend::new();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stream.sock");
        let listener = bind(&path).await.unwrap();
        let serve_backend = Arc::clone(&backend);
        tokio::spawn(async move { serve(listener, serve_backend).await });
        let host = StreamHost {
            backend,
            path,
            _dir: dir,
        };
        (host, tx)
    }

    /// The frames a stream test publishes, in order: the begin marker,
    /// `n_chunks` payload chunks of `chunk_len` bytes, then the end marker
    /// carrying `exit`. Each frame is sent through `tx` directly, so the
    /// test controls the publish rate.
    fn frames_for(wrapped: &[u8], n_chunks: usize, chunk_len: usize, exit: i32) -> Vec<Vec<u8>> {
        let mut end = markers_for_sent_command(wrapped).1;
        end.truncate(end.len() - 3);
        end.extend_from_slice(format!("{exit}\u{1f}\r\n").as_bytes());
        let chunk = vec![b'a'; chunk_len];
        let mut frames = vec![markers_for_sent_command(wrapped).0];
        frames.extend(std::iter::repeat_n(chunk, n_chunks));
        frames.push(end);
        frames
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn read_to_marker_large_output_is_linear() {
        let (host, tx) = spawn_stream().await;
        let mut timings: Vec<(String, std::time::Duration)> = Vec::new();
        for (body_chunks, label) in [(256usize, "1 MiB"), (2048usize, "8 MiB")] {
            let path = host.path.clone();
            let started = std::time::Instant::now();
            let client = tokio::spawn(async move {
                tokio::time::timeout(Duration::from_secs(60), async {
                    run_command_with_prompts(
                        &path,
                        "echo big",
                        "bash",
                        Duration::from_secs(55),
                        |_: &str| async { PromptReply::Wait },
                    )
                    .await
                })
                .await
                .expect("the 60 s bound ends the read instead of hanging")
                .expect("the read resolves inside the bound")
            });
            let sent = await_input_with(|| host.backend.writes()).await;
            for frame in frames_for(sent.as_slice(), body_chunks, 4096, 0) {
                tx.send(frame).expect("the channel accepts");
            }
            let outcome = client.await.expect("the client task joins");
            assert_eq!(
                outcome.exit_code, 0,
                "the scripted exit code is real ({label})"
            );
            timings.push((label.to_string(), started.elapsed()));
            host.backend.clear_writes();
        }
        assert_eq!(timings.len(), 2, "both rounds ran: {timings:?}");
        let small = timings[0].1.as_secs_f64();
        let large = timings[1].1.as_secs_f64();
        assert!(
            large < small * 24.0,
            "the 8 MiB read must not be quadratic: {small:?} → {large:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn read_to_marker_offers_a_bounded_tail() {
        let (host, tx) = spawn_stream().await;
        let path = host.path.clone();
        // The callback answers Wait for every offer and records the longest
        // string it was offered. 1 MiB of output arrives in 256 4-KiB
        // chunks; the longest offer must stay within OFFER_WINDOW — today
        // each offer carries the whole buffer since `offered_at`, which
        // only a `Send`/`GiveUp` advance.
        let longest = std::sync::Arc::new(std::sync::Mutex::new(0usize));
        let longest_cb = std::sync::Arc::clone(&longest);
        let client = tokio::spawn(async move {
            run_command_with_prompts(
                &path,
                "echo plain",
                "bash",
                Duration::from_secs(30),
                move |offered: &str| {
                    let len = offered.len();
                    if len > *longest_cb.lock().unwrap() {
                        *longest_cb.lock().unwrap() = len;
                    }
                    std::future::ready(PromptReply::Wait)
                },
            )
            .await
        });
        let sent = await_input_with(|| host.backend.writes()).await;
        for frame in frames_for(sent.as_slice(), 256, 4096, 0) {
            tx.send(frame).expect("the channel accepts");
        }
        let outcome = client
            .await
            .expect("the client task joins")
            .expect("1 MiB as Read-only offers resolves within the bound");
        assert_eq!(outcome.exit_code, 0);
        let longest = *longest.lock().unwrap();
        assert!(
            longest <= OFFER_WINDOW,
            "the longest offer must stay within OFFER_WINDOW={OFFER_WINDOW}, saw {longest}"
        );
    }
    /// Behaviour item 1, scanned: the end marker, split between two chunks at
    /// every byte offset strictly inside it, is still found with its real
    /// exit code — the chunk-length overlap seals each split. One complete
    /// command per offset, so every split actually reaches a live reader;
    /// the unsplit first-iteration case of a one-command loop never does.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn marker_scan_finds_a_marker_split_at_every_offset() {
        let (host, tx) = spawn_stream().await;
        for split in 1..test_end_marker(&Nonce::new(), 7).len() {
            host.backend.clear_writes();
            let path = host.path.clone();
            let client = tokio::spawn(async move {
                tokio::time::timeout(Duration::from_secs(30), async {
                    run_command_with_prompts(
                        &path,
                        "echo split",
                        "bash",
                        Duration::from_secs(25),
                        |_: &str| std::future::ready(PromptReply::Wait),
                    )
                    .await
                })
                .await
                .expect("the 30 s bound ends the read instead of hanging")
                .expect("the split marker resolves inside the bound")
            });
            let sent = await_input_with(|| host.backend.writes()).await;
            let nonce = nonce_of(sent.as_slice());
            let begin = test_begin_marker(&nonce);
            let end = test_end_marker(&nonce, 7);
            tx.send(begin).ok();
            tx.send(end[..split].to_vec()).ok();
            tx.send(end[split..].to_vec()).ok();
            let outcome = client.await.expect("the client task joins");
            assert_eq!(
                outcome.exit_code,
                7,
                "the end marker split at byte {split} of {} is found with its real exit code",
                end.len()
            );
        }
    }
    /// Behaviour item 4: a `Lagged` frame becomes a visible gap line in the
    /// command's output, exactly where it fell, and the read continues to the
    /// marker so the exit code stays real. The real host only reports a lag
    /// when a subscriber actually falls behind, so this test plays the host
    /// itself: it takes the client's `Subscribe` and `Input` lines, recovers
    /// the nonce the wrapped command carries, and streams the frames by hand —
    /// including the `Lagged` the queue overflow would have produced.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn read_to_marker_reports_a_lag_gap() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lag-gap.sock");
        let listener = bind(&path).await.unwrap();
        let host_task = tokio::spawn(async move {
            let (stream, _) = match listener.accept().await {
                Ok(conn) => conn,
                Err(e) => panic!("the lag-gap host failed to accept: {e}"),
            };
            if let Err(e) = lag_gap_host(stream).await {
                panic!("the lag-gap host failed: {e:#}");
            }
        });

        let path_clone = path.clone();
        let client = tokio::spawn(async move {
            run_command_with_prompts(
                &path_clone,
                "echo gap",
                "bash",
                Duration::from_secs(15),
                |_: &str| std::future::ready(PromptReply::Wait),
            )
            .await
        });
        let outcome = client
            .await
            .expect("the client task joins")
            .expect("the lagged read still resolves to its real exit code");
        host_task.await.expect("the host task joins");
        assert_eq!(outcome.exit_code, 3, "the scripted exit code is real");
        let text = String::from_utf8_lossy(&outcome.output);
        let aaa = text.find("aaa").expect("output holds aaa before the gap");
        let gap = text
            .find("[daemoneye: 7 output chunks dropped here: the reader fell behind]")
            .expect("the gap line names the dropped chunks");
        let bbb = text.find("bbb").expect("output holds bbb after the gap");
        assert!(
            aaa < gap && gap < bbb,
            "the gap line falls between the chunks it separates: {text:?}"
        );
    }

    /// The lag-gap host's one connection: read the client's `Subscribe` and
    /// `Input` lines, recover the markers from the wrapped command, and write
    /// the scripted frame sequence — a begin-marker chunk, `aaa`, the lag
    /// announcement, `bbb`, and the end marker carrying exit 3.
    async fn lag_gap_host(stream: UnixStream) -> anyhow::Result<()> {
        let (reader, mut writer) = stream.into_split();
        let mut reader = BufReader::new(reader);
        let mut line = Vec::new();
        let mut wrapped = None;
        let mut subscribed = false;
        while wrapped.is_none() {
            reader.read_until(b'\n', &mut line).await?;
            if line.is_empty() {
                anyhow::bail!("the client hung up before its command arrived");
            }
            if !line.ends_with(b"\n") {
                continue;
            }
            let complete: Vec<Vec<u8>> = line
                .clone()
                .split_inclusive(|b| *b == b'\n')
                .map(|f| f.to_vec())
                .collect();
            for frame in complete {
                let req: ShellRequest = serde_json::from_slice(frame.trim_ascii())?;
                match req {
                    ShellRequest::Subscribe => {
                        subscribed = true;
                        writer
                            .write_all(encode(&ShellResponse::Ok)?.as_bytes())
                            .await?;
                        writer.flush().await?;
                    }
                    ShellRequest::Input { bytes } => {
                        if !subscribed {
                            anyhow::bail!("the client wrote its command before subscribing");
                        }
                        wrapped = Some(bytes);
                    }
                    other => anyhow::bail!("unexpected request: {other:?}"),
                }
            }
            line.clear();
        }
        let wrapped = wrapped.expect("the wrapped command arrived");
        let nonce = nonce_of(&wrapped);
        let (begin, _) = markers_for_sent_command(&wrapped);
        let end = test_end_marker(&nonce, 3);
        for frame in [
            encode(&ShellResponse::Chunk { bytes: begin })?,
            encode(&ShellResponse::Chunk {
                bytes: b"aaa".to_vec(),
            })?,
            encode(&ShellResponse::Lagged { skipped: 7 })?,
            encode(&ShellResponse::Chunk {
                bytes: b"bbb".to_vec(),
            })?,
            encode(&ShellResponse::Chunk { bytes: end })?,
        ] {
            writer.write_all(frame.as_bytes()).await?;
            writer.flush().await?;
        }
        Ok(())
    }

    /// C3: output past `OUTPUT_CAP` is cut from the middle — the head
    /// through the begin marker and the most recent tail are kept, with a
    /// one-line note where the cut happened, and the exit code stays real.
    /// Streams more than the cap in 64-KiB chunks, then the end marker.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn output_past_the_cap_keeps_head_tail_and_a_note() {
        let (host, tx) = spawn_stream().await;
        let path = host.path.clone();
        let client = tokio::spawn(async move {
            run_command(&path, "yes | head -c 32M", "bash", Duration::from_secs(60)).await
        });
        let sent = await_input_with(|| host.backend.writes()).await;
        let nonce = nonce_of(sent.as_slice());
        let begin = test_begin_marker(&nonce);
        let end = test_end_marker(&nonce, 0);
        let chunk_len = 64 * 1024;
        let chunks = (OUTPUT_CAP * 2) / chunk_len;
        let chunk = vec![b'y'; chunk_len];
        let publisher = tokio::spawn(async move {
            let _ = tx.send(begin);
            for _ in 0..chunks {
                let _ = tx.send(chunk.clone());
            }
            let _ = tx.send(end);
        });
        let outcome = tokio::time::timeout(Duration::from_secs(60), client)
            .await
            .expect("the 60 s bound ends the read instead of hanging")
            .expect("the client task joins")
            .expect("a command that ends inside its deadline completes");
        publisher.await.expect("the script task finishes");
        assert_eq!(outcome.exit_code, 0, "the scripted exit code is real");
        assert!(
            outcome.output.len() <= OUTPUT_CAP,
            "the output is capped: {} bytes",
            outcome.output.len()
        );
        let text = String::from_utf8_lossy(&outcome.output);
        assert!(
            text.contains("bytes of output dropped here"),
            "the cut is announced with the drop note: {text:?}"
        );
        assert!(
            text.ends_with("yyyy"),
            "the tail kept is the most recent bytes sent: …{:?}",
            &text[text.len() - 40..]
        );
    }

    /// C3: the cut is amortized — driving the cutter directly with 4 KiB
    /// chunks totalling three times the cap must cut at most 8 times, so
    /// steady output past the cap does not re-copy the buffer every chunk.
    #[test]
    fn output_cap_cuts_are_amortized() {
        let nonce = Nonce::new();
        let mut cutter = OutputCutter::new(OUTPUT_CAP, &nonce);
        let mut buf = test_begin_marker(&nonce);
        buf.extend_from_slice(b"\r\n");
        let mut offered_at = buf.len();
        let chunk = vec![b'y'; 4 * 1024];
        let total = OUTPUT_CAP * 3;
        let mut cuts = 0;
        for _ in (0..total).step_by(chunk.len()) {
            if cutter.absorb(&mut buf, &chunk, &mut offered_at).is_some() {
                cuts += 1;
            }
        }
        assert!(
            cuts <= 8,
            "4 KiB chunks totalling three times the cap must cut at most 8 times, saw {cuts}"
        );
        assert!(
            buf.len() <= OUTPUT_CAP,
            "the buffer never passes the cap: {} bytes",
            buf.len()
        );
        assert!(offered_at <= buf.len(), "offered_at never points past buf");
    }

    /// C3: exactly one note names the *total* bytes dropped since the begin
    /// marker, so `N + (output length − note length)` equals the bytes the
    /// command actually printed between its markers.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn output_cap_note_counts_every_dropped_byte() {
        let (host, tx) = spawn_stream().await;
        let path = host.path.clone();
        let client = tokio::spawn(async move {
            run_command(&path, "yes | head -c 32M", "bash", Duration::from_secs(60)).await
        });
        let sent = await_input_with(|| host.backend.writes()).await;
        let nonce = nonce_of(sent.as_slice());
        let begin = test_begin_marker(&nonce);
        let end = test_end_marker(&nonce, 0);
        let chunk_len = 64 * 1024;
        let chunks = (OUTPUT_CAP * 2) / chunk_len;
        let between_markers = chunks * chunk_len;
        let chunk = vec![b'y'; chunk_len];
        let publisher = tokio::spawn(async move {
            let _ = tx.send(begin);
            for _ in 0..chunks {
                let _ = tx.send(chunk.clone());
            }
            let _ = tx.send(end);
        });
        let outcome = tokio::time::timeout(Duration::from_secs(60), client)
            .await
            .expect("the 60 s bound ends the read instead of hanging")
            .expect("the client task joins")
            .expect("a command that ends inside its deadline completes");
        publisher.await.expect("the script task finishes");
        let text = String::from_utf8_lossy(&outcome.output);
        let note_start = text
            .find("[daemoneye: ")
            .expect("exactly one note: {text:?}");
        assert_eq!(
            text.find("[daemoneye: "),
            text.rfind("[daemoneye: "),
            "there is exactly one note in the output"
        );
        let note_line_len = text[note_start..]
            .find("]\r\n")
            .map(|p| p + 3)
            .expect("the note ends its own line");
        let n: usize = text[note_start + "[daemoneye: ".len()..]
            .split(" bytes of output dropped here")
            .next()
            .expect("the note names its byte count")
            .parse()
            .expect("the note's byte count is a number");
        assert_eq!(
            n + (text.len() - note_line_len),
            between_markers,
            "the note's N plus the kept bytes must equal the bytes sent between the markers: \
             n={n} kept={} sent={between_markers}",
            text.len() - note_line_len
        );
    }
}

// ── shell-exit detection (M21 phase-08b) ─────────────────────────────────

#[tokio::test]
async fn client_run_command_fails_fast_when_the_shell_is_dead() {
    let host = spawn_host_exited().await;
    let started = std::time::Instant::now();
    let result = run_command(&host.path, "echo hi", "sh", Duration::from_secs(20)).await;
    let elapsed = started.elapsed();
    let err = result.expect_err("exiting the shell must fail the command");
    assert!(
        elapsed < Duration::from_secs(5),
        "the failure must land in seconds, not at the 20 s timeout: {elapsed:?}"
    );
    let text = format!("{err:#}");
    assert!(text.contains("exited"), "the error says exited: {text}");
}

#[tokio::test]
async fn client_run_command_on_a_live_shell_is_not_cut_short_by_the_exit_check() {
    let host = spawn_host().await;
    let outcome = run_command(
        &host.path,
        "sleep 2; echo LIVE_OK",
        "bash",
        Duration::from_secs(10),
    )
    .await
    .expect("the live shell completes the command");
    let text = String::from_utf8_lossy(&outcome.output);
    assert!(
        text.contains("LIVE_OK"),
        "the live command's output must arrive intact: {text:?}"
    );
}

#[tokio::test]
async fn client_run_command_pause_does_not_count_against_the_deadline() {
    let host = spawn_host().await;
    let sock = host.path.clone();
    let task = tokio::spawn(async move {
        run_command(
            &sock,
            "sleep 1; echo PAUSED_OK",
            "bash",
            Duration::from_secs(2),
        )
        .await
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    send_signal(&host.path, ShellSignal::Stop, Duration::from_secs(5))
        .await
        .expect("the shell acknowledges the stop");
    // Sleep past the 2 s limit entirely while paused: none of it may
    // count against the command's deadline.
    tokio::time::sleep(Duration::from_secs(3)).await;
    send_signal(&host.path, ShellSignal::Cont, Duration::from_secs(5))
        .await
        .expect("the shell acknowledges the continue");
    let outcome = task
        .await
        .expect("the command task joins")
        .expect("paused time is not the command's run time");
    let text = String::from_utf8_lossy(&outcome.output);
    assert!(
        text.contains("PAUSED_OK"),
        "the command must complete after the resume, with its output: {text:?}"
    );
}

#[tokio::test]
async fn client_run_command_still_times_out_when_not_paused() {
    let host = spawn_host().await;
    let started = std::time::Instant::now();
    let result = run_command(&host.path, "sleep 5", "bash", Duration::from_secs(1)).await;
    let elapsed = started.elapsed();
    let err = result.expect_err("an unpaused command past its deadline must Err");
    assert!(
        elapsed < Duration::from_secs(8),
        "the extension must apply only while paused; the Ctrl-C grace bounds the return: elapsed={elapsed:?}"
    );
    let msg = format!("{err:#}");
    assert!(
        msg.contains("timed out"),
        "the error must name the timeout: {msg}"
    );
}

#[tokio::test]
async fn client_spawn_command_fails_fast_when_the_shell_program_has_exited() {
    let host = spawn_host_exited().await;
    let started = std::time::Instant::now();
    let handle = spawn_command(&host.path, "echo hi", "sh", Duration::from_secs(20))
        .await
        .expect("the spawn starts");
    let outcome = handle.outcome.await.expect("the reader task joins");
    let elapsed = started.elapsed();
    let err = outcome.expect_err("a dead shell must fail the spawned command");
    assert!(
        elapsed < Duration::from_secs(5),
        "the spawned command must fail in seconds, not at the 20 s timeout: {elapsed:?}"
    );
    let text = format!("{err:#}");
    assert!(text.contains("exited"), "the error says exited: {text}");
}

/// The live check (Task 6): a real `ssh` whose connection is refused in
/// BatchMode — the shape 08c's ghost shells take — fails in seconds with
/// "exited", not at the command's timeout. Run by hand:
/// `cargo test --lib a_batchmode_ssh_shell_that_cannot_connect_fails_fast_on_pinky -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "requires the configured host `pinky` reachable over ssh"]
async fn a_batchmode_ssh_shell_that_cannot_connect_fails_fast_on_pinky() {
    let host = {
        let _home = crate::test_home_guard();
        let dir = tempfile::tempdir().unwrap();
        let known = dir.path().join("known_hosts");
        std::fs::write(&known, b"").unwrap();
        let cast = dir.path().join("e2e.cast");
        let args: Vec<String> = [
            "-tt",
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=8",
            "-o",
            &format!("UserKnownHostsFile={}", known.display()),
            "-o",
            "StrictHostKeyChecking=ask",
            "pinky",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let path = dir.path().join("shell.sock");
        let listener = host::bind(&path).await.expect("bind the shell socket");
        let backend =
            PtyBackend::spawn("ssh", &args, 24, 80, 100, &cast, 0).expect("ssh is on PATH");
        tokio::spawn(host::serve(listener, Arc::clone(&backend)));
        Host { path, _dir: dir }
    };
    let started = std::time::Instant::now();
    let result = run_command(&host.path, "echo hi", "sh", Duration::from_secs(20)).await;
    let elapsed = started.elapsed();
    println!("elapsed={elapsed:?}");
    let err = result.expect_err("a refused ssh must fail the command");
    let text = format!("{err:#}");
    assert!(
        text.contains("exited"),
        "the failure names the exit, not a timeout: {text}"
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "the failure must land in seconds, not at the 20 s timeout: {elapsed:?}"
    );
}

#[test]
fn prompt_reply_debug_hides_the_answer() {
    let reply: PromptReply = PromptReply::Send(b"hunter2\n".to_vec().into());
    let text = format!("{reply:?}");
    assert!(
        !text.contains("hunter2"),
        "the Debug of a Send must never print the answer bytes: {text}"
    );
    assert!(
        text.contains("8 bytes"),
        "the Debug names the answer's length instead: {text}"
    );
}

/// An older host (a binary from before `ShellRequest::Programs`) answers an
/// unknown request with `ShellResponse::Error { message: "malformed frame:
/// …" }` and keeps the connection open; `programs` must then fall back to a
/// full `Status` probe and take the records from its `Status` frame.
#[tokio::test]
async fn programs_falls_back_to_status_on_an_older_host() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.sock");
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    let host = tokio::spawn(async move {
        for expect_programs in [true, false] {
            let (stream, _) = listener.accept().await.expect("the client connects");
            let (reader_half, mut writer) = stream.into_split();
            let mut reader = BufReader::new(reader_half);
            let mut line = Vec::new();
            reader
                .read_until(b'\n', &mut line)
                .await
                .expect("read the request");
            let request: ShellRequest =
                serde_json::from_slice(trim_client_frame(&line)).expect("parse the request");
            let reply = if expect_programs {
                assert!(
                    matches!(request, ShellRequest::Programs),
                    "the first frame is the Programs probe"
                );
                ShellResponse::Error {
                    message: "malformed frame: unknown variant `Programs`".into(),
                }
            } else {
                assert!(
                    matches!(request, ShellRequest::Status),
                    "the fallback re-probes with Status"
                );
                ShellResponse::Status {
                    state: crate::shell::proto::ShellState::Idle,
                    rows: 24,
                    cols: 80,
                    pid: 4242,
                    raw_mode: None,
                    alt_screen: None,
                    foreground: None,
                    programs: vec![legacy_record()],
                }
            };
            let wire = encode(&reply).expect("encode the reply");
            writer
                .write_all(wire.as_bytes())
                .await
                .expect("write the reply");
        }
    });

    let answered = programs(&path, Duration::from_secs(1))
        .await
        .expect("the fallback completes");
    assert_eq!(
        answered,
        Some(vec![legacy_record()]),
        "the records come from the older host's Status frame"
    );
    host.await.expect("the host task joins");
}

/// The record the legacy host answers with; a distinct id so the assertion
/// proves the bytes crossed the socket rather than matching a default.
fn legacy_record() -> crate::shell::program_status::Record {
    crate::shell::program_status::Record {
        id: Some("legacy-1".to_string()),
        state: crate::shell::program_status::State::Done,
        kind: None,
        progress: None,
        app: None,
        title: Some("legacy record".to_string()),
        msg: None,
    }
}

/// Strip the trailing newline the frame protocol uses, as the host does.
fn trim_client_frame(buf: &[u8]) -> &[u8] {
    let end = buf.iter().rposition(|b| !b.is_ascii_whitespace());
    match end {
        Some(i) => &buf[..=i],
        None => buf,
    }
}
