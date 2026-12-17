//! The runbook trial's ghost runner (M49 08b1): the engine side of the
//! trial ghost. A runbook trial starts its ghost through an injected
//! [`TrialGhostRunner`]; the daemon installs [`daemon_runner`] on
//! [`SandboxState`] at startup, and `run_runbook_trial` (`sbx_trial`) reads
//! it back. Tests and CLI processes set nothing, so a trial there uses a
//! fake runner.

use crate::daemon::session::with_sessions;
use crate::daemon::state::DaemonState;
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use std::sync::Arc;

/// The most turns a trial ghost runs, whatever the runbook asks: a trial is
/// a fit check, not a real run.
pub const FIT_TRIAL_MAX_TURNS: usize = 12;

/// What the trial needs from its ghost before it starts it.
pub struct TrialGhostStart {
    pub runbook: String,
    pub sandbox: String,
    /// The draft profile's exec options: the trial ghost's shell runs with
    /// them, as the applied fit's real run will.
    pub exec: crate::shell::sbx::ExecOpts,
    pub message: String,
}

/// What one trial-ghost run came back with: whether the turn ended cleanly,
/// the ghost's final answer, the turn's error as text when it failed, and
/// the needs the ghost was refused.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrialGhostOutcome {
    pub completed: bool,
    pub final_text: String,
    pub error: Option<String>,
    pub needs: Vec<String>,
}

/// Starts a trial ghost in `start`'s trial sandbox and reports its outcome.
/// The daemon installs `daemon_runner`; a test injects a fake.
pub type TrialGhostRunner =
    Arc<dyn Fn(TrialGhostStart) -> BoxFuture<'static, TrialGhostOutcome> + Send + Sync>;

/// The turn cap a runbook trial gives its ghost: the runbook's own
/// `max_ghost_turns` when it is set and within [`FIT_TRIAL_MAX_TURNS`], the
/// trial cap otherwise (0 means "daemon default", which a trial never takes).
pub fn trial_turn_cap(runbook_turns: usize) -> usize {
    if runbook_turns == 0 || runbook_turns > FIT_TRIAL_MAX_TURNS {
        FIT_TRIAL_MAX_TURNS
    } else {
        runbook_turns
    }
}

/// The ghost config a runbook trial runs with: the runbook's merged config
/// with the trial turn cap applied, and the `host` profile cleared — a trial
/// always runs in its trial sandbox, so the routing must never see `host`
/// and run the trial's commands on the daemon host.
fn trial_ghost_config(merged: crate::ipc::GhostConfig) -> crate::ipc::GhostConfig {
    let mut gc = merged;
    gc.max_ghost_turns = trial_turn_cap(gc.max_ghost_turns);
    gc.sandbox_profile = None;
    gc
}

/// The message the trial's ghost starts on.
pub fn trial_message(runbook: &str) -> String {
    format!(
        "Sandbox trial of runbook {runbook}: carry out the runbook as you would for a real run. \
         Your commands run in a throwaway trial sandbox. A call that needs the daemon host, \
         another host, an MCP server or an approval-gated write is refused and recorded as a \
         need; carry on without it, and finish with a short summary of what worked and what \
         did not."
    )
}

/// The runner the daemon installs: it runs the ghost through the live
/// daemon state. A `Weak`, because `DaemonState` owns `SandboxState`, which
/// owns this runner.
pub fn daemon_runner(state: std::sync::Weak<DaemonState>) -> TrialGhostRunner {
    Arc::new(move |start: TrialGhostStart| {
        let Some(state) = state.upgrade() else {
            return async move {
                TrialGhostOutcome {
                    error: Some("the daemon is shutting down; no trial ghost ran".to_string()),
                    ..Default::default()
                }
            }
            .boxed();
        };
        async move { run_trial_ghost(state, start).await }.boxed()
    })
}

/// Run one trial ghost for `start`: load the runbook, cap its turns, start
/// the ghost, register it with the trial-ghost gate, run its turn, and take
/// its needs and final answer back. The registration is taken on every path
/// after the start, so no session stays registered.
async fn run_trial_ghost(state: Arc<DaemonState>, start: TrialGhostStart) -> TrialGhostOutcome {
    let config = crate::config::current();
    let rb = match crate::runbook::load_runbook(&start.runbook) {
        Ok(rb) => rb,
        Err(e) => {
            return TrialGhostOutcome {
                error: Some(format!("runbook {}: {e}", start.runbook)),
                ..Default::default()
            };
        }
    };
    let gc = trial_ghost_config(crate::agents::merge_runbook_ghost_config(&rb));
    let Some(slot) =
        crate::daemon::ghost::spawn::reserve(&config, &crate::daemon::ghost::spawn::SilentNotices)
    else {
        return TrialGhostOutcome {
            error: Some(format!(
                "the ghost concurrency limit ({}) is reached; no trial ghost ran",
                config.ghost.max_concurrent_ghosts
            )),
            ..Default::default()
        };
    };
    let started = crate::daemon::ghost::spawn::start(
        state.sessions.clone(),
        crate::daemon::ghost::spawn::StartArgs {
            runbook: &rb,
            ghost_config: &gc,
            message: &start.message,
            trigger: crate::daemon::GhostTrigger::Interactive,
            ghost_commands_default: config.approvals.ghost_commands,
        },
        slot,
        &crate::daemon::ghost::spawn::SilentNotices,
    )
    .await;
    let session_id = started.session_id;
    super::fit_ghost::register(
        &state.sandboxes,
        &session_id,
        &start.sandbox,
        start.exec.clone(),
    );
    let turn = crate::daemon::ghost::spawn::run_turn(
        &session_id,
        &state,
        &config,
        &crate::daemon::ghost::spawn::SilentNotices,
    )
    .await;
    let needs = super::fit_ghost::take(&state.sandboxes, &session_id)
        .map(|g| g.needs)
        .unwrap_or_default();
    let final_text = with_sessions(&state.sessions, |store| {
        store
            .get(&session_id)
            .and_then(|e| {
                // The turn's results land in a trailing `user` message, so
                // the final assistant answer is not necessarily `.last()`.
                e.history
                    .messages
                    .iter()
                    .rev()
                    .find(|m| m.role == "assistant")
            })
            .map(|m| m.content.clone())
            .unwrap_or_default()
    });
    TrialGhostOutcome {
        completed: turn.is_ok(),
        final_text,
        error: turn.err().map(|e| e.to_string()),
        needs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trial_turn_cap_bounds_the_runbook_turns() {
        assert_eq!(trial_turn_cap(0), FIT_TRIAL_MAX_TURNS, "0 means default");
        assert_eq!(
            trial_turn_cap(5),
            5,
            "a runbook cap within the bound is kept"
        );
        assert_eq!(trial_turn_cap(12), FIT_TRIAL_MAX_TURNS);
        assert_eq!(
            trial_turn_cap(40),
            FIT_TRIAL_MAX_TURNS,
            "a runbook cap over the bound is cut"
        );
    }

    #[test]
    fn a_trial_ghost_of_a_host_runbook_stays_sandboxed() {
        let cfg = trial_ghost_config(crate::ipc::GhostConfig {
            sandbox_profile: Some("host".into()),
            max_ghost_turns: 40,
            ..Default::default()
        });
        assert!(
            cfg.sandbox_profile.is_none(),
            "the trial clears the host profile so the routing never sees it"
        );
        assert_eq!(
            cfg.max_ghost_turns, FIT_TRIAL_MAX_TURNS,
            "the trial turn cap still applies"
        );
        assert!(
            !crate::daemon::executor::ghost_sandbox::ghost_unsandboxed(Some(&cfg)),
            "a trial ghost is never treated as unsandboxed"
        );
    }

    #[test]
    fn the_trial_message_names_the_runbook_and_the_rules() {
        let msg = trial_message("Disk Check");
        assert!(msg.contains("Sandbox trial of runbook Disk Check"), "{msg}");
        assert!(msg.contains("refused and recorded as a need"), "{msg}");
        assert!(msg.contains("short summary"), "{msg}");
    }
}
