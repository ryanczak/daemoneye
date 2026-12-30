//! The one approval gate: `decide()` for every gate.
//!
//! `decide()` is pure: given the `[approvals]` config, the session's
//! approval state and one request, it says allow, ask or deny, and why.
//! No I/O, no IPC, no locks, no events — the callers (phase 04a's helper,
//! then phases 05a–05e) own those.

use std::collections::HashMap;
use std::fmt;

use crate::config::approvals::{ApprovalMode, ApprovalsConfig, GateSetting};
use crate::daemon::approval::safe::{NotSafe, classify_command};

/// One gate, one variant per config key, in the README's gate-table order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Gate {
    Commands,
    Sudo,
    RemoteCommands,
    RemoteSudo,
    UserShell,
    NewHosts,
    SandboxEscape,
    FileEdits,
    SudoFileEdits,
    Scripts,
    Runbooks,
    Agents,
    Deletes,
    Schedules,
    GhostSpawn,
    Mcp,
    SandboxShells,
    SandboxRuns,
    SandboxChanges,
    Fit,
    Skills,
    Kits,
    Config,
    Restart,
    Prompts,
    Factory,
}

impl Gate {
    /// Every gate, in table order.
    pub const ALL: [Gate; 26] = [
        Gate::Commands,
        Gate::Sudo,
        Gate::RemoteCommands,
        Gate::RemoteSudo,
        Gate::UserShell,
        Gate::NewHosts,
        Gate::SandboxEscape,
        Gate::FileEdits,
        Gate::SudoFileEdits,
        Gate::Scripts,
        Gate::Runbooks,
        Gate::Agents,
        Gate::Deletes,
        Gate::Schedules,
        Gate::GhostSpawn,
        Gate::Mcp,
        Gate::SandboxShells,
        Gate::SandboxRuns,
        Gate::SandboxChanges,
        Gate::Fit,
        Gate::Skills,
        Gate::Kits,
        Gate::Config,
        Gate::Restart,
        Gate::Prompts,
        Gate::Factory,
    ];

    /// The config key this gate is stored under (equal to `GATE_NAMES`).
    pub fn key(self) -> &'static str {
        match self {
            Gate::Commands => "commands",
            Gate::Sudo => "sudo",
            Gate::RemoteCommands => "remote_commands",
            Gate::RemoteSudo => "remote_sudo",
            Gate::UserShell => "user_shell",
            Gate::NewHosts => "new_hosts",
            Gate::SandboxEscape => "sandbox_escape",
            Gate::FileEdits => "file_edits",
            Gate::SudoFileEdits => "sudo_file_edits",
            Gate::Scripts => "scripts",
            Gate::Runbooks => "runbooks",
            Gate::Agents => "agents",
            Gate::Deletes => "deletes",
            Gate::Schedules => "schedules",
            Gate::GhostSpawn => "ghost_spawn",
            Gate::Mcp => "mcp",
            Gate::SandboxShells => "sandbox_shells",
            Gate::SandboxRuns => "sandbox_runs",
            Gate::SandboxChanges => "sandbox_changes",
            Gate::Fit => "fit",
            Gate::Skills => "skills",
            Gate::Kits => "kits",
            Gate::Config => "config",
            Gate::Restart => "restart",
            Gate::Prompts => "prompts",
            Gate::Factory => "factory",
        }
    }

    /// The gate's setting in `cfg`.
    pub fn setting(self, cfg: &ApprovalsConfig) -> GateSetting {
        match self {
            Gate::Commands => cfg.commands.clone(),
            Gate::Sudo => cfg.sudo.clone(),
            Gate::RemoteCommands => cfg.remote_commands.clone(),
            Gate::RemoteSudo => cfg.remote_sudo.clone(),
            Gate::UserShell => cfg.user_shell.clone(),
            Gate::NewHosts => cfg.new_hosts.clone(),
            Gate::SandboxEscape => cfg.sandbox_escape.clone(),
            Gate::FileEdits => cfg.file_edits.clone(),
            Gate::SudoFileEdits => cfg.sudo_file_edits.clone(),
            Gate::Scripts => cfg.scripts.clone(),
            Gate::Runbooks => cfg.runbooks.clone(),
            Gate::Agents => cfg.agents.clone(),
            Gate::Deletes => cfg.deletes.clone(),
            Gate::Schedules => cfg.schedules.clone(),
            Gate::GhostSpawn => cfg.ghost_spawn.clone(),
            Gate::Mcp => cfg.mcp.clone(),
            Gate::SandboxShells => cfg.sandbox_shells.clone(),
            Gate::SandboxRuns => cfg.sandbox_runs.clone(),
            Gate::SandboxChanges => cfg.sandbox_changes.clone(),
            Gate::Fit => cfg.fit.clone(),
            Gate::Skills => cfg.skills.clone(),
            Gate::Kits => cfg.kits.clone(),
            Gate::Config => cfg.config.clone(),
            Gate::Restart => cfg.restart.clone(),
            Gate::Prompts => cfg.prompts.clone(),
            Gate::Factory => cfg.factory.clone(),
        }
    }

    /// One of the three floor gates: never overridden or YOLO'd, always
    /// asked unless the config denies it — or, for the one gate
    /// [`Gate::session_grantable_floor`] names, already granted for the
    /// session.
    pub fn is_floor(self) -> bool {
        matches!(self, Gate::NewHosts | Gate::SandboxEscape | Gate::Restart)
    }

    /// The one floor gate a person's `[A]` may grant for the session: the
    /// sandbox escape. The prompt still asks every session; a grant covers
    /// only that session's later escapes, and YOLO, an override and a
    /// config `allow` never skip the gate.
    pub fn session_grantable_floor(self) -> bool {
        self == Gate::SandboxEscape
    }

    /// False for the gates whose README `[A]` scope is "none" — a grant of
    /// the whole gate would approve something no single prompt asked about.
    /// The sandbox escape is a floor gate but grants for the session, via
    /// [`Gate::session_grantable_floor`].
    pub fn grantable(self) -> bool {
        self.session_grantable_floor()
            || !matches!(
                self,
                Gate::UserShell
                    | Gate::NewHosts
                    | Gate::SudoFileEdits
                    | Gate::SandboxRuns
                    | Gate::SandboxChanges
                    | Gate::Fit
                    | Gate::Skills
                    | Gate::Kits
                    | Gate::Config
                    | Gate::Restart
                    | Gate::Prompts
                    | Gate::Factory
            )
    }
}

/// True when the dotted config key path touches the `[approvals]` section:
/// `approvals` itself, or anything under `approvals.` / `approvals[`.
pub fn touches_approvals(key_path: &str) -> bool {
    key_path == "approvals"
        || key_path.starts_with("approvals.")
        || key_path.starts_with("approvals[")
}

/// One request to the gate: which gate, what it is aimed at, and the text
/// the safe mode needs.
#[derive(Debug, Clone)]
pub struct GateRequest {
    /// The gate the request goes through.
    pub gate: Gate,
    /// The host, path, name, server/tool or profile a grant is keyed on;
    /// `None` for a whole-gate request.
    pub scope: Option<String>,
    /// The command text, read only when the gate's mode is `safe`.
    pub command: Option<String>,
    /// The config key paths a config edit touches, read only for
    /// `Gate::Config`.
    pub key_paths: Vec<String>,
    /// An allow the config states outside `[approvals]` (an MCP server's
    /// `auto_approve` entry); read at the allow step, so `deny`, the floor
    /// and a session ask-override still win.
    pub preapproved: bool,
}

impl GateRequest {
    /// A whole-gate request, no scope and no command.
    pub fn new(gate: Gate) -> Self {
        GateRequest {
            gate,
            scope: None,
            command: None,
            key_paths: Vec::new(),
            preapproved: false,
        }
    }

    /// A request for one scope.
    pub fn scoped(gate: Gate, scope: impl Into<String>) -> Self {
        let mut req = GateRequest::new(gate);
        req.scope = Some(scope.into());
        req
    }
}

/// Why a grant or override was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The gate's README `[A]` scope is "none": there is nothing a grant of
    /// the gate would cover.
    NotGrantable(Gate),
    /// A floor gate: its decisions are never pre-made by the session.
    Floor(Gate),
    /// A gate the config sets to `deny` cannot be overridden to `allow`.
    ConfigDenies(Gate),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::NotGrantable(gate) => {
                write!(f, "{} cannot be granted: its scope is \"none\"", gate.key())
            }
            Refusal::Floor(gate) => {
                write!(
                    f,
                    "{} is a floor gate: it is always asked, never granted or overridden",
                    gate.key()
                )
            }
            Refusal::ConfigDenies(gate) => {
                write!(
                    f,
                    "{} is set to \"deny\" in the config: it cannot be overridden to allow",
                    gate.key()
                )
            }
        }
    }
}

impl std::error::Error for Refusal {}

/// A session override of one gate's mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Override {
    /// Skip the prompt for this gate for the rest of the session.
    Allow,
    /// Ask every call of this gate, even where the config allows.
    Ask,
}

/// The session's approval state: grants, overrides and YOLO, in memory.
#[derive(Debug, Clone, Default)]
pub struct SessionGrants {
    grants: HashMap<Gate, Vec<Option<String>>>,
    overrides: HashMap<Gate, Override>,
    yolo: Option<bool>,
}

impl SessionGrants {
    /// Record a grant of `gate`, whole-gate when `scope` is `None`. Refused
    /// on a gate that is not `grantable()`.
    pub fn grant(&mut self, gate: Gate, scope: Option<String>) -> Result<(), Refusal> {
        if !gate.grantable() {
            return Err(Refusal::NotGrantable(gate));
        }
        self.grants.entry(gate).or_default().push(scope);
        Ok(())
    }

    /// True when a grant of `gate` covers `scope`: a whole-gate grant
    /// covers every scope, a scoped grant only its own.
    fn covers(&self, gate: Gate, scope: Option<&str>) -> bool {
        self.grants.get(&gate).is_some_and(|scopes| {
            scopes.iter().any(|s| match s.as_deref() {
                Some(granted) => Some(granted) == scope,
                None => true,
            })
        })
    }

    /// Override `gate`'s mode for this session. Refused on a floor gate,
    /// and refused to allow a gate the config sets to `deny`.
    pub fn set_override(
        &mut self,
        cfg: &ApprovalsConfig,
        gate: Gate,
        mode: Override,
    ) -> Result<(), Refusal> {
        if gate.is_floor() {
            return Err(Refusal::Floor(gate));
        }
        if mode == Override::Allow && gate.setting(cfg).mode() == ApprovalMode::Deny {
            return Err(Refusal::ConfigDenies(gate));
        }
        self.overrides.insert(gate, mode);
        Ok(())
    }

    /// Set this session's YOLO, independent of `cfg.yolo`.
    pub fn set_yolo(&mut self, on: bool) {
        self.yolo = Some(on);
    }

    /// Clear one gate's grants and override.
    pub fn revoke(&mut self, gate: Gate) {
        self.grants.remove(&gate);
        self.overrides.remove(&gate);
    }

    /// Clear everything: every gate's grants and overrides, and YOLO back
    /// to unset.
    pub fn revoke_all(&mut self) {
        self.grants.clear();
        self.overrides.clear();
        self.yolo = None;
    }

    /// The scopes granted `gate`, in grant order: `None` for a whole-gate
    /// grant, `Some(name)` for a scoped one.
    pub fn scopes(&self, gate: Gate) -> Vec<Option<String>> {
        self.grants.get(&gate).cloned().unwrap_or_default()
    }

    /// The session's override of `gate`, if any.
    pub fn override_of(&self, gate: Gate) -> Option<Override> {
        self.overrides.get(&gate).copied()
    }

    /// The session's YOLO setting, independent of `cfg.yolo`.
    pub fn yolo_setting(&self) -> Option<bool> {
        self.yolo
    }

    /// Whether YOLO is in effect for this session: the session's setting,
    /// else `cfg.yolo`.
    pub fn yolo_effective(&self, cfg: &ApprovalsConfig) -> bool {
        self.yolo.unwrap_or(cfg.yolo)
    }
}

/// What the gate decided, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Run without asking. The source is written to the audit event.
    Allow(AllowSource),
    /// Ask the user.
    Ask {
        /// True when the request sits on the approval floor: never granted,
        /// overridden or YOLO'd.
        floor: bool,
        /// The classifier's reason, when the gate's mode is `safe` and the
        /// command was not safe.
        not_safe: Option<NotSafe>,
    },
    /// Refuse without asking.
    Deny,
}

/// Where an allow came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllowSource {
    /// The `[approvals]` config set the gate to `allow`.
    Config,
    /// A session grant or override.
    Session,
    /// The gate's mode is `safe` and the classifier called the command
    /// read-only.
    Safe,
    /// YOLO is in effect.
    Yolo,
}

/// Decide one request, applying the README's precedence. The first rule
/// that applies wins:
///
/// 1. the config mode is `deny`;
/// 2. the request is on the floor;
/// 3. a session override;
/// 4. a session grant covering the request;
/// 5. the config mode is `allow`;
/// 6. the config mode is `safe` and the command classifies safe;
/// 7. YOLO is in effect;
/// 8. otherwise ask.
pub fn decide(cfg: &ApprovalsConfig, session: &SessionGrants, req: &GateRequest) -> Decision {
    let gate = req.gate;
    let mode = gate.setting(cfg).mode();

    if mode == ApprovalMode::Deny {
        return Decision::Deny;
    }

    let on_floor = gate.is_floor()
        || (gate == Gate::Config && req.key_paths.iter().any(|p| touches_approvals(p)));
    if on_floor {
        // The one session-grantable floor gate a person granted for the
        // session is allowed before the floor's ask; the grant is refused
        // anywhere but a person's `[A]`, and `deny` already returned.
        if gate.session_grantable_floor() && session.covers(gate, req.scope.as_deref()) {
            return Decision::Allow(AllowSource::Session);
        }
        return Decision::Ask {
            floor: true,
            not_safe: None,
        };
    }

    if let Some(&mode) = session.overrides.get(&gate) {
        return match mode {
            Override::Allow => Decision::Allow(AllowSource::Session),
            Override::Ask => Decision::Ask {
                floor: false,
                not_safe: None,
            },
        };
    }
    if session.covers(gate, req.scope.as_deref()) {
        return Decision::Allow(AllowSource::Session);
    }

    if mode == ApprovalMode::Allow || req.preapproved {
        return Decision::Allow(AllowSource::Config);
    }

    if mode == ApprovalMode::Safe
        && let Some(cmd) = &req.command
    {
        match classify_command(cmd, &cfg.safe_commands.add, &cfg.safe_commands.remove) {
            Ok(()) => return Decision::Allow(AllowSource::Safe),
            Err(reason) => {
                return if session.yolo_effective(cfg) {
                    Decision::Allow(AllowSource::Yolo)
                } else {
                    Decision::Ask {
                        floor: false,
                        not_safe: Some(reason),
                    }
                };
            }
        }
    }

    if session.yolo_effective(cfg) {
        return Decision::Allow(AllowSource::Yolo);
    }

    Decision::Ask {
        floor: false,
        not_safe: None,
    }
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
