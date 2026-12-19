//! `restart_daemon` (M46 08f1): the AI-requested, user-approved daemon
//! restart. Always asked, never session-approved; a ghost and a config file
//! with an `Error` are refused before any prompt; a ghost run in flight is
//! refused unless `cancel_running` was set. On approval the tool only
//! records the intent on the session — the restart itself begins after the
//! asking turn has sent its final answer (`handle_ask`'s after-turn path,
//! `daemon::restart::after_turn_restart`), through the same checks
//! `daemoneye restart` runs. A child module of `dispatch_config.rs`.

use super::{GHOST_REFUSAL, ToolCallOutcome};
use crate::ai::filter::mask_sensitive;

/// Refuse what must never reach the panel, then ask the user and record
/// the intent. Nothing restarts here.
#[allow(clippy::too_many_arguments)]
pub(super) async fn restart_daemon<C>(
    id: &str,
    cancel_running: bool,
    is_ghost: bool,
    session_id: Option<&str>,
    runs: &crate::daemon::run::RunRegistry,
    sessions: &crate::daemon::session::SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    if is_ghost {
        return Ok(ToolCallOutcome::Result(GHOST_REFUSAL.to_string()));
    }
    if let Err(reason) = crate::daemon::restart::config_check().await {
        return Ok(ToolCallOutcome::Result(format!("Error: {reason}")));
    }
    let ghost_runs = crate::daemon::restart::ghost_runs_in_flight(runs);
    if !ghost_runs.is_empty() && !cancel_running {
        return Ok(ToolCallOutcome::Result(format!(
            "Error: restart refused: ghost runs in flight: {} — call \
             restart_daemon again with cancel_running: true to cancel them first",
            ghost_runs.join(", ")
        )));
    }
    let cancel_runs = if cancel_running {
        ghost_runs
    } else {
        Vec::new()
    };
    let restart_required = crate::config::pending_restart_keys();
    ask_and_record(
        id,
        restart_required,
        cancel_runs,
        cancel_running,
        session_id,
        sessions,
        human,
        client,
    )
    .await
}

/// The gate ask and the intent record: ask the restart gate, and on
/// approval record `Some(cancel_running)` as the session's intent. The
/// restart gate is a floor gate: config and YOLO never approve it, so it is
/// asked when a person can answer and refused with no frame when `human`
/// is false. Nothing restarts here.
#[allow(clippy::too_many_arguments)]
pub(super) async fn ask_and_record<C>(
    id: &str,
    restart_required: Vec<String>,
    cancel_runs: Vec<String>,
    cancel_running: bool,
    session_id: Option<&str>,
    sessions: &crate::daemon::session::SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    use crate::daemon::executor::knowledge::artifact_gate;

    let mut lines: Vec<String> = restart_required
        .iter()
        .map(|key| mask_sensitive(&format!("waiting for a restart: {key}")))
        .collect();
    if lines.is_empty() {
        lines.push("no config keys are waiting".to_string());
    }
    lines.extend(
        cancel_runs
            .iter()
            .map(|run| mask_sensitive(&format!("cancels ghost run: {run}"))),
    );
    let call = artifact_gate::gate_call(
        artifact_gate::Asker {
            id,
            session_id,
            human,
        },
        "restart_daemon",
        crate::daemon::approval::gate::Gate::Restart,
        "daemon",
        "Restart daemon",
        "daemon",
        "daemon".to_string(),
    );
    let mut call = call;
    call.lines = lines;
    if let Err(outcome) = artifact_gate::ask(&call, sessions, client).await? {
        return Ok(outcome);
    }

    if let Some(sid) = session_id {
        crate::daemon::session::with_sessions(sessions, |store| {
            if let Some(entry) = store.get_mut(sid) {
                entry.pending_restart = Some(cancel_running);
            }
        });
    }
    let keys = if restart_required.is_empty() {
        "no config keys are waiting, so the daemon restarts as is".to_string()
    } else {
        format!("it will apply {}", restart_required.join(", "))
    };
    Ok(ToolCallOutcome::Result(format!(
        "Approved. The restart begins after this answer; {keys}. Finish your \
         answer now: the chat reconnects by itself."
    )))
}
