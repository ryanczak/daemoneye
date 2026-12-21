//! Client for a shell host's socket: run a marker-wrapped command over the
//! wire frames defined in `proto.rs` and parse the real outcome from the
//! accumulated chunk stream.

use std::path::Path;
use std::time::Duration;

use anyhow::Context;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

use crate::shell::proto::{ShellRequest, ShellResponse, ShellSignal, encode};
use crate::shell::pty::{CommandOutcome, Nonce, wrap_command};
#[cfg(test)]
use crate::shell::test_begin_marker;
#[cfg(test)]
use crate::shell::test_end_marker;

#[path = "client_read.rs"]
mod client_read;
use client_read::read_to_marker;

/// How long one prompt answer may take to reach the shell. Bounded well below
/// any plausible command timeout so a wedged host cannot wedge the caller.
const PROMPT_ROUND_TIMEOUT: Duration = Duration::from_secs(10);

/// The most output, in bytes, one offer to `on_chunk` may carry: the tail of
/// what arrived since the last answer. A prompt sits at the stream's tail
/// (the classifiers match with `contains`), so a bounded window sees it,
/// while a long-running command's output no longer re-decodes whole buffer
/// sizes per chunk.
const OFFER_WINDOW: usize = 4096;

/// How long the shell's output must be quiet before an answer the user has
/// given is typed. The frames that arrived as they typed are read first: if
/// the command's end marker is among them nobody is waiting for the answer,
/// and it is dropped instead of being typed at the shell's own prompt.
const ANSWER_HOLD: Duration = Duration::from_millis(50);

/// The longest an answer is held when the output never goes quiet: another
/// job may print for as long as sudo waits.
const ANSWER_HOLD_CAP: Duration = Duration::from_secs(2);

/// The most output `read_to_marker` accumulates for one command, in bytes.
/// Past this, bytes from the middle are dropped — the head through the begin
/// marker and the most recent tail are kept, with a one-line note where the
/// cut happened — so a command that never stops printing cannot grow the
/// buffer without bound.
pub(crate) const OUTPUT_CAP: usize = 16 * 1024 * 1024;

/// How often `read_to_marker` wakes to ask the host whether the shell's
/// program is still alive. 500 ms keeps a dead shell's failure well under
/// "a few seconds" while staying off a live command's critical path.
const EXIT_POLL_INTERVAL: Duration = Duration::from_millis(500);

/// One `status` probe's own budget. Shorter than a poll interval so the probe
/// itself cannot delay the next slice by more than it saves.
const EXIT_STATUS_TIMEOUT: Duration = Duration::from_secs(1);

/// How long `read_to_marker` keeps draining after the host says the shell's
/// program has exited: an end marker for a command that ran to completion may
/// already be in flight on the connection.
const EXIT_DRAIN_WINDOW: Duration = Duration::from_millis(250);

/// The shell's program exited before this command's end marker arrived.
///
/// Distinct from a timeout on purpose: nothing the caller wrote exceeded any
/// limit, and the command is *not* still running — its shell is gone. The
/// error model sees it and stops saying "may still be running"; the caller is
/// told to aim the command at a live shell instead of retrying into a dead one.
#[derive(Debug)]
pub struct ShellExited {
    /// The command that was sent into the dead shell, as it was sent.
    pub cmd: String,
}

impl std::fmt::Display for ShellExited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "shell exited before the command finished: {:?}",
            self.cmd
        )
    }
}

impl std::error::Error for ShellExited {}

/// How long `read_to_marker` keeps reading for the end marker after it typed
/// Ctrl-C into the shell: a command that handles SIGINT and exits on its own
/// still prints its end marker, and that real outcome must be captured
/// instead of reported as a bare timeout. In the usual bash case nothing
/// answers the Ctrl-C — the wrapped list is aborted whole and the shell is
/// back at its prompt within milliseconds — so the grace ends
/// [`INTERRUPT_IDLE_DRAIN`] after a status probe reports the shell `Idle`,
/// not at once; only a shell still holding the terminal waits out the full
/// duration before the typed [`CommandTimedOut`] is returned.
const INTERRUPT_GRACE: Duration = Duration::from_secs(5);

/// After the interrupt grace's status probe reads `Idle`, how long the read
/// still waits for an end marker already on its way: a command that traps
/// SIGINT can print its end marker and exit within a few milliseconds of
/// that probe, and shortening the deadline to `now + INTERRUPT_IDLE_DRAIN`
/// lets the read catch it — with its real exit code — instead of returning
/// a bare [`CommandTimedOut`] at once.
const INTERRUPT_IDLE_DRAIN: Duration = Duration::from_millis(500);

/// A command's own timeout passed while reading its output. Ctrl-C was typed
/// into the shell (as input bytes, never a signal frame) to free it.
///
/// `interrupted` carries the real outcome when the end marker arrived within
/// [`INTERRUPT_GRACE`] of the interrupt — the command handled SIGINT and
/// exited on its own. `None` is the usual case under bash: Ctrl-C aborts the
/// whole wrapped list, so no end marker ever prints; the shell is at its
/// prompt again and free for the next command, and the read ends
/// [`INTERRUPT_IDLE_DRAIN`] after a status probe reports it `Idle` rather
/// than waiting out the whole grace.
#[derive(Debug)]
pub struct CommandTimedOut {
    /// The caller's original timeout — not the extended post-interrupt
    /// deadline.
    pub timeout: Duration,
    /// The command that was sent into the shell, as it was sent.
    pub cmd: String,
    /// The outcome, when the command answered the Ctrl-C by exiting.
    pub interrupted: Option<CommandOutcome>,
}

impl std::fmt::Display for CommandTimedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "timed out after {:?} waiting for command output: {:?}",
            self.timeout, self.cmd
        )
    }
}

impl std::error::Error for CommandTimedOut {}

/// Send `sig` to the shell hosted at `sock`. Returns when the host has
/// acknowledged, which is not the same as the job having reacted.
pub async fn send_signal(sock: &Path, sig: ShellSignal, timeout: Duration) -> anyhow::Result<()> {
    let stream = UnixStream::connect(sock)
        .await
        .with_context(|| format!("connecting to shell socket at {}", sock.display()))?;
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);

    let wire = encode(ShellRequest::Signal { signal: sig }).context("encoding Signal frame")?;
    writer
        .write_all(wire.as_bytes())
        .await
        .context("sending Signal frame")?;
    writer.flush().await.context("flushing Signal frame")?;

    read_ack(sock, &mut reader, timeout).await
}

/// Write `bytes` into the shell hosted at `sock`. Returns when the host has
/// acknowledged the write, which is not the same as the program having
/// reacted — reading what happened is `read_shell`'s or `watch_shell`'s job.
pub async fn send_input(sock: &Path, bytes: &[u8], timeout: Duration) -> anyhow::Result<()> {
    let stream = UnixStream::connect(sock)
        .await
        .with_context(|| format!("connecting to shell socket at {}", sock.display()))?;
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);

    let wire = encode(ShellRequest::Input {
        bytes: bytes.to_vec(),
    })
    .context("encoding Input frame")?;
    writer
        .write_all(wire.as_bytes())
        .await
        .context("sending Input frame")?;
    writer.flush().await.context("flushing Input frame")?;

    read_ack(sock, &mut reader, timeout).await
}

/// Resize the shell hosted at `sock` to `rows` × `cols`. Returns when the host
/// has acknowledged, which is not the same as the program having reflowed —
/// reading what happened is `read_shell`'s or `watch_shell`'s job.
pub async fn send_resize(
    sock: &Path,
    rows: u16,
    cols: u16,
    timeout: Duration,
) -> anyhow::Result<()> {
    let stream = UnixStream::connect(sock)
        .await
        .with_context(|| format!("connecting to shell socket at {}", sock.display()))?;
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);

    let wire = encode(ShellRequest::Resize { rows, cols }).context("encoding Resize frame")?;
    writer
        .write_all(wire.as_bytes())
        .await
        .context("sending Resize frame")?;
    writer.flush().await.context("flushing Resize frame")?;

    read_ack(sock, &mut reader, timeout).await
}

/// Ask the host to end its shell (`ShellRequest::Close`). A host from before
/// `Close` refuses the frame, so fall back to `Signal { TERM }`, the only
/// closure it understands.
pub async fn close_or_term(sock: &Path, timeout: Duration) -> anyhow::Result<()> {
    let stream = UnixStream::connect(sock)
        .await
        .with_context(|| format!("connecting to shell socket at {}", sock.display()))?;
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);
    let wire = encode(ShellRequest::Close).context("encoding Close frame")?;
    writer
        .write_all(wire.as_bytes())
        .await
        .context("sending Close frame")?;
    writer.flush().await.context("flushing Close frame")?;
    match read_ack(sock, &mut reader, timeout).await {
        Ok(()) => Ok(()),
        Err(_) => send_signal(sock, ShellSignal::Term, timeout).await,
    }
}

/// The shell's current state, rows, cols and pid.
pub async fn status(sock: &Path, timeout: Duration) -> anyhow::Result<ShellResponse> {
    let stream = UnixStream::connect(sock)
        .await
        .with_context(|| format!("connecting to shell socket at {}", sock.display()))?;
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);

    let wire = encode(ShellRequest::Status).context("encoding Status frame")?;
    writer
        .write_all(wire.as_bytes())
        .await
        .context("sending Status frame")?;
    writer.flush().await.context("flushing Status frame")?;

    read_one(sock, &mut reader, timeout).await
}

/// Ask the host for only its terminal's program records
/// (`ShellRequest::Programs`), falling back to a full `Status` probe when the
/// host is from a binary that predates the request. `Some` carries the
/// records; `None` means the read failed or the host answered with
/// something else — a caller that only wants notices proceeds without them.
pub async fn programs(
    sock: &Path,
    timeout: Duration,
) -> anyhow::Result<Option<Vec<crate::shell::program_status::Record>>> {
    let stream = UnixStream::connect(sock)
        .await
        .with_context(|| format!("connecting to shell socket at {}", sock.display()))?;
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);

    let wire = encode(ShellRequest::Programs).context("encoding Programs frame")?;
    writer
        .write_all(wire.as_bytes())
        .await
        .context("sending Programs frame")?;
    writer.flush().await.context("flushing Programs frame")?;

    match read_one(sock, &mut reader, timeout).await {
        Ok(ShellResponse::Programs { programs }) => Ok(Some(programs)),
        Ok(ShellResponse::Error { message }) if message.starts_with("malformed frame") => {
            let status = status(sock, timeout).await?;
            Ok(match status {
                ShellResponse::Status { programs, .. } => Some(programs),
                _ => None,
            })
        }
        Ok(_) => Ok(None),
        Err(_) => Ok(None),
    }
}

/// Read the shell's rendered screen from the host at `sock`: the last
/// `scrollback` rows that scrolled off the top prepended to the visible
/// screen, inverse-video runs marked `[SEL: …]`, and — when `annotated` —
/// the colour runs marked too.
pub async fn screen(
    sock: &Path,
    annotated: bool,
    scrollback: u16,
    timeout: Duration,
) -> anyhow::Result<ShellResponse> {
    let stream = UnixStream::connect(sock)
        .await
        .with_context(|| format!("connecting to shell socket at {}", sock.display()))?;
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);

    let wire = encode(ShellRequest::Screen {
        annotated,
        scrollback,
    })
    .context("encoding Screen frame")?;
    writer
        .write_all(wire.as_bytes())
        .await
        .context("sending Screen frame")?;
    writer.flush().await.context("flushing Screen frame")?;

    read_one(sock, &mut reader, timeout).await
}

/// The single answer frame of a one-shot request that expects `Ok`.
async fn read_ack(
    sock: &Path,
    reader: &mut (impl AsyncBufReadExt + Unpin),
    timeout: Duration,
) -> anyhow::Result<()> {
    let frame = read_one(sock, reader, timeout).await?;
    match frame {
        ShellResponse::Ok => Ok(()),
        ShellResponse::Error { message } => Err(anyhow::anyhow!(
            "shell host at {} rejected the request: {message}",
            sock.display()
        )),
        other => Err(anyhow::anyhow!(
            "shell host at {} answered a signal with {other:?}",
            sock.display()
        )),
    }
}

/// Read exactly one response frame, bounded by `timeout`.
async fn read_one(
    sock: &Path,
    reader: &mut (impl AsyncBufReadExt + Unpin),
    timeout: Duration,
) -> anyhow::Result<ShellResponse> {
    let deadline = tokio::time::Instant::now() + timeout;
    let mut line: Vec<u8> = Vec::new();
    let read = tokio::time::timeout_at(deadline, reader.read_until(b'\n', &mut line)).await;
    let n = match read {
        Ok(Ok(n)) => n,
        Ok(Err(e)) => {
            return Err(e).with_context(|| format!("reading frame from {}", sock.display()));
        }
        Err(_) => anyhow::bail!(
            "timed out after {timeout:?} waiting for the shell host's reply at {}",
            sock.display()
        ),
    };
    if n == 0 {
        anyhow::bail!("shell socket at {} closed before a reply", sock.display());
    }
    serde_json::from_slice::<ShellResponse>(&line).with_context(|| {
        format!(
            "malformed frame from {} while expecting one reply",
            sock.display()
        )
    })
}

/// What the prompt handler decided about the output so far.
pub enum PromptReply {
    /// Nothing to answer; keep reading.
    Wait,
    /// Write these bytes into the shell, unless the command has ended by then,
    /// and keep reading. The payload is a
    /// password or passphrase as often as not, so it is zeroized on drop and
    /// its `Debug` never prints the bytes.
    Send(zeroize::Zeroizing<Vec<u8>>),
    /// Nobody is waiting for an answer any more: type nothing, do not offer
    /// this output again, and keep reading.
    Unwanted,
    /// Stop: this prompt cannot be answered. The command is abandoned. The
    /// string is the reason, surfaced in the returned error.
    GiveUp(String),
}

impl std::fmt::Debug for PromptReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PromptReply::Wait => f.write_str("Wait"),
            PromptReply::Send(bytes) => {
                write!(f, "Send({} bytes redacted)", bytes.len())
            }
            PromptReply::Unwanted => f.write_str("Unwanted"),
            PromptReply::GiveUp(reason) => f.debug_tuple("GiveUp").field(reason).finish(),
        }
    }
}

/// A prompt the caller could not answer was cancelled with Ctrl-C.
#[derive(Debug)]
pub struct PromptGivenUp {
    /// Why the prompt was abandoned, in the caller's words.
    pub reason: String,
}

impl std::fmt::Display for PromptGivenUp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.reason)
    }
}

impl std::error::Error for PromptGivenUp {}

/// How long the shell's output must have been quiet after a Ctrl-C give-up
/// before the caller may reuse it: sudo-rs has already read the next
/// command's bytes as password characters when they land in the same
/// millisecond as the cancel.
const GIVE_UP_QUIET_WINDOW: Duration = Duration::from_millis(300);

/// Hard cap on the give-up settle wait, so a chatty shell cannot stretch the
/// abandon past a bounded time.
const GIVE_UP_SETTLE_CAP: Duration = Duration::from_secs(3);

/// The byte written to cancel a prompt the caller could not answer: a real
/// sudo treats an empty newline as a wrong password and re-prompts.
const GIVE_UP_BYTES: &[u8] = b"\x03";

/// Run `cmd` in the shell hosted at `sock` and return its real outcome, with
/// no prompt handling: the always-[`PromptReply::Wait`] callback keeps every
/// frame flowing exactly as an unwrapped read loop would.
///
/// Opens a single connection, subscribes first so no byte of this command's
/// output can precede the subscription, sends the marker-wrapped command as an
/// `Input` frame, then accumulates `Chunk` frames until `parse_outcome`
/// answers or `timeout` elapses. Every other response frame is ignored —
/// `Ok`, `Status`, `Exited` and `Error` may interleave and are not this
/// command's output. On timeout the error names the command and the timeout;
/// a partial outcome is never returned and an exit code is never invented.
pub async fn run_command(
    sock: &Path,
    cmd: &str,
    shell_name: &str,
    timeout: Duration,
) -> anyhow::Result<CommandOutcome> {
    run_command_with_prompts(sock, cmd, shell_name, timeout, |_: &str| async {
        PromptReply::Wait
    })
    .await
}

/// [`run_command`], reacting to the output while the command is still running.
///
/// Each time a `Chunk` arrives the accumulated output so far is lossy-decoded
/// and handed to `on_chunk`. Its [`PromptReply`] drives the connection:
///
/// - [`PromptReply::Wait`] — keep reading, as `run_command` does.
/// - [`PromptReply::Send(bytes)`] — the bytes are written through **the same
///   single connection's writer**, exactly as the command itself was (the
///   write half is load-bearing: dropping it half-shuts the stream and the
///   host tears the connection down before the end marker arrives). Reading
///   then continues for this command's end marker.
/// - [`PromptReply::Unwanted`] — write nothing and keep reading; the output so
///   far is not offered again.
/// - [`PromptReply::GiveUp(reason)`] — cancel the prompt with the single byte
///   `0x03` (Ctrl-C, an input byte, not a signal frame): a real sudo treats
///   an empty newline as a wrong password and re-prompts, eating the next
///   command's bytes. The shell's output is then given time to settle —
///   quiet for [`GIVE_UP_QUIET_WINDOW`], capped at [`GIVE_UP_SETTLE_CAP`] —
///   so the caller's next command cannot be read as password characters, and
///   the reason is returned as an error whose chain carries
///   [`PromptGivenUp`]. The command's end marker is **not** awaited: on
///   sudo-rs it never comes after a cancel.
///
/// A give-up is acted on as it is returned. An answer is held until the output
/// has been quiet for [`ANSWER_HOLD`], so it is dropped when the command ended
/// while the user was typing; output that arrived meanwhile is offered once
/// the answer is typed, because it may hold another program's prompt. `on_chunk` is free to answer a later chunk differently —
/// there is no internal dedup — so a caller that must answer a given prompt
/// only once tracks that itself (Task 4 does, by root the answer in the
/// sentinel and a fresh sentinel per command).
pub async fn run_command_with_prompts<F, Fut>(
    sock: &Path,
    cmd: &str,
    shell_name: &str,
    timeout: Duration,
    on_chunk: F,
) -> anyhow::Result<CommandOutcome>
where
    F: FnMut(&str) -> Fut,
    Fut: std::future::Future<Output = PromptReply>,
{
    run_command_with_prompts_and_live(sock, cmd, shell_name, timeout, on_chunk, None).await
}

/// [`run_command_with_prompts`], publishing the command's output tail to
/// `live` as it arrives: after every chunk the last
/// [`client_read::LIVE_WINDOW_BYTES`] of what the command has printed are
/// sent through the `watch` channel, so a caller can show them while the
/// command still runs. `None` is `run_command_with_prompts` exactly.
pub async fn run_command_with_prompts_and_live<F, Fut>(
    sock: &Path,
    cmd: &str,
    shell_name: &str,
    timeout: Duration,
    mut on_chunk: F,
    live: Option<&tokio::sync::watch::Sender<Vec<u8>>>,
) -> anyhow::Result<CommandOutcome>
where
    F: FnMut(&str) -> Fut,
    Fut: std::future::Future<Output = PromptReply>,
{
    let (mut reader, mut writer, nonce) = start_command(sock, cmd, shell_name).await?;
    // The writing half must outlive the read loop: tokio shuts the stream's
    // write direction down when it is dropped, and a host that reads EOF on
    // its side tears the connection down — before the end marker could ever
    // arrive. So it is dropped only after the read loop returns. Prompt
    // answers flow through this same writer, never a second connection.
    let result = read_to_marker(
        &mut reader,
        &nonce,
        sock,
        cmd,
        timeout,
        &mut writer,
        &mut on_chunk,
        live,
    )
    .await;
    drop(writer);
    result
}

/// Connect, subscribe, and write the marker-wrapped command. Returns the
/// reader, the still-open write half, and the nonce the command's end marker
/// will carry. Everything that can fail *before the command is running* fails
/// here. The caller keeps the write half alive until it is done with the
/// connection: dropping it half-shuts the stream (tokio's documented
/// `OwnedWriteHalf` drop), which the host reads as end-of-writes.
async fn start_command(
    sock: &Path,
    cmd: &str,
    shell_name: &str,
) -> anyhow::Result<(
    BufReader<tokio::net::unix::OwnedReadHalf>,
    tokio::net::unix::OwnedWriteHalf,
    Nonce,
)> {
    let stream = UnixStream::connect(sock)
        .await
        .with_context(|| format!("connecting to shell socket at {}", sock.display()))?;
    let (reader, mut writer) = stream.into_split();
    let reader = BufReader::new(reader);

    // Subscribe before writing, so no byte of this command's output can
    // precede the subscription.
    let wire = encode(ShellRequest::Subscribe).context("encoding Subscribe frame")?;
    writer
        .write_all(wire.as_bytes())
        .await
        .context("sending Subscribe frame")?;

    let nonce = Nonce::new();
    let wrapped = wrap_command(cmd, &nonce, shell_name);
    let wire = encode(ShellRequest::Input {
        bytes: wrapped.into_bytes(),
    })
    .context("encoding Input frame")?;
    writer
        .write_all(wire.as_bytes())
        .await
        .context("sending Input frame")?;
    writer.flush().await.context("flushing Input frame")?;
    Ok((reader, writer, nonce))
}

/// A command that was started in a shell but not awaited.
#[derive(Debug)]
pub struct CommandHandle {
    /// Resolves once the end marker arrives, the timeout expires, or the
    /// socket closes. A dropped receiver simply discards the outcome; the
    /// reader task ends at its own deadline either way.
    pub outcome: tokio::sync::oneshot::Receiver<anyhow::Result<CommandOutcome>>,
}

/// Start `cmd` in the shell at `sock` and return **as soon as it is running**.
///
/// The handshake — connect, subscribe, write, flush — completes before this
/// returns, so a missing socket, a dead host or an encode failure is an `Err`
/// from this call. After `Ok`, the command is running and its outcome arrives
/// on [`CommandHandle::outcome`]; a start failure is never delivered as a late
/// outcome, because the caller must be able to tell the model "it is running"
/// or "it did not start" synchronously.
///
/// The write half moves into the reader task and is dropped only when that
/// task ends, so the connection stays open in both directions for as long as
/// the outcome can still arrive — the host must not see EOF on its read side
/// while the command runs.
pub async fn spawn_command(
    sock: &Path,
    cmd: &str,
    shell_name: &str,
    timeout: Duration,
) -> anyhow::Result<CommandHandle> {
    let (reader, mut writer, nonce) = start_command(sock, cmd, shell_name).await?;
    let task_sock = sock.to_path_buf();
    let task_cmd = cmd.to_string();
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let mut reader = reader;
        let mut never_wait = |_: &str| async { PromptReply::Wait };
        let result = read_to_marker(
            &mut reader,
            &nonce,
            &task_sock,
            &task_cmd,
            timeout,
            &mut writer,
            &mut never_wait,
            None,
        )
        .await;
        // The writer must outlive the read loop: dropping it half-closes the
        // stream and the host tears the connection down before the end marker
        // can arrive. It dies here, when the outcome has already been handed
        // over.
        drop(writer);
        let _ = tx.send(result);
    });
    Ok(CommandHandle { outcome: rx })
}

#[cfg(test)]
#[path = "client_grace_tests.rs"]
mod grace_tests;
#[cfg(test)]
#[path = "client_prompt_tests.rs"]
mod prompt_tests;
#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
