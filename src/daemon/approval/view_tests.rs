//! Tests for the `/approvals` view (M51 07a).

use super::*;
use crate::config::approvals::{ApprovalMode, GateSetting};
use crate::daemon::approval::gate::SessionGrants;

#[test]
fn the_view_names_each_gates_mode_and_source() {
    let cfg = ApprovalsConfig {
        scripts: GateSetting::new(ApprovalMode::Deny),
        ..ApprovalsConfig::default()
    };
    let mut session = SessionGrants::default();
    session
        .set_override(&cfg, Gate::FileEdits, Override::Allow)
        .expect("file_edits is not a floor gate");
    session
        .grant(Gate::Scripts, Some("deploy.sh".to_string()))
        .expect("scripts is grantable");

    let state = approval_state(&cfg, &session);
    let by_gate = |name: &str| {
        state
            .gates
            .iter()
            .find(|g| g.gate == name)
            .unwrap_or_else(|| panic!("no {name} row"))
    };

    let commands = by_gate("commands");
    assert_eq!(commands.mode, "safe", "commands: {:?}", commands);
    assert_eq!(commands.source, "config");
    assert!(commands.scopes.is_empty());

    let restart = by_gate("restart");
    assert_eq!(restart.mode, "ask", "restart: {:?}", restart);
    assert_eq!(restart.source, "floor");

    let scripts = by_gate("scripts");
    assert_eq!(scripts.mode, "deny", "scripts: {:?}", scripts);
    assert_eq!(scripts.source, "config");
    assert_eq!(scripts.scopes, vec!["deploy.sh"], "the scoped grant shows");

    let file_edits = by_gate("file_edits");
    assert_eq!(file_edits.mode, "allow", "file_edits: {:?}", file_edits);
    assert_eq!(file_edits.source, "session");
}

#[test]
fn yolo_shows_in_the_view_but_not_on_the_floor_or_a_deny() {
    let cfg = ApprovalsConfig {
        scripts: GateSetting::new(ApprovalMode::Deny),
        ..ApprovalsConfig::default()
    };
    let mut session = SessionGrants::default();
    session.set_yolo(true);

    let state = approval_state(&cfg, &session);
    assert!(state.yolo, "yolo is on");
    assert_eq!(state.yolo_source, "session");

    let by_gate = |name: &str| {
        state
            .gates
            .iter()
            .find(|g| g.gate == name)
            .unwrap_or_else(|| panic!("no {name} row"))
    };

    let sudo = by_gate("sudo");
    assert_eq!(sudo.mode, "allow", "an ask gate under yolo: {:?}", sudo);
    assert_eq!(sudo.source, "yolo");

    let restart = by_gate("restart");
    assert_eq!(restart.mode, "ask", "the floor stays asked: {:?}", restart);
    assert_eq!(restart.source, "floor");

    let scripts = by_gate("scripts");
    assert_eq!(
        scripts.mode, "deny",
        "a deny gate stays denied: {:?}",
        scripts
    );
    assert_eq!(scripts.source, "config");
}

#[test]
fn the_view_counts_every_gate_in_table_order() {
    let state = approval_state(&ApprovalsConfig::default(), &SessionGrants::default());
    let keys: Vec<&str> = state.gates.iter().map(|g| g.gate.as_str()).collect();
    let expected: Vec<&str> = Gate::ALL.iter().map(|g| g.key()).collect();
    assert_eq!(keys, expected);
    assert_eq!(keys.len(), 25);
    assert_eq!(state.yolo_source, "off");
}

fn row<'a>(state: &'a ApprovalState, name: &str) -> &'a GateState {
    state
        .gates
        .iter()
        .find(|g| g.gate == name)
        .unwrap_or_else(|| panic!("no {name} row"))
}

#[test]
fn the_view_reports_yolo_off_when_the_session_turns_it_off() {
    let cfg = ApprovalsConfig {
        yolo: true,
        ..ApprovalsConfig::default()
    };

    // The config turns YOLO on and nothing in the session says otherwise.
    let session = SessionGrants::default();
    let state = approval_state(&cfg, &session);
    assert!(state.yolo);
    assert_eq!(state.yolo_source, "config");
    let file_edits = row(&state, "file_edits");
    assert_eq!(
        (file_edits.mode.as_str(), file_edits.source.as_str()),
        ("allow", "yolo"),
        "an ask gate under the config's YOLO"
    );

    // The session turns it off: off, whatever the config says.
    let mut session = SessionGrants::default();
    session.set_yolo(false);
    let state = approval_state(&cfg, &session);
    assert!(!state.yolo);
    assert_eq!(state.yolo_source, "off", "YOLO off reads off");
    let out = crate::daemon::approval::command::run_approvals_command(&cfg, &mut session, "");
    assert_eq!(
        out.lines.last().map(String::as_str),
        Some("yolo: off"),
        "the list's last line says YOLO is off: {:?}",
        out.lines
    );
}

#[test]
fn a_scope_named_star_is_not_a_whole_gate_grant() {
    use crate::daemon::approval::gate::{AllowSource, Decision, GateRequest, decide};
    let cfg = ApprovalsConfig::default();
    let request = GateRequest::scoped(Gate::Scripts, "deploy.sh");

    let mut star = SessionGrants::default();
    star.grant(Gate::Scripts, Some("*".to_string()))
        .expect("scripts is grantable");
    let scripts = row(&approval_state(&cfg, &star), "scripts").clone();
    assert_eq!(
        (scripts.mode.as_str(), scripts.source.as_str()),
        ("ask", "config"),
        "a grant scoped \"*\" covers only that scope"
    );
    assert!(
        matches!(decide(&cfg, &star, &request), Decision::Ask { .. }),
        "decide agrees: another script still asks"
    );

    let mut whole = SessionGrants::default();
    whole
        .grant(Gate::Scripts, None)
        .expect("scripts is grantable");
    let scripts = row(&approval_state(&cfg, &whole), "scripts").clone();
    assert_eq!(
        (scripts.mode.as_str(), scripts.source.as_str()),
        ("allow", "session"),
        "a whole-gate grant allows the gate"
    );
    assert_eq!(
        decide(&cfg, &whole, &request),
        Decision::Allow(AllowSource::Session),
        "decide agrees"
    );
}
