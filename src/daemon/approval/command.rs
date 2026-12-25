//! The `/approvals` command interpreter (M51 07a): turns the command's
//! arguments into panel lines, acting on the session's `SessionGrants`
//! under the running config's `[approvals]`. Pure; the IPC handler routes
//! the result.

use crate::config::approvals::{ApprovalsConfig, GATE_NAMES};
use crate::daemon::approval::gate::{Gate, Override, Refusal, SessionGrants};
use crate::daemon::approval::view::approval_state;
use crate::ipc::ApprovalState;

/// What YOLO still asks or refuses even while it is on.
pub const YOLO_WARNING: &str = "YOLO auto-approves every grantable gate, but still asks: \
     the floor (restart, new_hosts, sandbox_escape — a person's [A] on an escape \
     grants it for the session), credential prompts, and any \
     [approvals] config change — and every gate set to \"deny\" is still refused.";

/// The chat loop's one-line version: at most 80 characters with the `⚠ `
/// prefix, naming YOLO, the floor, `deny` and `/approvals`.
pub const YOLO_NOTICE: &str = "YOLO on — the floor still asks, \"deny\" still refuses; \
     /approvals lists it all";

/// The interpreter's answer: the panel lines and whether this command
/// turned YOLO on (so the client can highlight it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalsOutcome {
    /// The panel lines: confirmations first, then the list.
    pub lines: Vec<String>,
    /// True when this command was `yolo on` and it succeeded.
    pub yolo_turned_on: bool,
}

/// Interpret one `/approvals` command against `session`.
pub fn run_approvals_command(
    cfg: &ApprovalsConfig,
    session: &mut SessionGrants,
    args: &str,
) -> ApprovalsOutcome {
    let words: Vec<&str> = args.split_whitespace().collect();
    let mut yolo_turned_on = false;
    let mut confirmations: Vec<String> = Vec::new();

    match words.as_slice() {
        [] | ["list"] => {}
        ["yolo", verb] => {
            let on = match *verb {
                "on" => true,
                "off" => false,
                other => {
                    return ApprovalsOutcome {
                        lines: vec![usage(&format!("yolo {other}"))],
                        yolo_turned_on: false,
                    };
                }
            };
            session.set_yolo(on);
            if on {
                yolo_turned_on = true;
                confirmations.push("YOLO on for this session.".to_string());
                confirmations.push(YOLO_WARNING.to_string());
            } else {
                confirmations.push("YOLO off for this session.".to_string());
            }
        }
        ["all", "off"] | ["revoke", "all"] => {
            session.revoke_all();
            confirmations.push("All session grants, overrides and YOLO cleared.".to_string());
        }
        ["reset"] => {
            session.revoke_all();
            confirmations.push("All session grants, overrides and YOLO cleared.".to_string());
        }
        [gate, verb @ ("on" | "ask" | "off")] => {
            let Some(gate) = gate_of(gate) else {
                return unknown_gate(gate);
            };
            let mode = if *verb == "on" {
                Override::Allow
            } else {
                Override::Ask
            };
            match session.set_override(cfg, gate, mode) {
                Ok(()) => confirmations.push(format!(
                    "{} set to {} for this session.",
                    gate.key(),
                    if mode == Override::Allow {
                        "allow"
                    } else {
                        "ask"
                    }
                )),
                Err(refusal) => {
                    return refusal_outcome(refusal, cfg, session);
                }
            }
        }
        ["revoke", gate] => {
            let Some(gate) = gate_of(gate) else {
                return unknown_gate(gate);
            };
            session.revoke(gate);
            confirmations.push(format!("{} revoked for this session.", gate.key()));
        }
        [one] => {
            return ApprovalsOutcome {
                lines: vec![usage(one)],
                yolo_turned_on: false,
            };
        }
        _ => {
            return ApprovalsOutcome {
                lines: vec![usage(&words.join(" "))],
                yolo_turned_on: false,
            };
        }
    }

    let mut lines = confirmations;
    lines.extend(list_lines(cfg, session));
    ApprovalsOutcome {
        lines,
        yolo_turned_on,
    }
}

fn gate_of(name: &str) -> Option<Gate> {
    Gate::ALL.into_iter().find(|g| g.key() == name)
}

fn unknown_gate(name: &str) -> ApprovalsOutcome {
    ApprovalsOutcome {
        lines: vec![
            format!("Error: unknown gate '{name}'"),
            format!("gates: {}", GATE_NAMES.join(", ")),
        ],
        yolo_turned_on: false,
    }
}

fn refusal_outcome(
    refusal: Refusal,
    cfg: &ApprovalsConfig,
    session: &SessionGrants,
) -> ApprovalsOutcome {
    ApprovalsOutcome {
        lines: [format!("Error: {refusal}")]
            .into_iter()
            .chain(list_lines(cfg, session))
            .collect(),
        yolo_turned_on: false,
    }
}

fn usage(input: &str) -> String {
    format!(
        "Error: unknown command '{input}' — usage: /approvals [list] | <gate> on|ask|off | \
         revoke <gate> | revoke all | reset | yolo on|off"
    )
}

/// The list: one line per gate plus the yolo line.
fn list_lines(cfg: &ApprovalsConfig, session: &SessionGrants) -> Vec<String> {
    let state = approval_state(cfg, session);
    let mut lines: Vec<String> = state.gates.iter().map(gate_line).collect();
    lines.push(yolo_line(&state));
    lines
}

fn gate_line(g: &crate::ipc::GateState) -> String {
    let mut line = format!("{:<16} {} ({})", g.gate, g.mode, g.source);
    if !g.scopes.is_empty() {
        line.push_str(&format!(" — granted: {}", g.scopes.join(", ")));
    }
    line
}

fn yolo_line(state: &ApprovalState) -> String {
    if state.yolo {
        format!("yolo: on ({})", state.yolo_source)
    } else {
        "yolo: off".to_string()
    }
}

#[cfg(test)]
#[path = "command_tests.rs"]
mod tests;
