use crate::ai::CallKind;
use crate::ai::{AiEvent, Message, PendingCall, TokenBreakdown, ToolResult, make_client};
use crate::config::{Config, PricingSource};
use crate::cost::CostAttribution;
use crate::daemon::auto_name;
use crate::daemon::executor::{self, SessionCtx};
use crate::daemon::run::RunLogGuard;
use crate::daemon::session::{
    SessionStore, append_session_message, with_sessions, write_session_file,
};
use crate::daemon::utils::{log_event, send_response_split};
use crate::ipc::Response;
use anyhow::Result;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use tokio::io::{AsyncBufRead, AsyncWrite};

mod conversation;
mod endings;

pub use conversation::run_conversation_loop;

/// Test seam: the chat turn loop's `ToolResult` builder, reached from
/// `dispatch_meta`'s wire-name test without a model.
#[cfg(test)]
pub(crate) use conversation::tool_result_for_tests;

// Bounded re-issue when the chat task dies without a terminal event
// (panic / backend bug). Without the bound this was an infinite silent
// retry loop — the user saw only KeepAlives while API calls burned.
const MAX_CHANNEL_CLOSED_RETRIES: u32 = 2;

/// Approval-gated tool names. Tools in this list bypass the per-turn,
/// per-session and per-tool budget caps because the user's per-call approval
/// prompt is the gate instead.
///
/// Re-exported from `crate::ai::tools::APPROVAL_GATED_TOOLS`, which is the
/// single source of truth for "this tool prompts the user". It used to be a
/// hand-maintained copy that had drifted in both directions — see that
/// constant's doc comment.
use crate::ai::tools::APPROVAL_GATED_TOOLS as APPROVAL_GATED;

/// The `stage` recorded in `RunState::Cancelled`: the door the cancellation
/// came through. Both doors fire `CancelReason::UserStop`, so the reason
/// cannot tell them apart — the mark each door leaves before firing can.
fn cancel_stage(
    runs: &crate::daemon::run::RunRegistry,
    run_id: &crate::daemon::run::RunId,
) -> String {
    runs.take_cancel_door(run_id)
        .map(crate::daemon::run::CancelDoor::stage)
        .unwrap_or("unmarked_cancel")
        .to_string()
}

/// Only an explicit `wait: false` skips the wait; an omitted `wait` waits.
fn routes_to_background(wait: Option<bool>, interactive: bool) -> bool {
    !interactive && wait == Some(false)
}

/// Whether this call skips the per-turn, per-session and per-tool caps on a
/// person's answer: a non-`InvalidArgs` call to an approval-gated tool. The
/// exemption holds only when a person answers — a call the gate approves on
/// its own (`allow`, a session grant, `safe`, YOLO) is counted after it
/// runs, and once a cap is reached the gate asks instead (M51 phase 06b). A call whose arguments
/// failed schema validation prompts for nothing and runs nothing, so the
/// model-visible mistake must still count against the caps — otherwise a
/// model stuck sending bad arguments to `edit_file` is uncapped (M29
/// phase-01).
fn is_budget_exempt(call: &PendingCall) -> bool {
    !matches!(call.kind, CallKind::InvalidArgs { .. }) && APPROVAL_GATED.contains(&call.tool_name())
}

/// Run the AI conversation loop: stream tokens, collect tool calls, execute,
/// and repeat until the AI produces a final answer with no pending tool calls.
///
/// This is the core inner loop of the daemon. It handles:
/// - Event streaming from the LLM (with keep-alive on timeout)
/// - Tool call collection and budget enforcement
/// - Tool execution (foreground, background, ghost spawn)
/// - Response persistence (in-memory and on-disk)
/// - Auto-name suggestion for unnamed sessions
pub struct ConversationLoopCtx<'a> {
    pub session_id: Option<String>,
    pub messages: Vec<Message>,
    pub sys_prompt: String,
    pub session_active_model: Option<String>,
    pub is_ghost_session: bool,
    /// A human is attached to this turn and can answer a gate prompt.
    /// False only for `daemoneye ask --raw` turns.
    pub human: bool,
    pub this_turn_count: usize,
    pub post_trim_len: usize,
    pub needs_compaction: bool,
    pub wants_background_compaction: bool,
    pub config: &'a Config,
    pub state: Arc<crate::daemon::state::DaemonState>,
    pub cost_attribution: CostAttribution,
}

impl ConversationLoopCtx<'_> {
    /// The `SessionCtx` a chat tool call runs with: this turn's session,
    /// the daemon's registries, and whether a human is attached to the turn.
    pub(crate) fn tool_session_ctx(&self) -> SessionCtx<'_> {
        SessionCtx::new(
            self.session_id.as_deref(),
            &self.state.sessions,
            &self.state.shells,
            &self.state.bus,
            &self.state.sandboxes,
            &self.state.mcp,
            &self.state.runs,
            self.human,
        )
        .with_daemon(&self.state)
    }
}

/// Truncate tool results for history storage when they exceed the character cap.
fn truncate_tool_results(
    tool_results: Vec<ToolResult>,
    char_cap: Option<usize>,
) -> Vec<ToolResult> {
    tool_results
        .into_iter()
        .map(|r| match char_cap {
            Some(cap) if r.content.len() > cap => {
                let mut end = cap;
                while !r.content.is_char_boundary(end) {
                    end -= 1;
                }
                ToolResult {
                    tool_call_id: r.tool_call_id,
                    tool_name: r.tool_name,
                    content: format!(
                        "{}\n[truncated — {} chars total; full output archived in pane log]",
                        &r.content[..end],
                        r.content.len()
                    ),
                }
            }
            _ => r,
        })
        .collect()
}

/// Abort the in-flight provider stream when the turn ends early for any
/// reason (error return, client gone, deadline). Without this the spawned
/// chat task keeps consuming (and billing) the provider stream with nobody
/// listening.
struct ChatTaskGuard(Option<tokio::task::JoinHandle<()>>);

impl ChatTaskGuard {
    fn new(handle: tokio::task::JoinHandle<()>) -> Self {
        ChatTaskGuard(Some(handle))
    }

    /// Reap the task and describe how it ended — used when the event channel
    /// closed without a terminal `Done`/`Error` event.
    async fn describe_end(&mut self) -> String {
        match self.0.take() {
            Some(handle) => match handle.await {
                Ok(()) => "backend returned without sending Done or Error \
                           (backend bug)"
                    .to_string(),
                Err(e) if e.is_panic() => {
                    format!("chat task panicked: {}", panic_message(e))
                }
                Err(e) => format!("chat task was cancelled: {e}"),
            },
            None => "chat task already reaped".to_string(),
        }
    }
}

impl Drop for ChatTaskGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

/// Extract the payload string from a panicked task's JoinError.
fn panic_message(e: tokio::task::JoinError) -> String {
    match e.try_into_panic() {
        Ok(payload) => payload
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "non-string panic payload".to_string()),
        Err(e) => e.to_string(),
    }
}

/// The event name for one completed model call's turn record. A constant
/// rather than a literal at each site so the helper and its tests cannot
/// drift apart on the name.
const AI_TURN_EVENT: &str = "ai_turn";

/// The one cost-and-`ai_turn` site a chat turn's `AiEvent::Done` arm runs,
/// on both its paths (final answer and tool-call continuation): emit the
/// cost record, tally the model call, accumulate the cost on the session
/// entry, and log the `ai_turn` event.
///
/// The event's `model` is the entry `emit_cost` is given — the session's
/// active model when one is set, the configured default otherwise — so the
/// cost line and the event line can no longer disagree about which model
/// answered (M31 #85).
#[allow(clippy::too_many_arguments)]
fn record_model_call(
    config: &Config,
    session_active_model: Option<&str>,
    usage: &TokenBreakdown,
    attribution: &CostAttribution,
    session_id: Option<&str>,
    run_log: &mut RunLogGuard,
    sessions: &SessionStore,
    spend: &crate::daemon::spend::SpendLedger,
) {
    let active_entry = config.resolve_model(session_active_model);
    let record = crate::cost::emit_cost(crate::cost::CostCall {
        model_entry: active_entry,
        usage,
        attribution,
        session_id: session_id.unwrap_or("-"),
        run_id: run_log.run_id().as_str(),
        now: chrono::Utc::now(),
        spend,
    });
    run_log.metrics_mut().record_model_call(
        active_entry.provider.name().to_string(),
        active_entry.model.clone(),
        usage,
        record.cost.total_cost_usd,
    );

    // Accumulate cost on the session entry.
    if let Some(id) = session_id {
        with_sessions(sessions, |store| {
            if let Some(l) = store.get_mut(id).map(|e| &mut e.ledger) {
                l.cost_usd += record.cost.total_cost_usd;
                *l.cost_by_agent
                    .entry(record.agent_name.clone())
                    .or_insert(0.0) += record.cost.total_cost_usd;
                if record.pricing_source == PricingSource::Unknown {
                    l.has_untracked_cost = true;
                }
            }
        });
    }

    log_event(
        AI_TURN_EVENT,
        serde_json::json!({
            "session": session_id.unwrap_or("-"),
            "model": active_entry.model,
            "prompt_tokens": usage.input_tokens
                + usage.cache_read_tokens
                + usage.cache_write_tokens,
            "completion_tokens": usage.output_tokens,
            "cache_read_tokens": usage.cache_read_tokens,
            "cache_write_tokens": usage.cache_write_tokens,
        }),
    );
}

#[cfg(test)]
mod tests {

    static TEST_LEDGER: std::sync::LazyLock<crate::daemon::spend::SpendLedger> =
        std::sync::LazyLock::new(crate::daemon::spend::SpendLedger::default);

    fn test_ledger() -> &'static crate::daemon::spend::SpendLedger {
        &TEST_LEDGER
    }

    use super::*;
    use crate::ai::FileCall;

    #[test]
    fn the_chat_tool_call_carries_the_turns_human() {
        let config = Config::default();
        for human in [true, false] {
            let ctx = ConversationLoopCtx {
                session_id: Some("s1".to_string()),
                messages: Vec::new(),
                sys_prompt: String::new(),
                session_active_model: None,
                is_ghost_session: false,
                human,
                this_turn_count: 1,
                post_trim_len: 0,
                needs_compaction: false,
                wants_background_compaction: false,
                config: &config,
                state: crate::daemon::state::DaemonState::new_for_test(Config::default()),
                cost_attribution: CostAttribution {
                    agent_name: "chat".to_string(),
                    is_ghost: false,
                    parent_job_id: None,
                },
            };
            let tool = ctx.tool_session_ctx();
            assert_eq!(tool.human, human, "the tool call carries the turn's human");
            assert_eq!(tool.session_id, Some("s1"));
        }
    }

    #[test]
    fn an_invalid_args_call_is_never_budget_exempt() {
        let invalid = PendingCall {
            id: "tc_1".into(),
            thought_signature: None,
            kind: CallKind::InvalidArgs {
                name: "edit_file",
                arguments: "{}".into(),
                error: "bad args".into(),
            },
        };
        assert!(
            !is_budget_exempt(&invalid),
            "an InvalidArgs call naming a gated tool is never exempt"
        );

        let edit = PendingCall {
            id: "tc_2".into(),
            thought_signature: None,
            kind: CallKind::File(FileCall::EditFile {
                path: "/tmp/f".into(),
                operation: "replace".into(),
                old_string: None,
                new_string: None,
                content: None,
                dest_path: None,
                host: None,
                sudo: None,
            }),
        };
        assert!(is_budget_exempt(&edit), "a gated tool call is exempt");

        let read = PendingCall {
            id: "tc_3".into(),
            thought_signature: None,
            kind: CallKind::File(FileCall::ReadFile {
                path: "/tmp/f".into(),
                offset: None,
                limit: None,
                pattern: None,
                host: None,
            }),
        };
        assert!(!is_budget_exempt(&read), "a non-gated call is not exempt");
    }

    #[tokio::test(start_paused = true)]
    async fn cancel_stage_distinguishes_the_two_doors() {
        use crate::daemon::run::cancel::test_support::{HomeGuard, fresh_run_id};
        use crate::daemon::run::{
            CancelReason, cancel_session, global, register_active, register_run, request_stop,
            watch_stop_sentinel,
        };
        let _home = HomeGuard::new();
        let runs = global();

        let chat_run = fresh_run_id();
        let (_chat_cancel, chat_signal) = register_run(&chat_run);
        let _chat_active = register_active("stream-cancel-stage-chat", &chat_run);
        assert!(cancel_session(
            "stream-cancel-stage-chat",
            CancelReason::UserStop
        ));
        let chat_stage = cancel_stage(runs, &chat_run);

        let sentinel_run = fresh_run_id();
        let (_sentinel_cancel, sentinel_signal) = register_run(&sentinel_run);
        let watcher = tokio::spawn(watch_stop_sentinel(
            runs.clone(),
            sentinel_run.clone(),
            std::time::Duration::from_millis(10),
        ));
        request_stop(sentinel_run.as_str()).expect("sentinel written before the watcher polls");
        tokio::task::yield_now().await;
        for _ in 0..3 {
            tokio::time::advance(std::time::Duration::from_millis(10)).await;
            tokio::task::yield_now().await;
        }
        assert!(
            watcher.is_finished(),
            "the watcher must fire on the sentinel"
        );
        let sentinel_stage = cancel_stage(runs, &sentinel_run);

        assert_eq!(chat_signal.reason(), Some(CancelReason::UserStop));
        assert_eq!(
            sentinel_signal.reason(),
            Some(CancelReason::UserStop),
            "both doors fire the same reason — the stage is what must differ"
        );
        assert_ne!(
            chat_stage, sentinel_stage,
            "the chat door and the sentinel door must record different stages"
        );
        assert_eq!(
            cancel_stage(runs, &chat_run),
            "unmarked_cancel",
            "a consumed mark must not be read twice"
        );
    }

    #[test]
    fn approval_gated_contains_expected_tools() {
        assert!(APPROVAL_GATED.contains(&"run_terminal_command"));
        assert!(APPROVAL_GATED.contains(&"edit_file"));
        assert!(APPROVAL_GATED.contains(&"write_script"));
        assert!(!APPROVAL_GATED.contains(&"read_file"));
        assert!(!APPROVAL_GATED.contains(&"get_shell_context"));

        // The 2026-08-08 reconciliation, pinned in both directions. These four
        // are the tools whose budget treatment changed when the exemption
        // stopped being a hand-maintained copy and became the prompting set.
        // `spawn_ghost_shell` prompts from chat (M40 phase 06b), and
        // `cancel_schedule` / `delete_schedule` prompt from chat too (M40
        // phase 07), so all three are exempt; `create_agent` and
        // `delete_agent` do prompt, so a cap no longer can.
        assert!(
            APPROVAL_GATED.contains(&"spawn_ghost_shell"),
            "spawn_ghost_shell prompts from chat — it must be exempt from the caps"
        );
        assert!(
            APPROVAL_GATED.contains(&"delete_schedule"),
            "delete_schedule prompts from chat — it must be exempt from the caps"
        );
        assert!(
            APPROVAL_GATED.contains(&"cancel_schedule"),
            "cancel_schedule prompts from chat — it must be exempt from the caps"
        );
        assert!(
            APPROVAL_GATED.contains(&"create_agent"),
            "create_agent prompts the user, so the caps must not also apply"
        );
        assert!(
            APPROVAL_GATED.contains(&"delete_agent"),
            "delete_agent prompts the user, so the caps must not also apply"
        );
    }

    #[test]
    fn omitting_wait_runs_in_the_foreground() {
        assert!(
            !routes_to_background(None, false),
            "an omitted `wait` waits — the PTY foreground path is the default"
        );
    }

    #[test]
    fn wait_false_runs_in_the_background() {
        assert!(
            routes_to_background(Some(false), false),
            "`wait: false` is the old `background: true`"
        );
    }

    #[test]
    fn wait_true_runs_in_the_foreground() {
        assert!(
            !routes_to_background(Some(true), false),
            "an explicit `wait: true` waits — a `wait.is_some()` routing would invert this"
        );
    }

    #[test]
    fn an_interactive_call_is_never_backgrounded() {
        assert!(
            !routes_to_background(Some(false), true),
            "interactive: true takes the waited foreground launch path even with \
             wait: false"
        );
        assert!(
            routes_to_background(Some(false), false),
            "without interactive, wait: false still backgrounds"
        );
    }

    #[test]
    fn truncate_tool_results_noop_when_under_cap() {
        let results = vec![ToolResult {
            tool_call_id: "1".to_string(),
            tool_name: "test".to_string(),
            content: "short".to_string(),
        }];
        let truncated = truncate_tool_results(results, Some(100));
        assert_eq!(truncated.len(), 1);
        assert_eq!(truncated[0].content, "short");
    }

    #[test]
    fn truncate_tool_results_truncates_over_cap() {
        let results = vec![ToolResult {
            tool_call_id: "1".to_string(),
            tool_name: "test".to_string(),
            content: "a".repeat(200),
        }];
        let truncated = truncate_tool_results(results, Some(50));
        assert_eq!(truncated.len(), 1);
        assert!(truncated[0].content.contains("[truncated"));
        assert!(truncated[0].content.contains("200 chars total"));
    }

    #[test]
    fn truncate_tool_results_noop_when_no_cap() {
        let results = vec![ToolResult {
            tool_call_id: "1".to_string(),
            tool_name: "test".to_string(),
            content: "a".repeat(200),
        }];
        let truncated = truncate_tool_results(results, None);
        assert_eq!(truncated.len(), 1);
        assert_eq!(truncated[0].content.len(), 200);
    }

    #[tokio::test]
    async fn panicking_chat_task_is_classified() {
        let handle = tokio::spawn(async { panic!("boom") });
        let mut guard = ChatTaskGuard::new(handle);
        let description = guard.describe_end().await;
        assert!(
            description.contains("panicked"),
            "expected panic classification, got: {description}"
        );
        assert!(
            description.contains("boom"),
            "expected panic payload, got: {description}"
        );
    }

    #[tokio::test]
    async fn clean_return_without_done_is_named_backend_bug() {
        let handle = tokio::spawn(async {});
        let mut guard = ChatTaskGuard::new(handle);
        let description = guard.describe_end().await;
        assert!(
            description.contains("without sending Done"),
            "expected backend-bug classification, got: {description}"
        );
    }

    #[tokio::test]
    async fn guard_drop_aborts_task() {
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let handle = tokio::spawn(async move {
            let _tx = tx;
            std::future::pending::<()>().await;
        });
        let guard = ChatTaskGuard::new(handle);
        drop(guard);
        tokio::task::yield_now().await;
        assert!(rx.await.is_err(), "oneshot should be dropped by the abort");
    }

    /// A config with a `default` model and a second named model whose model
    /// string differs, so the two `resolve_model` outcomes are tellable apart.
    fn two_model_config() -> Config {
        let mut config = Config::default();
        config.models.insert(
            "sonnet".to_string(),
            crate::config::ModelEntry {
                model: "claude-sonnet-4-6-active".to_string(),
                ..crate::config::ModelEntry::default()
            },
        );
        config
    }

    /// The `ai_turn` records written since the run started, read back from
    /// today's events segment.
    fn ai_turn_records() -> Vec<serde_json::Value> {
        let seg = crate::config::current_event_segment_path();
        let content = std::fs::read_to_string(&seg).unwrap_or_default();
        content
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|v| v.get("event").and_then(|e| e.as_str()) == Some(AI_TURN_EVENT))
            .collect()
    }

    fn usage() -> TokenBreakdown {
        TokenBreakdown {
            input_tokens: 100,
            output_tokens: 50,
            cache_read_tokens: 10,
            cache_write_tokens: 5,
        }
    }

    fn attribution() -> CostAttribution {
        CostAttribution {
            agent_name: "chat".to_string(),
            is_ghost: false,
            parent_job_id: None,
        }
    }

    #[test]
    fn record_model_call_logs_the_active_model() {
        let _home = crate::daemon::run::cancel::test_support::HomeGuard::new();
        let config = two_model_config();
        let run_id = crate::daemon::run::cancel::test_support::fresh_run_id();
        let mut run_log = RunLogGuard::start(
            run_id,
            crate::daemon::run::RunKind::Chat {
                session: "sess-1".into(),
            },
        );
        let sessions = SessionStore::new();

        record_model_call(
            &config,
            Some("sonnet"),
            &usage(),
            &attribution(),
            Some("sess-1"),
            &mut run_log,
            &sessions,
            test_ledger(),
        );

        let records = ai_turn_records();
        assert_eq!(records.len(), 1, "one call, one ai_turn record");
        assert_eq!(
            records[0]["model"], "claude-sonnet-4-6-active",
            "the event names the model the cost line names: the session's active model"
        );
        assert_eq!(records[0]["session"], "sess-1");
    }

    #[test]
    fn record_model_call_logs_the_default_without_an_active_model() {
        let _home = crate::daemon::run::cancel::test_support::HomeGuard::new();
        let config = two_model_config();
        let run_id = crate::daemon::run::cancel::test_support::fresh_run_id();
        let mut run_log = RunLogGuard::start(
            run_id,
            crate::daemon::run::RunKind::Chat {
                session: "sess-2".into(),
            },
        );
        let sessions = SessionStore::new();

        record_model_call(
            &config,
            None,
            &usage(),
            &attribution(),
            None,
            &mut run_log,
            &sessions,
            test_ledger(),
        );

        let records = ai_turn_records();
        assert_eq!(records.len(), 1, "one call, one ai_turn record");
        assert_eq!(
            records[0]["model"],
            crate::config::ModelEntry::default().model,
            "no active model resolves the configured default"
        );
        assert_eq!(records[0]["session"], "-");
    }
}
