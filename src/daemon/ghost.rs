use crate::ai::CallKind;
use anyhow::Result;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::ai::{AiEvent, Message, PendingCall, ToolResult, make_client};
use crate::config::{Config, PricingSource};
use crate::daemon::run::{
    Briefing, Budget, BudgetDimension, RunId, RunKind, RunLogGuard, RunMetrics, RunRegistry,
    RunState, TurnLogEvent, TurnLogRecord, append_turn_event, emit_turn_started,
};
use crate::daemon::session::{
    SessionEntry, SessionStore, append_session_message, with_sessions, write_session_file,
};
use crate::daemon::utils::daemon_hostname;
use crate::runbook::Runbook;
use crate::sys_context::get_or_init_sys_context;

mod prompt;
pub(crate) mod spawn;
mod turn;

/// Static ghost shell operating rules, appended to the ghost system prompt.
const GHOST_SHELL_RULES: &str = include_str!("../../assets/prompts/ghost-shell.txt");

/// Write a mailbox entry when a ghost shell exits (clean or error).
/// Best-effort: failures are logged but do not affect the caller.
pub(super) async fn write_mailbox_on_exit(
    session_id: &str,
    sessions: &SessionStore,
    error: Option<&anyhow::Error>,
    run: Option<crate::daemon::run::RunResult>,
) {
    let Some((configured_agent, ghost_config)) = with_sessions(sessions, |store| {
        let entry = store.get(session_id)?;
        let g = entry.as_ghost()?;
        Some((g.config.agent.clone(), g.config.clone()))
    }) else {
        return;
    };
    // An unnamed ghost publishes under the mailbox label spawn reported, so
    // `await_agent_result` can find it. It is only a label: the ghost keeps
    // running without an agent and no `default` agent config is read.
    let agent_name = configured_agent
        .unwrap_or_else(|| crate::agents::mailbox::DEFAULT_MAILBOX_LABEL.to_string());

    let last_content = with_sessions(sessions, |store| {
        store
            .get(session_id)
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

    let (status, err_text, result_text) = if let Some(e) = error {
        (
            crate::agents::mailbox::MailboxStatus::Failed,
            Some(e.to_string()),
            if last_content.is_empty() {
                None
            } else {
                Some(last_content)
            },
        )
    } else {
        (
            crate::agents::mailbox::MailboxStatus::Complete,
            None,
            if last_content.is_empty() {
                None
            } else {
                Some(last_content)
            },
        )
    };

    let completed_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let spawn_depth = ghost_config.spawn_depth;
    let parent_job_id = ghost_config.parent_job_id.clone();

    let task_desc = with_sessions(sessions, |store| {
        store
            .get(session_id)
            .and_then(|e| e.as_ghost().and_then(|g| g.task_message.clone()))
            .unwrap_or_else(|| match &parent_job_id {
                Some(pid) => format!(
                    "ghost shell for session {} (depth {}, parent: {})",
                    session_id, spawn_depth, pid
                ),
                None => format!(
                    "ghost shell for session {} (depth {})",
                    session_id, spawn_depth
                ),
            })
    });

    let mailbox_entry = crate::agents::mailbox::MailboxResult {
        job_id: session_id.to_string(),
        agent: agent_name.clone(),
        task: task_desc,
        status,
        result: result_text,
        error: err_text,
        completed_at: Some(completed_at),
        run,
    };

    if let Err(e) = crate::agents::mailbox::write_mailbox(&agent_name, &mailbox_entry) {
        log::warn!(
            "Failed to write mailbox result for agent '{}': {}",
            agent_name,
            e
        );
    } else {
        log::info!(
            "Mailbox result written for agent '{}' (job_id: {})",
            agent_name,
            session_id
        );
    }
}

/// Reserve a ghost concurrency slot on the process-wide metrics, honouring
/// `max_concurrent_ghosts` (0 disables the cap). `None` means the cap is
/// reached and the ghost must be skipped.
pub fn reserve_ghost_slot(
    config: &crate::config::Config,
) -> Option<crate::daemon::stats::GhostSlot> {
    crate::daemon::stats::GhostSlot::try_claim(
        crate::daemon::stats::global().clone(),
        config.ghost.max_concurrent_ghosts,
    )
}

/// Resolve a ghost's `ssh_target` against `[hosts]` and record the outcome.
///
/// Runs **once, at ghost start** — `start_session_with_config` is the one
/// funnel every ghost start passes through — so the session's `GhostConfig`
/// carries the resolution and `GhostPolicy::from_config` copies it into the
/// policy like any other field, instead of the per-tool-call policy path
/// doing file I/O under the sessions lock.
///
/// `None` (no `ssh_target`) changes nothing and logs nothing: every ghost
/// without a remote target keeps today's behaviour exactly.
pub(crate) fn apply_ssh_target_resolution(
    gc: &mut crate::ipc::GhostConfig,
    hosts: &std::collections::HashMap<String, crate::config::HostEntry>,
    session_id: &str,
) -> Option<crate::host::SshTargetResolution> {
    let target = gc.ssh_target.as_deref()?;
    let resolution = crate::host::resolve_ssh_target(target, hosts);
    let resolution_label;
    let host;
    let candidates: Vec<String>;
    match &resolution {
        crate::host::SshTargetResolution::Configured(key) => {
            gc.ssh_target_host = Some(key.clone());
            gc.ssh_target_sudo_scripts = hosts
                .get(key)
                .map(|entry| entry.sudo_scripts.clone())
                .unwrap_or_default();
            resolution_label = "configured";
            host = serde_json::json!(key);
            candidates = Vec::new();
        }
        crate::host::SshTargetResolution::Unconfigured => {
            gc.ssh_target_host = None;
            gc.ssh_target_sudo_scripts = Vec::new();
            resolution_label = "unconfigured";
            host = serde_json::Value::Null;
            candidates = Vec::new();
        }
        crate::host::SshTargetResolution::Ambiguous(keys) => {
            gc.ssh_target_host = None;
            gc.ssh_target_sudo_scripts = Vec::new();
            resolution_label = "ambiguous";
            host = serde_json::Value::Null;
            candidates = keys.clone();
        }
    }
    crate::daemon::utils::log_event(
        "ghost_ssh_target_resolved",
        serde_json::json!({
            "session": session_id,
            "ssh_target": target,
            "resolution": resolution_label,
            "host": host,
            "candidates": candidates,
        }),
    );
    Some(resolution)
}

pub use crate::daemon::session::GhostTrigger;

/// Orchestrates the lifecycle of an autonomous Ghost Shell.
pub struct GhostManager;

impl GhostManager {
    /// Start a new Ghost Shell for a specific alert and runbook.
    ///
    /// 1. Initializes a new ghost `SessionEntry` with the alert as the first user turn.
    /// 2. Records the [`GhostTrigger`] that initiated the session.
    /// 3. Returns the session ID for use by `trigger_ghost_turn`.
    ///
    /// Test helper: production spawn paths go through `spawn::start`.
    #[cfg(test)]
    pub async fn start_session(
        sessions: SessionStore,
        runbook: &Runbook,
        alert_msg: &str,
        trigger: GhostTrigger,
        // Seed from config.approvals.ghost_commands — OR-ed with per-runbook frontmatter.
        ghost_commands_default: bool,
        slot: crate::daemon::stats::GhostSlot,
    ) -> String {
        Self::start_session_with_config(
            sessions,
            runbook,
            &runbook.ghost_config,
            alert_msg,
            trigger,
            ghost_commands_default,
            slot,
        )
        .await
    }

    /// Start a new Ghost Shell with a pre-merged `GhostConfig`.
    ///
    /// Used when an agent config or runbook `agent:` field overrides the
    /// runbook's own ghost config. The `ghost_config` parameter is the
    /// fully merged config (runbook + agent, with runbook winning conflicts).
    ///
    /// `slot` is the concurrency slot the caller reserved before calling;
    /// on success it is committed to the started run (whose own `GhostSlot`
    /// then releases it).
    ///
    /// This cannot fail: it always returns the new session id.
    pub async fn start_session_with_config(
        sessions: SessionStore,
        runbook: &Runbook,
        ghost_config: &crate::ipc::GhostConfig,
        alert_msg: &str,
        trigger: GhostTrigger,
        ghost_commands_default: bool,
        slot: crate::daemon::stats::GhostSlot,
    ) -> String {
        let alert_name = &runbook.name;

        // 2. Initialize ghost shell entry
        let session_id = format!("ghost-{}-{}", alert_name, uuid::Uuid::new_v4().simple());

        let mut messages = Vec::new();

        // The alert payload plus the full runbook body form the first user turn.
        // Including the runbook content here ensures the ghost AI has its instructions
        // from the start regardless of the trigger path — a scheduled job fires with
        // only a terse "job fired" message, so without this the ghost would produce a
        // text-only response with no tool calls and exit after one turn.
        //
        // Ghost behavioral instructions (autonomous mode, background-only execution,
        // no human present) live in the system prompt assembled by `trigger_ghost_turn`,
        // not here.  Putting them in an assistant-role message causes the Anthropic API
        // to reject the request because conversations must begin with a user turn.
        let prior = crate::daemon::situational::assemble_incident_context(alert_msg)
            .map(|b| format!("\n\n{}", b))
            .unwrap_or_default();
        // The alert text is attacker-controlled, so when the trigger is the
        // webhook it enters the prompt inside an untrusted-data block. The
        // incident-context block is a search query and keeps the raw text.
        let alert_body = if trigger == GhostTrigger::Webhook {
            crate::daemon::webhook::untrusted_alert_block(alert_msg)
        } else {
            alert_msg.to_string()
        };
        let user_msg = Message {
            role: "user".to_string(),
            content: format!(
                "Incoming alert:\n{}\n\nRunbook: {}\n\n{}{}",
                alert_body, runbook.name, runbook.content, prior,
            ),
            tool_calls: None,
            tool_results: None,
            turn: Some(1),
        };
        // Write initial message to session file immediately so the file exists
        // even if the ghost shell fails before completing its first turn.
        crate::daemon::session::append_session_message(&session_id, &user_msg);
        messages.push(user_msg);

        let mut gc = ghost_config.clone();
        // Merge daemon-wide default: if either source enables the flag, the ghost gets it.
        gc.auto_approve_commands |= ghost_commands_default;
        apply_ssh_target_resolution(&mut gc, &crate::config::current().hosts, &session_id);

        let entry = SessionEntry::new_ghost(runbook.name.clone(), gc, trigger, messages);

        with_sessions(&sessions, |store| {
            store.insert(session_id.clone(), entry);
        });

        slot.commit();

        log::info!(
            "Ghost Shell started: {} (alert: {}, trigger: {})",
            session_id,
            alert_name,
            trigger.as_str(),
        );
        crate::daemon::utils::log_event(
            "ghost_start",
            serde_json::json!({
                "session_id": session_id,
                "alert_name": alert_name,
                "trigger": trigger.as_str(),
                "spawn_depth": ghost_config.spawn_depth,
                "parent_job_id": ghost_config.parent_job_id,
            }),
        );

        session_id
    }
}

/// The `RunKind` a ghost session runs as. A ghost spawned by another ghost is
/// `Delegated` and names its parent; everything else is a `Ghost` naming its
/// runbook and what set it off.
pub fn ghost_run_kind(
    runbook: Option<&str>,
    agent: Option<&str>,
    parent_job_id: Option<&str>,
    trigger: GhostTrigger,
) -> RunKind {
    if let (Some(agent), Some(parent)) = (agent, parent_job_id)
        && let Ok(parent_id) = RunId::parse(parent)
    {
        return RunKind::Delegated {
            agent: agent.to_string(),
            parent: parent_id,
        };
    }
    RunKind::Ghost {
        runbook: runbook.unwrap_or("unknown").to_string(),
        trigger: trigger.as_str().to_string(),
    }
}

/// What the ghost turn loop reports back about how it ended. `turns` is the
/// count the loop actually ran, which `RunState::Cancelled` and the
/// `RunResult` both need.
#[derive(Debug, Default, Clone)]
pub struct GhostLoopOutcome {
    pub turns: u32,
    pub budget_exhausted: bool,
    pub cancelled: bool,
    /// The daily-cap gate's refusal message, set when the cap stopped a
    /// turn from being made at all (no wrap-up turn).
    pub cost_refused: Option<String>,
}

/// The terminal [`RunState`] a ghost run records, from the loop's outcome and
/// its [`Result`]. The order is the contract: an error is the most specific
/// outcome even when the run was also cancelled or out of budget;
/// cancellation beats an exhausted budget, and the cost cap beats the turn
/// budget.
fn ghost_terminal_state(
    result: &Result<()>,
    outcome: &GhostLoopOutcome,
    stage: String,
    session_id: &str,
) -> RunState {
    match result {
        Err(e) => RunState::HardFail(Briefing::new(
            format!("ghost shell {session_id}"),
            None,
            Vec::new(),
            Vec::new(),
            Some(e.to_string()),
            None,
        )),
        _ if outcome.cancelled => RunState::Cancelled {
            stage,
            turns: outcome.turns,
        },
        _ if outcome.cost_refused.is_some() => RunState::BudgetExceeded(Briefing::new(
            format!("ghost shell {session_id}"),
            None,
            Vec::new(),
            Vec::new(),
            outcome.cost_refused.clone(),
            Some(BudgetDimension::Usd),
        )),
        _ if outcome.budget_exhausted => RunState::BudgetExceeded(Briefing::new(
            format!("ghost shell {session_id}"),
            None,
            Vec::new(),
            Vec::new(),
            Some("ghost turn budget exhausted".to_string()),
            Some(BudgetDimension::Turns),
        )),
        _ => RunState::Complete,
    }
}

/// The literal a ghost must emit to mark a seeded step resolved.
pub const STEP_MARKER_PREFIX: &str = "STEP";

/// The 1-based indices of seeded steps with no `STEP <n>: DONE|SKIPPED`
/// marker anywhere in `transcript`. Empty when every step is covered.
///
/// Pure: no I/O, no session access. A step is covered only by a line whose
/// trimmed, uppercased form is `STEP <n>:` followed by `DONE` or `SKIPPED` —
/// prose describing the step marks nothing (the lesson of `parse_ghost_trigger`'s
/// removed `ALERT` heuristic: remarks about a condition are not the condition).
pub fn uncovered_steps(transcript: &str, step_count: usize) -> Vec<usize> {
    if step_count == 0 {
        return Vec::new();
    }
    let marker_line = |line: &str| -> Option<usize> {
        let trimmed = line.trim();
        let trimmed = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .unwrap_or(trimmed)
            .trim();
        let upper = trimmed.to_uppercase();
        let rest = upper.strip_prefix(&format!("{STEP_MARKER_PREFIX} "))?;
        let (index, verdict) = rest.split_once(':')?;
        let index: usize = index.trim().parse().ok()?;
        let verdict = verdict.trim();
        if verdict.starts_with("DONE") || verdict.starts_with("SKIPPED") {
            Some(index)
        } else {
            None
        }
    };
    let marked: std::collections::BTreeSet<usize> =
        transcript.lines().filter_map(marker_line).collect();
    (1..=step_count).filter(|n| !marked.contains(n)).collect()
}

/// Trigger a headless AI turn for a Ghost Shell.
///
/// This simulates a user's `Ask` request but without an attached terminal.
/// Results and tool outcomes are persisted to the session file.
pub async fn trigger_ghost_turn(
    session_id: &str,
    state: &std::sync::Arc<crate::daemon::state::DaemonState>,
    config: &Config,
) -> Result<()> {
    // The concurrency slot `start_session_with_config` claimed is held from
    // here on. Whatever way this run ends — `Ok`, `Err`, or this future being
    // dropped — the guard releases it (as `Completed` on success, `Failed`
    // otherwise), so a cancelled or errored run can never strand the cap
    // until restart (M36 phase-13 B2).
    let _slot = crate::daemon::stats::GhostSlot::held();
    let ghost_s = with_sessions(&state.sessions, |store| {
        store.get(session_id)?.as_ghost().cloned()
    });
    let kind = ghost_s.as_ref().map_or_else(
        || ghost_run_kind(None, None, None, GhostTrigger::default()),
        |g| {
            ghost_run_kind(
                Some(&g.runbook_name),
                g.config.agent.as_deref(),
                g.config.parent_job_id.as_deref(),
                g.trigger,
            )
        },
    );
    let mut run_log = RunLogGuard::start(RunId::new(), kind.clone());
    if let Some(ref g) = ghost_s {
        if let Some(ref agent) = g.config.agent {
            run_log.tag("agent", agent.clone());
        }
        if let Some(ref host) = g.config.ssh_target {
            run_log.tag("host", host.clone());
        }
    }
    let (_cancel_guard, cancel_signal, _active_guard) =
        register_ghost_run(&state.runs, session_id, run_log.run_id());
    let run_id = run_log.run_id().clone();
    let watcher_runs = state.runs.clone();
    let watcher_run_id = run_id.clone();
    tokio::spawn(async move {
        watcher_runs
            .watch_stop_sentinel(watcher_run_id, crate::daemon::run::STOP_POLL_INTERVAL)
            .await
    });
    let mut outcome = GhostLoopOutcome::default();
    let daemon_state = state;
    let result = turn::do_ghost_turn(
        session_id,
        daemon_state,
        config,
        &run_id,
        &cancel_signal,
        &mut outcome,
        run_log.metrics_mut(),
    )
    .await;
    let end = match &result {
        Ok(()) => crate::daemon::stats::GhostEnd::Completed,
        Err(_) => crate::daemon::stats::GhostEnd::Failed,
    };
    _slot.finish(end);
    let terminal = ghost_terminal_state(
        &result,
        &outcome,
        cancel_stage(&daemon_state.runs, run_log.run_id()),
        session_id,
    );
    record_ghost_sandbox_egress(
        &daemon_state.sandboxes,
        config,
        session_id,
        run_log.run_id(),
    )
    .await;
    run_log.finish(terminal.clone());
    let summary = with_sessions(&daemon_state.sessions, |store| {
        store
            .get(session_id)
            .and_then(|e| {
                e.history
                    .messages
                    .iter()
                    .rev()
                    .find(|m| m.role == "assistant")
            })
            .map(|m| m.content.clone())
            .unwrap_or_default()
    });
    // The ghost's `Budget` says what the run actually spent: `max_turns` is
    // the effective turn cap the loop enforced, the other four limits are 0
    // (no other cap exists yet), and the tally folds its spend in. The wall
    // clock is read off the guard's `Instant`, which covers the whole run.
    let daemon_ceiling = config.ghost.max_ghost_turns as u64;
    let effective_cap = ghost_s
        .and_then(|g| (g.config.max_ghost_turns > 0).then_some(g.config.max_ghost_turns as u64))
        .map_or(daemon_ceiling, |n| n.min(daemon_ceiling));
    let mut budget = Budget::from_limits(effective_cap, 0, 0, 0, 0);
    run_log
        .metrics()
        .fold_into_budget(&mut budget, run_log.elapsed_secs());
    write_mailbox_on_exit(
        session_id,
        &daemon_state.sessions,
        result.as_ref().err(),
        crate::daemon::run::RunResult::from_state(
            run_log.run_id().clone(),
            kind,
            terminal,
            summary,
            outcome.turns,
            budget,
        )
        .ok(),
    )
    .await;
    teardown_ghost_resources(daemon_state, config, session_id).await;
    result
}

/// 08b: record the sandbox's egress before its teardown — the
/// `sandbox_egress` event and the created-set check are
/// `ghost_sandbox::record_egress`'s; this adds the turn-log note.
async fn record_ghost_sandbox_egress(
    sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState,
    config: &Config,
    session_id: &str,
    run_id: &RunId,
) {
    if !config.sandbox.enabled {
        return;
    }
    let name = crate::daemon::executor::ghost_sandbox::run_sandbox_name(sandboxes, session_id);
    let program = crate::shell::which_sbx().unwrap_or_else(|_| "sbx".to_string());
    if let Some(audit) = crate::daemon::executor::ghost_sandbox::record_egress(
        sandboxes,
        &crate::shell::real_runner(program),
        &name,
    )
    .await
    {
        append_turn_event(&TurnLogRecord {
            timestamp: chrono::Utc::now().to_rfc3339(),
            run_id: run_id.clone(),
            event: TurnLogEvent::Note {
                text: crate::daemon::executor::sbx::egress_summary(&audit),
            },
        });
    }
}

/// 08c + 06c: close the ghost's PTY shells and tear down its sbx sandbox when
/// the run ends.
async fn teardown_ghost_resources(
    daemon_state: &crate::daemon::state::DaemonState,
    config: &Config,
    session_id: &str,
) {
    let owner = crate::shell::Owner::Ghost(session_id.to_string());
    let closed = crate::daemon::executor::knowledge::close_owner_shells(
        &daemon_state.shells,
        &owner,
        Duration::from_secs(5),
    )
    .await;
    if !closed.is_empty() {
        crate::daemon::utils::log_event(
            "ghost_shells_closed",
            serde_json::json!({
                "session": session_id,
                "shells": closed.iter().map(|(id, _)| id).collect::<Vec<_>>(),
            }),
        );
    }
    if config.sandbox.enabled {
        let program = crate::shell::which_sbx().unwrap_or_else(|_| "sbx".to_string());
        // A trial ghost's sandbox is the trial engine's to tear down.
        if let Some(outcome) = crate::daemon::executor::ghost_sandbox::teardown_ghost_sandbox(
            &daemon_state.sandboxes,
            &crate::shell::real_runner(program),
            session_id,
        )
        .await
        {
            crate::daemon::utils::log_event(
                "ghost_sandbox_teardown",
                serde_json::json!({
                    "session": session_id,
                    "outcome": format!("{outcome:?}"),
                }),
            );
        }
    }
}

/// Register a ghost run for cancellation: by run id, which the stop sentinel
/// fires, and by the ghost's session id, so `Ctrl-c` while attached to one of
/// its shells (owner `ghost:<session>`) reaches it too.
fn register_ghost_run(
    runs: &RunRegistry,
    session_id: &str,
    run_id: &RunId,
) -> (
    crate::daemon::run::RunCancelGuard,
    crate::daemon::run::RunCancelSignal,
    crate::daemon::run::ActiveRunGuard,
) {
    let (cancel_guard, signal) = runs.register_run(run_id);
    let active_guard = runs.register_active(session_id, run_id);
    (cancel_guard, signal, active_guard)
}

/// How often a parked ghost checks whether the user has resumed it.
const PAUSE_POLL: Duration = Duration::from_millis(250);

/// Park at a turn boundary while the user has one of this ghost's shells
/// paused from attached mode. Returns the line to tell the model once it has
/// been resumed, or `None` when it was not paused or was cancelled while
/// parked. Both edges are noted in the run log.
async fn park_while_paused(
    runs: &RunRegistry,
    run_id: &RunId,
    cancel: &crate::daemon::run::RunCancelSignal,
) -> Option<String> {
    let note = |text: String| {
        append_turn_event(&TurnLogRecord {
            timestamp: chrono::Utc::now().to_rfc3339(),
            run_id: run_id.clone(),
            event: TurnLogEvent::Note { text },
        })
    };
    if runs.is_paused(run_id) {
        note("paused by the user from attached mode".to_string());
        while runs.is_paused(run_id) && !cancel.is_cancelled() {
            tokio::time::sleep(PAUSE_POLL).await;
        }
    }
    if cancel.is_cancelled() {
        return None;
    }
    let (shell, lasted) = runs.take_pause_notice(run_id)?;
    let secs = lasted.as_secs();
    note(format!("resumed after {secs} s"));
    Some(format!(
        "[The user paused shell {shell} for {secs} s from attached mode. It is running again.]"
    ))
}

/// What to tell the model when the user typed into one of this ghost's shells
/// from attached mode since its last turn, or `None` when nothing was typed.
fn typed_notice(runs: &RunRegistry, run_id: &RunId) -> Option<String> {
    let (shell, bytes) = runs.take_typed_notice(run_id)?;
    Some(format!(
        "[The user typed {bytes} bytes into shell {shell} from attached mode. \
         Read its recent output before relying on what you last saw.]"
    ))
}

/// Add `text` to the ghost's conversation as a user message for `turn`, and
/// persist it, as the wrap-up message is.
fn push_user_note(session_id: &str, sessions: &SessionStore, text: String, turn: usize) {
    let message = crate::ai::Message {
        role: "user".to_string(),
        content: text,
        tool_calls: None,
        tool_results: None,
        turn: Some(turn),
    };
    let pushed = with_sessions(sessions, |store| {
        if let Some(entry) = store.get_mut(session_id) {
            entry.history.messages.push(message.clone());
            true
        } else {
            false
        }
    });
    if pushed {
        crate::daemon::session::append_session_message(session_id, &message);
    }
}

/// The `PendingCall` a ghost's turn loop collects from an `AiEvent::ToolCall`
/// (F9): ghosts are background-only, so the call becomes `Background` — but a
/// call asking for the interactive launch path is refused as invalid args,
/// with the reason, instead of being silently backgrounded.
fn ghost_pending_for_tool_call(
    id: String,
    cmd: String,
    interactive: bool,
    thought_signature: Option<String>,
    host: Option<String>,
) -> PendingCall {
    if interactive {
        PendingCall {
            id,
            thought_signature,
            kind: CallKind::InvalidArgs {
                name: "run_terminal_command",
                arguments: serde_json::json!({
                    "command": cmd,
                    "background": false,
                    "interactive": true,
                    "host": host
                })
                .to_string(),
                error: "interactive: true is not available to a ghost: ghosts run \
                    every command in the background and wait for it to exit, so \
                    a program that never exits (a TUI) cannot be launched. Run a \
                    command that exits."
                    .to_string(),
            },
        }
    } else {
        PendingCall {
            id,
            thought_signature,
            kind: CallKind::Background { cmd, host },
        }
    }
}

fn cancel_stage(runs: &RunRegistry, run_id: &crate::daemon::run::RunId) -> String {
    runs.take_cancel_door(run_id)
        .map(crate::daemon::run::CancelDoor::stage)
        .unwrap_or("unmarked_cancel")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::{FileCall, MemoryCall};

    /// F9: a ghost is background-only, so a tool call asking for the
    /// interactive launch path is refused as invalid args with the reason —
    /// never silently backgrounded. The call is otherwise unchanged.
    #[test]
    fn a_ghost_interactive_call_is_refused_with_the_reason() {
        let call = ghost_pending_for_tool_call(
            "tc_1".to_string(),
            "claude".to_string(),
            true,
            Some("sig".to_string()),
            Some("pinky".to_string()),
        );
        let PendingCall {
            id,
            thought_signature,
            kind:
                CallKind::InvalidArgs {
                    name,
                    arguments,
                    error,
                },
        } = call
        else {
            panic!("expected CallKind::InvalidArgs for the interactive call")
        };
        assert_eq!(id, "tc_1");
        assert_eq!(name, "run_terminal_command");
        assert_eq!(thought_signature, Some("sig".to_string()));
        assert!(
            error.contains("not available to a ghost"),
            "the refusal says why interactive is refused: {error}"
        );
        assert!(
            error.contains("Run a command that exits"),
            "the refusal says what to do instead: {error}"
        );
        let args: serde_json::Value =
            serde_json::from_str(&arguments).expect("the raw arguments parse as JSON");
        assert_eq!(
            args.get("command").and_then(|c| c.as_str()),
            Some("claude"),
            "the raw arguments are kept for history: {arguments}"
        );
        assert_eq!(
            args.get("interactive").and_then(|i| i.as_bool()),
            Some(true),
            "the arguments show the call as the model made it: {arguments}"
        );

        let call = ghost_pending_for_tool_call(
            "tc_2".to_string(),
            "echo hi".to_string(),
            false,
            None,
            None,
        );
        let CallKind::Background { cmd, .. } = &call.kind else {
            panic!("expected CallKind::Background for a call without interactive")
        };
        assert_eq!(
            cmd, "echo hi",
            "a call without interactive stays a background run"
        );
    }

    #[test]
    fn ghost_event_to_pending_call_collects_add_memory_read_file_and_load_tools() {
        let add_mem = turn::ghost_event_to_pending_call(AiEvent::Tool(PendingCall {
            id: "tc_mem".into(),
            thought_signature: None,
            kind: CallKind::Memory(MemoryCall::AddMemory {
                key: "followup".into(),
                value: "disk cleaned".into(),
                category: "incident".into(),
            }),
        }))
        .expect("AddMemory must be collected in ghost turns (required by wrap-up prompt)");
        assert_eq!(add_mem.tool_name(), "add_memory");

        let del_mem = turn::ghost_event_to_pending_call(AiEvent::Tool(PendingCall {
            id: "tc_del".into(),
            thought_signature: None,
            kind: CallKind::Memory(MemoryCall::DeleteMemory {
                key: "old".into(),
                category: "incident".into(),
            }),
        }))
        .expect("DeleteMemory must be collected in ghost turns");
        assert_eq!(del_mem.tool_name(), "delete_memory");

        let read_file = turn::ghost_event_to_pending_call(AiEvent::Tool(PendingCall {
            id: "tc_rf".into(),
            thought_signature: None,
            kind: CallKind::File(FileCall::ReadFile {
                path: "/var/log/syslog".into(),
                offset: None,
                limit: Some(100),
                pattern: None,
                host: None,
            }),
        }))
        .expect("ReadFile must be collected in ghost turns");
        assert_eq!(read_file.tool_name(), "read_file");

        let load_tools = turn::ghost_event_to_pending_call(AiEvent::Tool(PendingCall {
            id: "tc_lt".into(),
            thought_signature: None,
            kind: CallKind::LoadTools {
                groups: vec!["memory".into()],
            },
        }))
        .expect("LoadTools must be collected in ghost turns");
        assert_eq!(load_tools.tool_name(), "load_tools");

        let term_bg = turn::ghost_event_to_pending_call(AiEvent::ToolCall {
            id: "tc_cmd".into(),
            cmd: "df -h".into(),
            wait: Some(true),
            interactive: false,
            thought_signature: None,
            shell: None,
            host: None,
            timeout_secs: None,
        })
        .expect("ToolCall must route through ghost_pending_for_tool_call");
        assert!(
            matches!(term_bg.kind, CallKind::Background { .. }),
            "ghost ToolCall without interactive becomes CallKind::Background"
        );

        assert!(
            turn::ghost_event_to_pending_call(AiEvent::Token("hi".into())).is_none(),
            "non-tool events return None"
        );
    }

    #[test]
    fn ghost_start_records_how_its_ssh_target_resolved() {
        let _lock = crate::test_home_guard();
        let tmp = tempfile::tempdir().expect("tempdir");
        let saved = std::env::var("HOME").ok();
        unsafe { std::env::set_var("HOME", tmp.path()) };
        crate::config::Config::ensure_dirs().expect("ensure dirs");

        let hosts = std::collections::HashMap::from([(
            "db01".to_string(),
            crate::config::HostEntry {
                ssh: "matt@db01.lan".to_string(),
                sudo_scripts: vec!["allowed.sh".to_string()],
                ..Default::default()
            },
        )]);
        let mut gc = crate::ipc::GhostConfig {
            ssh_target: Some("db01".to_string()),
            ..Default::default()
        };

        let resolution = apply_ssh_target_resolution(&mut gc, &hosts, "ghost-resolved");

        assert_eq!(
            resolution,
            Some(crate::host::SshTargetResolution::Configured(
                "db01".to_string()
            )),
            "a target naming a configured host must resolve to it"
        );
        assert_eq!(
            gc.ssh_target_host,
            Some("db01".to_string()),
            "the GhostConfig must carry the resolved host"
        );
        assert_eq!(
            gc.ssh_target_sudo_scripts,
            vec!["allowed.sh".to_string()],
            "the GhostConfig must carry the host's script whitelist"
        );

        let seg = crate::config::current_event_segment_path();
        let content = std::fs::read_to_string(&seg).expect("read the event segment");
        let records: Vec<serde_json::Value> = content
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|v| {
                v.get("event").and_then(|e| e.as_str()) == Some("ghost_ssh_target_resolved")
            })
            .collect();
        assert_eq!(
            records.len(),
            1,
            "exactly one resolution event per ghost start:\n{content}"
        );
        let record = &records[0];
        assert_eq!(
            record.get("resolution").and_then(|r| r.as_str()),
            Some("configured"),
            "the event must say which way the value resolved"
        );
        assert_eq!(
            record.get("host").and_then(|h| h.as_str()),
            Some("db01"),
            "the event must carry the resolved host key"
        );
        assert_eq!(
            record
                .get("candidates")
                .and_then(|c| c.as_array())
                .map(Vec::len),
            Some(0),
            "a configured resolution carries no candidates"
        );
        assert_eq!(
            record.get("ssh_target").and_then(|t| t.as_str()),
            Some("db01"),
            "the event must carry the raw ssh_target"
        );
        assert_eq!(
            record.get("session").and_then(|s| s.as_str()),
            Some("ghost-resolved"),
            "the event must carry the ghost session id"
        );

        unsafe {
            match saved {
                Some(v) => std::env::set_var("HOME", v),
                None => std::env::remove_var("HOME"),
            }
        }
    }

    #[test]
    fn uncovered_steps_all_marked_done_is_empty() {
        let transcript = "working on it\nSTEP 1: DONE\nSTEP 2: DONE\n";
        assert!(
            uncovered_steps(transcript, 2).is_empty(),
            "a marker for every seeded step means nothing is uncovered"
        );
    }

    #[test]
    fn uncovered_steps_skipped_counts_as_covered() {
        let transcript = "STEP 1: DONE\nSTEP 2: SKIPPED disk was already clean\n";
        assert!(
            uncovered_steps(transcript, 2).is_empty(),
            "SKIPPED is a legitimate verdir for covering a step"
        );
    }

    #[test]
    fn uncovered_steps_reports_the_gaps() {
        let transcript = "STEP 1: DONE\nSTEP 3: DONE\n";
        assert_eq!(
            uncovered_steps(transcript, 4),
            vec![2, 4],
            "steps 1 and 3 are marked, so 2 and 4 are the uncovered gaps, in order"
        );
    }

    #[test]
    fn uncovered_steps_is_case_insensitive() {
        let transcript = "step 1: done\nstep 2: skipped reason\n";
        assert!(
            uncovered_steps(transcript, 2).is_empty(),
            "lower-case markers cover their steps, as parse_ghost_trigger uppercases before matching"
        );
    }

    #[test]
    fn uncovered_steps_accepts_a_bulleted_marker() {
        let transcript = "- STEP 1: DONE\n* STEP 2: SKIPPED not needed\n";
        assert!(
            uncovered_steps(transcript, 2).is_empty(),
            "a model writing markdown will bullet the marker line; it still covers the step"
        );
    }

    #[test]
    fn uncovered_steps_prose_about_a_step_covers_nothing() {
        let transcript = "I could not complete step 2 to my satisfaction.\n";
        assert_eq!(
            uncovered_steps(transcript, 3),
            vec![1, 2, 3],
            "prose about a step is not a marker — only a literal STEP <n>: DONE|SKIPPED line \
             covers it, exactly as a bare ALERT remark stopped triggering in H3"
        );
    }

    #[test]
    fn uncovered_steps_in_progress_is_not_covered() {
        let transcript = "STEP 1: DONE\nSTEP 2: IN PROGRESS\n";
        assert_eq!(
            uncovered_steps(transcript, 2),
            vec![2],
            "neither DONE nor SKIPPED means the step is still open"
        );
    }

    #[test]
    fn uncovered_steps_ignores_an_out_of_range_index() {
        let transcript = "STEP 20: DONE\n";
        assert_eq!(
            uncovered_steps(transcript, 3),
            vec![1, 2, 3],
            "an index beyond step_count covers nothing and must not alias step 2"
        );
    }

    #[test]
    fn uncovered_steps_zero_steps_is_empty() {
        let transcript = "STEP 1: DONE\n";
        assert!(
            uncovered_steps(transcript, 0).is_empty(),
            "no seeded steps means nothing can be uncovered"
        );
    }

    #[test]
    fn ghost_run_kind_names_the_runbook_and_a_webhook_trigger() {
        let kind = ghost_run_kind(Some("investigate-disk"), None, None, GhostTrigger::Webhook);
        assert_eq!(
            kind,
            RunKind::Ghost {
                runbook: "investigate-disk".into(),
                trigger: "webhook".into()
            }
        );
    }

    #[test]
    fn ghost_run_kind_names_a_scheduled_trigger() {
        let kind = ghost_run_kind(Some("nightly-sweep"), None, None, GhostTrigger::Scheduled);
        let trigger = match &kind {
            RunKind::Ghost { trigger, .. } => trigger.clone(),
            other => panic!("expected Ghost, got {other:?}"),
        };
        assert_eq!(trigger, "scheduled");
    }

    #[test]
    fn ghost_run_kind_is_delegated_when_a_parent_run_id_and_agent_are_present() {
        let parent = RunId::parse("2190b361c94e7a45").expect("a valid 16-hex id");
        let kind = ghost_run_kind(
            Some("investigate-disk"),
            Some("analyst"),
            Some(parent.as_str()),
            GhostTrigger::Delegated,
        );
        assert_eq!(
            kind,
            RunKind::Delegated {
                agent: "analyst".into(),
                parent
            }
        );
    }

    #[test]
    fn ghost_run_kind_falls_back_to_ghost_when_the_parent_is_not_a_run_id() {
        let kind = ghost_run_kind(
            Some("investigate-disk"),
            Some("analyst"),
            Some("ghost-disk-full-0123456789abcdef0123456789abcdef"),
            GhostTrigger::Webhook,
        );
        assert_ne!(
            kind,
            RunKind::Delegated {
                agent: "analyst".into(),
                parent: RunId::parse("2190b361c94e7a45").expect("fixture id"),
            },
            "a parent that is not a run id must stay a Ghost, not a Delegated run"
        );
        let (runbook, trigger) = match kind {
            RunKind::Ghost { runbook, trigger } => (runbook, trigger),
            other => panic!("expected Ghost for the non-run-id parent, got {other:?}"),
        };
        assert_eq!(runbook, "investigate-disk");
        assert_eq!(trigger, "webhook");
    }

    #[test]
    fn ghost_run_kind_without_a_runbook_says_unknown() {
        let kind = ghost_run_kind(None, None, None, GhostTrigger::Webhook);
        match kind {
            RunKind::Ghost { runbook, .. } => {
                assert_eq!(runbook, "unknown", "a nameless runbook must read 'unknown'")
            }
            other => panic!("expected Ghost, got {other:?}"),
        }
    }

    #[test]
    fn ghost_turn_log_records_a_turn_started_for_each_turn() {
        use crate::daemon::run::cancel::test_support::{HomeGuard, fresh_run_id};
        use crate::daemon::run::{TurnLogEvent, read_turn_log};
        let _home = HomeGuard::new();
        let id = fresh_run_id();
        emit_turn_started(&id, 1);
        emit_turn_started(&id, 2);
        let records = read_turn_log(&id);
        let turns: Vec<u32> = records
            .iter()
            .filter_map(|r| match &r.event {
                TurnLogEvent::TurnStarted { turn } => Some(*turn),
                _ => None,
            })
            .collect();
        assert_eq!(
            turns,
            vec![1, 2],
            "each emit must land exactly one TurnStarted record, in order"
        );
        assert!(records.iter().all(|r| r.run_id == id));
    }

    #[test]
    fn ghost_loop_outcome_defaults_to_zero_turns_and_no_flags() {
        let outcome = GhostLoopOutcome::default();
        assert_eq!(
            (
                outcome.turns,
                outcome.budget_exhausted,
                outcome.cancelled,
                outcome.cost_refused.is_none()
            ),
            (0u32, false, false, true),
            "Default must give zero turns, no flags and no refusal — the wrapper \
             relies on starting from a clean outcome"
        );
    }

    #[test]
    fn ghost_terminal_state_prefers_hard_fail_over_cancel_and_budget() {
        let outcome = GhostLoopOutcome {
            turns: 3,
            budget_exhausted: true,
            cancelled: true,
            cost_refused: None,
        };
        let state = ghost_terminal_state(
            &Err(anyhow::anyhow!("model exploded")),
            &outcome,
            "stop_sentinel".to_string(),
            "gs-session-1",
        );
        match state {
            RunState::HardFail(briefing) => {
                assert!(
                    briefing
                        .blocker
                        .as_deref()
                        .is_some_and(|b| b.contains("model exploded")),
                    "the error must land in the briefing blocker, got {:?}",
                    briefing.blocker
                );
            }
            other => panic!("an Err with both flags set must stay HardFail, got {other:?}"),
        }
    }

    #[test]
    fn ghost_terminal_state_prefers_cancel_over_budget() {
        let outcome = GhostLoopOutcome {
            turns: 5,
            budget_exhausted: true,
            cancelled: true,
            cost_refused: None,
        };
        let state = ghost_terminal_state(&Ok(()), &outcome, "chat_cancel".to_string(), "gs-2");
        match state {
            RunState::Cancelled { stage, turns } => {
                assert_eq!(
                    stage, "chat_cancel",
                    "the stage must be the door mark, not a default"
                );
                assert_eq!(turns, 5, "Cancelled.turns must be the loop's actual count");
            }
            other => panic!("Ok with both flags must read Cancelled, got {other:?}"),
        }
    }

    #[test]
    fn a_cost_cap_ends_the_ghost_budget_exceeded_usd() {
        let outcome = GhostLoopOutcome {
            turns: 2,
            budget_exhausted: false,
            cancelled: false,
            cost_refused: Some(crate::daemon::spend::refusal_message(5.0, 5.0)),
        };
        let state =
            ghost_terminal_state(&Ok(()), &outcome, "unmarked_cancel".to_string(), "gs-cap");
        match state {
            RunState::BudgetExceeded(briefing) => {
                assert_eq!(
                    briefing.budget_left,
                    Some(BudgetDimension::Usd),
                    "the cost cap ends the run on the Usd dimension"
                );
                assert!(
                    briefing
                        .blocker
                        .as_deref()
                        .is_some_and(|b| b.contains("$5.00") && b.contains("midnight")),
                    "the blocker must be the gate's refusal message, got {:?}",
                    briefing.blocker
                );
            }
            other => panic!("a cost refusal must read BudgetExceeded, got {other:?}"),
        }
    }

    #[test]
    fn cancellation_beats_the_cost_cap() {
        let outcome = GhostLoopOutcome {
            turns: 3,
            budget_exhausted: false,
            cancelled: true,
            cost_refused: Some(crate::daemon::spend::refusal_message(5.0, 5.0)),
        };
        let state = ghost_terminal_state(
            &Ok(()),
            &outcome,
            "stop_sentinel".to_string(),
            "gs-cap-cancel",
        );
        match state {
            RunState::Cancelled { stage, turns } => {
                assert_eq!(
                    stage, "stop_sentinel",
                    "a cancellation and a cost refusal must still read Cancelled"
                );
                assert_eq!(turns, 3);
            }
            other => panic!("cancelled beats the cost cap, got {other:?}"),
        }
    }

    #[test]
    fn the_cost_cap_beats_the_turn_budget() {
        let outcome = GhostLoopOutcome {
            turns: 9,
            budget_exhausted: true,
            cancelled: false,
            cost_refused: Some(crate::daemon::spend::refusal_message(5.0, 5.0)),
        };
        let state = ghost_terminal_state(
            &Ok(()),
            &outcome,
            "unmarked_cancel".to_string(),
            "gs-cap-turns",
        );
        match state {
            RunState::BudgetExceeded(briefing) => {
                assert_eq!(
                    briefing.budget_left,
                    Some(BudgetDimension::Usd),
                    "the cost cap must beat the turn budget: both flags set, the \
                     briefing names the cost cap's dimension"
                );
                assert!(
                    briefing
                        .blocker
                        .as_deref()
                        .is_some_and(|b| b.contains("midnight")),
                    "the blocker must be the cost refusal, not the turn-budget one"
                );
            }
            other => panic!("the cost cap beats the turn budget, got {other:?}"),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn park_while_paused_waits_for_the_resume_and_says_how_long() {
        use crate::daemon::run::cancel::test_support::{HomeGuard, fresh_run_id};
        use crate::daemon::run::{
            CancelReason, cancel_run, global, pause_run, register_run, resume_run,
        };
        let _home = HomeGuard::new();
        let id = fresh_run_id();
        let runs = global();
        let (_cancel_guard, signal) = register_run(&id);
        assert_eq!(
            park_while_paused(runs, &id, &signal).await,
            None,
            "a run that is not paused does not wait"
        );

        pause_run(&id, "s5");
        let resumer = tokio::spawn({
            let id = id.clone();
            async move {
                tokio::time::sleep(Duration::from_secs(40)).await;
                resume_run(&id);
            }
        });
        assert_eq!(
            park_while_paused(runs, &id, &signal).await.as_deref(),
            Some("[The user paused shell s5 for 40 s from attached mode. It is running again.]"),
            "it waits for the resume, then says which shell and how long"
        );
        resumer.await.unwrap();

        pause_run(&id, "s5");
        let canceller = tokio::spawn({
            let id = id.clone();
            async move {
                tokio::time::sleep(Duration::from_secs(1)).await;
                cancel_run(&id, CancelReason::UserStop);
            }
        });
        assert_eq!(
            park_while_paused(runs, &id, &signal).await,
            None,
            "a cancel ends the wait, and a cancelled run is told nothing"
        );
        canceller.await.unwrap();
    }

    #[test]
    fn typed_notice_tells_the_ghost_where_the_user_typed() {
        use crate::daemon::run::cancel::test_support::fresh_run_id;
        use crate::daemon::run::{global, note_typed};
        let id = fresh_run_id();
        let runs = global();
        assert_eq!(typed_notice(runs, &id), None, "nothing typed, nothing said");
        note_typed(&id, "s5", 12);
        assert_eq!(
            typed_notice(runs, &id).as_deref(),
            Some(
                "[The user typed 12 bytes into shell s5 from attached mode. \
                 Read its recent output before relying on what you last saw.]"
            )
        );
        assert_eq!(typed_notice(runs, &id), None, "said once");
    }

    #[test]
    fn ghost_run_is_cancellable_from_an_attached_shell() {
        use crate::daemon::run::cancel::test_support::{HomeGuard, fresh_run_id};
        use crate::daemon::run::{cancel_owner_run, global};
        let _home = HomeGuard::new();
        let id = fresh_run_id();
        let runs = global();
        let session = "gs-attach-cancel-1";
        let (_cancel_guard, signal, _active_guard) = register_ghost_run(runs, session, &id);
        assert_eq!(
            cancel_owner_run(
                &format!("ghost:{session}"),
                crate::daemon::run::CancelReason::UserStop
            ),
            Some(id.clone()),
            "the ghost's shell owner key reaches the ghost's run"
        );
        assert!(signal.is_cancelled());
        assert_eq!(cancel_stage(runs, &id), "user_attached");
    }

    #[test]
    fn ghost_tool_turn_persists_calls_then_results() {
        let _lock = crate::test_home_guard();
        let tmp = tempfile::tempdir().expect("tempdir");
        let saved = std::env::var("HOME").ok();
        unsafe { std::env::set_var("HOME", tmp.path()) };
        crate::config::Config::ensure_dirs().expect("ensure dirs");

        let sessions = SessionStore::new();
        let session_id = "ghost-persist-shape";
        let entry = SessionEntry::new_ghost(
            "investigate-disk",
            crate::ipc::GhostConfig::default(),
            GhostTrigger::Webhook,
            vec![Message {
                role: "user".to_string(),
                content: "check disk".to_string(),
                tool_calls: None,
                tool_results: None,
                turn: Some(1),
            }],
        );
        with_sessions(&sessions, |store| {
            store.insert(session_id.to_string(), entry);
        });

        let calls = [
            PendingCall {
                id: "tc_1".to_string(),
                thought_signature: None,
                kind: CallKind::Background {
                    cmd: "df -h".to_string(),
                    host: None,
                },
            },
            PendingCall {
                id: "tc_2".to_string(),
                thought_signature: None,
                kind: CallKind::Background {
                    cmd: "du -sh /var".to_string(),
                    host: None,
                },
            },
        ];
        let results = vec![
            ToolResult {
                tool_call_id: "tc_1".to_string(),
                tool_name: "run_terminal_command".to_string(),
                content: "/dev/sda1 87%".to_string(),
            },
            ToolResult {
                tool_call_id: "tc_2".to_string(),
                tool_name: "run_terminal_command".to_string(),
                content: "4.2G /var".to_string(),
            },
        ];

        turn::persist_ghost_turn_message(
            session_id,
            &sessions,
            "Checking disk pressure".to_string(),
            &calls,
            results,
            1,
        );

        let history = with_sessions(&sessions, |store| {
            store
                .get(session_id)
                .map(|e| e.history.messages.clone())
                .unwrap_or_default()
        });
        // Turn 1's seed user message, then the turn's two messages.
        assert_eq!(
            history.len(),
            3,
            "a tool turn persists exactly two messages after the seed: {:?}",
            history
                .iter()
                .map(|m| (&m.role, &m.content))
                .collect::<Vec<_>>()
        );
        let assistant = &history[1];
        assert_eq!(assistant.role, "assistant");
        assert_eq!(assistant.content, "Checking disk pressure");
        let assistant_calls = assistant
            .tool_calls
            .as_ref()
            .expect("the assistant message carries the turn's tool calls");
        assert_eq!(
            assistant_calls
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            vec!["tc_1", "tc_2"],
            "the assistant message carries both calls, in order"
        );
        assert!(
            assistant.tool_results.is_none(),
            "the assistant message must not carry the results: {:?}",
            assistant.tool_results
        );
        let user = &history[2];
        assert_eq!(user.role, "user", "the results land in a user message");
        assert!(
            user.content.is_empty(),
            "the user message's content is empty"
        );
        assert!(user.tool_calls.is_none());
        let user_results = user
            .tool_results
            .as_ref()
            .expect("the user message carries the turn's results");
        assert_eq!(
            user_results
                .iter()
                .map(|r| r.tool_call_id.as_str())
                .collect::<Vec<_>>(),
            vec!["tc_1", "tc_2"],
            "the user message carries both results, in order"
        );
        assert_eq!(
            assistant.turn,
            Some(1),
            "both messages carry the turn number"
        );
        assert_eq!(user.turn, Some(1), "both messages carry the turn number");

        // The session file holds the same two lines, in the same order
        // (the seed user message lives in the store, not the file —
        // `new_ghost` seeds it without an append).
        let path = crate::daemon::session::session_file(session_id);
        let text = std::fs::read_to_string(&path).expect("session file exists");
        let file_msgs: Vec<Message> = text
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        assert_eq!(
            file_msgs.len(),
            2,
            "the session file holds exactly the turn's two lines: {text}"
        );
        assert_eq!(
            serde_json::to_string(&file_msgs[0]).unwrap(),
            serde_json::to_string(assistant).unwrap(),
            "the file's assistant line matches the history"
        );
        assert_eq!(
            serde_json::to_string(&file_msgs[1]).unwrap(),
            serde_json::to_string(user).unwrap(),
            "the file's user line matches the history"
        );

        unsafe {
            match saved {
                Some(v) => std::env::set_var("HOME", v),
                None => std::env::remove_var("HOME"),
            }
        }
    }

    #[tokio::test]
    async fn webhook_ghost_first_turn_frames_the_alert() {
        let _lock = crate::test_home_guard();
        let tmp = tempfile::tempdir().expect("tempdir");
        let saved = std::env::var("HOME").ok();
        unsafe { std::env::set_var("HOME", tmp.path()) };
        crate::config::Config::ensure_dirs().expect("ensure dirs");

        let runbook = Runbook {
            name: "investigate-disk".to_string(),
            content: "# Runbook: investigate-disk\n\n## Alert Criteria\nhigh disk".to_string(),
            tags: Vec::new(),
            memories: Vec::new(),
            ghost_config: crate::ipc::GhostConfig::default(),
        };
        let alert_msg = "alertname=DiskFull node=host-1 summary=87% full";
        let alert_in_block = format!("\n{alert_msg}\n");

        let sessions = SessionStore::new();
        let webhook_id = GhostManager::start_session(
            sessions.clone(),
            &runbook,
            alert_msg,
            GhostTrigger::Webhook,
            false,
            crate::daemon::stats::GhostSlot::claim(std::sync::Arc::new(
                crate::daemon::stats::DaemonMetrics::new(),
            )),
        )
        .await;
        let scheduled_id = GhostManager::start_session(
            sessions.clone(),
            &runbook,
            alert_msg,
            GhostTrigger::Scheduled,
            false,
            crate::daemon::stats::GhostSlot::claim(std::sync::Arc::new(
                crate::daemon::stats::DaemonMetrics::new(),
            )),
        )
        .await;

        let first_turn = |id: &str| {
            with_sessions(&sessions, |store| {
                store
                    .get(id)
                    .map(|e| e.history.messages[0].content.clone())
                    .unwrap_or_default()
            })
        };
        let webhook_turn = first_turn(&webhook_id);
        let scheduled_turn = first_turn(&scheduled_id);

        assert!(
            webhook_turn.contains("<untrusted-alert-data>")
                && webhook_turn.contains("</untrusted-alert-data>"),
            "a webhook ghost's first turn holds the untrusted-data block: {webhook_turn}"
        );
        assert!(
            webhook_turn.contains(&alert_in_block),
            "the alert text is inside the block: {webhook_turn}"
        );
        let lower = webhook_turn.to_lowercase();
        assert_eq!(
            lower.matches("<untrusted-alert-data>").count(),
            1,
            "exactly one opening marker: {webhook_turn}"
        );
        assert!(
            !scheduled_turn.contains("<untrusted-alert-data>"),
            "a scheduled ghost's first turn is not framed: {scheduled_turn}"
        );
        assert!(
            scheduled_turn.contains(alert_msg),
            "a scheduled ghost's first turn still carries the alert text: {scheduled_turn}"
        );

        unsafe {
            match saved {
                Some(v) => std::env::set_var("HOME", v),
                None => std::env::remove_var("HOME"),
            }
        }
    }

    #[test]
    fn ghost_two_turn_history_converts_for_every_provider() {
        let _lock = crate::test_home_guard();
        let tmp = tempfile::tempdir().expect("tempdir");
        let saved = std::env::var("HOME").ok();
        unsafe { std::env::set_var("HOME", tmp.path()) };
        crate::config::Config::ensure_dirs().expect("ensure dirs");

        let sessions = SessionStore::new();
        let session_id = "ghost-two-turn-convert";
        let entry = SessionEntry::new_ghost(
            "investigate-disk",
            crate::ipc::GhostConfig::default(),
            GhostTrigger::Webhook,
            vec![Message {
                role: "user".to_string(),
                content: "check disk".to_string(),
                tool_calls: None,
                tool_results: None,
                turn: Some(1),
            }],
        );
        with_sessions(&sessions, |store| {
            store.insert(session_id.to_string(), entry);
        });

        // Turn 1: one tool call and its result.
        let call = PendingCall {
            id: "tc_a".to_string(),
            thought_signature: None,
            kind: CallKind::Background {
                cmd: "df -h".to_string(),
                host: None,
            },
        };
        let result = ToolResult {
            tool_call_id: "tc_a".to_string(),
            tool_name: "run_terminal_command".to_string(),
            content: "/dev/sda1 87%".to_string(),
        };
        turn::persist_ghost_turn_message(
            session_id,
            &sessions,
            "Running df".to_string(),
            &[call],
            vec![result],
            1,
        );
        // Turn 2: a plain answer, no tool calls.
        turn::persist_ghost_turn_message(
            session_id,
            &sessions,
            "Disk is 87% full.".to_string(),
            &[],
            Vec::new(),
            2,
        );

        let history = with_sessions(&sessions, |store| {
            store
                .get(session_id)
                .map(|e| e.history.messages.clone())
                .unwrap_or_default()
        });
        assert_eq!(history.len(), 4, "seed, assistant+results, final answer");
        let result_call_id = "tc_a";

        // Anthropic: a tool_use block with the id precedes the tool_result
        // carrying that tool_use_id.
        let anthropic =
            crate::ai::AnthropicClient::new("key".to_string(), "model".to_string(), 4096)
                .convert_messages(history.clone());
        let tool_use_pos = anthropic.iter().position(|m| {
            m["content"].as_array().is_some_and(|blocks| {
                blocks
                    .iter()
                    .any(|b| b["type"] == "tool_use" && b["id"] == result_call_id)
            })
        });
        let tool_result_pos = anthropic.iter().position(|m| {
            m["content"].as_array().is_some_and(|blocks| {
                blocks
                    .iter()
                    .any(|b| b["type"] == "tool_result" && b["tool_use_id"] == result_call_id)
            })
        });
        assert!(
            tool_use_pos.is_some(),
            "anthropic history holds a tool_use block for {result_call_id}: {anthropic:?}"
        );
        assert!(
            tool_result_pos.is_some(),
            "anthropic history holds a tool_result for {result_call_id}: {anthropic:?}"
        );
        assert!(
            tool_use_pos.unwrap() < tool_result_pos.unwrap(),
            "anthropic: the tool_use block precedes its tool_result"
        );

        // OpenAI: an assistant tool_calls entry precedes the role:"tool"
        // message with that tool_call_id.
        let openai = crate::ai::OpenAiClient::new(
            "key".to_string(),
            "model".to_string(),
            "https://api.openai.com/v1".to_string(),
            4096,
        )
        .convert_messages(history.clone());
        let openai_call_pos = openai.iter().position(|m| {
            m["tool_calls"]
                .as_array()
                .is_some_and(|calls| calls.iter().any(|c| c["id"] == result_call_id))
        });
        let openai_result_pos = openai
            .iter()
            .position(|m| m["role"] == "tool" && m["tool_call_id"] == result_call_id);
        assert!(
            openai_call_pos.is_some(),
            "openai history holds a tool_calls entry for {result_call_id}: {openai:?}"
        );
        assert!(
            openai_result_pos.is_some(),
            "openai history holds a role:tool message for {result_call_id}: {openai:?}"
        );
        assert!(
            openai_call_pos.unwrap() < openai_result_pos.unwrap(),
            "openai: the tool_calls entry precedes its role:tool message"
        );

        // Gemini: a functionCall precedes the functionResponse for that call.
        let gemini = crate::ai::GeminiClient::new("key".to_string(), "model".to_string(), 4096)
            .convert_messages(history.clone());
        let gemini_call_pos = gemini.iter().position(|m| {
            m["parts"]
                .as_array()
                .is_some_and(|parts| parts.iter().any(|p| p["functionCall"].is_object()))
        });
        let gemini_result_pos = gemini.iter().position(|m| {
            m["parts"].as_array().is_some_and(|parts| {
                parts
                    .iter()
                    .any(|p| p["functionResponse"]["name"] == "run_terminal_command")
            })
        });
        assert!(
            gemini_call_pos.is_some(),
            "gemini history holds a functionCall: {gemini:?}"
        );
        assert!(
            gemini_result_pos.is_some(),
            "gemini history holds a functionResponse: {gemini:?}"
        );
        assert!(
            gemini_call_pos.unwrap() < gemini_result_pos.unwrap(),
            "gemini: the functionCall precedes its functionResponse"
        );

        unsafe {
            match saved {
                Some(v) => std::env::set_var("HOME", v),
                None => std::env::remove_var("HOME"),
            }
        }
    }

    #[test]
    fn ghost_final_turn_persists_one_message() {
        let _lock = crate::test_home_guard();
        let tmp = tempfile::tempdir().expect("tempdir");
        let saved = std::env::var("HOME").ok();
        unsafe { std::env::set_var("HOME", tmp.path()) };
        crate::config::Config::ensure_dirs().expect("ensure dirs");

        let sessions = SessionStore::new();
        let session_id = "ghost-final-one-message";
        let entry = SessionEntry::new_ghost(
            "investigate-disk",
            crate::ipc::GhostConfig::default(),
            GhostTrigger::Webhook,
            vec![Message {
                role: "user".to_string(),
                content: "check disk".to_string(),
                tool_calls: None,
                tool_results: None,
                turn: Some(1),
            }],
        );
        with_sessions(&sessions, |store| {
            store.insert(session_id.to_string(), entry);
        });

        turn::persist_ghost_turn_message(
            session_id,
            &sessions,
            "Disk is 87% full.".to_string(),
            &[],
            Vec::new(),
            2,
        );

        let history = with_sessions(&sessions, |store| {
            store
                .get(session_id)
                .map(|e| e.history.messages.clone())
                .unwrap_or_default()
        });
        assert_eq!(
            history.len(),
            2,
            "seed user message plus one assistant message"
        );
        let final_msg = &history[1];
        assert_eq!(final_msg.role, "assistant");
        assert_eq!(final_msg.content, "Disk is 87% full.");
        assert!(
            final_msg.tool_calls.is_none(),
            "no tool calls on a final turn"
        );
        assert!(
            final_msg.tool_results.is_none(),
            "no tool results on a final turn"
        );
        assert_eq!(final_msg.turn, Some(2));

        let path = crate::daemon::session::session_file(session_id);
        let text = std::fs::read_to_string(&path).expect("session file exists");
        let file_msgs: Vec<Message> = text
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        assert_eq!(file_msgs.len(), 1, "the file holds exactly the final line");
        assert_eq!(
            serde_json::to_string(&file_msgs[0]).unwrap(),
            serde_json::to_string(final_msg).unwrap(),
            "the file's line matches the history"
        );

        unsafe {
            match saved {
                Some(v) => std::env::set_var("HOME", v),
                None => std::env::remove_var("HOME"),
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ghost_cancel_signal_stops_the_run_and_names_the_sentinel_door() {
        use crate::daemon::run::cancel::test_support::{HomeGuard, fresh_run_id};
        use std::time::Duration;
        let _home = HomeGuard::new();
        let id = fresh_run_id();
        let runs = crate::daemon::run::global();
        let (guard, signal) = runs.register_run(&id);
        crate::daemon::run::request_stop(id.as_str()).expect("a valid run id writes its sentinel");
        let watcher_runs = runs.clone();
        let watcher = tokio::spawn(crate::daemon::run::watch_stop_sentinel(
            watcher_runs,
            id.clone(),
            Duration::from_millis(10),
        ));
        tokio::task::yield_now().await;
        for _ in 0..3 {
            tokio::time::advance(Duration::from_millis(10)).await;
            tokio::task::yield_now().await;
        }
        drop(watcher);
        assert!(
            signal.is_cancelled(),
            "the sentinel the watcher fired must flip the ghost's registered signal"
        );
        drop(guard);
        let stage = crate::daemon::run::take_cancel_door(runs, &id);
        assert_eq!(
            stage,
            Some(crate::daemon::run::CancelDoor::Sentinel),
            "the door mark must name the sentinel door, not the chat door and not \
             the sweep-on-drop default"
        );
    }
}

#[cfg(test)]
mod ghost_prompt_skills_tests {
    use super::prompt::build_ghost_prompt;
    use crate::daemon::session::{GhostTrigger, SessionEntry, SessionStore, with_sessions};

    fn install_skill(name: &str, description: &str, extra: &str) {
        let dir = crate::config::skills_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: {description}\n{extra}---\nbody\n"),
        )
        .unwrap();
    }

    fn ghost_entry(skills: &[&str]) -> SessionEntry {
        SessionEntry::new_ghost(
            "skills-rb",
            crate::ipc::GhostConfig {
                skills: skills.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            },
            GhostTrigger::Interactive,
            Vec::new(),
        )
    }

    fn prompt_for(entry: SessionEntry) -> String {
        let sessions = SessionStore::new();
        with_sessions(&sessions, |store| {
            store.insert("g-skills".to_string(), entry);
        });
        let config = crate::config::Config::default();
        build_ghost_prompt("g-skills", &sessions, &config).system
    }

    #[test]
    fn ghost_catalog_lists_only_the_named_skills() {
        let (_guard, _dir) = crate::test_home();
        install_skill("pdf", "Read PDFs.", "");
        install_skill("jq", "Query JSON.", "");
        install_skill("hidden", "User only.", "disable-model-invocation: true\n");

        let system = prompt_for(ghost_entry(&["pdf"]));
        assert!(
            system.contains("## Available Skills"),
            "the ghost catalog block is present: {system}"
        );
        assert!(
            system.contains("- pdf — Read PDFs."),
            "the named skill is listed: {system}"
        );
        assert!(
            !system.contains("- jq"),
            "an unnamed skill is left out: {system}"
        );
        assert!(
            !system.contains("- hidden"),
            "model-invocability still applies: {system}"
        );

        // The chat catalog would list both pdf and jq: this ghost sees one.
        let chat =
            crate::skills::catalog::catalog_block(&crate::config::SkillsConfig::default(), None);
        assert!(chat.contains("- jq"), "chat is unchanged: {chat}");
    }

    #[test]
    fn ghost_catalog_is_absent_without_named_skills() {
        let (_guard, _dir) = crate::test_home();
        install_skill("pdf", "Read PDFs.", "");

        // No named skills: no catalog block, even though pdf is installed.
        let system = prompt_for(ghost_entry(&[]));
        assert!(
            !system.contains("## Available Skills\n"),
            "an empty list means none: {system}"
        );

        // Skills disabled: no block either.
        let mut config = crate::config::Config::default();
        config.skills.enabled = false;
        let sessions = SessionStore::new();
        with_sessions(&sessions, |store| {
            store.insert("g-skills".to_string(), ghost_entry(&["pdf"]));
        });
        let system = build_ghost_prompt("g-skills", &sessions, &config).system;
        assert!(
            !system.contains("## Available Skills\n"),
            "skills disabled, no catalog: {system}"
        );
    }

    #[test]
    fn sandboxed_ghost_prompt_lists_its_named_skills() {
        let (_guard, _dir) = crate::test_home();
        install_skill("pdf", "Read PDFs.", "");
        install_skill("jq", "Query JSON.", "");

        // sbx enabled + no ssh_target = a sandboxed ghost. The catalog is
        // the same filtered block as any ghost's: sandboxing narrows where
        // the skill's files live, not which skills the ghost may use.
        let sessions = SessionStore::new();
        with_sessions(&sessions, |store| {
            store.insert(
                "g-skills".to_string(),
                SessionEntry::new_ghost(
                    "skills-rb",
                    crate::ipc::GhostConfig {
                        skills: vec!["pdf".to_string()],
                        ..Default::default()
                    },
                    GhostTrigger::Interactive,
                    Vec::new(),
                ),
            );
        });
        let mut config = crate::config::Config::default();
        config.sandbox.enabled = true;
        let system = build_ghost_prompt("g-skills", &sessions, &config).system;
        assert!(
            system.contains("## Available Skills"),
            "the ghost catalog block is present: {system}"
        );
        assert!(
            system.contains("- pdf — Read PDFs."),
            "the named skill is listed: {system}"
        );
        assert!(
            !system.contains("- jq"),
            "an unnamed skill is left out: {system}"
        );
    }
}

#[cfg(test)]
mod ghost_prompt_agent_role_tests {
    use super::prompt::build_ghost_prompt;
    use crate::daemon::session::{GhostTrigger, SessionEntry, SessionStore, with_sessions};

    const CONFIGURED_ROLE_FIRST_LINE: &str = "You are DaemonEye, a conductor";

    fn ghost_entry_for(agent: Option<&str>) -> SessionEntry {
        SessionEntry::new_ghost(
            "agent-role-rb",
            crate::ipc::GhostConfig {
                agent: agent.map(|a| a.to_string()),
                ..Default::default()
            },
            GhostTrigger::Interactive,
            Vec::new(),
        )
    }

    fn prompt_for(entry: SessionEntry) -> String {
        let sessions = SessionStore::new();
        with_sessions(&sessions, |store| {
            store.insert("g-agent-role".to_string(), entry);
        });
        let config = crate::config::Config::default();
        build_ghost_prompt("g-agent-role", &sessions, &config).system
    }

    fn write_agent(name: &str, prompt: &str) {
        crate::agents::save_agent(&crate::agents::AgentConfig {
            name: name.to_string(),
            description: format!("test agent {name}"),
            prompt: prompt.to_string(),
            ..crate::agents::AgentConfig {
                name: name.to_string(),
                description: String::new(),
                prompt: String::new(),
                model: None,
                sandbox: None,
                memory_namespace: String::new(),
                max_turns: None,
                auto_approve_read_only: false,
                auto_approve_scripts: Vec::new(),
                read_namespaces: Vec::new(),
                skills: Vec::new(),
                tools: None,
            }
        })
        .unwrap();
    }

    #[test]
    fn a_ghost_runs_in_its_agents_prompt() {
        let (_guard, _dir) = crate::test_home();
        write_agent(
            "role-test-agent",
            "A uniquely identifiable agent role sentence.",
        );

        let system = prompt_for(ghost_entry_for(Some("role-test-agent")));
        assert!(
            system.starts_with("A uniquely identifiable agent role sentence."),
            "the agent's prompt comes first: {system}"
        );
        assert!(
            system.contains(crate::config::BASE_PROMPT),
            "the prompt carries the built-in base: {system}"
        );
        assert!(
            !system.contains(CONFIGURED_ROLE_FIRST_LINE),
            "the configured role's text is replaced, not layered: {system}"
        );
    }

    #[test]
    fn a_ghost_with_no_agent_prompt_keeps_the_configured_role() {
        let (_guard, _dir) = crate::test_home();
        write_agent("empty-prompt-agent", "");

        let with_empty = prompt_for(ghost_entry_for(Some("empty-prompt-agent")));
        assert!(
            with_empty.starts_with(CONFIGURED_ROLE_FIRST_LINE),
            "an agent whose prompt is empty keeps the configured role: {with_empty}"
        );

        let without_agent = prompt_for(ghost_entry_for(None));
        assert!(
            without_agent.starts_with(CONFIGURED_ROLE_FIRST_LINE),
            "a ghost with no agent keeps the configured role: {without_agent}"
        );
    }

    #[test]
    fn a_ghost_whose_agent_is_gone_keeps_the_configured_role() {
        let (_guard, _dir) = crate::test_home();

        let system = prompt_for(ghost_entry_for(Some("vanished-agent")));
        assert!(
            system.starts_with(CONFIGURED_ROLE_FIRST_LINE),
            "a missing agent falls back to the configured role: {system}"
        );
    }
}
