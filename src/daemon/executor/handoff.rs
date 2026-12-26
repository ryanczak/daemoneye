//! The foreground hand-off (M53 phase 01a). In an interactive chat with a
//! chat client attached, a foreground `run_terminal_command` that is still
//! running at the hand-off point is not interrupted: the call returns at
//! once with the shell id and its screen, the command keeps running in the
//! same shell, and `bg_shell::await_and_notify` (the `wait: false` watcher)
//! delivers its result later as a `[Background Task Completed]` notice. A
//! child module of `src/daemon/executor/mod.rs`.

use std::path::Path;

use crate::shell::{CommandOutcome, PromptReply, run_command_with_prompts};
use std::sync::Arc;
use std::time::Duration;

use super::bg_shell::{self, BACKGROUND_CMD_TIMEOUT, BackgroundStart};
use super::shell_exec::{self, RUN_MAX_TIMEOUT_SECS, ShellRunResult, SudoPromptArgs};
use crate::daemon::run::{RunId, RunKind, TurnLogEvent, TurnLogRecord, append_turn_event};
use crate::daemon::session::{SessionStore, with_sessions};
use crate::shell::{CommandHandle, InFlightGuard, Owner, ShellId, ShellRegistry, spawn_command};

/// How many of the shell's screen rows a hand-off result carries.
pub(super) const SCREEN_TAIL_LINES: usize = 20;

/// What a foreground run needs to hand its command off: where the
/// completion notice goes, and when the hand-off happens.
#[derive(Clone)]
pub(crate) struct HandOff {
    pub bus: Arc<crate::bus::Bus>,
    pub sessions: SessionStore,
    pub session_id: String,
    /// How long the call waits before handing the command off.
    pub after: Duration,
    /// The reader's deadline for the whole run, from the start: past it the
    /// reader gives up with a Ctrl-C. `BACKGROUND_CMD_TIMEOUT`; tests shorten it.
    pub reader_deadline: Duration,
}

/// The hand-off for one foreground call, or `None` for today's
/// wait-then-Ctrl-C: a ghost, a call with no session, `[shells]
/// handoff_secs = 0`, or a session no chat client is attached to (a
/// `daemoneye ask` turn has nobody to wake). The point is the call's own
/// `timeout_secs` when given, else `handoff_secs`, capped like the run.
pub(super) fn handoff_for(
    config: &crate::config::Config,
    timeout_secs: Option<u64>,
    is_ghost: bool,
    ctx: &super::SessionCtx<'_>,
) -> Option<HandOff> {
    handoff_in(
        config.shells.handoff_secs,
        timeout_secs,
        is_ghost,
        ctx.session_id,
        ctx.sessions,
        ctx.bus,
    )
}

/// [`handoff_for`] over its parts: the seam the tests drive.
pub(super) fn handoff_in(
    handoff_secs: u32,
    timeout_secs: Option<u64>,
    is_ghost: bool,
    session_id: Option<&str>,
    sessions: &SessionStore,
    bus: &Arc<crate::bus::Bus>,
) -> Option<HandOff> {
    if is_ghost || handoff_secs == 0 {
        return None;
    }
    let session_id = session_id?;
    let attached = with_sessions(sessions, |store| {
        store
            .get(session_id)
            .and_then(|entry| entry.as_interactive())
            .is_some_and(|i| i.chat_attached)
    });
    if !attached {
        return None;
    }
    let secs = timeout_secs
        .filter(|s| *s > 0)
        .unwrap_or(u64::from(handoff_secs))
        .min(RUN_MAX_TIMEOUT_SECS);
    Some(HandOff {
        bus: bus.clone(),
        sessions: sessions.clone(),
        session_id: session_id.to_string(),
        after: Duration::from_secs(secs),
        reader_deadline: BACKGROUND_CMD_TIMEOUT,
    })
}

/// The result a handed-off call returns. Pure.
pub(super) fn handoff_text(shell: &str, secs: u64, run_id: &RunId, screen_tail: &str) -> String {
    let head = format!(
        "still running in {shell} after {secs}s; its result will arrive as a \
         [Background Task Completed] message — do not poll it. To stop it: \
         /stop {run_id}."
    );
    if screen_tail.trim().is_empty() {
        head
    } else {
        format!("{head} Its screen now:\n{screen_tail}")
    }
}

/// The last [`SCREEN_TAIL_LINES`] non-blank-trailing rows of `text`. Pure.
pub(super) fn tail_lines(text: &str) -> String {
    let rows: Vec<&str> = text.trim_end().lines().collect();
    let from = rows.len().saturating_sub(SCREEN_TAIL_LINES);
    rows[from..].join("\n")
}

/// [`shell_exec::run_in_shell_with_prompts`] with a hand-off: a command
/// without sudo is handed off at `handoff.after` when it is still running.
/// `None` is exactly `run_in_shell_with_prompts`.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_in_shell_handing_off<'p, C, F, Fut>(
    reg: &ShellRegistry,
    owner: Owner,
    cmd: &str,
    max_per_owner: u32,
    shell: Option<&str>,
    timeout_secs: Option<u64>,
    prompt_id: &str,
    client: &'p mut C,
    host: crate::host::HostId,
    spawn: F,
    handoff: Option<HandOff>,
) -> anyhow::Result<(ShellId, ShellRunResult)>
where
    C: super::client::ToolClient + 'p,
    F: FnOnce(ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    let prompts = crate::daemon::utils::command_has_sudo(cmd).then(|| SudoPromptArgs {
        id: prompt_id.to_string(),
        client,
    });
    shell_exec::run_in_shell_core::<C, F, Fut>(
        reg,
        owner,
        cmd,
        max_per_owner,
        shell,
        timeout_secs,
        false,
        prompts,
        host,
        spawn,
        handoff,
    )
    .await
}

/// The shell a plain run types into and what it types.
pub(super) struct PlainRun<'a> {
    pub reg: &'a ShellRegistry,
    pub cmd: &'a str,
    pub typed: &'a str,
    pub id: &'a ShellId,
    pub socket: &'a Path,
    pub marker: &'a str,
    pub applied_timeout: Duration,
    pub before: Option<u64>,
}

/// The plain (no-sudo) foreground run, handed off at `handoff.after` when
/// there is a hand-off, else run to completion as it always was: index a run
/// the timeout's Ctrl-C drove to a real outcome, then map the error.
pub(super) async fn run_plain_or_hand_off(
    run: PlainRun<'_>,
    handoff: Option<HandOff>,
    in_flight: InFlightGuard<'_>,
) -> anyhow::Result<(ShellId, ShellRunResult)> {
    let PlainRun {
        reg,
        cmd,
        typed,
        id,
        socket,
        marker,
        applied_timeout,
        before,
    } = run;
    if let Some(handoff) = handoff {
        return run_or_hand_off(
            reg, cmd, typed, id, socket, marker, before, handoff, in_flight,
        )
        .await;
    }
    let never_answer = |_: &str| std::future::ready(PromptReply::Wait);
    let result =
        run_command_with_prompts(socket, typed, marker, applied_timeout, never_answer).await;
    settle_plain(reg, cmd, id, before, result, applied_timeout).await
}

/// A plain run's outcome as the model sees it, shared by the run to
/// completion and the hand-off's early finish.
async fn settle_plain(
    reg: &ShellRegistry,
    cmd: &str,
    id: &ShellId,
    before: Option<u64>,
    result: anyhow::Result<CommandOutcome>,
    applied_timeout: Duration,
) -> anyhow::Result<(ShellId, ShellRunResult)> {
    match result {
        Ok(outcome) => shell_exec::finish_run(reg, cmd, id, &outcome, before).await,
        Err(e) => {
            // A timeout that interrupted the command into a real outcome is
            // indexed like any other completed run — the cast carries both
            // markers and the real exit code. Nothing is invented for the
            // `None` case: without the end marker the indexer has no range
            // to point at.
            if let Some(timed_out) = e.downcast_ref::<crate::shell::CommandTimedOut>()
                && let Some(outcome) = &timed_out.interrupted
            {
                shell_exec::index_command_output(reg, cmd, id, outcome, before).await;
            }
            Err(shell_exec::map_run_command_error(
                e,
                applied_timeout,
                id.as_str(),
            ))
        }
    }
}

/// The plain run with a hand-off: start the command, then either its
/// outcome arrives first (settled as the plain path settles it) or the
/// hand-off point does, and the command goes to the `wait: false` watcher.
#[allow(clippy::too_many_arguments)]
async fn run_or_hand_off(
    reg: &ShellRegistry,
    cmd: &str,
    typed: &str,
    id: &ShellId,
    socket: &Path,
    marker: &str,
    before: Option<u64>,
    handoff: HandOff,
    in_flight: InFlightGuard<'_>,
) -> anyhow::Result<(ShellId, ShellRunResult)> {
    let deadline = handoff.reader_deadline;
    let handle = spawn_command(socket, typed, marker, deadline).await?;
    let reader = handle.reader;
    let mut outcome = handle.outcome;
    tokio::select! {
        biased;
        result = &mut outcome => {
            let result = result.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "the command's reader task ended without delivering an outcome"
                ))
            });
            return settle_plain(reg, cmd, id, before, result, deadline).await;
        }
        _ = tokio::time::sleep(handoff.after) => {}
    }
    // The run belongs to the watcher now: the mark stays until it clears it,
    // marked as handed off so the session sees it as a `bg:` line.
    drop(in_flight);
    crate::shell::set_in_flight_handed_off(reg, id, cmd, crate::shell::now_unix(), true);
    let run_id = RunId::new();
    append_turn_event(&TurnLogRecord {
        timestamp: chrono::Utc::now().to_rfc3339(),
        run_id: run_id.clone(),
        event: TurnLogEvent::RunStarted {
            kind: RunKind::Chat {
                session: Owner::Chat(handoff.session_id.clone()).key(),
            },
        },
    });
    tokio::spawn(bg_shell::await_and_notify(
        handoff.bus,
        handoff.sessions,
        handoff.session_id,
        cmd.to_string(),
        BackgroundStart {
            run_id: run_id.clone(),
            shell_id: id.clone(),
            reg: reg.clone(),
            before,
        },
        CommandHandle { outcome, reader },
    ));
    let screen = super::knowledge::screen_text(id.as_str(), super::knowledge::SCREEN_TIMEOUT)
        .await
        .map(|text| shell_exec::format_for_model(&tail_lines(&text)))
        .unwrap_or_default();
    Ok((
        id.clone(),
        ShellRunResult {
            text: handoff_text(id.as_str(), handoff.after.as_secs(), &run_id, &screen),
            exit_code: 0,
            subshell: false,
        },
    ))
}

#[cfg(test)]
#[path = "handoff_tests.rs"]
mod tests;
