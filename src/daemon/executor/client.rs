//! The executor's view of the chat client: one trait that sends a frame and
//! reads one reply line, so the tool-call code is written once against the
//! abstraction and works for both a real client connection and a ghost's
//! absent one.

use crate::daemon::utils::{KEEPALIVE_PERIOD_SECS, send_response_split};
use crate::ipc::{MAX_IPC_MESSAGE_BYTES, Request, Response, read_bounded_line};
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncWrite};
use tokio::sync::{mpsc, watch};
use zeroize::Zeroizing;

/// One end of the client connection the executor talks prompts and feedback
/// over.
///
/// `Send` is required on the returned futures because the daemon spawns each
/// chat turn with `tokio::spawn`; a future holding a client must be `Send`.
pub trait ToolClient: Send {
    /// Send one frame to the client.
    fn send(&mut self, response: Response) -> impl Future<Output = anyhow::Result<()>> + Send;
    /// Read one reply line into `line`, capped at
    /// [`MAX_IPC_MESSAGE_BYTES`]. `Ok(0)` is EOF.
    fn read_reply(
        &mut self,
        line: &mut Vec<u8>,
    ) -> impl Future<Output = std::io::Result<usize>> + Send;
}

/// A live client connection: borrows the write and read halves of a stream.
pub struct StreamClient<'a, W, R> {
    tx: &'a mut W,
    rx: &'a mut R,
}

impl<'a, W, R> StreamClient<'a, W, R>
where
    W: AsyncWrite + Unpin + Send,
    R: AsyncBufRead + Unpin + Send,
{
    /// Wrap the write and read halves of one connection.
    pub fn new(tx: &'a mut W, rx: &'a mut R) -> Self {
        Self { tx, rx }
    }
}

impl<W, R> ToolClient for StreamClient<'_, W, R>
where
    W: AsyncWrite + Unpin + Send,
    R: AsyncBufRead + Unpin + Send,
{
    async fn send(&mut self, response: Response) -> anyhow::Result<()> {
        send_response_split(self.tx, response).await
    }

    async fn read_reply(&mut self, line: &mut Vec<u8>) -> std::io::Result<usize> {
        read_bounded_line(self.rx, line, MAX_IPC_MESSAGE_BYTES).await
    }
}

/// A ghost's client: a ghost has no user attached, so every frame it sends is
/// discarded and every prompt read through it sees EOF.
pub struct NoClient;

impl ToolClient for NoClient {
    async fn send(&mut self, _response: Response) -> anyhow::Result<()> {
        Ok(())
    }

    async fn read_reply(&mut self, _line: &mut Vec<u8>) -> std::io::Result<usize> {
        Ok(0)
    }
}

/// What a [`RelayClient`] passes to its [`RelayServer`].
enum Relayed {
    Frame(Box<Response>),
    /// The next line from the user is wanted.
    ReplyWanted,
}

/// The client of a task that outlives its tool call: it owns no part of the
/// connection, and what it sends and reads goes through the [`RelayServer`]
/// the tool call holds. Once that is gone, so is the user.
pub struct RelayClient {
    to_user: mpsc::Sender<Relayed>,
    replies: mpsc::Receiver<Zeroizing<Vec<u8>>>,
}

/// The tool call's end of a relay.
pub struct RelayServer {
    from_task: mpsc::Receiver<Relayed>,
    replies: mpsc::Sender<Zeroizing<Vec<u8>>>,
}

/// The two ends of a relay.
pub fn relay_client() -> (RelayClient, RelayServer) {
    let (to_user, from_task) = mpsc::channel(4);
    let (reply_tx, reply_rx) = mpsc::channel(1);
    (
        RelayClient {
            to_user,
            replies: reply_rx,
        },
        RelayServer {
            from_task,
            replies: reply_tx,
        },
    )
}

impl ToolClient for RelayClient {
    async fn send(&mut self, response: Response) -> anyhow::Result<()> {
        self.to_user
            .send(Relayed::Frame(Box::new(response)))
            .await
            .map_err(|_| {
                anyhow::anyhow!(
                    "it was asked for too long after the start. Put the sudo command \
                     first, or run it with wait: true"
                )
            })
    }

    async fn read_reply(&mut self, line: &mut Vec<u8>) -> std::io::Result<usize> {
        if self.to_user.send(Relayed::ReplyWanted).await.is_err() {
            return Ok(0);
        }
        let Some(reply) = self.replies.recv().await else {
            return Ok(0);
        };
        line.extend_from_slice(&reply);
        Ok(reply.len())
    }
}

/// How long [`RelayServer::serve`] waits for the task to ask something.
#[derive(Clone, Copy)]
pub struct AskWindows {
    /// Before the task's first frame.
    pub first: Duration,
    /// After a frame.
    pub next: Duration,
    /// After the user's answer went back.
    pub answered: Duration,
}

impl RelayServer {
    /// Pass the task's frames to `client` and the user's lines back, until the
    /// task has asked for nothing for as long as `windows` say, or has ended. A
    /// question that is with the user is waited for as long as the task itself
    /// waits.
    pub async fn serve<C: ToolClient>(mut self, client: &mut C, windows: AskWindows) {
        let mut quiet = windows.first;
        while let Ok(Some(relayed)) = tokio::time::timeout(quiet, self.from_task.recv()).await {
            match relayed {
                Relayed::Frame(frame) => {
                    if client.send(*frame).await.is_err() {
                        return;
                    }
                    quiet = windows.next;
                }
                Relayed::ReplyWanted => {
                    let mut line = Zeroizing::new(Vec::new());
                    let read = tokio::select! {
                        read = client.read_reply(&mut line) => read,
                        // The task gave up on the answer.
                        _ = self.from_task.recv() => return,
                    };
                    if !matches!(read, Ok(1..)) || self.replies.send(line).await.is_err() {
                        return;
                    }
                    quiet = windows.answered;
                }
            }
        }
    }
}

/// A changed tail is sent at most this often.
const LIVE_TAIL_PERIOD: Duration = Duration::from_millis(500);

/// Drive one foreground run for the user behind `client`: pass its frames and
/// the user's replies through `relay`, keep the connection alive, and send the
/// last lines of its output, which `live` carries, when they have changed. No
/// lines go out while a question is with the user.
///
/// A user who is gone when a reply is wanted reads as EOF to the run, which
/// then cancels its prompt itself. A keepalive or a tail that cannot be sent is
/// an error, as in [`with_keepalive_client`].
pub async fn drive_run_with_live_output<C, F>(
    client: &mut C,
    relay: RelayServer,
    mut live: watch::Receiver<Vec<u8>>,
    tool_call_id: &str,
    run: F,
) -> anyhow::Result<F::Output>
where
    C: ToolClient,
    F: Future,
{
    tokio::pin!(run);
    let RelayServer {
        mut from_task,
        replies,
    } = relay;
    // `None` once the user is gone.
    let mut replies = Some(replies);
    let mut keepalive = ticker(Duration::from_secs(KEEPALIVE_PERIOD_SECS));
    let mut tail_due = ticker(LIVE_TAIL_PERIOD);
    let mut shown = Vec::new();
    let mut typed = Vec::new();
    // A question is with the user, from its frame until the reply.
    let mut asked = false;
    let mut reply_wanted = false;
    // Kept across the loop's turns: a tick may come in the middle of a reply.
    let mut line = Zeroizing::new(Vec::new());
    loop {
        // In this order: a question is seen before the next tail is sent, and
        // a run that is always ready cannot hold up the ticks.
        tokio::select! {
            biased;
            Some(relayed) = from_task.recv() => match relayed {
                Relayed::Frame(frame) => {
                    asked |= matches!(*frame, Response::CredentialPrompt { .. });
                    // Not an error: a run that asked must cancel its prompt.
                    if replies.is_some() && client.send(*frame).await.is_err() {
                        replies = None;
                    }
                }
                Relayed::ReplyWanted => reply_wanted = replies.is_some(),
            },
            read = client.read_reply(&mut line), if reply_wanted => {
                (reply_wanted, asked) = (false, false);
                let reply = std::mem::take(&mut line);
                match &replies {
                    Some(replies) if matches!(read, Ok(1..)) => {
                        typed.extend(credential_in(&reply));
                        let _ = replies.try_send(reply);
                    }
                    _ => replies = None,
                }
            }
            _ = keepalive.tick(), if replies.is_some() => {
                client.send(Response::KeepAlive).await?;
            }
            _ = tail_due.tick(), if replies.is_some() && !asked => {
                // An error says the run has dropped its end: it is over.
                if !live.has_changed().unwrap_or(false) {
                    continue;
                }
                let mut output = live.borrow_and_update().clone();
                super::shell_exec::scrub_answers(&mut output, &typed);
                let lines = super::live_output::tail(&output);
                if !lines.is_empty() && lines != shown {
                    shown.clone_from(&lines);
                    let tool_call_id = tool_call_id.to_string();
                    client.send(Response::ToolOutput { tool_call_id, lines }).await?;
                }
            }
            out = &mut run => {
                // What it sent last.
                while let Ok(relayed) = from_task.try_recv() {
                    if let Relayed::Frame(frame) = relayed {
                        client.send(*frame).await?;
                    }
                }
                return Ok(out);
            }
        }
    }
}

/// An interval whose first tick is one period away, and which skips the ticks
/// it missed.
fn ticker(period: Duration) -> tokio::time::Interval {
    let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    ticker
}

/// What the user typed, if `reply` answers a credential prompt.
fn credential_in(reply: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    match serde_json::from_slice(reply) {
        Ok(Request::CredentialResponse { credential, .. }) => {
            Some(Zeroizing::new(credential.into_inner().into_bytes()))
        }
        _ => None,
    }
}

/// `with_keepalive` for a `ToolClient`: drive `fut` to completion while
/// sending `Response::KeepAlive` through the client every
/// [`KEEPALIVE_PERIOD_SECS`]. A failed keepalive send means the client is
/// gone — the error propagates immediately, which is deliberate: it turns a
/// vanished client into a prompt turn abort instead of a much later EPIPE.
pub async fn with_keepalive_client<C, F, T>(client: &mut C, fut: F) -> anyhow::Result<T>
where
    C: ToolClient + ?Sized,
    F: std::future::Future<Output = T>,
{
    tokio::pin!(fut);
    let mut tick = tokio::time::interval(Duration::from_secs(KEEPALIVE_PERIOD_SECS));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // interval fires immediately on first tick; burn it so the first
    // keepalive goes out after one full period, not at once.
    tick.tick().await;
    loop {
        tokio::select! {
            out = &mut fut => return Ok(out),
            _ = tick.tick() => {
                client.send(Response::KeepAlive).await?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use tokio::io::duplex;

    #[tokio::test]
    async fn no_client_discards_frames_and_reads_eof() {
        let mut client = NoClient;
        client
            .send(Response::Ok)
            .await
            .expect("NoClient::send discards");

        let mut line = b"stale".to_vec();
        let n = client
            .read_reply(&mut line)
            .await
            .expect("NoClient::read_reply is EOF");
        assert_eq!(n, 0, "EOF must return Ok(0)");
        assert_eq!(line, b"stale".to_vec(), "EOF must leave the line untouched");

        let (daemon_side, mut client_side) = duplex(4096);
        let frame = serde_json::to_vec(&Response::Ok).expect("frame serialises");
        {
            let mut daemon_side = daemon_side;
            let mut reader = tokio::io::BufReader::new(&mut client_side);
            let mut stream_client = StreamClient::new(&mut daemon_side, &mut reader);
            stream_client
                .send(Response::Ok)
                .await
                .expect("StreamClient::send writes one frame");
            // daemon_side drops here, so the read below sees EOF after the frame.
        }
        let mut buf = Vec::new();
        let n = {
            use tokio::io::AsyncReadExt;
            client_side
                .read_to_end(&mut buf)
                .await
                .expect("read the frame back")
        };
        assert_eq!(n, frame.len() + 1, "one JSON line plus newline");
        assert_eq!(buf[..frame.len()], frame, "the frame round-trips");
        assert_eq!(buf[frame.len()], b'\n');

        let mut reader = tokio::io::BufReader::new(Cursor::new(frame.clone()));
        let mut sink = tokio::io::sink();
        let mut stream_client = StreamClient::new(&mut sink, &mut reader);
        let mut line = Vec::new();
        let n = stream_client
            .read_reply(&mut line)
            .await
            .expect("read_reply reads one bounded line");
        assert_eq!(n, frame.len(), "Cursor without trailing newline");
        assert_eq!(line, frame);
    }

    const WINDOWS: AskWindows = AskWindows {
        first: Duration::from_secs(9),
        next: Duration::from_secs(3),
        answered: Duration::from_secs(5),
    };

    fn question() -> Response {
        Response::CredentialPrompt {
            id: "q".to_string(),
            prompt: "password".to_string(),
        }
    }

    /// A user who answers `secret` after `delay`.
    async fn answering(mut user: tokio::io::DuplexStream, delay: Duration) -> String {
        use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _};
        let (rx, mut tx) = tokio::io::split(&mut user);
        let mut asked = String::new();
        tokio::io::BufReader::new(rx)
            .read_line(&mut asked)
            .await
            .expect("the question arrives");
        tokio::time::sleep(delay).await;
        tx.write_all(b"secret\n").await.expect("the answer is sent");
        asked
    }

    /// Ask one question through a relay whose user answers after `delay`, and
    /// return what was read and how long `serve` ran.
    async fn ask_through_a_relay(delay: Duration) -> (Vec<u8>, String, Duration) {
        let (daemon, user) = duplex(4096);
        let user = tokio::spawn(answering(user, delay));
        let (mut relay, server) = relay_client();
        let task = tokio::spawn(async move {
            relay.send(question()).await.expect("the question is sent");
            let mut line = Vec::new();
            relay.read_reply(&mut line).await.expect("the answer");
            (line, relay)
        });
        let (rx, mut tx) = tokio::io::split(daemon);
        let mut rx = tokio::io::BufReader::new(rx);
        let mut client = StreamClient::new(&mut tx, &mut rx);
        let began = tokio::time::Instant::now();
        server.serve(&mut client, WINDOWS).await;
        let served = began.elapsed();
        let (line, _relay) = task.await.expect("the task ends");
        (line, user.await.expect("the user"), served)
    }

    #[tokio::test(start_paused = true)]
    async fn a_relay_carries_a_question_and_its_answer() {
        let (line, asked, served) = ask_through_a_relay(Duration::ZERO).await;
        assert!(asked.contains("CredentialPrompt"), "{asked}");
        assert_eq!(line, b"secret\n");
        assert_eq!(served.as_secs(), 5, "it ends after the quiet time");
    }

    /// The quiet time does not run while the question is with the user.
    #[tokio::test(start_paused = true)]
    async fn a_relay_waits_for_an_owed_reply() {
        let (line, _, served) = ask_through_a_relay(Duration::from_secs(60)).await;
        assert_eq!(line, b"secret\n");
        assert_eq!(served.as_secs(), 65);
    }

    /// The first frame may take longer than the ones after it.
    #[tokio::test(start_paused = true)]
    async fn a_relay_waits_longer_for_the_first_frame() {
        for (frames, waits) in [(0, 9), (1, 8 + 3)] {
            let (mut relay, server) = relay_client();
            let task = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(8)).await;
                for _ in 0..frames {
                    relay.send(Response::KeepAlive).await.expect("it is served");
                }
                tokio::time::sleep(Duration::from_secs(60)).await;
            });
            let began = tokio::time::Instant::now();
            server.serve(&mut NoClient, WINDOWS).await;
            assert_eq!(began.elapsed().as_secs(), waits);
            task.abort();
        }
    }

    #[tokio::test]
    async fn a_dropped_relay_reads_eof() {
        let (mut relay, server) = relay_client();
        drop(server);
        let refused = relay.send(question()).await.expect_err("nobody listens");
        assert!(refused.to_string().contains("wait: true"), "{refused}");
        let mut line = Vec::new();
        assert_eq!(relay.read_reply(&mut line).await.expect("EOF"), 0);
        assert!(line.is_empty());
    }

    /// A user who never answers does not hold the tool call once the task has
    /// stopped waiting.
    #[tokio::test(start_paused = true)]
    async fn a_relay_ends_when_the_task_gives_up_on_the_answer() {
        let (daemon, _user) = duplex(4096);
        let (mut relay, server) = relay_client();
        tokio::spawn(async move {
            relay.send(question()).await.expect("the question is sent");
            let mut line = Vec::new();
            let wait = Duration::from_secs(120);
            let _ = tokio::time::timeout(wait, relay.read_reply(&mut line)).await;
        });
        let (rx, mut tx) = tokio::io::split(daemon);
        let mut rx = tokio::io::BufReader::new(rx);
        let mut client = StreamClient::new(&mut tx, &mut rx);
        let began = tokio::time::Instant::now();
        server.serve(&mut client, WINDOWS).await;
        assert_eq!(began.elapsed().as_secs(), 120);
    }

    fn count_keepalives(data: &[u8]) -> usize {
        data.split(|&b| b == b'\n')
            .filter(|line| !line.is_empty())
            .filter(|line| {
                serde_json::from_slice::<Response>(line)
                    .map(|r| matches!(r, Response::KeepAlive))
                    .unwrap_or(false)
            })
            .count()
    }

    /// Captures what `send` writes so the test can count the keepalives.
    struct CountingWriter(Vec<u8>);

    impl tokio::io::AsyncWrite for CountingWriter {
        fn poll_write(
            mut self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            buf: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            self.0.extend_from_slice(buf);
            std::task::Poll::Ready(Ok(buf.len()))
        }

        fn poll_flush(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }

        fn poll_shutdown(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }

    #[tokio::test(start_paused = true)]
    async fn with_keepalive_client_ticks_and_returns_the_output() {
        // A `StreamClient` needs both halves of a connection, so the test
        // pairs a capturing in-memory writer with a cursor reader: the
        // reader never blocks, and the writer records every frame sent.
        let notify = std::sync::Arc::new(tokio::sync::Notify::new());
        let notify_fut = std::sync::Arc::clone(&notify);
        let fut = async move {
            notify_fut.notified().await;
            42
        };
        let task = tokio::spawn(async move {
            let mut writer = CountingWriter(Vec::new());
            let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::<u8>::new()));
            let mut client = StreamClient::new(&mut writer, &mut reader);
            let out = with_keepalive_client(&mut client, fut)
                .await
                .expect("with_keepalive_client");
            let CountingWriter(frames) = writer;
            (out, frames)
        });
        // Paused clock: a single big advance only fires the first re-armed
        // timer; step the clock so each 15 s keepalive tick can fire. The
        // pre-loop yield lets the spawned task register its interval at t=0.
        tokio::task::yield_now().await;
        for _ in 0..3 {
            tokio::time::advance(Duration::from_secs(16)).await;
            tokio::task::yield_now().await;
        }
        notify.notify_one();
        tokio::task::yield_now().await;
        let (out, frames) = task.await.expect("task should complete");
        assert_eq!(out, 42);
        let n = count_keepalives(&frames);
        assert!(
            n >= 1,
            "expected at least one keepalive past one period, got {n}: {:?}",
            String::from_utf8_lossy(&frames)
        );
    }

    /// Drive `run` for a user who answers its question with `pieces`, each sent
    /// so many milliseconds after the one before. Returns every frame with the
    /// millisecond it came at, and what the run returned.
    async fn driven<F>(
        relay: RelayServer,
        live: watch::Receiver<Vec<u8>>,
        pieces: &'static [(u64, &'static str)],
        run: F,
    ) -> (Vec<(u128, Response)>, F::Output)
    where
        F: Future,
    {
        use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _};
        let (daemon, user) = duplex(64 * 1024);
        let began = tokio::time::Instant::now();
        let user = tokio::spawn(async move {
            let (rx, mut tx) = tokio::io::split(user);
            let mut lines = tokio::io::BufReader::new(rx).lines();
            let (ask, asked) = tokio::sync::oneshot::channel::<()>();
            tokio::spawn(async move {
                let _ = asked.await;
                for (after, piece) in pieces {
                    tokio::time::sleep(Duration::from_millis(*after)).await;
                    let _ = tx.write_all(piece.as_bytes()).await;
                }
                std::future::pending::<()>().await;
            });
            let mut ask = Some(ask);
            let mut frames = Vec::new();
            while let Ok(Some(line)) = lines.next_line().await {
                let frame = serde_json::from_str(&line).expect("a Response");
                if matches!(frame, Response::CredentialPrompt { .. })
                    && let Some(ask) = ask.take()
                {
                    let _ = ask.send(());
                }
                frames.push((began.elapsed().as_millis(), frame));
            }
            frames
        });
        let out = {
            let (rx, mut tx) = tokio::io::split(daemon);
            let mut rx = tokio::io::BufReader::new(rx);
            let mut client = StreamClient::new(&mut tx, &mut rx);
            drive_run_with_live_output(&mut client, relay, live, "call-1", run)
                .await
                .expect("the user is there")
        };
        (user.await.expect("the user"), out)
    }

    /// The live lines among `frames`, with their times.
    fn live_lines(frames: &[(u128, Response)]) -> Vec<(u128, String)> {
        frames
            .iter()
            .filter_map(|(at, frame)| match frame {
                Response::ToolOutput { lines, .. } => Some((*at, lines.join("|"))),
                _ => None,
            })
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn a_running_command_sends_its_last_lines() {
        let (_relay, server) = relay_client();
        let (live, shown) = watch::channel(Vec::new());
        let (frames, ()) = driven(server, shown, &[], async {
            for n in 1..=15 {
                live.send_replace(format!("line {n}\r\n").into_bytes());
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            // More output that shows the same lines, then none.
            live.send_replace(b"line 15\r\nhalf a li".to_vec());
            tokio::time::sleep(Duration::from_secs(5)).await;
        })
        .await;
        let sent = live_lines(&frames);
        let times: Vec<u128> = sent.iter().map(|(at, _)| *at).collect();
        assert_eq!(times, [500, 1000, 1500], "{sent:?}");
        assert_eq!(sent[2].1, "line 15");
    }

    /// The hold ends with the answer, and an answer that comes in two pieces,
    /// with ticks between them, arrives whole.
    #[tokio::test(start_paused = true)]
    async fn a_question_holds_back_the_tail_but_not_the_keepalive() {
        let (mut relay, server) = relay_client();
        let (live, shown) = watch::channel(Vec::new());
        let answer = &[(10_000, "sec"), (10_000, "ret\n")];
        let (frames, line) = driven(server, shown, answer, async {
            live.send_replace(b"before\r\n".to_vec());
            // The question falls on a tick.
            tokio::time::sleep(Duration::from_secs(1)).await;
            live.send_replace(b"meanwhile\r\n".to_vec());
            relay.send(question()).await.expect("the question is sent");
            let mut line = Vec::new();
            relay.read_reply(&mut line).await.expect("the answer");
            live.send_replace(b"after\r\n".to_vec());
            tokio::time::sleep(Duration::from_secs(1)).await;
            line
        })
        .await;
        assert_eq!(line, b"secret\n");
        let sent = live_lines(&frames);
        let texts: Vec<&str> = sent.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(texts, ["before", "meanwhile", "after"], "{frames:?}");
        assert!(sent[1].0 >= 21_000, "{sent:?}");
        assert!(
            frames
                .iter()
                .any(|(at, f)| (1_000..21_000).contains(at) && matches!(f, Response::KeepAlive)),
            "{frames:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_run_reads_eof_when_the_user_is_gone() {
        let (mut relay, server) = relay_client();
        let (_live, shown) = watch::channel(Vec::new());
        let began = tokio::time::Instant::now();
        let run = async {
            relay.send(question()).await.expect("the question is sent");
            let first = relay.read_reply(&mut Vec::new()).await.expect("EOF");
            let again = relay.read_reply(&mut Vec::new()).await.expect("EOF");
            (first, again)
        };
        let mut nobody = NoClient;
        let driven = drive_run_with_live_output(&mut nobody, server, shown, "call-1", run);
        let out = tokio::time::timeout(Duration::from_secs(60), driven).await;
        assert_eq!(out.expect("it ends").expect("no error"), (0, 0));
        assert_eq!(began.elapsed(), Duration::ZERO);
    }

    /// The same when the user left before the question was sent.
    #[tokio::test(start_paused = true)]
    async fn a_question_nobody_can_get_reads_eof() {
        let (daemon, user) = duplex(4096);
        drop(user);
        let (mut relay, server) = relay_client();
        let (_live, shown) = watch::channel(Vec::new());
        let (rx, mut tx) = tokio::io::split(daemon);
        let mut rx = tokio::io::BufReader::new(rx);
        let mut client = StreamClient::new(&mut tx, &mut rx);
        let run = async {
            relay.send(question()).await.expect("the relay is there");
            relay.read_reply(&mut Vec::new()).await.expect("EOF")
        };
        let out = drive_run_with_live_output(&mut client, server, shown, "call-1", run).await;
        assert_eq!(out.expect("no error"), 0);
    }

    /// `sudo a | sudo b` can leave the terminal's echo on for the second one.
    #[tokio::test(start_paused = true)]
    async fn an_echoed_password_is_not_in_the_live_lines() {
        let (mut relay, server) = relay_client();
        let (live, shown) = watch::channel(Vec::new());
        let answer = &[(
            100,
            "{\"CredentialResponse\":{\"id\":\"call-1\",\"credential\":\"correct horse\"}}\n",
        )];
        let (frames, _) = driven(server, shown, answer, async {
            relay.send(question()).await.expect("the question is sent");
            let mut line = Vec::new();
            relay.read_reply(&mut line).await.expect("the answer");
            live.send_replace(b"correct horse\r\ndone\r\n".to_vec());
            tokio::time::sleep(Duration::from_secs(1)).await;
        })
        .await;
        let sent = live_lines(&frames);
        assert_eq!(sent.len(), 1, "{frames:?}");
        assert_eq!(sent[0].1, "<REDACTED>|done");
    }

    /// Frames sent just before the run ends are passed on.
    #[tokio::test(start_paused = true)]
    async fn the_last_frames_of_a_run_arrive() {
        let (mut relay, server) = relay_client();
        let (_live, shown) = watch::channel(Vec::new());
        let (frames, ()) = driven(server, shown, &[], async {
            for _ in 0..3 {
                relay.send(Response::KeepAlive).await.expect("it is served");
            }
        })
        .await;
        assert_eq!(frames.len(), 3, "{frames:?}");
    }
}
