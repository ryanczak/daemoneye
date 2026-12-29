//! The payload structs `Request` and `Response` carry: container, pane,
//! schedule, script, shell, log, ghost, limits, runbook and session summaries.

use super::*;

/// What kind of approval an `ApprovalPrompt` is asking for, so the client can
/// render the stakes rather than showing every command identically.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum Classification {
    /// An ordinary command on the daemon host.
    #[default]
    Command,
    /// A command on a configured `[hosts.<name>]` host.
    RemoteShell { host: String },
    /// A command naming a host that `[hosts]` does not configure.
    NewHost { host: String },
    /// A ghost shell reaching outside its sandbox, or a chat command in a
    /// host shell while chat sandboxing is on.
    EscapeHatch,
    /// A command or input aimed at a shell the user opened with `/shell`.
    /// Always asked: no session grant covers the user's own shell.
    UserShell { shell: String },
}

/// Classify a tool-call approval from its destination and origin — pure, so
/// the classifier is unit-testable with no config on disk.
///
/// The rules, in order:
/// 1. a ghost reaching a shell is the escape-hatch case, whatever the host —
///    it outranks the host question;
/// 2. no host, or `"local"` in any case, is an ordinary command on the daemon
///    host (`HostId::parse` maps `"local"` to `HostId::Local`; this matches
///    it rather than diverging);
/// 3. a name `[hosts]` configures is a remote shell;
/// 4. anything else is a new host.
pub fn classify(host: Option<&str>, is_ghost: bool, known_hosts: &[String]) -> Classification {
    if is_ghost {
        return Classification::EscapeHatch;
    }
    let named = match host {
        None => return Classification::Command,
        Some(name) if crate::host::HostId::is_local_spelling(name) => {
            return Classification::Command;
        }
        Some(name) => name,
    };
    if known_hosts.iter().any(|k| k == named) {
        Classification::RemoteShell {
            host: named.to_string(),
        }
    } else {
        Classification::NewHost {
            host: named.to_string(),
        }
    }
}

/// One sbx sandbox this daemon owns, as `daemoneye status` lists it. The
/// type kept its docker-era name; the fields are filled by
/// `sbx_lifecycle::sandbox_rows` from `sbx ls --json`.
/// A key waiting for a restart, as the running daemon holds it
/// (`Response::ConfigRunning`): `path` in `config show`'s form, `value` the
/// running value as inline TOML with a secret masked, `None` when the
/// running config does not set it.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct RunningValue {
    pub path: String,
    pub value: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct ContainerInfo {
    /// The sandbox name: `de-ghost-<id>` or `de-chat-<id>`.
    pub id: String,
    /// The sandbox's status as sbx reports it.
    pub state: String,
    /// Always `"shell"` under sbx, and no renderer prints it. Kept because it
    /// is wire format: dropping it would break an older client reading a
    /// newer daemon's status reply.
    pub image: String,
    /// The owning session or job id: the sandbox name after its `de-ghost-`
    /// or `de-chat-` prefix.
    pub session: Option<String>,
    /// True for a ghost run's sandbox (the `de-ghost-` prefix).
    pub is_ghost: bool,
}

/// One secret sbx has stored for a scope the daemon shows in `sandbox
/// status`. There is no value field on purpose: sbx's `secret` field leaks a
/// custom value's first six characters, and nothing may read or carry one.
/// Plain data: `ipc` (L2) cannot name `shell` (L4), so this is its own
/// struct, not `shell::sbx::StoredSecret`.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct SecretInfo {
    /// The scope it is stored under: `"global"` or a sandbox name.
    pub scope: String,
    /// `"service"` or `"custom"`.
    pub kind: String,
    /// A service secret's name, or a custom secret's env var.
    pub name: String,
    /// A custom secret's bound hosts; empty for a service secret.
    pub targets: Vec<String>,
}

/// Sandbox health plus the containers it owns, returned by
/// `Request::ContainerStatus`.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct ContainerStatusReport {
    /// `[sandbox] enabled`. When false the rest is reported, not enforced.
    pub enabled: bool,
    pub runtime_ok: bool,
    /// Version string when reachable; the operator-facing reason when not.
    pub runtime_detail: String,
    /// Live image id vs the lockfile, already rendered for display.
    pub image_detail: String,
    pub containers: Vec<ContainerInfo>,
    /// The daemon's scoped secrets plus the global ones — names and scopes,
    /// never a value. Defaulted so an older client still reads a newer
    /// daemon's frame (no protocol bump).
    #[serde(default)]
    pub secrets: Vec<SecretInfo>,
    /// The cloud side, when this daemon has cloud sandboxes (its ledger) or
    /// a cloud profile: `sbx cloud ok` or the reason cloud is unusable.
    /// `None` makes no cloud call. Defaulted: no protocol bump.
    #[serde(default)]
    pub cloud_detail: Option<String>,
}

/// One PTY shell the daemon runs, as the client sees it (M23).
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct ShellInfo {
    /// `s3`.
    pub id: String,
    /// `"local"` or the configured host name (`HostId::as_str()`).
    pub host: String,
    /// The owner's key (`Owner::key()`), e.g. `chat:<session>` or `ghost:<job>`.
    pub owner: String,
    pub started_unix: u64,
    pub dedicated: bool,
    /// `Some` once the shell's host has been seen dead.
    pub exited_unix: Option<u64>,
    /// The most recent command recorded in the shell's index, if any.
    pub last_command: Option<String>,
    /// What holds the shell's foreground, as the daemon last observed it —
    /// the `Display` of its `last_foreground`, or `running <cmd>` when an
    /// in-flight command started later. `None` when nothing was observed.
    #[serde(default)]
    pub foreground: Option<String>,
    /// The last readable line of the shell's latest recorded command output,
    /// masked and cut to 120 characters. `None` when there is none.
    #[serde(default)]
    pub last_line: Option<String>,
    /// The shell's OSC 7501 program-status records, rendered through
    /// `program_line` (masked and escaped). Empty when the shell's host holds
    /// none, or when the reply came from a daemon older than the field.
    #[serde(default)]
    pub programs: Vec<String>,
    /// The sbx sandbox the shell's child runs in (`de-shell-…`), or `None`
    /// for a shell on a host itself.
    #[serde(default)]
    pub sandbox: Option<String>,
    /// The `[sandbox.profile.<name>]` a sandbox shell was opened from, when
    /// the record or its sidecar names one.
    #[serde(default)]
    pub profile: Option<String>,
    /// Where the shell runs, as the daemon labels it: a sandbox shell reads
    /// `user@sbx-<profile>:sN`, a local shell `user@<host>:sN`, and a shell
    /// on a configured host the host's label. `None` from an older daemon.
    #[serde(default)]
    pub where_label: Option<String>,
}

/// One shell recording on disk, as `/logs` lists it (M23).
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct ShellLogInfo {
    /// The log id, `s3-1788470000`: the shell id plus its start time.
    pub id: String,
    pub started_unix: u64,
    /// The owner's key (`chat:<session>`, `ghost:<job>`), when the recording's
    /// command index carries one.
    pub owner: Option<String>,
    /// `"local"` or the host name, when the command index carries one.
    pub host: Option<String>,
    /// How many commands the index holds; `None` when there is no readable
    /// index (which is not the same as 0).
    pub commands: Option<usize>,
    /// The first recorded command, masked.
    pub first_command: Option<String>,
}

/// One output event of a shell recording: its time since the recording
/// started, in seconds, and the text the shell wrote (M23).
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct LogEvent {
    pub t: f64,
    pub data: String,
}

/// One recorded command in a shell recording (M23): `event` is the index in
/// `ShellLog.events` where the command begins — the output event right after
/// it was typed, so the prompt and the command line are in view.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct LogCommand {
    pub event: usize,
    pub command: String,
    pub exit_code: i32,
}

/// Configuration for autonomous Ghost Shells triggered by a runbook.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct GhostConfig {
    /// Whether the AI can operate autonomously in a Ghost Shell.
    pub enabled: bool,
    /// List of script names (in `~/.daemoneye/scripts/`) pre-approved for sudo execution.
    /// Non-sudo commands are always allowed; sudo commands must be listed here and have a
    /// corresponding `/etc/sudoers.d/` `NOPASSWD` entry (via `daemoneye install-sudoers`).
    pub auto_approve_scripts: Vec<String>,
    /// Maximum number of AI turns before the session is forcibly stopped.
    /// `0` means use the daemon default (20).
    pub max_ghost_turns: usize,
    /// Whether to prepend `sudo` when executing pre-approved scripts.
    /// Intended for use with `/etc/sudoers.d/` `NOPASSWD` rules.
    pub run_with_sudo: bool,
    /// Optional SSH destination (e.g. `user@host` or `host`) for remote execution.
    /// When set, approved commands are automatically wrapped in `ssh <target> <cmd>`.
    /// Scripts are resolved to `~/.daemoneye/scripts/<name>` on the remote host.
    /// The AI is instructed not to SSH manually — the policy handles it transparently.
    #[serde(default)]
    pub ssh_target: Option<String>,
    /// Optional model name override (a key from `[models.<name>]` in config).
    /// When set, this ghost shell uses the named model instead of the daemon default.
    /// Falls back to the default model if the name is not found in config.
    #[serde(default)]
    pub model: Option<String>,
    /// Allow the ghost to run non-sudo commands freely without listing them in
    /// `auto_approve_scripts`.  Non-sudo commands are already permitted by the OS
    /// permission boundary; this flag makes that permission explicit in the ghost
    /// shell system prompt and in `/approvals` status output.
    /// Set per-runbook via `auto_approve_commands: true` in frontmatter, or
    /// daemon-wide via `[approvals] ghost_commands = true` in `config.toml`.
    #[serde(default)]
    pub auto_approve_commands: bool,
    /// Whether a ghost may type into a shell whose foreground is a running
    /// program (line mode or TUI), rather than only at its prompt. Set
    /// per-runbook via `allow_tui_input: true` in frontmatter. It widens
    /// **where** a permitted ghost may type, never **whether** it may: the
    /// agent `ToolPolicy` must still explicitly allow `send_input` first.
    /// A paused, exited or unknown shell stays refused either way.
    #[serde(default)]
    pub allow_tui_input: bool,
    /// Name of the agent this ghost shell was spawned from.
    /// Set when a runbook specifies `agent: <name>` or the AI passes an agent
    /// to `spawn_ghost_shell`. Used for logging and audit purposes.
    #[serde(default)]
    pub agent: Option<String>,
    /// The `[sandbox.profile.<name>]` this ghost's sandbox uses. Set from the
    /// runbook's `profile:` frontmatter, else the agent's `sandbox = "<profile>"`;
    /// the runbook's `profile:` wins when both name one. `None` = the default
    /// profile. A name that is not configured refuses the run.
    #[serde(default)]
    pub sandbox_profile: Option<String>,
    /// Agent-level tool access policy merged from `AgentConfig.tools`.
    /// Enforced in `execute_tool_call()` before the runbook `GhostPolicy` check.
    #[serde(default)]
    pub tool_policy: Option<crate::ipc::tool_policy::ToolPolicy>,
    /// Delegation depth: 0 = top-level coordinator, 1 = specialist, 2+ = blocked.
    #[serde(default)]
    pub spawn_depth: u8,
    /// Job ID of the parent ghost that spawned this one (if any).
    #[serde(default)]
    pub parent_job_id: Option<String>,
    /// Hosts this ghost may open shells on, by `[hosts.<name>]` key.
    /// Empty = unrestricted, preserving every existing runbook's behaviour
    /// (a `hosts:` line is absent from all of them). Enforced by
    /// `GhostPolicy::may_use_host` at both host-taking tool calls.
    #[serde(default)]
    pub hosts: Vec<String>,
    /// The `[hosts]` key this runbook's `ssh_target` resolved to at ghost
    /// start; `None` when it named no configured host (the 1.x path) or was
    /// ambiguous.
    #[serde(default)]
    pub ssh_target_host: Option<String>,
    /// That host's `sudo_scripts`, copied at ghost start.
    #[serde(default)]
    pub ssh_target_sudo_scripts: Vec<String>,
    /// The skills this ghost may use: names that resolve like
    /// `activate_skill` resolves them — a directory name under
    /// `~/.daemoneye/skills/`, else a frontmatter name. **Empty means
    /// none** (unlike `hosts`, where empty is unrestricted): a ghost with
    /// no named skill sees no catalog and is refused every
    /// `activate_skill`. Filled from the runbook's `skills:` frontmatter
    /// plus the agent's `skills` list (the union).
    #[serde(default)]
    pub skills: Vec<String>,
}

/// Effective limit configuration sent in `DaemonStatus` and `LimitsInfo` responses.
/// All values mirror `config.limits.*`; 0 means unlimited.
#[derive(Debug, Serialize, Deserialize, Clone, Default, PartialEq)]
pub struct LimitsSummary {
    pub per_tool_batch: u32,
    pub total_tool_calls_per_turn: u32,
    pub tool_result_chars: usize,
    pub max_turns: usize,
    pub max_tool_calls_per_session: usize,
    /// Per-tool overrides sorted by tool name.  Each entry is `(tool_name, cap)`; 0 = uncapped.
    #[serde(default)]
    pub per_tool_overrides: Vec<(String, u32)>,
}

/// Every field of the `Response::DaemonStatus` payload (F1), in wire order.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct DaemonStatusReport {
    pub uptime_secs: u64,
    pub pid: u32,
    pub active_sessions: usize,
    /// Sum of turn_count across all active sessions.
    #[serde(default)]
    pub total_turns: usize,
    pub provider: String,
    pub model: String,
    /// All model names configured in `[models.*]` sections, sorted.
    #[serde(default)]
    pub available_models: Vec<String>,
    pub socket_path: String,
    pub schedule_count: usize,
    pub commands_fg_succeeded: usize,
    pub commands_fg_failed: usize,
    #[serde(default)]
    pub commands_fg_approved: usize,
    #[serde(default)]
    pub commands_fg_denied: usize,
    pub commands_bg_succeeded: usize,
    pub commands_bg_failed: usize,
    #[serde(default)]
    pub commands_bg_approved: usize,
    #[serde(default)]
    pub commands_bg_denied: usize,
    pub commands_sched_succeeded: usize,
    pub commands_sched_failed: usize,
    #[serde(default)]
    pub ghosts_launched: usize,
    #[serde(default)]
    pub ghosts_active: usize,
    #[serde(default)]
    pub ghosts_completed: usize,
    #[serde(default)]
    pub ghosts_failed: usize,
    pub webhooks_received: usize,
    pub webhooks_rejected: usize,
    pub webhook_url: String,
    pub runbook_count: usize,
    pub runbooks_created: usize,
    pub runbooks_executed: usize,
    pub runbooks_deleted: usize,
    pub script_count: usize,
    pub scripts_created: usize,
    pub scripts_executed: usize,
    pub scripts_deleted: usize,
    pub memories_created: usize,
    pub memories_recalled: usize,
    pub memories_deleted: usize,
    pub schedules_created: usize,
    pub schedules_executed: usize,
    pub schedules_deleted: usize,
    pub active_prompt_tokens: u32,
    pub context_window_tokens: u32,
    pub recent_commands: Vec<RecentCommand>,
    pub memory_breakdown: std::collections::HashMap<String, usize>,
    /// Redaction counts by type since daemon start (all built-in types included, even if zero).
    #[serde(default)]
    pub redaction_counts: std::collections::HashMap<String, usize>,
    /// Number of session history compaction events since daemon start.
    #[serde(default)]
    pub compactions: usize,
    /// Cumulative compression ratio (msgs_in / msgs_out) across all compactions.  0.0 if none.
    #[serde(default)]
    pub compaction_ratio: f64,
    /// Script write approvals/denials since daemon start.
    #[serde(default)]
    pub scripts_approved: usize,
    #[serde(default)]
    pub scripts_denied: usize,
    /// Runbook write approvals/denials since daemon start.
    #[serde(default)]
    pub runbooks_approved: usize,
    #[serde(default)]
    pub runbooks_denied: usize,
    /// File edit approvals/denials since daemon start.
    #[serde(default)]
    pub file_edits_approved: usize,
    #[serde(default)]
    pub file_edits_denied: usize,
    /// Effective limit configuration (from `config.limits`).
    #[serde(default)]
    pub limits: LimitsSummary,
    /// Active agent sessions: `(agent_name, task_or_unknown)`. The second element is
    /// the first 40 chars of the task message passed to `spawn_ghost_shell`, or
    /// `"unknown"` if none was recorded.
    #[serde(default)]
    pub active_agents: Vec<(String, String)>,
    /// Per-session cost totals: `(session_id, cost_usd)`.
    #[serde(default)]
    pub daemon_session_costs: Vec<(String, f64)>,
    /// Aggregated daemon-wide cost for today from events.jsonl.
    #[serde(default)]
    pub daemon_total_cost_today_usd: f64,
    /// Cost breakdown by provider for today: `(provider, cost_usd)`.
    #[serde(default)]
    pub daemon_cost_by_provider: Vec<(String, f64)>,
    /// Cost breakdown by agent for today: `(agent_name, cost_usd)`.
    #[serde(default)]
    pub daemon_cost_by_agent: Vec<(String, f64)>,
    /// The spend ledger's total for the local calendar day (the day the
    /// cap uses). Independent of `daemon_total_cost_today_usd`, whose
    /// day is UTC.
    #[serde(default)]
    pub daemon_spend_today_usd: f64,
    /// The configured daily cap: `config.budget.max_cost_per_day`. `0.0`
    /// means no cap.
    #[serde(default)]
    pub daemon_cost_cap_usd: f64,
    /// IPC protocol the daemon was built against. `0` means a daemon from
    /// before protocol versioning.
    #[serde(default)]
    pub protocol: u32,
    /// The daemon binary's package version (`CARGO_PKG_VERSION`).
    #[serde(default)]
    pub version: String,
    /// Every configured MCP server's state (M44 04b), one per configured
    /// name. Defaulted so an older daemon's frame still decodes.
    #[serde(default)]
    pub mcp: Vec<McpServerInfo>,
    /// Whether the daemon's own binary has been replaced on disk since it
    /// started (the kernel's `" (deleted)"` marker on its exe). Defaulted
    /// so an older daemon's frame still decodes.
    #[serde(default)]
    pub exe_replaced: bool,
}

/// One configured MCP server, as `daemoneye mcp list` prints it (M44 04b).
/// Plain data: `ipc` (L2) cannot name `mcp` (L4).
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct McpServerInfo {
    /// The `[mcp.servers.<name>]` name.
    pub name: String,
    /// `"stdio"` or `"http"`.
    pub transport: String,
    /// One of `connected`, `connecting`, `restarting`, `disabled`, `invalid`.
    pub state: String,
    /// `pid <n>` (stdio) or `http` when connected; `attempt <n>: <last_error>`
    /// when restarting; the problems joined with `; ` when invalid; empty
    /// otherwise. Masked by the daemon before it goes on the wire.
    pub detail: String,
    /// The server's tool names; non-empty only when connected.
    pub tools: Vec<String>,
}

/// Summary of a saved named session for `/session list`.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct SessionSummary {
    pub name: String,
    pub description: String,
    /// RFC 3339 — when the session was first saved.
    pub created_at: String,
    /// RFC 3339 — when the session was last saved or resumed.
    pub last_updated: String,
    pub turn_count: usize,
    pub message_count: usize,
    pub artifact_count: usize,
}

/// One alert the daemon currently holds as firing, as `AlertState` carries
/// it to a chat client (M37 phase 01) and `top` will list it (phase 03).
/// `fingerprint` is the registry key, the same string the webhook payload
/// carried; the ages both phases display tick from the two unix stamps.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct AlertBadge {
    pub fingerprint: String,
    pub name: String,
    pub severity: String,
    /// Seconds since the UNIX epoch when this alert was first recorded firing.
    pub first_seen_unix: u64,
    /// Seconds since the UNIX epoch when this alert was last re-seen firing.
    pub last_seen_unix: u64,
}

/// One running `wait: false` command of a chat session, as
/// `Response::SessionCounters` carries it (M52 03d1). The chat's status
/// model stores these so the chat can draw one line per run under the
/// spinner row.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct BackgroundRun {
    /// The shell id the daemon assigned, e.g. `s5`.
    pub shell: String,
    /// Where the shell runs, as the approval panel names it: `user@host:sN`
    /// (`shell_label::shell_label_for`), so a command on a configured host
    /// or in a sandbox reads as such. Empty from an older daemon; the chat
    /// then shows the bare shell id.
    #[serde(default)]
    pub where_label: String,
    /// The command, masked of secrets, cut to its first non-blank line, at
    /// most 200 characters, then ` …` when it was cut or more lines follow.
    pub command: String,
    /// Seconds since the UNIX epoch when the command started.
    pub started_unix: u64,
}

impl Response {
    /// A stable, human-readable label for this variant — its PascalCase
    /// name. Used in user-facing "unexpected reply" messages instead of a
    /// `{:?}` debug dump, which would leak internal field values.
    pub fn kind(&self) -> &'static str {
        match self {
            Response::Ok => "Ok",
            Response::SessionCounters { .. } => "SessionCounters",
            Response::McpServers { .. } => "McpServers",
            Response::Approvals { .. } => "Approvals",
            Response::ApprovalState { .. } => "ApprovalState",
            Response::ShellList { .. } => "ShellList",
            Response::ShellLogList { .. } => "ShellLogList",
            Response::ShellLog { .. } => "ShellLog",
            Response::ShellScreen { .. } => "ShellScreen",
            Response::ShellChunk { .. } => "ShellChunk",
            Response::ShellSignalled { .. } => "ShellSignalled",
            Response::ShellOpened { .. } => "ShellOpened",
            Response::ShellExited => "ShellExited",
            Response::Error(_) => "Error",
            Response::SessionInfo { .. } => "SessionInfo",
            Response::Token(_) => "Token",
            Response::SystemMsg(_) => "SystemMsg",
            Response::Wake { .. } => "Wake",
            Response::ApprovalPrompt(_) => "ApprovalPrompt",
            Response::CredentialPrompt { .. } => "CredentialPrompt",
            Response::ToolResult { .. } => "ToolResult",
            Response::ToolStarted { .. } => "ToolStarted",
            Response::ToolApproved { .. } => "ToolApproved",
            Response::ToolOutput { .. } => "ToolOutput",
            Response::ToolFinished { .. } => "ToolFinished",
            Response::AlertState { .. } => "AlertState",
            Response::UsageUpdate { .. } => "UsageUpdate",
            Response::KeepAlive => "KeepAlive",
            Response::ModelChanged { .. } => "ModelChanged",
            Response::ModelList { .. } => "ModelList",
            Response::ContainerStatus { .. } => "ContainerStatus",
            Response::TopState(_) => "TopState",
            Response::DaemonStatus(_) => "DaemonStatus",
            Response::SessionSaved { .. } => "SessionSaved",
            Response::SessionLoaded { .. } => "SessionLoaded",
            Response::SavedSessionList { .. } => "SavedSessionList",
            Response::Restarting { .. } => "Restarting",
            Response::Reloaded { .. } => "Reloaded",
            Response::ConfigRunning { .. } => "ConfigRunning",
            Response::LimitsInfo { .. } => "LimitsInfo",
            Response::Notice { .. } => "Notice",
            Response::FactoryStarted { .. } => "FactoryStarted",
            Response::FactoryRuns { .. } => "FactoryRuns",
            Response::FactoryKeys { .. } => "FactoryKeys",
            Response::FactoryDone { .. } => "FactoryDone",
        }
    }
}

/// A user's `/skill <name> [args]` invocation, carried on `Request::Ask`.
/// The client splits the line; the daemon resolves the name against the
/// skills store and injects the activation text as the turn's user message.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct SkillInvocation {
    /// The name as typed: matched against directory names first, then
    /// frontmatter names.
    pub name: String,
    /// The rest of the line, trimmed; empty when the user typed none.
    pub arguments: String,
}

/// A user-supplied credential (password / passphrase) on the wire. Transparent
/// over `String`, so the serialized bytes are unchanged; the `Debug` never
/// prints the credential.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(transparent)]
pub struct Credential(String);

impl Credential {
    /// The credential as a string slice, for reading it into `Zeroizing`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Consumes the newtype, yielding the credential so the caller can move
    /// it into `Zeroizing` without an unzeroed copy.
    pub fn into_inner(self) -> String {
        self.0
    }
}

impl From<String> for Credential {
    fn from(s: String) -> Self {
        Credential(s)
    }
}

impl From<&str> for Credential {
    fn from(s: &str) -> Self {
        Credential(s.to_string())
    }
}

impl std::fmt::Debug for Credential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

impl PartialEq<str> for Credential {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for Credential {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

/// One panel's prompt from the approval gate (M51 04a): the decision the
/// caller wants, where it applies and what the gate says about it. Every
/// optional and repeated field is defaulted so an older client's JSON still
/// deserialises.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ApprovalPromptFrame {
    /// The tool call id the reply echoes back.
    pub id: String,
    /// The gate's config key, e.g. `"file_edits"`.
    pub gate: String,
    /// The tool asking.
    pub tool: String,
    /// One line naming what is wanted.
    pub title: String,
    /// Where it applies: `user@host:sN`, a host, or a path.
    #[serde(default)]
    pub where_label: Option<String>,
    /// Body lines: the command, a summary.
    #[serde(default)]
    pub lines: Vec<String>,
    /// A diff, when the call edits.
    #[serde(default)]
    pub diff: Option<String>,
    /// The gate sits on the approval floor: always asked.
    #[serde(default)]
    pub floor: bool,
    /// Why a `"safe"` gate asked: the classifier's reason.
    #[serde(default)]
    pub not_safe: Option<String>,
    /// The `[A]` session grant the panel offers, as the answer line names
    /// it; `None` when the gate offers no grant.
    #[serde(default)]
    pub session_offer: Option<String>,
}

/// One gate's view as `/approvals` reports it (M51 07a): its effective
/// mode, where that mode comes from, and the scopes granted.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GateState {
    /// The gate's config key (`Gate::key()`).
    pub gate: String,
    /// The effective mode: `ApprovalMode::as_str()`.
    pub mode: String,
    /// `config`, `session`, `yolo` or `floor`.
    pub source: String,
    /// The scopes granted this gate: each grant's name, `*` for a
    /// whole-gate grant.
    pub scopes: Vec<String>,
}

/// The whole approval view (M51 07a): every gate plus the session's YOLO.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ApprovalState {
    /// Whether YOLO is in effect for this session.
    pub yolo: bool,
    /// `config`, `session` or `off`.
    pub yolo_source: String,
    /// One entry per gate, in `Gate::ALL` order.
    pub gates: Vec<GateState>,
}

/// One live chat session's row, as the `top` chats panel (M52 09b1) reads
/// it: the facts the chat status bar shows, one row per interactive session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatRow {
    /// The session id.
    pub session: String,
    /// The session's `/model` override, or the configured default when it
    /// has none — the model id as the config names it.
    pub model: String,
    /// The session's turn counter.
    pub turn: usize,
    /// The saved session's name; `None` when unnamed.
    #[serde(default)]
    pub name: Option<String>,
    /// The last turn's prompt tokens.
    #[serde(default)]
    pub prompt_tokens: u32,
    /// The resolved model's context window, in tokens.
    #[serde(default)]
    pub context_window: u32,
    /// Cumulative session cost in USD.
    #[serde(default)]
    pub cost_usd: f64,
    /// Whether any AI call in this session had unknown pricing.
    #[serde(default)]
    pub has_untracked: bool,
    /// A turn is in flight for this session.
    #[serde(default)]
    pub busy: bool,
    /// The session has a live presence connection.
    #[serde(default)]
    pub attached: bool,
    /// Seconds since the UNIX epoch when the session started.
    #[serde(default)]
    pub started_unix: u64,
    /// The session's open PTY shells.
    #[serde(default)]
    pub shells: u32,
    /// The session's running `wait: false` commands.
    #[serde(default)]
    pub background: u32,
    /// The live sandbox shells the session or the user owns.
    #[serde(default)]
    pub sandboxes: u32,
    /// The session's approval state (M51 07a).
    #[serde(default)]
    pub approvals: ApprovalState,
}

/// The daemon's live chat snapshot (response to `Request::TopState`, M52
/// 09b1): one `ChatRow` per interactive session, newest first, plus the run
/// ids in flight — the rows phase 09b2 uses to find dead runs.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TopState {
    /// The interactive sessions, newest first.
    pub chats: Vec<ChatRow>,
    /// Every run id currently in flight.
    pub in_flight_runs: Vec<String>,
}

/// The answer a panel sends for one `ApprovalPromptFrame`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ApprovalAnswer {
    /// Approve this call only.
    Once,
    /// Approve and grant the session offer for the rest of the session.
    Session,
    /// Refuse the call.
    Deny,
    /// Refuse and give the model a corrective message instead of an error.
    Redirect { text: String },
}

/// One factory run's summary (response to `Request::FactoryStatus`, M54
/// 06b): the run's facts and its folded state, one row per run whose ledger
/// reads and folds, newest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FactoryRunSummary {
    pub run: String,
    pub repo: String,
    pub milestone: String,
    pub branch: String,
    /// `running`, `finished`, `parked` or `queued`.
    pub state_word: String,
    pub phase: u32,
    pub phase_id: Option<String>,
    pub total_cost_usd: f64,
    pub assists: u32,
    /// The open park's id, when the run is parked.
    #[serde(default)]
    pub park: Option<String>,
    /// The open park's gate, snake_case.
    #[serde(default)]
    pub park_gate: Option<String>,
    /// The open park's detail.
    #[serde(default)]
    pub park_detail: Option<String>,
}

/// Whether one factory role's model answers (M54 09).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactoryKeyProbe {
    /// `architect`, `reviewer` or `executor`.
    pub role: String,
    /// The `[models]` name, empty when the role has none.
    pub model: String,
    /// What is wrong, masked. `None` when the model answered.
    pub error: Option<String>,
}
