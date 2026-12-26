//! The stop door of a background or handed-off run (M53 01b2): while its
//! completion watcher waits for the outcome, the run's stop sentinel is
//! polled, and a `/stop <run>` interrupts the command once with Ctrl-C. The
//! completion notice still arrives and reports what the interrupted command
//! did — a stop is an interrupt, not a cancellation.

use std::time::Duration;

use super::knowledge::SIGNAL_TIMEOUT;
use crate::daemon::run::{RunId, STOP_POLL_INTERVAL, clear_sentinel, sentinel_present};
use crate::shell::{
    ShellId, ShellResponse, ShellSignal, ShellState, send_signal, socket_path, status,
};

/// How long the host has to acknowledge the Ctrl-C before the send gives up.
const SIGNAL_SEND_TIMEOUT: Duration = SIGNAL_TIMEOUT;

/// After the interrupt, how long the watcher waits for the interrupted
/// command to hand the terminal back before declaring the run stopped. The
/// usual bash case is milliseconds; a command that traps SIGINT gets the
/// full window to end on its own — and when it does, its own end marker
/// reaches the reader first and carries the real exit code.
const STOP_ABORT_WINDOW: Duration = Duration::from_secs(10);

/// How `watch_stops` resolved: the run's outcome arrived (`Completed`), or a
/// stop request interrupted the command and the shell took the terminal back
/// (`Stopped`) — the wrapped list was aborted whole, so no end marker will
/// ever print and the outcome can only be reported by the watcher.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum StopOutcome {
    Completed,
    Stopped,
}

/// While `future` waits, poll the run's stop sentinel. When it appears: clear
/// it, interrupt the command once with Ctrl-C, and wait for the shell to
/// take the terminal back (bounded by [`STOP_ABORT_WINDOW`]); then return
/// [`StopOutcome::Stopped`], leaving `future` to end at its own deadline.
/// Otherwise `future`'s result is returned unchanged with
/// [`StopOutcome::Completed`]. A failed signal send is warned about and the
/// wait goes on. Any sentinel left when the outcome arrives is cleared too,
/// so it never outlives the run.
///
/// The `Stopped` arm carries `future` itself back unconsumed: the caller
/// drops it (the reader task inside ends at its own deadline either way), so
/// `T` need not exist for that arm.
pub(super) async fn watch_stops<F, T>(
    run_id: &RunId,
    shell_id: &ShellId,
    future: F,
) -> (Option<T>, StopOutcome)
where
    F: std::future::Future<Output = T>,
{
    tokio::pin!(future);
    let socket = socket_path(shell_id.as_str());
    let mut interrupted_at: Option<tokio::time::Instant> = None;
    let result = loop {
        tokio::select! {
            result = &mut future => break (Some(result), StopOutcome::Completed),
            _ = tokio::time::sleep(STOP_POLL_INTERVAL) => {
                match interrupted_at {
                    None => {
                        if sentinel_present(run_id) {
                            clear_sentinel(run_id);
                            if let Err(e) =
                                send_signal(&socket, ShellSignal::Int, SIGNAL_SEND_TIMEOUT).await
                            {
                                log::warn!("stop of run {run_id}: sending Ctrl-C failed: {e:#}");
                            }
                            interrupted_at = Some(tokio::time::Instant::now());
                        }
                    }
                    Some(at) => {
                        let window_over =
                            tokio::time::Instant::now().duration_since(at) > STOP_ABORT_WINDOW;
                        let free = shell_is_free(&socket).await;
                        if window_over || free {
                            break (None, StopOutcome::Stopped);
                        }
                    }
                }
            }
        }
    };
    clear_sentinel(run_id);
    result
}

/// Whether the shell has taken its terminal back: idle and with no child
/// process — the shape an idle prompt has. An interrupted command hands the
/// terminal back within milliseconds; one that traps SIGINT ends on its own
/// first, its end marker reaching the reader.
async fn shell_is_free(socket: &std::path::Path) -> bool {
    let probed = status(socket, STOP_POLL_INTERVAL).await;
    let Ok(ShellResponse::Status {
        state: ShellState::Idle,
        pid,
        ..
    }) = probed
    else {
        return false;
    };
    !has_child(pid)
}

/// Whether `pid` has a living child. False when that cannot be read: the
/// interrupted command is then assumed gone, as `back_at_prompt` assumes the
/// opposite for a password still being typed.
fn has_child(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children"))
        .map(|children| !children.trim().is_empty())
        .unwrap_or(false)
}
