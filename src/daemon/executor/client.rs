//! The executor's view of the chat client: one trait that sends a frame and
//! reads one reply line, so the tool-call code is written once against the
//! abstraction and works for both a real client connection and a ghost's
//! absent one.

use crate::daemon::utils::{KEEPALIVE_PERIOD_SECS, send_response_split};
use crate::ipc::{MAX_IPC_MESSAGE_BYTES, Response, read_bounded_line};
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncWrite};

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
}
