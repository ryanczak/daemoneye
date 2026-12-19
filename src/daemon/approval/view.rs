//! The `/approvals` view (M51 07a): every gate's effective mode, where it
//! comes from, and what the session has granted. Pure; the command
//! interpreter and the IPC handler format and route it.

use crate::config::approvals::{ApprovalMode, ApprovalsConfig};
use crate::daemon::approval::gate::{Gate, Override, SessionGrants};
use crate::ipc::{ApprovalState, GateState};

/// One `GateState` per gate, in `Gate::ALL` order, mirroring `decide`'s
/// precedence: `deny`, the floor, the session's override, a whole-gate
/// grant, the config's `allow`, YOLO, then the config's mode.
pub fn approval_state(cfg: &ApprovalsConfig, session: &SessionGrants) -> ApprovalState {
    let yolo = session.yolo_effective(cfg);
    // The source of the YOLO that applies: off whenever it is off, even
    // with `[approvals] yolo = true` and the session's setting at off.
    let yolo_source = if !yolo {
        "off"
    } else if session.yolo_setting() == Some(true) {
        "session"
    } else {
        "config"
    };
    let gates = Gate::ALL
        .iter()
        .map(|&gate| gate_state(cfg, session, gate, yolo))
        .collect();
    ApprovalState {
        yolo,
        yolo_source: yolo_source.to_string(),
        gates,
    }
}

fn gate_state(cfg: &ApprovalsConfig, session: &SessionGrants, gate: Gate, yolo: bool) -> GateState {
    let mode = gate.setting(cfg).mode();
    let granted = session.scopes(gate);
    // A whole-gate grant is a `None` scope; a grant scoped literally "*"
    // covers only that scope, as `decide` reads it.
    let whole_gate = granted.iter().any(Option::is_none);
    let scopes = granted
        .into_iter()
        .map(|scope| scope.unwrap_or_else(|| "*".to_string()))
        .collect::<Vec<_>>();

    let (mode, source) = if mode == ApprovalMode::Deny {
        ("deny", "config")
    } else if gate.is_floor() {
        ("ask", "floor")
    } else if let Some(over) = session.override_of(gate) {
        match over {
            Override::Allow => ("allow", "session"),
            Override::Ask => ("ask", "session"),
        }
    } else if whole_gate {
        ("allow", "session")
    } else if mode == ApprovalMode::Allow {
        ("allow", "config")
    } else if yolo && matches!(mode, ApprovalMode::Ask | ApprovalMode::Safe) {
        ("allow", "yolo")
    } else {
        (mode.as_str(), "config")
    };

    GateState {
        gate: gate.key().to_string(),
        mode: mode.to_string(),
        source: source.to_string(),
        scopes,
    }
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
