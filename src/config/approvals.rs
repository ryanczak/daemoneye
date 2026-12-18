//! Config section: `[approvals]`.

use serde::{Deserialize, Serialize};

use super::diagnostic::{Diagnostic, KeyPath, Severity};

/// Default approval mode for every action DaemonEye can ask about, one key
/// per gate.
///
/// Each gate takes `"allow"` (skip the prompt for that class from the moment
/// a new session opens), `"ask"` (the default: the user decides every call)
/// or `"deny"` (refuse without asking). `commands` and `remote_commands`
/// also take `"safe"`, which auto-approves only what the read-only command
/// classifier calls safe, adjusted by `safe_commands`. The legacy boolean
/// form still loads — `true` meaning `"allow"`, `false` meaning `"ask"` —
/// with a warning naming the string to write. `allow` on a floor gate
/// (`new_hosts`, `sandbox_escape`, `restart`) is a load error: a floor gate
/// takes only `"ask"` or `"deny"`.
///
/// `yolo`, `deny` and `safe` take effect as the gates move to the policy
/// engine in M51; until then only `commands`, `sudo`, `scripts`, `runbooks`
/// and `file_edits` set as `"allow"` skip a prompt, and everything else
/// still asks exactly as it did.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ApprovalsConfig {
    /// `run_terminal_command` on the daemon host, non-sudo (foreground and
    /// `wait: false`).
    #[serde(default = "default_gate_allow")]
    pub commands: GateSetting,
    /// Sudo commands on the daemon host.
    #[serde(default = "default_gate_ask")]
    pub sudo: GateSetting,
    /// Non-sudo commands on a configured `[hosts.*]` host.
    #[serde(default = "default_gate_ask")]
    pub remote_commands: GateSetting,
    /// Sudo commands on a configured host.
    #[serde(default = "default_gate_ask")]
    pub remote_sudo: GateSetting,
    /// A command or `send_input` into the user's own `/shell` shell.
    #[serde(default = "default_gate_ask")]
    pub user_shell: GateSetting,
    /// A command to an unconfigured destination.
    #[serde(default = "default_gate_ask")]
    pub new_hosts: GateSetting,
    /// A ghost reaching outside its sandbox.
    #[serde(default = "default_gate_ask")]
    pub sandbox_escape: GateSetting,
    /// `edit_file` (every operation, local or `host`), not sudo, not config.
    #[serde(default = "default_gate_ask")]
    pub file_edits: GateSetting,
    /// `edit_file` with `sudo: true`.
    #[serde(default = "default_gate_ask")]
    pub sudo_file_edits: GateSetting,
    /// `write_script`.
    #[serde(default = "default_gate_ask")]
    pub scripts: GateSetting,
    /// `write_runbook`.
    #[serde(default = "default_gate_ask")]
    pub runbooks: GateSetting,
    /// `create_agent`.
    #[serde(default = "default_gate_ask")]
    pub agents: GateSetting,
    /// `delete_script`, `delete_runbook`, `delete_agent`.
    #[serde(default = "default_gate_ask")]
    pub deletes: GateSetting,
    /// `schedule_command`, `update_schedule`, `cancel_schedule`,
    /// `delete_schedule`.
    #[serde(default = "default_gate_ask")]
    pub schedules: GateSetting,
    /// `spawn_ghost_shell` from chat.
    #[serde(default = "default_gate_ask")]
    pub ghost_spawn: GateSetting,
    /// MCP tool calls (`[mcp.servers.<n>] auto_approve` stays as a per-tool
    /// `allow`).
    #[serde(default = "default_gate_ask")]
    pub mcp: GateSetting,
    /// `open_shell` with `sandbox`.
    #[serde(default = "default_gate_ask")]
    pub sandbox_shells: GateSetting,
    /// `run_sandbox`.
    #[serde(default = "default_gate_ask")]
    pub sandbox_runs: GateSetting,
    /// `publish_port`, `unpublish_port`, `save_template`.
    #[serde(default = "default_gate_ask")]
    pub sandbox_changes: GateSetting,
    /// `trial_sandbox` (first trial of a target), `apply_sandbox_fit`.
    #[serde(default = "default_gate_ask")]
    pub fit: GateSetting,
    /// `install_skill`, `update_skill`, `remove_skill`, `write_skill`.
    #[serde(default = "default_gate_ask")]
    pub skills: GateSetting,
    /// `write_kit`, `delete_kit`.
    #[serde(default = "default_gate_ask")]
    pub kits: GateSetting,
    /// `set_config`, `unset_config`, `set_config_secret`'s file plan, config
    /// edits.
    #[serde(default = "default_gate_ask")]
    pub config: GateSetting,
    /// `restart_daemon`.
    #[serde(default = "default_gate_ask")]
    pub restart: GateSetting,
    /// Approve every gate set to `"ask"` without prompting (the floor gates
    /// stay asked, and `deny` still refuses). Takes effect when the gates
    /// move to the policy engine in M51. Default: `false`.
    #[serde(default)]
    pub yolo: bool,
    /// Commands added to and removed from the read-only safe-command
    /// classifier (`add` wins nothing over `remove`: an entry in `remove`
    /// is never safe). Entries that are empty or contain `/` are ignored.
    #[serde(default)]
    pub safe_commands: SafeCommandsConfig,
    /// Ghost shells: allow non-sudo commands without requiring the script to
    /// be listed in `auto_approve_scripts`.  Can also be set per-runbook via
    /// the `auto_approve_commands: true` frontmatter field.  Default: `false`.
    #[serde(default)]
    pub ghost_commands: bool,
}

/// The 24 gate keys, in the README's gate-table order.
pub const GATE_NAMES: [&str; 24] = [
    "commands",
    "sudo",
    "remote_commands",
    "remote_sudo",
    "user_shell",
    "new_hosts",
    "sandbox_escape",
    "file_edits",
    "sudo_file_edits",
    "scripts",
    "runbooks",
    "agents",
    "deletes",
    "schedules",
    "ghost_spawn",
    "mcp",
    "sandbox_shells",
    "sandbox_runs",
    "sandbox_changes",
    "fit",
    "skills",
    "kits",
    "config",
    "restart",
];

/// The gates that also take `"safe"`.
const SAFE_GATES: [&str; 2] = ["commands", "remote_commands"];

/// The floor gates: `allow` is refused, they take only `"ask"` or `"deny"`.
const FLOOR_GATES: [&str; 3] = ["new_hosts", "sandbox_escape", "restart"];

fn default_gate_allow() -> GateSetting {
    GateSetting::new(ApprovalMode::Allow)
}

fn default_gate_ask() -> GateSetting {
    GateSetting::new(ApprovalMode::Ask)
}

impl Default for ApprovalsConfig {
    fn default() -> Self {
        Self {
            commands: default_gate_allow(),
            sudo: default_gate_ask(),
            remote_commands: default_gate_ask(),
            remote_sudo: default_gate_ask(),
            user_shell: default_gate_ask(),
            new_hosts: default_gate_ask(),
            sandbox_escape: default_gate_ask(),
            file_edits: default_gate_ask(),
            sudo_file_edits: default_gate_ask(),
            scripts: default_gate_ask(),
            runbooks: default_gate_ask(),
            agents: default_gate_ask(),
            deletes: default_gate_ask(),
            schedules: default_gate_ask(),
            ghost_spawn: default_gate_ask(),
            mcp: default_gate_ask(),
            sandbox_shells: default_gate_ask(),
            sandbox_runs: default_gate_ask(),
            sandbox_changes: default_gate_ask(),
            fit: default_gate_ask(),
            skills: default_gate_ask(),
            kits: default_gate_ask(),
            config: default_gate_ask(),
            restart: default_gate_ask(),
            yolo: false,
            safe_commands: SafeCommandsConfig::default(),
            ghost_commands: false,
        }
    }
}

/// Commands added to and removed from the read-only safe-command classifier.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct SafeCommandsConfig {
    /// Commands (one or more words each) that are safe with any arguments,
    /// on top of the built-in table. Default: none.
    #[serde(default)]
    pub add: Vec<String>,
    /// Commands or `command subcommand` prefixes taken out of the safe set;
    /// `remove` wins over `add` and over the built-in table. Default: none.
    #[serde(default)]
    pub remove: Vec<String>,
}

/// One gate's mode: `"allow"`, `"ask"`, `"deny"` — or, for `commands` and
/// `remote_commands`, `"safe"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalMode {
    /// Skip the prompt for this gate.
    Allow,
    /// The user decides every call.
    Ask,
    /// Refuse without asking.
    Deny,
    /// Auto-approve only what the read-only classifier calls safe.
    Safe,
}

impl ApprovalMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ApprovalMode::Allow => "allow",
            ApprovalMode::Ask => "ask",
            ApprovalMode::Deny => "deny",
            ApprovalMode::Safe => "safe",
        }
    }
}

/// One gate's configured setting: its mode, plus whether it was written as
/// the legacy boolean form, which it keeps when serialized.
#[derive(Debug, Clone, PartialEq)]
pub struct GateSetting {
    mode: ApprovalMode,
    boolean: Option<bool>,
}

impl GateSetting {
    pub fn new(mode: ApprovalMode) -> Self {
        GateSetting {
            mode,
            boolean: None,
        }
    }

    /// The legacy boolean form: `true` means `allow`, `false` means `ask`.
    pub fn from_legacy(value: bool) -> Self {
        GateSetting {
            mode: if value {
                ApprovalMode::Allow
            } else {
                ApprovalMode::Ask
            },
            boolean: Some(value),
        }
    }

    pub fn mode(&self) -> ApprovalMode {
        self.mode
    }

    /// `Some(true)` / `Some(false)` when the setting was read as the legacy
    /// boolean form.
    fn boolean_form(&self) -> Option<bool> {
        self.boolean
    }
}

impl From<bool> for GateSetting {
    fn from(value: bool) -> Self {
        GateSetting::from_legacy(value)
    }
}

impl Serialize for GateSetting {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.boolean {
            Some(value) => serializer.serialize_bool(value),
            None => serializer.serialize_str(self.mode.as_str()),
        }
    }
}

impl<'de> Deserialize<'de> for GateSetting {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct GateVisitor;

        impl serde::de::Visitor<'_> for GateVisitor {
            type Value = GateSetting;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(
                    "a gate mode: \"allow\", \"ask\", \"deny\" or \"safe\" — or a \
                     boolean, the legacy form",
                )
            }

            fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<GateSetting, E> {
                Ok(GateSetting {
                    mode: if value {
                        ApprovalMode::Allow
                    } else {
                        ApprovalMode::Ask
                    },
                    boolean: Some(value),
                })
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<GateSetting, E> {
                match value {
                    "allow" => Ok(GateSetting::new(ApprovalMode::Allow)),
                    "ask" => Ok(GateSetting::new(ApprovalMode::Ask)),
                    "deny" => Ok(GateSetting::new(ApprovalMode::Deny)),
                    "safe" => Ok(GateSetting::new(ApprovalMode::Safe)),
                    other => Err(E::custom(format!(
                        "unknown gate mode \"{other}\" — expected \"allow\", \"ask\", \
                         \"deny\" or \"safe\""
                    ))),
                }
            }
        }

        deserializer.deserialize_any(GateVisitor)
    }
}

impl schemars::JsonSchema for GateSetting {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "GateSetting".into()
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "A gate's mode: \"allow\" (skip the prompt), \"ask\" \
                            (the user decides every call), \"deny\" (refuse without \
                            asking) — or \"safe\" on commands and remote_commands only, \
                            which auto-approves what the read-only classifier calls \
                            safe. The legacy boolean form still loads: true means \
                            \"allow\", false means \"ask\".",
            "oneOf": [
                { "type": "string", "enum": ["allow", "ask", "deny", "safe"] },
                { "type": "boolean" }
            ]
        })
    }
}

impl ApprovalsConfig {
    /// Every gate's key name and setting, in the README's gate-table order.
    pub fn gates(&self) -> Vec<(&'static str, &GateSetting)> {
        let Self {
            commands,
            sudo,
            remote_commands,
            remote_sudo,
            user_shell,
            new_hosts,
            sandbox_escape,
            file_edits,
            sudo_file_edits,
            scripts,
            runbooks,
            agents,
            deletes,
            schedules,
            ghost_spawn,
            mcp,
            sandbox_shells,
            sandbox_runs,
            sandbox_changes,
            fit,
            skills,
            kits,
            config,
            restart,
            ..
        } = self;
        vec![
            ("commands", commands),
            ("sudo", sudo),
            ("remote_commands", remote_commands),
            ("remote_sudo", remote_sudo),
            ("user_shell", user_shell),
            ("new_hosts", new_hosts),
            ("sandbox_escape", sandbox_escape),
            ("file_edits", file_edits),
            ("sudo_file_edits", sudo_file_edits),
            ("scripts", scripts),
            ("runbooks", runbooks),
            ("agents", agents),
            ("deletes", deletes),
            ("schedules", schedules),
            ("ghost_spawn", ghost_spawn),
            ("mcp", mcp),
            ("sandbox_shells", sandbox_shells),
            ("sandbox_runs", sandbox_runs),
            ("sandbox_changes", sandbox_changes),
            ("fit", fit),
            ("skills", skills),
            ("kits", kits),
            ("config", config),
            ("restart", restart),
        ]
    }

    /// Every gate's key name and setting, mutably, in the same order as
    /// [`ApprovalsConfig::gates`].
    pub fn gates_mut(&mut self) -> Vec<(&'static str, &mut GateSetting)> {
        let Self {
            commands,
            sudo,
            remote_commands,
            remote_sudo,
            user_shell,
            new_hosts,
            sandbox_escape,
            file_edits,
            sudo_file_edits,
            scripts,
            runbooks,
            agents,
            deletes,
            schedules,
            ghost_spawn,
            mcp,
            sandbox_shells,
            sandbox_runs,
            sandbox_changes,
            fit,
            skills,
            kits,
            config,
            restart,
            ..
        } = self;
        vec![
            ("commands", commands),
            ("sudo", sudo),
            ("remote_commands", remote_commands),
            ("remote_sudo", remote_sudo),
            ("user_shell", user_shell),
            ("new_hosts", new_hosts),
            ("sandbox_escape", sandbox_escape),
            ("file_edits", file_edits),
            ("sudo_file_edits", sudo_file_edits),
            ("scripts", scripts),
            ("runbooks", runbooks),
            ("agents", agents),
            ("deletes", deletes),
            ("schedules", schedules),
            ("ghost_spawn", ghost_spawn),
            ("mcp", mcp),
            ("sandbox_shells", sandbox_shells),
            ("sandbox_runs", sandbox_runs),
            ("sandbox_changes", sandbox_changes),
            ("fit", fit),
            ("skills", skills),
            ("kits", kits),
            ("config", config),
            ("restart", restart),
        ]
    }

    /// Every diagnostic for the `[approvals]` section, in gate-table order
    /// then `safe_commands` order. A legacy boolean warns; `"safe"` outside
    /// the two command gates and `allow` on a floor gate refuse the load.
    pub fn diagnostics(&self, file: &str) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        for (name, gate) in self.gates() {
            let path = KeyPath::new().key("approvals").key(name);
            if let Some(value) = gate.boolean_form() {
                let replacement = if value { "allow" } else { "ask" };
                out.push(Diagnostic::new(
                    Severity::Warning,
                    path.clone(),
                    file,
                    format!(
                        "[approvals] {name} = {value} is the legacy boolean form — \
                         write \"{replacement}\" instead"
                    ),
                ));
            }
            match gate.mode() {
                ApprovalMode::Safe if !SAFE_GATES.contains(&name) => out.push(Diagnostic::new(
                    Severity::Error,
                    path,
                    file,
                    format!(
                        "[approvals] {name} = \"safe\" is not valid here — \"safe\" \
                         applies only to approvals.commands and \
                         approvals.remote_commands"
                    ),
                )),
                ApprovalMode::Allow if FLOOR_GATES.contains(&name) => {
                    out.push(Diagnostic::new(
                        Severity::Error,
                        path,
                        file,
                        format!(
                            "[approvals] {name} = \"allow\" — a floor gate takes only \
                             \"ask\" or \"deny\""
                        ),
                    ));
                }
                _ => {}
            }
        }
        for (key, entries) in [
            ("add", &self.safe_commands.add),
            ("remove", &self.safe_commands.remove),
        ] {
            for (i, entry) in entries.iter().enumerate() {
                let reason = if entry.trim().is_empty() {
                    "is empty".to_string()
                } else if entry.contains('/') {
                    "contains \"/\"".to_string()
                } else {
                    continue;
                };
                let path = KeyPath::new()
                    .key("approvals")
                    .key("safe_commands")
                    .key(key)
                    .index(i);
                out.push(Diagnostic::new(
                    Severity::Warning,
                    path,
                    file,
                    format!(
                        "[approvals] safe_commands.{key}[{i}] {reason} — the \
                         safe-command classifier ignores it"
                    ),
                ));
            }
        }
        out
    }
}

#[cfg(test)]
#[path = "approvals_tests.rs"]
mod tests;
