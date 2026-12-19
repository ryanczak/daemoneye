//! Tests for the `/approvals` command interpreter (M51 07a).

use super::*;
use crate::config::approvals::{ApprovalMode, GateSetting};
use crate::daemon::approval::gate::{Gate, Override};

fn cfg_with_scripts_deny() -> ApprovalsConfig {
    ApprovalsConfig {
        scripts: GateSetting::new(ApprovalMode::Deny),
        ..ApprovalsConfig::default()
    }
}

fn gate_line_of(state: &ApprovalState, name: &str) -> String {
    let g = state
        .gates
        .iter()
        .find(|g| g.gate == name)
        .unwrap_or_else(|| panic!("no {name} row"));
    gate_line(g)
}

#[test]
fn approvals_list_names_every_gate() {
    let cfg = ApprovalsConfig::default();
    let mut session = SessionGrants::default();
    let out = run_approvals_command(&cfg, &mut session, "");

    assert_eq!(
        out.lines.len(),
        Gate::ALL.len() + 1,
        "one line per gate plus yolo: {:?}",
        out.lines
    );
    for gate in Gate::ALL {
        assert!(
            out.lines.iter().any(|l| l.starts_with(gate.key())),
            "missing {}: {:?}",
            gate.key(),
            out.lines
        );
    }
    assert_eq!(out.lines.last().map(String::as_str), Some("yolo: off"));
    assert!(!out.yolo_turned_on);

    let same = run_approvals_command(&cfg, &mut session, "list");
    assert_eq!(same.lines, out.lines, "`list` matches the empty form");
}

#[test]
fn approvals_on_and_ask_set_a_session_override() {
    let cfg = ApprovalsConfig::default();
    let mut session = SessionGrants::default();

    let out = run_approvals_command(&cfg, &mut session, "file_edits on");
    assert_eq!(session.override_of(Gate::FileEdits), Some(Override::Allow));
    let state = approval_state(&cfg, &session);
    assert!(
        gate_line_of(&state, "file_edits").contains("allow (session)"),
        "{}",
        gate_line_of(&state, "file_edits")
    );
    assert!(out.lines[0].starts_with("file_edits"), "{:?}", out.lines);
    assert!(!out.yolo_turned_on);

    let _out = run_approvals_command(&cfg, &mut session, "file_edits ask");
    assert_eq!(session.override_of(Gate::FileEdits), Some(Override::Ask));
    let state = approval_state(&cfg, &session);
    assert!(
        gate_line_of(&state, "file_edits").contains("ask (session)"),
        "{}",
        gate_line_of(&state, "file_edits")
    );

    let _out = run_approvals_command(&cfg, &mut session, "file_edits off");
    assert_eq!(session.override_of(Gate::FileEdits), Some(Override::Ask));

    let state = approval_state(&cfg, &session);
    let out = run_approvals_command(&cfg, &mut session, "revoke file_edits");
    assert_eq!(session.override_of(Gate::FileEdits), None);
    assert!(session.scopes(Gate::FileEdits).is_empty());
    assert_eq!(
        gate_line_of(&approval_state(&cfg, &session), "file_edits"),
        gate_line_of(&state, "file_edits").replace("ask (session)", "ask (config)"),
        "revoking returns the gate to its config mode: {:?}",
        out.lines
    );
}

#[test]
fn approvals_refuses_the_floor_and_a_config_deny() {
    let cfg = cfg_with_scripts_deny();
    let mut session = SessionGrants::default();

    let before = approval_state(&cfg, &session);
    let out = run_approvals_command(&cfg, &mut session, "restart on");
    assert!(
        out.lines[0].starts_with("Error: restart is a floor gate"),
        "{:?}",
        out.lines
    );
    assert!(!out.yolo_turned_on);
    assert_eq!(
        approval_state(&cfg, &session),
        before,
        "the refused command leaves the state unchanged"
    );

    let out = run_approvals_command(&cfg, &mut session, "scripts on");
    assert!(
        out.lines[0].starts_with("Error: scripts is set to \"deny\" in the config"),
        "{:?}",
        out.lines
    );
    assert_eq!(session.override_of(Gate::Scripts), None);
}

#[test]
fn approvals_revoke_clears_a_gate_and_all() {
    let cfg = ApprovalsConfig::default();
    let mut session = SessionGrants::default();
    session
        .grant(Gate::Scripts, Some("deploy.sh".to_string()))
        .expect("scripts is grantable");
    session
        .set_override(&cfg, Gate::Scripts, Override::Allow)
        .expect("scripts is not a floor gate");
    session.set_yolo(true);

    run_approvals_command(&cfg, &mut session, "revoke scripts");
    assert!(session.scopes(Gate::Scripts).is_empty());
    assert_eq!(session.override_of(Gate::Scripts), None);
    assert_eq!(session.yolo_setting(), Some(true), "yolo survives");

    run_approvals_command(&cfg, &mut session, "revoke all");
    assert_eq!(session.yolo_setting(), None, "revoke all clears yolo");

    session.set_yolo(true);
    run_approvals_command(&cfg, &mut session, "all off");
    assert_eq!(session.yolo_setting(), None);

    session.set_yolo(true);
    run_approvals_command(&cfg, &mut session, "reset");
    assert_eq!(session.yolo_setting(), None);
}

#[test]
fn approvals_yolo_on_warns_and_names_the_floor() {
    let cfg = ApprovalsConfig::default();
    let mut session = SessionGrants::default();

    let out = run_approvals_command(&cfg, &mut session, "yolo on");
    assert!(
        out.yolo_turned_on,
        "yolo on reports itself: {:?}",
        out.lines
    );
    assert_eq!(session.yolo_setting(), Some(true));
    let joined = out.lines.join("\n");
    for needle in ["restart", "new_hosts", "sandbox_escape", "deny"] {
        assert!(
            joined.contains(needle),
            "the warning names {needle}: {joined}"
        );
    }
    let state = approval_state(&cfg, &session);
    assert!(state.yolo);
    assert_eq!(state.yolo_source, "session");
    assert_eq!(
        out.lines.last().map(String::as_str),
        Some("yolo: on (session)")
    );

    let out = run_approvals_command(&cfg, &mut session, "yolo off");
    assert!(!out.yolo_turned_on);
    assert_eq!(session.yolo_setting(), Some(false));
}

#[test]
fn approvals_rejects_an_unknown_gate_or_verb() {
    let cfg = ApprovalsConfig::default();
    let mut session = SessionGrants::default();

    let out = run_approvals_command(&cfg, &mut session, "nope on");
    assert_eq!(out.lines[0], "Error: unknown gate 'nope'");
    assert!(
        out.lines[1].starts_with("gates: commands,"),
        "{:?}",
        out.lines
    );

    let out = run_approvals_command(&cfg, &mut session, "frobnicate");
    assert!(
        out.lines[0].starts_with("Error: unknown command 'frobnicate'"),
        "{:?}",
        out.lines
    );
    assert_eq!(out.lines.len(), 1);

    let out = run_approvals_command(&cfg, &mut session, "yolo sideways");
    assert!(
        out.lines[0].starts_with("Error: unknown command"),
        "{:?}",
        out.lines
    );
}

#[test]
fn approvals_grants_show_in_the_list() {
    let cfg = ApprovalsConfig::default();
    let mut session = SessionGrants::default();
    session
        .grant(Gate::Commands, Some("build.sh".to_string()))
        .expect("commands is grantable");
    session.grant(Gate::Mcp, None).expect("mcp is grantable");

    let out = run_approvals_command(&cfg, &mut session, "");
    let joined = out.lines.join("\n");
    assert!(
        joined.contains("commands         safe (config) — granted: build.sh"),
        "{joined}"
    );
    assert!(
        joined.contains("mcp              allow (session) — granted: *"),
        "{joined}"
    );
}
