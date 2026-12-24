//! `run_terminal_command` and `send_input` through the one gate (M51 05a1).
//! Builds a [`GateCall`] from the tool call's classification and asks
//! [`run_gate`]; ghosts never reach here (`ghost_auto_outcome` runs first).

use super::ApprovalRequest;
use crate::config::approvals::ApprovalsConfig;
use crate::daemon::approval::ask::{GateCall, GateOutcome, run_gate};
use crate::daemon::approval::gate::Gate;
use crate::daemon::executor::client::ToolClient;
use crate::daemon::session::SessionStore;
use crate::ipc::Classification;

#[cfg(test)]
std::thread_local! {
    static APPROVALS_OVERRIDE: std::cell::RefCell<Option<ApprovalsConfig>> =
        const { std::cell::RefCell::new(None) };
}

/// The `[approvals]` section this call is decided from. Production reads the
/// running config; a test sets a thread-local override through
/// [`approvals_guard`] and never touches the real `HOME`.
pub fn approvals_config() -> ApprovalsConfig {
    #[cfg(test)]
    if let Some(cfg) = APPROVALS_OVERRIDE.with(|o| o.borrow().clone()) {
        return cfg;
    }
    crate::config::current().approvals.clone()
}

#[cfg(test)]
pub(crate) fn approvals_guard(cfg: ApprovalsConfig) -> impl Drop {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            APPROVALS_OVERRIDE.with(|o| *o.borrow_mut() = None);
        }
    }
    APPROVALS_OVERRIDE.with(|o| *o.borrow_mut() = Some(cfg));
    Guard
}

/// The gate one call goes through, from its classification and its sudo
/// fact. The request carries the command text only for a non-sudo
/// `run_terminal_command` on `commands` / `remote_commands`: `send_input`'s
/// text goes to whatever program holds the shell and must never be
/// auto-approved as a safe command.
pub fn gate_request_for(
    class: &Classification,
    is_sudo: bool,
    command: Option<&str>,
) -> crate::daemon::approval::gate::GateRequest {
    use crate::daemon::approval::gate::GateRequest;
    let (gate, scope) = match class {
        Classification::Command if is_sudo => (Gate::Sudo, None),
        Classification::Command => (Gate::Commands, None),
        Classification::RemoteShell { host } if is_sudo => (Gate::RemoteSudo, Some(host.clone())),
        Classification::RemoteShell { host } => (Gate::RemoteCommands, Some(host.clone())),
        Classification::NewHost { host } => (Gate::NewHosts, Some(host.clone())),
        Classification::EscapeHatch => (Gate::SandboxEscape, None),
        Classification::UserShell { shell } => (Gate::UserShell, Some(shell.clone())),
    };
    let gated_command = match gate {
        Gate::Commands | Gate::RemoteCommands => command,
        _ => None,
    };
    GateRequest {
        gate,
        scope,
        command: gated_command.map(str::to_string),
        key_paths: Vec::new(),
        preapproved: false,
    }
}

/// The panel's title, where-label and body lines: what runs, where, and the
/// facts a person needs before answering. Pure.
pub fn command_panel(
    req: &ApprovalRequest<'_>,
    class: &Classification,
    is_sudo: bool,
) -> (String, Option<String>, Vec<String>) {
    let title = if req.is_send_input {
        "type into a shell".to_string()
    } else {
        "run a command".to_string()
    };
    let where_label = req.shell_label.clone().or_else(|| req.host.map(Into::into));
    let mut lines = vec![req.cmd.to_string()];
    if req.background {
        lines.push("wait: false — runs in a dedicated shell".to_string());
    }
    if req.interactive {
        lines.push("launch — keeps the shell, nothing waits for it".to_string());
    }
    if is_sudo {
        lines.push("runs as root (sudo)".to_string());
    }
    match class {
        Classification::RemoteShell { host } => {
            lines.push(format!("on configured host {host}"));
        }
        Classification::NewHost { host } => {
            lines.push(format!("{host} is not a configured host"));
        }
        Classification::UserShell { shell } => {
            lines.push(format!("your own shell {shell}"));
        }
        _ => {}
    }
    (title, where_label, lines)
}

/// A call's classification: the user's own shell first (always asked),
/// then a command leaving the chat sandbox (`sandbox_escape`), then the
/// destination and origin rule. Pure.
pub(super) fn classify_request(
    req: &ApprovalRequest<'_>,
    is_ghost: bool,
    known_hosts: &[String],
) -> Classification {
    match req.user_shell {
        Some(shell) => Classification::UserShell {
            shell: shell.to_string(),
        },
        None if req.escape => Classification::EscapeHatch,
        None => crate::ipc::classify(req.host, is_ghost, known_hosts),
    }
}

/// Ask the gate about one non-ghost call. The ghost decisions have already
/// been made (or there is no ghost); `human` is the turn's no-human signal.
pub(super) async fn ask_command_gate<C: ToolClient>(
    req: &ApprovalRequest<'_>,
    known_hosts: &[String],
    is_ghost: bool,
    human: bool,
    sessions: &SessionStore,
    client: &mut C,
) -> anyhow::Result<Result<usize, super::ToolCallOutcome>> {
    use super::ToolCallOutcome;
    let class = classify_request(req, is_ghost, known_hosts);
    let is_sudo = req
        .sudo
        .unwrap_or_else(|| crate::daemon::utils::command_has_sudo(req.cmd));
    let (title, where_label, lines) = command_panel(req, &class, is_sudo);
    let command = (!req.is_send_input).then_some(req.cmd);
    let call = GateCall {
        id: req.id.to_string(),
        tool: if req.is_send_input {
            "send_input".to_string()
        } else {
            "run_terminal_command".to_string()
        },
        session_id: req.session_id.map(str::to_string),
        request: gate_request_for(&class, is_sudo, command),
        title,
        where_label,
        lines,
        diff: None,
        subject: req.cmd.to_string(),
        human,
    };
    match run_gate(&approvals_config(), sessions, &call, client).await? {
        GateOutcome::Approved(by) => {
            let source = match by {
                crate::daemon::approval::ask::ApprovedBy::Config => "config",
                crate::daemon::approval::ask::ApprovedBy::Session => "session",
                crate::daemon::approval::ask::ApprovedBy::User => "user",
                crate::daemon::approval::ask::ApprovedBy::Safe => "safe",
                crate::daemon::approval::ask::ApprovedBy::Yolo => "yolo",
            };
            log::info!("{}", approval_log_line(req.background, "approved", req.cmd));
            if req.background {
                crate::daemon::stats::inc_commands_bg_approved();
            } else {
                crate::daemon::stats::inc_commands_fg_approved();
            }
            log_approval(req, "approved", Some(source));
            let cmd_id = crate::daemon::stats::start_command(req.cmd, mode(req.background));
            if req.cmd.contains(".daemoneye/scripts/") {
                crate::daemon::stats::inc_scripts_executed();
            }
            Ok(Ok(cmd_id))
        }
        GateOutcome::Refused(text) => {
            if req.background {
                crate::daemon::stats::inc_commands_bg_denied();
            } else {
                crate::daemon::stats::inc_commands_fg_denied();
            }
            log_approval(req, "denied", None);
            log::info!("{}", approval_log_line(req.background, "denied", req.cmd));
            crate::daemon::utils::log_command(
                req.session_id,
                mode(req.background),
                "",
                req.cmd,
                "denied",
                "",
            );
            Ok(Err(ToolCallOutcome::Result(text)))
        }
        GateOutcome::Redirect(text) => {
            log::info!(
                "{} command redirected by user message: {}",
                mode(req.background),
                req.cmd
            );
            log_approval(req, "user_message", None);
            Ok(Err(ToolCallOutcome::UserMessage(text)))
        }
    }
}

/// daemon.log line for an approval decision, in 2.0 terms: a command is
/// waited or run with `wait: false`, never "foreground" or "background".
pub(crate) fn approval_log_line(background: bool, decision: &str, cmd: &str) -> String {
    if background {
        format!("command {decision} (wait: false): {cmd}")
    } else {
        format!("command {decision} (waited): {cmd}")
    }
}

fn mode(background: bool) -> &'static str {
    if background {
        "background"
    } else {
        "foreground"
    }
}

/// The executor-side `command_approval` audit event. The gate writes its own
/// `approval` event with the decision and its source; this one keeps the
/// counters-adjacent event every existing consumer reads.
fn log_approval(req: &ApprovalRequest<'_>, decision: &str, source: Option<&str>) {
    let mut fields = serde_json::json!({
        "session": req.session_id.unwrap_or("-"),
        "mode": mode(req.background),
        "cmd": req.cmd,
        "decision": decision,
    });
    if let Some(source) = source
        && let Some(obj) = fields.as_object_mut()
    {
        obj.insert("source".to_string(), serde_json::json!(source));
    }
    crate::daemon::utils::log_event("command_approval", fields);
}

#[cfg(test)]
#[path = "command_gate_tests.rs"]
pub(super) mod tests;
