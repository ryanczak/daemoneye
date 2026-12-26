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

/// How many polls in a row must find the shell free before a stop resolves
/// the run: one probe can land in the gap between two commands of a list.
const FREE_POLLS: u32 = 2;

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
/// take the terminal back ([`FREE_POLLS`] polls in a row); then return
/// [`StopOutcome::Stopped`], and the caller ends the reader. A command that
/// survives the interrupt keeps its run: `future` is still awaited, and its
/// own end marker (or the reader's deadline) resolves it.
/// Otherwise `future`'s result is returned unchanged with
/// [`StopOutcome::Completed`]. A failed signal send is warned about and the
/// wait goes on. Any sentinel left when the outcome arrives is cleared too,
/// so it never outlives the run.
///
/// The `Stopped` arm drops `future` unconsumed, so `T` need not exist for
/// that arm.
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
    let mut interrupted = false;
    let mut free_polls = 0u32;
    let result = loop {
        tokio::select! {
            result = &mut future => break (Some(result), StopOutcome::Completed),
            _ = tokio::time::sleep(STOP_POLL_INTERVAL) => {
                match interrupted {
                    false => {
                        if sentinel_present(run_id) {
                            clear_sentinel(run_id);
                            if let Err(e) =
                                send_signal(&socket, ShellSignal::Int, SIGNAL_SEND_TIMEOUT).await
                            {
                                log::warn!("stop of run {run_id}: sending Ctrl-C failed: {e:#}");
                            }
                            interrupted = true;
                        }
                    }
                    true => {
                        free_polls = if shell_is_free(&socket).await { free_polls + 1 } else { 0 };
                        if free_polls >= FREE_POLLS {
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
/// terminal back within milliseconds; one that traps SIGINT keeps its run
/// until it ends on its own, its end marker reaching the reader.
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
