//! The tool-call budget as the chat turn loop applies it to gated calls
//! (M51 phase 06b): an approval without a person counts, and past a cap the
//! gate withholds it. Each test takes the HOME guard once; it is not
//! reentrant.

use super::*;
use crate::ai::ArtifactCall;
use crate::config::approvals::{ApprovalMode, ApprovalsConfig, GateSetting};
use crate::daemon::executor::approvals_guard;
use crate::daemon::run::cancel::test_support::{HomeGuard, fresh_run_id};
use crate::daemon::session::SessionEntry;

fn scripts_allowed() -> ApprovalsConfig {
    ApprovalsConfig {
        scripts: GateSetting::new(ApprovalMode::Allow),
        ..ApprovalsConfig::default()
    }
}

fn ctx_for(config: &Config, human: bool, ledger: usize) -> ConversationLoopCtx<'_> {
    let state = crate::daemon::state::DaemonState::new_for_test(Config::default());
    with_sessions(&state.sessions, |store| {
        let mut entry = SessionEntry::new_interactive();
        entry.ledger.tool_calls_this_session = ledger;
        store.insert("s1".to_string(), entry);
    });
    ConversationLoopCtx {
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
        config,
        state,
        cost_attribution: CostAttribution {
            agent_name: "chat".to_string(),
            is_ghost: false,
            parent_job_id: None,
        },
    }
}

fn write_script_call() -> PendingCall {
    PendingCall {
        id: "tc_ws".into(),
        thought_signature: None,
        kind: CallKind::Artifact(ArtifactCall::WriteScript {
            script_name: "budget.sh".into(),
            content: "#!/bin/sh\necho hi\n".into(),
        }),
    }
}

fn read_file_call() -> PendingCall {
    PendingCall {
        id: "tc_rf".into(),
        thought_signature: None,
        kind: CallKind::File(crate::ai::FileCall::ReadFile {
            path: "/etc/hostname".into(),
            offset: None,
            limit: None,
            pattern: None,
            host: None,
        }),
    }
}

fn ledger(ctx: &ConversationLoopCtx<'_>) -> usize {
    with_sessions(&ctx.state.sessions, |store| {
        store
            .get("s1")
            .map(|e| e.ledger.tool_calls_this_session)
            .unwrap_or_default()
    })
}

fn session_capped(limit: usize) -> Config {
    let mut config = Config::default();
    config.limits.max_tool_calls_per_session = limit;
    config
}

/// Run one batch of `calls` with a client that sends nothing back.
async fn run_batch(ctx: &mut ConversationLoopCtx<'_>, calls: &[PendingCall]) -> TurnLoopState {
    let mut tx: Vec<u8> = Vec::new();
    let mut rx = tokio::io::BufReader::new(std::io::Cursor::new(Vec::<u8>::new()));
    let mut state = TurnLoopState::default();
    let mut run_log = RunLogGuard::start(
        fresh_run_id(),
        crate::daemon::run::RunKind::Chat {
            session: "s1".into(),
        },
    );
    let (_handle, cancel) = crate::daemon::run::RunCancelSignal::new();
    let _ = execute_chat_tool_batch(
        ctx,
        calls,
        &mut tx,
        &mut rx,
        &mut state,
        &mut run_log,
        &cancel,
    )
    .await;
    state
}

fn last_result(ctx: &ConversationLoopCtx<'_>) -> String {
    ctx.messages
        .last()
        .and_then(|m| m.tool_results.as_ref())
        .and_then(|r| r.last())
        .map(|r| r.content.clone())
        .unwrap_or_default()
}

#[test]
fn the_caps_are_reached_at_their_limits() {
    assert!(
        caps_reached(5, Some(5), 0, None),
        "the session cap at its limit"
    );
    assert!(
        caps_reached(0, None, 3, Some(3)),
        "the turn cap at its limit"
    );
    assert!(
        !caps_reached(4, Some(5), 2, Some(3)),
        "both counts under their limits"
    );
    assert!(
        !caps_reached(9, None, 9, None),
        "no limit set, never reached"
    );
}

#[test]
fn a_gated_call_past_a_cap_is_marked_spent() {
    let _home = HomeGuard::new();
    let config = session_capped(1);
    for (count, want) in [(1, true), (0, false)] {
        let ctx = ctx_for(&config, true, count);
        let mut state = TurnLoopState::default();
        match check_tool_call_budgets(&write_script_call(), &ctx, &mut state) {
            ToolBudgetDecision::Allowed { spent, .. } => assert_eq!(
                spent, want,
                "a gated call with the ledger at {count} of 1: spent = {want}"
            ),
            ToolBudgetDecision::Blocked(_) => panic!("a gated call is never blocked by a cap"),
        }
        assert_eq!(
            state.total_turn_call_count, 0,
            "a gated call is not counted before it runs"
        );
    }
    let ctx = ctx_for(&config, true, 0);
    let mut state = TurnLoopState::default();
    match check_tool_call_budgets(&read_file_call(), &ctx, &mut state) {
        ToolBudgetDecision::Allowed { spent, .. } => {
            assert!(!spent, "a non-gated call is never marked spent")
        }
        ToolBudgetDecision::Blocked(_) => panic!("the non-gated call is under the cap"),
    }
}

#[tokio::test]
async fn the_batch_counts_an_auto_approved_gated_call() {
    let home = HomeGuard::new();
    let _approvals = approvals_guard(scripts_allowed());
    let config = Config::default();
    let mut ctx = ctx_for(&config, true, 0);
    let state = run_batch(&mut ctx, &[write_script_call()]).await;
    let script = home.tmp.path().join(".daemoneye/scripts/budget.sh");
    assert!(
        script.exists(),
        "the allowed call wrote the script: {}",
        last_result(&ctx)
    );
    assert_eq!(
        state.total_turn_call_count, 1,
        "an auto-approved gated call counts against the turn"
    );
    assert_eq!(
        ledger(&ctx),
        1,
        "an auto-approved gated call counts against the session"
    );
}

#[tokio::test]
async fn the_batch_refuses_a_gated_call_once_the_budget_is_spent() {
    let home = HomeGuard::new();
    let _approvals = approvals_guard(scripts_allowed());
    let config = session_capped(1);
    let mut ctx = ctx_for(&config, false, 1);
    let _ = run_batch(&mut ctx, &[write_script_call()]).await;
    let result = last_result(&ctx);
    assert!(
        result.contains("budget"),
        "the refusal names the spent budget: {result}"
    );
    assert!(
        !home
            .tmp
            .path()
            .join(".daemoneye/scripts/budget.sh")
            .exists(),
        "no script is written past the cap"
    );
    assert_eq!(ledger(&ctx), 1, "a refused call is not counted");
}
