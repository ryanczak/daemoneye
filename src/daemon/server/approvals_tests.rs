//! Tests for the `/approvals` handler (M51 07a).

use super::*;
use crate::config::approvals::{ApprovalMode, GateSetting};
use crate::daemon::approval::command::run_approvals_command;
use crate::daemon::approval::gate::{Gate, Override, SessionGrants};
use crate::daemon::approval::view::approval_state;
use crate::daemon::session::{SessionEntry, with_sessions};
use crate::daemon::state::DaemonState;
use crate::ipc::{ApprovalState, Response};

fn state_with_session() -> std::sync::Arc<DaemonState> {
    let cfg = crate::config::Config {
        approvals: crate::config::ApprovalsConfig {
            scripts: GateSetting::new(ApprovalMode::Deny),
            ..crate::config::ApprovalsConfig::default()
        },
        ..crate::config::Config::default()
    };
    let state = DaemonState::new_for_test(cfg);
    with_sessions(&state.sessions, |store| {
        store.insert("s1".to_string(), SessionEntry::new_interactive());
    });
    state
}

async fn send(state: &std::sync::Arc<DaemonState>, session_id: &str, args: &str) -> Response {
    let mut buf = Vec::new();
    handle_approvals(&mut buf, state, session_id, args)
        .await
        .expect("the handler answers");
    let line = std::str::from_utf8(&buf).expect("utf8").trim();
    serde_json::from_str(line).expect("the handler's frame parses")
}

#[tokio::test]
async fn the_approvals_request_acts_on_the_session() {
    let state = state_with_session();

    let Response::Approvals { lines, state: view } = send(&state, "s1", "yolo on").await else {
        panic!("wrong response");
    };
    assert!(view.yolo, "the reply's view has yolo on: {lines:?}");
    assert_eq!(view.yolo_source, "session");
    assert!(lines.iter().any(|l| l.contains("YOLO on")), "{lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("restart")), "{lines:?}");

    let setting = with_sessions(&state.sessions, |store| {
        store.get("s1").expect("s1").approvals.yolo_setting()
    });
    assert_eq!(
        setting,
        Some(true),
        "the command acted on the session's own grants"
    );
}

#[tokio::test]
async fn approvals_refuses_an_unknown_session() {
    let state = state_with_session();
    let Response::Approvals { lines, state: view } = send(&state, "missing", "").await else {
        panic!("wrong response");
    };
    assert_eq!(lines, vec!["Error: no such session"]);
    assert_eq!(view, ApprovalState::default());
}

#[tokio::test]
async fn approvals_refuses_a_ghost_session() {
    let state = state_with_session();
    let Response::Approvals { lines, state: view } = send(&state, "ghost-x-0", "").await else {
        panic!("wrong response");
    };
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("Error:"), "{lines:?}");
    assert_eq!(view, ApprovalState::default());
}

#[tokio::test]
async fn approvals_sees_the_config_deny() {
    let (_guard, dir) = crate::test_home();
    let path = dir.path().join(".daemoneye/etc/config.toml");
    std::fs::write(
        &path,
        "[approvals]\nscripts = \"deny\"\ncommands = \"allow\"\n",
    )
    .expect("write config.toml");
    let state = state_with_session();
    let Response::Approvals { lines, state: view } = send(&state, "s1", "scripts on").await else {
        panic!("wrong response");
    };
    assert!(
        lines[0].starts_with("Error: scripts is set to \"deny\" in the config"),
        "{lines:?}"
    );
    let scripts = view
        .gates
        .iter()
        .find(|g| g.gate == "scripts")
        .expect("scripts row");
    assert_eq!(scripts.mode, "deny");
    assert_eq!(scripts.source, "config");
    let commands = view
        .gates
        .iter()
        .find(|g| g.gate == "commands")
        .expect("commands row");
    assert_eq!(commands.mode, "allow");
    assert_eq!(commands.source, "config");
}

#[test]
fn the_view_reports_an_override_and_a_grant() {
    let cfg = crate::config::ApprovalsConfig::default();
    let mut session = SessionGrants::default();
    session
        .set_override(&cfg, Gate::FileEdits, Override::Allow)
        .expect("file_edits is not a floor gate");
    let outcome = run_approvals_command(&cfg, &mut session, "");
    let view = approval_state(&cfg, &session);
    assert!(
        view.gates
            .iter()
            .any(|g| g.gate == "file_edits" && g.mode == "allow" && g.source == "session")
    );
    assert!(!outcome.lines.is_empty());
}

#[tokio::test]
async fn the_approval_state_push_reaches_the_session() {
    let state = state_with_session();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(8);
    state.presence.register(
        "s1",
        crate::daemon::session::PresenceConnection { push: tx },
    );
    with_sessions(&state.sessions, |store| {
        store.get_mut("s1").expect("s1").approvals.set_yolo(true);
    });

    push_approval_state(&state, "s1");
    let line = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
        .await
        .expect("the push arrives within 5 s")
        .expect("a pushed line");
    let frame: Response = serde_json::from_str(&line).expect("the pushed frame parses");
    let Response::ApprovalState { state: view } = frame else {
        panic!("wrong frame: {frame:?}");
    };
    assert!(view.yolo, "the pushed state carries yolo on");
}

#[tokio::test]
async fn an_unknown_session_or_a_ghost_gets_no_push() {
    let state = state_with_session();
    let (missing_tx, mut missing_rx) = tokio::sync::mpsc::channel::<String>(8);
    state.presence.register(
        "missing",
        crate::daemon::session::PresenceConnection { push: missing_tx },
    );
    let ghost = "ghost-x-0";
    with_sessions(&state.sessions, |store| {
        store.insert(
            ghost.to_string(),
            crate::daemon::session::SessionEntry::new_interactive(),
        );
    });
    let (ghost_tx, mut ghost_rx) = tokio::sync::mpsc::channel::<String>(8);
    state.presence.register(
        ghost,
        crate::daemon::session::PresenceConnection { push: ghost_tx },
    );

    push_approval_state(&state, "missing");
    push_approval_state(&state, ghost);

    assert_eq!(
        missing_rx.try_recv(),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty),
        "a session the store does not hold is pushed nothing"
    );
    assert_eq!(
        ghost_rx.try_recv(),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty),
        "a ghost id is pushed nothing"
    );
}

#[tokio::test]
async fn the_approvals_request_pushes_the_new_state() {
    let state = state_with_session();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(8);
    state.presence.register(
        "s1",
        crate::daemon::session::PresenceConnection { push: tx },
    );

    let Response::Approvals { .. } = send(&state, "s1", "yolo on").await else {
        panic!("wrong response");
    };
    let line = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
        .await
        .expect("the push arrives within 5 s")
        .expect("a pushed line");
    let frame: Response = serde_json::from_str(&line).expect("the pushed frame parses");
    let Response::ApprovalState { state: view } = frame else {
        panic!("wrong frame: {frame:?}");
    };
    assert!(view.yolo, "the pushed state carries yolo on");
}
