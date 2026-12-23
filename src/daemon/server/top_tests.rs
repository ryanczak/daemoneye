//! Tests for `build_top_state` (M52 09b1): the daemon side of the `top`
//! chats panel. Each test builds a `DaemonState` the way the other
//! `server/` tests do, and holds `crate::test_home()` for its whole body.

use super::*;
use crate::config::Config;
use crate::daemon::session::{SessionEntry, with_sessions};
use crate::daemon::state::DaemonState;
use crate::ipc::ChatRow;

fn state_with(config: Config) -> std::sync::Arc<DaemonState> {
    DaemonState::new_for_test(config)
}

fn interactive() -> SessionEntry {
    let mut entry = SessionEntry::new_interactive();
    entry.persistence.started_at =
        chrono::DateTime::from_timestamp(1000, 0).expect("a fixed timestamp");
    entry.persistence.saved_name = None;
    entry
}

#[test]
fn top_state_lists_interactive_sessions_only() {
    let (_guard, _dir) = crate::test_home();
    let state = state_with(Config::default());
    with_sessions(&state.sessions, |store| {
        let mut older = interactive();
        older.persistence.started_at =
            chrono::DateTime::from_timestamp(1000, 0).expect("a fixed timestamp");
        let mut newer = interactive();
        newer.persistence.started_at =
            chrono::DateTime::from_timestamp(2000, 0).expect("a fixed timestamp");
        store.insert("older".to_string(), older);
        store.insert("newer".to_string(), newer);
        store.insert(
            "ghost-abc-1".to_string(),
            SessionEntry::new_ghost(
                "runbook",
                crate::ipc::GhostConfig::default(),
                crate::daemon::session::GhostTrigger::Scheduled,
                Vec::new(),
            ),
        );
    });

    let top = build_top_state(
        &state.sessions,
        &state.shells,
        &state.runs,
        &state.presence,
        &Config::default(),
    );
    assert_eq!(
        top.chats
            .iter()
            .map(|c| c.session.as_str())
            .collect::<Vec<_>>(),
        vec!["newer", "older"],
        "two interactive rows, newest first, and no ghost row"
    );
}

#[test]
fn top_state_row_carries_the_ledger_and_model() {
    let (_guard, _dir) = crate::test_home();
    let mut config = Config::default();
    config.models.insert(
        "big".to_string(),
        crate::config::ModelEntry {
            model: "claude-opus-4-6".to_string(),
            ..crate::config::ModelEntry::default()
        },
    );
    let state = state_with(config.clone());
    with_sessions(&state.sessions, |store| {
        let mut overridden = interactive();
        overridden.active_model = Some("big".to_string());
        overridden.ledger.last_prompt_tokens = 12_000;
        overridden.ledger.cost_usd = 0.42;
        store.insert("overridden".to_string(), overridden);
        let plain = interactive();
        store.insert("plain".to_string(), plain);
    });

    let top = build_top_state(
        &state.sessions,
        &state.shells,
        &state.runs,
        &state.presence,
        &config,
    );
    let by_session: std::collections::HashMap<&str, &ChatRow> =
        top.chats.iter().map(|c| (c.session.as_str(), c)).collect();
    let overridden = by_session.get("overridden").expect("the overridden row");
    assert_eq!(overridden.model, "claude-opus-4-6", "the override wins");
    assert_eq!(
        overridden.context_window,
        config.resolve_model(Some("big")).context_window(),
        "the context window is the resolved model's"
    );
    assert_eq!(overridden.prompt_tokens, 12_000);
    assert_eq!(overridden.cost_usd, 0.42);
    let plain = by_session.get("plain").expect("the plain row");
    assert_eq!(
        plain.model,
        config.resolve_model(None).model,
        "no override names the configured default"
    );
}

#[test]
fn top_state_marks_busy_and_attached() {
    let (_guard, _dir) = crate::test_home();
    let state = state_with(Config::default());
    let run_id = crate::daemon::run::RunId::new();
    with_sessions(&state.sessions, |store| {
        store.insert("busy".to_string(), interactive());
        store.insert("attached".to_string(), interactive());
        store.insert("idle".to_string(), interactive());
    });
    let _active = state.runs.register_active("busy", &run_id);
    let _cancel = state.runs.register_run(&run_id);
    let (tx, _rx) = tokio::sync::mpsc::channel::<String>(8);
    state.presence.register(
        "attached",
        crate::daemon::session::PresenceConnection { push: tx },
    );

    let top = build_top_state(
        &state.sessions,
        &state.shells,
        &state.runs,
        &state.presence,
        &Config::default(),
    );
    let by_session: std::collections::HashMap<&str, &ChatRow> =
        top.chats.iter().map(|c| (c.session.as_str(), c)).collect();
    assert!(by_session.get("busy").expect("busy row").busy);
    assert!(
        !by_session.get("busy").expect("busy row").attached,
        "busy without a presence connection is not attached"
    );
    assert!(by_session.get("attached").expect("attached row").attached);
    assert!(
        !by_session.get("attached").expect("attached row").busy,
        "attached without a run is not busy"
    );
    let idle = by_session.get("idle").expect("idle row");
    assert!(!idle.busy && !idle.attached, "neither");
    assert!(
        top.in_flight_runs.contains(&run_id.as_str().to_string()),
        "the registered run is in flight: {:?}",
        top.in_flight_runs
    );
}

#[test]
fn top_state_round_trips_on_the_wire() {
    let (_guard, _dir) = crate::test_home();
    let row = ChatRow {
        session: "abc".to_string(),
        model: "claude-sonnet-4-6".to_string(),
        turn: 3,
        name: None,
        prompt_tokens: 0,
        context_window: 0,
        cost_usd: 0.0,
        has_untracked: false,
        busy: false,
        attached: false,
        started_unix: 0,
        shells: 0,
        background: 0,
        sandboxes: 0,
        approvals: crate::ipc::ApprovalState::default(),
    };
    let original = crate::ipc::Response::TopState(TopState {
        chats: vec![row],
        in_flight_runs: vec!["run-1".to_string()],
    });
    let line = serde_json::to_string(&original).expect("serialises");
    let parsed: crate::ipc::Response = serde_json::from_str(&line).expect("parses back");
    assert_eq!(parsed, original, "a TopState round-trips");

    // Only the first-list fields: the rest land at their defaults.
    let minimal: ChatRow = serde_json::from_str(r#"{"session": "abc", "model": "m", "turn": 1}"#)
        .expect("a first-list-only ChatRow parses");
    assert_eq!(minimal.session, "abc");
    assert_eq!(minimal.model, "m");
    assert_eq!(minimal.turn, 1);
    assert_eq!(minimal.name, None);
    assert_eq!(minimal.prompt_tokens, 0);
    assert_eq!(minimal.context_window, 0);
    assert_eq!(minimal.cost_usd, 0.0);
    assert!(!minimal.has_untracked);
    assert!(!minimal.busy);
    assert!(!minimal.attached);
    assert_eq!(minimal.started_unix, 0);
    assert_eq!(minimal.shells, 0);
    assert_eq!(minimal.background, 0);
    assert_eq!(minimal.sandboxes, 0);
    assert_eq!(minimal.approvals, crate::ipc::ApprovalState::default());
}

#[tokio::test]
async fn the_top_state_request_answers_with_a_top_state() {
    let (_guard, _dir) = crate::test_home();
    let state = state_with(Config::default());
    with_sessions(&state.sessions, |store| {
        store.insert("s1".to_string(), interactive());
    });

    let mut tx: Vec<u8> = Vec::new();
    handle_top_state(&mut tx, &state, &state.config.current())
        .await
        .expect("the handler answers");
    let line = std::str::from_utf8(&tx)
        .expect("utf-8")
        .lines()
        .next()
        .expect("one response line");
    let frame: crate::ipc::Response = serde_json::from_str(line).expect("the response line parses");
    let crate::ipc::Response::TopState(top) = frame else {
        panic!("expected Response::TopState, got: {frame:?}");
    };
    assert_eq!(
        top.chats
            .iter()
            .map(|c| c.session.as_str())
            .collect::<Vec<_>>(),
        vec!["s1"],
        "the served state names the interactive session"
    );
}

/// M52 09b2: a run whose log is open counts as in flight even with no cancel
/// handle — a `wait: false` command or a scheduled job registers none.
#[test]
fn top_state_counts_an_open_run_log_in_flight() {
    let (_guard, _dir) = crate::test_home();
    let state = state_with(Config::default());
    let run_id = crate::daemon::run::RunId::new();
    crate::daemon::run::append_turn_event(&crate::daemon::run::TurnLogRecord {
        timestamp: "2026-12-23T10:00:00Z".to_string(),
        run_id: run_id.clone(),
        event: crate::daemon::run::TurnLogEvent::RunStarted {
            kind: crate::daemon::run::RunKind::Scheduled {
                job: "nightly".into(),
            },
        },
    });
    let top = build_top_state(
        &state.sessions,
        &state.shells,
        &state.runs,
        &state.presence,
        &Config::default(),
    );
    assert!(
        top.in_flight_runs.contains(&run_id.as_str().to_string()),
        "an open run log is in flight: {:?}",
        top.in_flight_runs
    );
}
