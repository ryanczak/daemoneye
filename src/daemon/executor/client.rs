//! The executor's view of the chat client: one trait that sends a frame and
//! reads one reply line, so the tool-call code is written once against the
//! abstraction and works for both a real client connection and a ghost's
//! absent one.

use crate::daemon::utils::send_response_split;
use crate::ipc::{MAX_IPC_MESSAGE_BYTES, Response, read_bounded_line};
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
        assert_eq!(n, frame.len() + 0, "Cursor without trailing newline");
        assert_eq!(line, frame);
    }
}
