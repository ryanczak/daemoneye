//! `end_text_line` as `handle_chat_done_event` applies it (M52 phase 01):
//! the model's text line closes on the client before the tool batch runs,
//! and a line that already ends never gets a second break. Each test takes
//! the HOME guard once; it is not reentrant.

use super::*;
use crate::config::approvals::{ApprovalMode, ApprovalsConfig, GateSetting};
use crate::daemon::executor::approvals_guard;
use crate::daemon::run::cancel::test_support::{HomeGuard, fresh_run_id};
use crate::daemon::session::SessionEntry;
use crate::ipc::Response;

fn scripts_allowed() -> ApprovalsConfig {
    ApprovalsConfig {
        scripts: GateSetting::new(ApprovalMode::Allow),
        ..ApprovalsConfig::default()
    }
}

fn ctx_for(config: &Config) -> ConversationLoopCtx<'_> {
    let state = crate::daemon::state::DaemonState::new_for_test(Config::default());
    with_sessions(&state.sessions, |store| {
        store.insert("s1".to_string(), SessionEntry::new_interactive());
    });
    ConversationLoopCtx {
        session_id: Some("s1".to_string()),
        messages: Vec::new(),
        sys_prompt: String::new(),
        session_active_model: None,
        is_ghost_session: false,
        human: true,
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

fn usage() -> TokenBreakdown {
    TokenBreakdown {
        input_tokens: 100,
        output_tokens: 50,
        cache_read_tokens: 10,
        cache_write_tokens: 5,
    }
}

/// Run one `Done` event with one `read_file` call and return the frames the
/// client received, in order, parsed as one JSON `Response` per line.
async fn run_done(ctx: &mut ConversationLoopCtx<'_>, full_response: &str) -> Vec<Response> {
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
    let _ = handle_chat_done_event(
        ctx,
        &mut tx,
        &mut rx,
        usage(),
        full_response,
        &[read_file_call()],
        &mut state,
        &mut run_log,
        &cancel,
    )
    .await;
    String::from_utf8_lossy(&tx)
        .lines()
        .filter_map(|l| serde_json::from_str::<Response>(l).ok())
        .collect()
}

#[tokio::test]
async fn text_before_a_tool_call_ends_with_a_line_break() {
    let _home = HomeGuard::new();
    let _approvals = approvals_guard(scripts_allowed());
    let config = Config::default();
    let mut ctx = ctx_for(&config);
    let frames = run_done(&mut ctx, "Let me check.").await;

    let token_count = frames
        .iter()
        .filter(|f| matches!(f, Response::Token(t) if t == "\n"))
        .count();
    assert_eq!(token_count, 1, "exactly one break token: {frames:?}");

    let break_at = frames
        .iter()
        .position(|f| matches!(f, Response::Token(t) if t == "\n"))
        .expect("a break frame");
    let started_at = frames
        .iter()
        .position(|f| matches!(f, Response::ToolStarted { .. }))
        .expect("read_file sends ToolStarted");
    assert!(
        break_at < started_at,
        "the break lands before the tool starts: {frames:?}"
    );

    let assistant = ctx
        .messages
        .iter()
        .find(|m| m.role == "assistant")
        .expect("an assistant message");
    assert_eq!(
        assistant.content, "Let me check.",
        "the history keeps the model's own text"
    );
}

#[tokio::test]
async fn text_that_ends_its_line_gets_no_second_break() {
    let _home = HomeGuard::new();
    let _approvals = approvals_guard(scripts_allowed());
    let config = Config::default();

    for text in ["Let me check.\n", ""] {
        let mut ctx = ctx_for(&config);
        let frames = run_done(&mut ctx, text).await;
        assert!(
            !frames.iter().any(|f| matches!(f, Response::Token(_))),
            "text {text:?} already ends its line: {frames:?}"
        );
    }
}
