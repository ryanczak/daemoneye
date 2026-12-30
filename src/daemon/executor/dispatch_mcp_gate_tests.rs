//! Tests for MCP calls through the one gate (M51 05c2): one frame per
//! `server/tool`, the `auto_approve` entry as a per-tool allow that `deny`
//! still beats, an unattended turn refused, and a redirect becomes a
//! `UserMessage`.

use super::{SessionCtx, ToolCallOutcome, mcp_gate};
use crate::ai::{CallKind, PendingCall};
use crate::config::approvals::{ApprovalMode, ApprovalsConfig, GateSetting};
use crate::daemon::executor::client::StreamClient;
use crate::daemon::executor::command_gate::approvals_guard;
use crate::daemon::session::{SessionEntry, SessionStore, with_sessions};
use crate::ipc::{ApprovalAnswer, ApprovalPromptFrame, Request, Response};
use std::io::Cursor;

fn cfg(mode: ApprovalMode) -> ApprovalsConfig {
    ApprovalsConfig {
        mcp: GateSetting::new(mode),
        ..ApprovalsConfig::default()
    }
}

fn store_with_session() -> SessionStore {
    let store = SessionStore::default();
    with_sessions(&store, |s| {
        s.insert("sess".to_string(), SessionEntry::new_interactive());
    });
    store
}

fn mcp_call(arguments: serde_json::Value) -> PendingCall {
    PendingCall {
        id: "mc-1".to_string(),
        thought_signature: None,
        kind: CallKind::Mcp {
            name: "mcp__srv__echo".to_string(),
            arguments,
        },
    }
}

fn echo_info() -> crate::mcp::McpToolInfo {
    crate::mcp::McpToolInfo {
        name: "echo".to_string(),
        description: "Echo back".to_string(),
        input_schema: serde_json::json!({"type": "object"}),
        read_only_hint: Some(true),
        destructive_hint: None,
    }
}

/// The session context's owned pieces, held by the caller so the borrows
/// outlive the context.
struct Held {
    sandboxes: crate::daemon::executor::ghost_sandbox::SandboxState,
    runs: crate::daemon::run::RunRegistry,
    mcp: std::sync::Arc<crate::mcp::McpSupervisor>,
}

fn ctx<'a>(sessions: &'a SessionStore, human: bool, held: &'a Held) -> SessionCtx<'a> {
    SessionCtx {
        session_id: Some("sess"),
        sessions,
        shells: crate::shell::registry(),
        bus: crate::bus::global(),
        sandboxes: &held.sandboxes,
        mcp: &held.mcp,
        cancel: None,
        daemon: None,
        runs: &held.runs,
        human,
    }
}

fn one_reply(id: &str, answer: ApprovalAnswer) -> tokio::io::BufReader<Cursor<Vec<u8>>> {
    let line = serde_json::to_string(&Request::ApprovalResponse {
        id: id.to_string(),
        answer,
    })
    .expect("ApprovalResponse serialises");
    tokio::io::BufReader::new(Cursor::new(format!("{line}\n").into_bytes()))
}

fn redirect_reply(text: &str) -> tokio::io::BufReader<Cursor<Vec<u8>>> {
    let line = serde_json::to_string(&Request::ApprovalResponse {
        id: "mc-1".to_string(),
        answer: ApprovalAnswer::Redirect {
            text: text.to_string(),
        },
    })
    .expect("ApprovalResponse serialises");
    tokio::io::BufReader::new(Cursor::new(format!("{line}\n").into_bytes()))
}

fn frames_of(tx: &Cursor<Vec<u8>>) -> Vec<ApprovalPromptFrame> {
    String::from_utf8_lossy(tx.get_ref())
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| match serde_json::from_str::<Response>(l) {
            Ok(Response::ApprovalPrompt(frame)) => Some(frame),
            _ => None,
        })
        .collect()
}

/// Drive the real `mcp_gate` with a scripted reply stream.
async fn run_gate(
    sessions: &SessionStore,
    human: bool,
    tool: &str,
    preapproved: bool,
    rx: tokio::io::BufReader<Cursor<Vec<u8>>>,
) -> (Cursor<Vec<u8>>, anyhow::Result<Result<(), ToolCallOutcome>>) {
    let mut tx = Cursor::new(Vec::new());
    let held = Held {
        sandboxes: crate::daemon::executor::ghost_sandbox::SandboxState::default(),
        runs: crate::daemon::run::RunRegistry::default(),
        mcp: crate::mcp::McpSupervisor::new(),
    };
    let call = mcp_call(serde_json::json!({
        "query": "postgres://u:secretpw@h/db",
        "count": 3
    }));
    let out = {
        let mut rx = rx;
        let mut client = StreamClient::new(&mut tx, &mut rx);
        let c = ctx(sessions, human, &held);
        mcp_gate(
            &call,
            "srv",
            tool,
            &serde_json::json!({
                "query": "postgres://u:secretpw@h/db",
                "count": 3
            }),
            Some(&echo_info()),
            preapproved,
            &c,
            &mut client,
        )
        .await
    };
    (tx, out)
}

#[tokio::test]
async fn an_mcp_call_asks_the_mcp_gate_per_server_tool() {
    let _home = crate::test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let sessions = store_with_session();

    let (tx, out) = run_gate(
        &sessions,
        true,
        "echo",
        false,
        one_reply("mc-1", ApprovalAnswer::Session),
    )
    .await;
    let frames = frames_of(&tx);
    let [frame] = frames.as_slice() else {
        panic!("expected one frame, got {frames:?}");
    };
    assert_eq!(frame.gate, "mcp");
    assert_eq!(frame.session_offer.as_deref(), Some("srv/echo"));
    assert_eq!(frame.where_label.as_deref(), Some("srv"));
    assert_eq!(frame.tool, "mcp__srv__echo");
    assert!(
        frame.lines.iter().any(|l| l.starts_with("arguments:")),
        "the panel shows the arguments: {:?}",
        frame.lines
    );
    assert!(
        frame.lines.iter().any(|l| l == "read-only hint: yes"),
        "the server's read-only hint shows: {:?}",
        frame.lines
    );
    assert!(
        !frame
            .lines
            .iter()
            .any(|l| l.starts_with("destructive hint:")),
        "an undeclared hint is left out: {:?}",
        frame.lines
    );
    assert!(
        !frame.lines.iter().any(|l| l.contains("secretpw")),
        "the arguments are masked: {:?}",
        frame.lines
    );
    assert_eq!(
        out.expect("mcp_gate returns Ok")
            .expect("a Session answer runs the call"),
        ()
    );

    let (tx, out) = run_gate(
        &sessions,
        true,
        "echo",
        false,
        one_reply("mc-1", ApprovalAnswer::Once),
    )
    .await;
    assert!(
        frames_of(&tx).is_empty(),
        "the session grant covers the same server/tool"
    );
    assert_eq!(out.expect("Ok").expect("runs"), ());

    let (tx, out) = run_gate(
        &sessions,
        true,
        "other",
        false,
        one_reply("mc-1", ApprovalAnswer::Once),
    )
    .await;
    let frames = frames_of(&tx);
    assert_eq!(frames.len(), 1, "another tool on the server asks again");
    assert_eq!(frames[0].session_offer.as_deref(), Some("srv/other"));
    assert_eq!(out.expect("Ok").expect("runs"), ());
}

#[tokio::test]
async fn auto_approve_is_a_per_tool_allow() {
    let _home = crate::test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let sessions = store_with_session();

    let (tx, out) = run_gate(
        &sessions,
        true,
        "echo",
        true,
        tokio::io::BufReader::new(Cursor::new(Vec::new())),
    )
    .await;
    assert!(
        frames_of(&tx).is_empty(),
        "a preapproved call sends no frame: {:?}",
        frames_of(&tx)
    );
    assert_eq!(out.expect("Ok").expect("runs"), ());

    let _guard = approvals_guard(cfg(ApprovalMode::Deny));
    let (tx, out) = run_gate(
        &sessions,
        true,
        "echo",
        true,
        tokio::io::BufReader::new(Cursor::new(Vec::new())),
    )
    .await;
    assert!(
        frames_of(&tx).is_empty(),
        "deny sends no frame: {:?}",
        frames_of(&tx)
    );
    let outcome = out.expect("mcp_gate returns Ok").expect_err("deny refuses");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result outcome, got {outcome:?}");
    };
    assert!(text.contains("mcp"), "{text:?}");
}

#[tokio::test]
async fn an_unattended_mcp_call_refuses() {
    let _home = crate::test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let sessions = store_with_session();

    let (tx, out) = run_gate(
        &sessions,
        false,
        "echo",
        false,
        tokio::io::BufReader::new(Cursor::new(Vec::new())),
    )
    .await;
    assert!(
        frames_of(&tx).is_empty(),
        "no frame is sent: {:?}",
        frames_of(&tx)
    );
    let outcome = out.expect("mcp_gate returns Ok").expect_err("refused");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result outcome, got {outcome:?}");
    };
    assert!(text.contains("/approvals"), "{text:?}");
}

#[tokio::test]
async fn an_mcp_redirect_becomes_a_user_message() {
    let _home = crate::test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let sessions = store_with_session();

    let (tx, out) = run_gate(
        &sessions,
        true,
        "echo",
        false,
        redirect_reply("name it nightly instead"),
    )
    .await;
    assert_eq!(frames_of(&tx).len(), 1);
    let outcome = out.expect("mcp_gate returns Ok").expect_err("redirect");
    match outcome {
        ToolCallOutcome::UserMessage(text) => assert_eq!(text, "name it nightly instead"),
        other => panic!("expected a UserMessage, got {other:?}"),
    }
}
