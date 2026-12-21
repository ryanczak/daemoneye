//! The executor's view of the chat client: one trait that sends a frame and
//! reads one reply line, so the tool-call code is written once against the
//! abstraction and works for both a real client connection and a ghost's
//! absent one.

use crate::daemon::utils::{KEEPALIVE_PERIOD_SECS, send_response_split};
use crate::ipc::{MAX_IPC_MESSAGE_BYTES, Response, read_bounded_line};
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncWrite};
use tokio::sync::mpsc;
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

/// How often the loop sends the tail at most: a changed tail goes out once
/// per this interval at the most.
const LIVE_TAIL_PERIOD: Duration = Duration::from_millis(500);

/// Drive one foreground run against the chat: run `fut` to completion while
/// forwarding every frame the run sends to `client`, taking the user's reply
/// the run asks for, sending `Response::KeepAlive` every
/// [`KEEPALIVE_PERIOD_SECS`] — including while a question is with the user —
/// and sending `Response::ToolOutput { tool_call_id, lines }` with the tail
/// [`live_rx`] carries at most every [`LIVE_TAIL_PERIOD`], only when it
/// differs from the last one sent.
///
/// The loop owns `client` for the whole run: the run's prompts and replies
/// go through the same connection, so the run can never silence the client
/// past its patience — that is what `with_keepalive_client` was for the
/// non-sudo arm, and what the sudo arm lacked.
///
/// `fut` ends when the command has, but its relay may still hold one last
/// frame (the run's final result); the loop takes what is left in the relay
/// before returning. A failed send means the client is gone — the error
/// propagates, the same way [`with_keepalive_client`]'s does.
pub async fn drive_run_with_live_output<C, F, T>(
    client: &mut C,
    relay_server: RelayServer,
    mut live_rx: Option<tokio::sync::watch::Receiver<Vec<u8>>>,
    tool_call_id: &str,
    fut: F,
) -> anyhow::Result<T>
where
    C: ToolClient,
    F: std::future::Future<Output = T>,
{
    tokio::pin!(fut);
    let RelayServer {
        mut from_task,
        replies,
    } = relay_server;
    let mut tick = tokio::time::interval(Duration::from_secs(KEEPALIVE_PERIOD_SECS));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tick.tick().await;
    let mut tail_tick = tokio::time::interval(LIVE_TAIL_PERIOD);
    tail_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tail_tick.tick().await;
    let mut last_sent: Option<Vec<String>> = None;
    // A question is with the user from the relayed `ReplyWanted` until its
    // reply is delivered; no tail goes out in between.
    let mut question_open = false;
    // The run's first relayed frame is a credential prompt's: the question
    // is with the user from that frame on, even before the run's read of the
    // reply shows up in the relay — the two are sent back to back, and a
    // tail that slips in between would show while the question is open.
    let mut frame_relayed = false;
    let mut held_relayed: Option<Relayed> = None;
    loop {
        let mut reply_line = Zeroizing::new(Vec::new());
        // A changed tail is read before the select so the send happens even
        // when nothing else wakes the loop: the tail tick fires it.
        let changed = match live_rx.as_mut() {
            Some(rx) => {
                let tail = rx.borrow_and_update().clone();
                let lines = crate::daemon::executor::live_output::tail(&tail);
                if lines.is_empty() || last_sent.as_ref() == Some(&lines) {
                    None
                } else {
                    Some(lines)
                }
            }
            None => None,
        };
        tokio::select! {
            out = &mut fut => {
                // The run is over, but its relay may hold one last frame:
                // take what is left before returning.
                while let Ok(relayed) = from_task.try_recv() {
                    match relayed {
                        Relayed::Frame(frame) => {
                            if client.send(*frame).await.is_err() {
                                return Ok(out);
                            }
                        }
                        Relayed::ReplyWanted => return Ok(out),
                    }
                }
                return Ok(out);
            }
            _ = tick.tick() => {
                client.send(Response::KeepAlive).await?;
            }
            _ = tail_tick.tick() => {
                // A reply the relay has already queued but this select has
                // not picked yet counts as a question with the user: the
                // tick arm must not win the race against it.
                let mut pending_reply = match from_task.try_recv() {
                    // Put back what this arm peeked: a Frame goes out on the
                    // next iteration, a ReplyWanted opens the question now.
                    Ok(relayed) => {
                        if matches!(relayed, Relayed::ReplyWanted) {
                            question_open = true;
                        } else {
                            held_relayed = Some(relayed);
                        }
                        true
                    }
                    Err(_) => false,
                };
                if !pending_reply {
                    // A run that is runnable but not yet polled may be about
                    // to ask; let it, then look again.
                    tokio::task::yield_now().await;
                    pending_reply = from_task
                        .try_recv()
                        .is_ok_and(|r| {
                            if matches!(r, Relayed::ReplyWanted) {
                                question_open = true;
                            } else {
                                held_relayed = Some(r);
                            }
                            true
                        });
                }
                if let Some(lines) = (!question_open && !frame_relayed && !pending_reply)
                    .then_some(())
                    .and(changed.clone())
                {
                    client
                        .send(Response::ToolOutput {
                            tool_call_id: tool_call_id.to_string(),
                            lines,
                        })
                        .await?;
                    last_sent = changed;
                }
            }
            relayed = from_task.recv(), if from_task.capacity() > 0 => {
                if let Some(relayed) = held_relayed.take() {
                    handle_relayed(relayed, client, &mut question_open, &mut frame_relayed)
                        .await?;
                    continue;
                }
                let Some(relayed) = relayed else {
                    // The run's relay is gone; keep driving the future.
                    continue;
                };
                handle_relayed(relayed, client, &mut question_open, &mut frame_relayed).await?;
            }
            // While a question is with the user its reply is awaited here —
            // as its own select arm, so the keepalive and the held tail's
            // ticks keep running around it.
            reply = client.read_reply(&mut reply_line), if question_open => {
                question_open = false;
                if !matches!(reply, Ok(1..)) || replies.send(reply_line).await.is_err() {
                    // The user is gone or the answer could not be delivered;
                    // the run will see it on its next read.
                }
            }
        }
    }
}

/// One relayed item: a frame goes to the client; a `ReplyWanted` opens the
/// question (the reply itself is awaited by the loop's own arm).
async fn handle_relayed<C>(
    relayed: Relayed,
    client: &mut C,
    question_open: &mut bool,
    frame_relayed: &mut bool,
) -> anyhow::Result<()>
where
    C: ToolClient,
{
    match relayed {
        Relayed::Frame(frame) => {
            *frame_relayed = true;
            client.send(*frame).await?;
        }
        Relayed::ReplyWanted => *question_open = true,
    }
    Ok(())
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

    /// The run's future, framed: it sends one frame and reads one reply
    /// through the relay the caller holds.
    async fn relaying_run(
        mut relay: RelayClient,
        asked: tokio::sync::oneshot::Sender<()>,
    ) -> anyhow::Result<String> {
        relay.send(question()).await.expect("the question is sent");
        let _ = asked.send(());
        let mut line = Vec::new();
        let n = relay.read_reply(&mut line).await.expect("the answer");
        Ok(String::from_utf8_lossy(&line[..n]).into_owned())
    }

    /// While a reply is owed the loop still sends `KeepAlive` every period,
    /// never a `ToolOutput`, and the reply still reaches the run. The user
    /// half reads everything the daemon writes, so a wrongly-ordered
    /// `ToolOutput` cannot hide behind a one-line read.
    #[tokio::test(start_paused = true)]
    async fn a_question_holds_back_the_tail_but_not_the_keepalive() {
        let (daemon, user) = duplex(4096);
        // Reads until EOF and answers the credential prompt 10 s in.
        let user = tokio::spawn(async move {
            use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _};
            let (rx, mut tx) = tokio::io::split(user);
            let mut reader = tokio::io::BufReader::new(rx);
            let mut transcript = String::new();
            let mut line = String::new();
            let mut answered = false;
            loop {
                line.clear();
                match reader.read_line(&mut line).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                transcript.push_str(&line);
                if !answered && transcript.contains("CredentialPrompt") {
                    answered = true;
                    tokio::time::sleep(Duration::from_secs(20)).await;
                    tx.write_all(b"secret\n").await.expect("the answer is sent");
                }
            }
            transcript
        });
        let (relay, server) = relay_client();
        let (asked_tx, asked_rx) = tokio::sync::oneshot::channel();
        let run = relaying_run(relay, asked_tx);
        let (live_tx, live_rx) = tokio::sync::watch::channel(b"changed\r\n".to_vec());
        let task = tokio::spawn(async move {
            let (rx, mut tx) = tokio::io::split(daemon);
            let mut rx = tokio::io::BufReader::new(rx);
            let mut client = StreamClient::new(&mut tx, &mut rx);
            drive_run_with_live_output(&mut client, server, Some(live_rx), "call-1", run).await
        });
        tokio::task::yield_now().await;
        asked_rx.await.expect("the run asked");
        drop(live_tx); // the sender is gone; the receiver keeps the last tail
        // The run ends when the answer arrives (t=10 s); the duplex closes
        // with the loop, so the user task reads everything written before
        // EOF and no send can race a closed pipe.
        let answer = task
            .await
            .expect("the task joins")
            .ok()
            .and_then(|a| a.ok());
        let written = user.await.expect("the user answers");
        assert!(written.contains("CredentialPrompt"), "{written}");
        let frames: Vec<Response> = written
            .split('\n')
            .filter(|l| !l.is_empty())
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        assert!(
            frames
                .iter()
                .all(|f| !matches!(f, Response::ToolOutput { .. })),
            "while a reply is owed no ToolOutput goes out: {written} FRAMES={frames:?}"
        );
        assert!(
            frames.iter().any(|f| matches!(f, Response::KeepAlive)),
            "keepalives go out while a reply is owed: {written}"
        );
        assert_eq!(answer.expect("the run's outcome"), "secret\n");
    }

    /// A changed tail goes out at most once per 500 ms, and an unchanged one
    /// is not sent again.
    #[tokio::test(start_paused = true)]
    async fn a_running_command_sends_its_last_lines() {
        let (daemon, mut user) = duplex(4096);
        let (_relay, server) = relay_client();
        let (live_tx, live_rx) = tokio::sync::watch::channel(Vec::new());
        let fut = std::future::pending::<()>();
        let task = tokio::spawn(async move {
            let (rx, mut tx) = tokio::io::split(daemon);
            let mut rx = tokio::io::BufReader::new(rx);
            let mut client = StreamClient::new(&mut tx, &mut rx);
            let _ =
                drive_run_with_live_output(&mut client, server, Some(live_rx), "call-1", fut).await;
        });
        // The spawned task must register its intervals first; yield twice so
        // the loop's first poll has run and its tail tick is armed.
        tokio::task::yield_now().await;
        tokio::task::yield_now().await;
        // The first tail: it goes out on the first tick after it changed.
        let _ = live_tx.send(b"one\r\n".to_vec());
        tokio::time::advance(Duration::from_millis(500)).await;
        tokio::task::yield_now().await;
        tokio::task::yield_now().await;
        // Changed again within the same period: still at most one send per
        // period, carrying the newest tail.
        let _ = live_tx.send(b"two\r\n".to_vec());
        tokio::time::advance(Duration::from_millis(500)).await;
        tokio::task::yield_now().await;
        tokio::task::yield_now().await;
        // Unchanged for a period: nothing new goes out.
        tokio::time::advance(Duration::from_millis(500)).await;
        tokio::task::yield_now().await;
        tokio::task::yield_now().await;
        task.abort();
        let mut raw = Vec::new();
        use tokio::io::AsyncReadExt as _;
        let _ = user.read_to_end(&mut raw).await;
        let outputs: Vec<String> = raw
            .split(|b| *b == b'\n')
            .filter(|l| !l.is_empty())
            .filter_map(|l| serde_json::from_slice::<Response>(l).ok())
            .filter_map(|r| match r {
                Response::ToolOutput { lines, .. } => Some(lines.join("|")),
                _ => None,
            })
            .collect();
        assert_eq!(
            outputs,
            vec!["one".to_string(), "two".to_string()],
            "one send per change, never for an unchanged tail: {outputs:?}"
        );
    }
}
