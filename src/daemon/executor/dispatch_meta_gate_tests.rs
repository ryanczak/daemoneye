//! Tests for `spawn_ghost_shell` through the one gate (M51 05c2): a chat
//! spawn asks the `ghost_spawn` gate once per runbook, `allow` runs and
//! `deny` refuses without a frame, and an unattended turn is refused.

use super::dispatch;
use crate::ai::{CallKind, PendingCall};
use crate::config::approvals::{ApprovalMode, ApprovalsConfig, GateSetting};
use crate::daemon::executor::ToolCallOutcome;
use crate::daemon::executor::client::StreamClient;
use crate::daemon::executor::command_gate::approvals_guard;
use crate::daemon::session::{SessionEntry, SessionStore, with_sessions};
use crate::ipc::{ApprovalAnswer, ApprovalPromptFrame, Request, Response};
use std::io::Cursor;

fn cfg(mode: ApprovalMode) -> ApprovalsConfig {
    ApprovalsConfig {
        ghost_spawn: GateSetting::new(mode),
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

fn spawn_call(runbook: &str) -> PendingCall {
    PendingCall {
        id: "gs-1".to_string(),
        thought_signature: None,
        kind: CallKind::SpawnGhost {
            runbook: runbook.to_string(),
            message: "do the thing".to_string(),
            agent: None,
            host: None,
        },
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

fn empty_rx() -> tokio::io::BufReader<tokio::io::Empty> {
    tokio::io::BufReader::new(tokio::io::empty())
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

fn outcome_text(outcome: &ToolCallOutcome) -> &str {
    match outcome {
        ToolCallOutcome::Result(text) => text,
        other => panic!("expected a Result outcome, got {other:?}"),
    }
}

/// A scripted reply, or an empty stream when no reply should arrive.
enum Rx {
    Reply(tokio::io::BufReader<Cursor<Vec<u8>>>),
    Silence(tokio::io::BufReader<tokio::io::Empty>),
}

/// Drive one spawn through the real `dispatch_meta::dispatch` with a
/// scripted reply.
async fn run_spawn(
    sessions: &SessionStore,
    runbook: &str,
    human: bool,
    answer: Option<ApprovalAnswer>,
) -> (Cursor<Vec<u8>>, anyhow::Result<ToolCallOutcome>) {
    let (mut tx, rx) = match answer {
        Some(answer) => {
            let rx = one_reply("gs-1", answer);
            (Cursor::new(Vec::new()), Rx::Reply(rx))
        }
        None => (Cursor::new(Vec::new()), Rx::Silence(empty_rx())),
    };
    let outcome = match rx {
        Rx::Reply(mut rx) => {
            let mut client = StreamClient::new(&mut tx, &mut rx);
            dispatch(
                &spawn_call(runbook),
                &mut client,
                Some("sess"),
                sessions,
                crate::bus::global(),
                &None,
                &None,
                0,
                &None,
                &crate::mcp::McpCatalog::default(),
                human,
            )
            .await
        }
        Rx::Silence(mut rx) => {
            let mut client = StreamClient::new(&mut tx, &mut rx);
            dispatch(
                &spawn_call(runbook),
                &mut client,
                Some("sess"),
                sessions,
                crate::bus::global(),
                &None,
                &None,
                0,
                &None,
                &crate::mcp::McpCatalog::default(),
                human,
            )
            .await
        }
    };
    (tx, outcome)
}

#[tokio::test]
async fn a_ghost_spawn_asks_the_ghost_spawn_gate_per_runbook() {
    let _home = crate::test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let sessions = store_with_session();

    let (tx, outcome) = run_spawn(&sessions, "rb-alpha", true, Some(ApprovalAnswer::Session)).await;
    let frames = frames_of(&tx);
    let [frame] = frames.as_slice() else {
        panic!("expected one frame, got {frames:?}");
    };
    assert_eq!(frame.gate, "ghost_spawn");
    assert_eq!(frame.session_offer.as_deref(), Some("rb-alpha"));
    assert!(
        frame.lines.iter().any(|l| l.starts_with("message: ")),
        "the panel shows the message: {:?}",
        frame.lines
    );
    let text = outcome_text(outcome.as_ref().expect("dispatch returns Ok"));
    assert!(
        text.contains("Failed to load runbook"),
        "a Session answer proceeds to spawn_ghost: {text}"
    );

    let (tx, _) = run_spawn(&sessions, "rb-alpha", true, None).await;
    assert!(
        frames_of(&tx).is_empty(),
        "the session grant covers the same runbook"
    );

    let (tx, _) = run_spawn(&sessions, "rb-beta", true, None).await;
    let frames = frames_of(&tx);
    assert_eq!(frames.len(), 1, "another runbook asks again: {frames:?}");
}

#[tokio::test]
async fn ghost_spawn_follows_allow_and_deny() {
    let _home = crate::test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Allow));
    let sessions = store_with_session();

    let (tx, outcome) = run_spawn(&sessions, "rb-allow", true, None).await;
    assert!(
        frames_of(&tx).is_empty(),
        "allow sends no frame: {:?}",
        frames_of(&tx)
    );
    assert!(
        outcome_text(outcome.as_ref().expect("dispatch returns Ok"))
            .contains("Failed to load runbook"),
        "allow reaches spawn_ghost"
    );

    let _guard = approvals_guard(cfg(ApprovalMode::Deny));
    let (tx, outcome) = run_spawn(&sessions, "rb-deny", true, None).await;
    assert!(
        frames_of(&tx).is_empty(),
        "deny sends no frame: {:?}",
        frames_of(&tx)
    );
    let text = outcome_text(outcome.as_ref().expect("dispatch returns Ok"));
    assert!(
        text.contains("ghost_spawn"),
        "the refusal names the gate: {text}"
    );
    assert!(
        !text.contains("Failed to load runbook"),
        "deny never reaches spawn_ghost: {text}"
    );
}

#[tokio::test]
async fn an_unattended_ghost_spawn_refuses() {
    let _home = crate::test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let sessions = store_with_session();

    let (tx, outcome) = run_spawn(&sessions, "rb-unattended", false, None).await;
    assert!(
        frames_of(&tx).is_empty(),
        "no frame is sent: {:?}",
        frames_of(&tx)
    );
    let text = outcome_text(outcome.as_ref().expect("dispatch returns Ok"));
    assert!(
        text.contains("/approvals"),
        "the refusal names the allow hint: {text}"
    );
    assert!(
        !text.contains("Failed to load runbook"),
        "an unattended spawn never reaches spawn_ghost: {text}"
    );
}

#[tokio::test]
async fn the_spawn_route_carries_the_turns_human() {
    use crate::daemon::executor::{SessionCtx, execute_tool_call};
    let _home = crate::test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let sessions = store_with_session();

    let (mut tx, mut rx) = (Cursor::new(Vec::new()), empty_rx());
    let outcome = {
        let mut client = StreamClient::new(&mut tx, &mut rx);
        execute_tool_call(
            &spawn_call("rb-route"),
            &mut client,
            SessionCtx {
                session_id: Some("sess"),
                sessions: &sessions,
                shells: crate::shell::registry(),
                bus: crate::bus::global(),
                sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState::default(),
                mcp: &crate::mcp::McpSupervisor::new(),
                cancel: None,
                daemon: None,
                runs: &crate::daemon::run::RunRegistry::default(),
                human: false,
            },
            &std::sync::Arc::new(crate::scheduler::ScheduleStore::new_empty()),
        )
        .await
        .expect("the route must not error")
    };
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("an unattended spawn is refused, got {outcome:?}");
    };
    assert!(text.contains("/approvals"), "{text:?}");
    assert!(
        frames_of(&tx).is_empty(),
        "no approval prompt is sent: {:?}",
        frames_of(&tx)
    );
}
