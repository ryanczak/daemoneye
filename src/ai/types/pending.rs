use super::AiEvent;

/// A tool call collected during AI streaming, to be executed after `Done`:
/// the provider's call id and thought signature, which every tool carries,
/// and the tool's own arguments in [`CallKind`].
#[derive(Debug)]
pub struct PendingCall {
    pub id: String,
    pub thought_signature: Option<String>,
    pub kind: CallKind,
}

/// The run-log tools: `run_log_tail`, `run_log_search`, `get_turn`.
/// Dispatched by `src/daemon/executor/dispatch_runs.rs`.
#[derive(Debug)]
pub enum RunLogCall {
    /// Read the last N records of one run's turn log (M24 phase-02b).
    RunLogTail { run_id: String, limit: Option<u64> },
    /// Search one run's turn log for records containing a query substring.
    RunLogSearch {
        run_id: String,
        query: String,
        limit: Option<u64>,
    },
    /// Read every record one turn logged — the uncapped escape hatch.
    GetTurn { run_id: String, turn: u32 },
}

/// The file tools: `read_file`, `edit_file`.
/// Dispatched by `src/daemon/executor/dispatch_files.rs`.
#[derive(Debug)]
pub enum FileCall {
    ReadFile {
        path: String,
        offset: Option<u64>,
        limit: Option<u64>,
        pattern: Option<String>,
        host: Option<String>,
    },
    EditFile {
        path: String,
        operation: String,
        old_string: Option<String>,
        new_string: Option<String>,
        content: Option<String>,
        dest_path: Option<String>,
        host: Option<String>,
        sudo: Option<bool>,
    },
}

/// The schedule tools: `schedule_command`, `list_schedules`,
/// `cancel_schedule`, `delete_schedule`.
/// Dispatched by `src/daemon/executor/dispatch_schedule.rs`.
#[derive(Debug)]
pub enum ScheduleCall {
    ScheduleCommand {
        name: String,
        command: String,
        is_script: bool,
        run_at: Option<String>,
        interval: Option<String>,
        runbook: Option<String>,
        /// When set, schedule a Ghost Shell job using this runbook instead of
        /// running a raw command or script.  Mutually exclusive with `command`/`is_script`.
        ghost_runbook: Option<String>,
        /// 5-field cron expression (e.g. `*/5 * * * *`). Mutually exclusive with `interval`.
        cron: Option<String>,
        /// IANA time zone for the cron expression (e.g. `America/Los_Angeles`).
        /// Only valid alongside `cron`; a zoned cron is evaluated in the zone
        /// and fired in UTC.
        tz: Option<String>,
        /// Where a script job runs when the sandbox is enabled:
        /// `"inherit"` (the daemon-wide decision), `"host"`, or a
        /// configured `[sandbox.profile.*]` name. Omitted: `inherit`.
        /// Refused with `ghost_runbook` — a ghost's sandbox comes from its
        /// agent.
        sandbox: Option<String>,
    },
    ListSchedules {},
    CancelSchedule {
        job_id: String,
    },
    DeleteSchedule {
        job_id: String,
    },
    /// Change an existing script job's sandbox — nothing else. Approval-gated.
    UpdateSchedule {
        job_id: String,
        sandbox: String,
    },
}

/// The shell readers and observers: `list_shells`, `read_shell`,
/// `read_shell_screen`, `find_in_shells`, `close_shell`, `watch_shell`,
/// `list_shell_logs`, `read_shell_log`.
/// Dispatched by `src/daemon/executor/dispatch_shells.rs`.
#[derive(Debug)]
pub enum ShellCall {
    ListShells {
        scope: Option<String>,
    },
    /// Read a shell's recorded command output from its asciicast log (M22
    /// phase-03b). Reads the **log**, not the live screen — there is no
    /// protocol frame for a screen read.
    ReadShell {
        shell: String,
        lines: Option<u64>,
        since_command: Option<u32>,
        filter: Option<String>,
    },
    /// Read a shell's live rendered screen (M28 phase 01c): the viewport as
    /// of the call, with a header naming what holds the terminal. Lossy by
    /// design; `ReadShell` reads the record. 03a adds the wait parameters —
    /// block until the screen shows `wait_for` or goes quiet for
    /// `settle_ms`, bounded by `timeout_secs`.
    ReadShellScreen {
        shell: String,
        lines: Option<u64>,
        scrollback: Option<u16>,
        pattern: Option<String>,
        annotated: bool,
        wait_for: Option<String>,
        settle_ms: Option<u64>,
        timeout_secs: Option<u64>,
        /// `background: true` returns at once and delivers the wait's result
        /// later as a `[Background Watch Completed]` notice (M48 phase 09).
        background: bool,
    },
    /// Search every in-scope shell's recorded output for a regex (M22
    /// phase-03c). Reads the **recordings**, like `read_shell` — not live
    /// screens; shells whose recording cannot be read are skipped and named.
    FindInShells {
        pattern: String,
        scope: Option<String>,
    },
    /// Close one of this session's PTY shells (M22 phase-04a). Sends Term and
    /// reports what it observed; there is no kill frame on this wire.
    CloseShell {
        shell: String,
    },
    /// Block on a PTY shell's arriving output (M22 phase-04b): with a
    /// `pattern`, until output written *after the call* matches it; without
    /// one, until the shell's running command finishes (or is found absent,
    /// paused, exited); or until `timeout_secs` elapses. Reads the live
    /// `.cast` recording, never the command index — nothing in production
    /// writes that index.
    WatchShell {
        shell: String,
        timeout_secs: u64,
        pattern: Option<String>,
        /// `background: true` returns at once and delivers the watch's
        /// result later as a `[Background Watch Completed]` notice (M48
        /// phase 09).
        background: bool,
    },
    /// List the shell recordings on disk (M22 phase-06b) — the deferred
    /// `history` group — newest first, each row carrying the recording's
    /// **log id** (`<shell id>-<started unix>`).
    ListShellLogs {
        since: Option<u64>,
        limit: Option<u64>,
    },
    /// Read one shell recording by its **log id** (M22 phase-06b). The log id
    /// is the filename stem — not the bare shell id, which is reused across
    /// daemon restarts and refused here.
    ReadShellLog {
        log: String,
        command_index: Option<u32>,
        lines: Option<u64>,
        filter: Option<String>,
    },
}

/// The memory and recall tools: `add_memory`, `update_memory`,
/// `delete_memory`, `read_memory`, `list_memories`, `search_repository`,
/// `recall_context`, `await_agent_result`.
/// Dispatched by `src/daemon/executor/dispatch_memory.rs`.
#[derive(Debug)]
pub enum MemoryCall {
    AddMemory {
        key: String,
        value: String,
        category: String,
    },
    UpdateMemory {
        key: String,
        category: String,
        body: Option<String>,
        append: bool,
        tags: Option<Vec<String>>,
        summary: Option<String>,
        relates_to: Option<Vec<String>>,
        expires: Option<String>,
    },
    DeleteMemory {
        key: String,
        category: String,
    },
    ReadMemory {
        key: String,
        category: String,
    },
    ListMemories {
        category: Option<String>,
    },
    SearchRepository {
        query: String,
        kind: String,
    },
    RecallContext {
        query: Option<String>,
        turn_start: Option<u32>,
        turn_end: Option<u32>,
        scope: Option<String>,
    },
    /// Wait for a spawned agent ghost shell to complete and return its result.
    AwaitAgentResult {
        job_id: String,
        agent_name: String,
        timeout_secs: u64,
    },
}

/// The config tools (M46 08c1): `find_config_keys`, `explain_config_key`,
/// `set_config`, `unset_config`.
/// Dispatched by `src/daemon/executor/dispatch_config.rs`.
#[derive(Debug)]
pub enum ConfigCall {
    /// Find config keys whose path or description matches the words of
    /// `query`.
    FindConfigKeys { query: String },
    /// One key's documentation and its current effective value.
    ExplainConfigKey { key: String },
    /// Set `key` to `value` (TOML, or a plain string) through the edit core.
    SetConfig { key: String, value: String },
    /// Remove `key` through the edit core.
    UnsetConfig { key: String },
    /// Ask the user for a secret's value (`CredentialPrompt`), store it in
    /// `etc/secrets/`, and point `key` at that file. With `move_literal`,
    /// the value instead comes from the literal `key` already holds in
    /// config.toml — nothing is asked or typed.
    SetConfigSecret { key: String, move_literal: bool },
    /// Apply the keys `set_config` reported as waiting for a restart by
    /// restarting the daemon. Always asked, never session-approved; the
    /// restart begins after the asking turn has sent its final answer.
    /// `cancel_running` cancels in-flight ghost runs first (default false).
    RestartDaemon { cancel_running: bool },
}

/// `create_agent`'s arguments. Every field but `name` is `None` when the
/// model omitted it; on an update an omitted field keeps its current value.
#[derive(Debug)]
pub struct CreateAgentCall {
    pub name: String,
    pub description: Option<String>,
    pub prompt: Option<String>,
    pub model: Option<String>,
    /// A `[sandbox.profile.<name>]` name; omitted = the default profile
    /// (no network).
    pub sandbox: Option<String>,
    pub memory_namespace: Option<String>,
    pub max_turns: Option<u32>,
    pub auto_approve_read_only: Option<bool>,
    pub auto_approve_scripts: Option<Vec<String>>,
    pub read_namespaces: Option<Vec<String>>,
    pub skills: Option<Vec<String>>,
    pub tools_allow: Option<Vec<String>>,
    pub tools_deny: Option<Vec<String>>,
}

/// The script, runbook and agent tools: `write_script`, `list_scripts`,
/// `read_script`, `delete_script`, `write_runbook`, `delete_runbook`,
/// `read_runbook`, `list_runbooks`, `create_agent`, `read_agent`,
/// `list_agents`, `delete_agent`.
/// Dispatched by `src/daemon/executor/dispatch_artifacts.rs`.
#[derive(Debug)]
pub enum ArtifactCall {
    WriteScript {
        script_name: String,
        content: String,
    },
    ListScripts {},
    ReadScript {
        script_name: String,
    },
    DeleteScript {
        script_name: String,
    },
    WriteRunbook {
        name: String,
        content: String,
    },
    DeleteRunbook {
        name: String,
    },
    ReadRunbook {
        name: String,
    },
    ListRunbooks {},
    /// Read one sbx kit's `kit.yaml` from `~/.daemoneye/kits/`.
    ReadKit {
        name: String,
    },
    /// List the sbx kits in `~/.daemoneye/kits/`.
    ListKits {},
    /// Create or replace one sbx kit's `kit.yaml`; validated by sbx, then
    /// always asked.
    WriteKit {
        name: String,
        content: String,
    },
    /// Delete one sbx kit directory; always asked.
    DeleteKit {
        name: String,
    },
    /// Create or update a named agent config. Boxed: its arguments are
    /// by far the family's largest.
    CreateAgent(Box<CreateAgentCall>),
    /// Read a named agent config.
    ReadAgent {
        name: String,
    },
    /// List all named agents.
    ListAgents {},
    /// Delete a named agent.
    DeleteAgent {
        name: String,
    },
}

/// The skills tools: `list_skills` (07a); `install_skill`, `update_skill`
/// and `remove_skill` (07b).
/// Dispatched by `src/daemon/executor/dispatch_skills.rs`.
#[derive(Debug)]
pub enum SkillCall {
    /// List every installed skill with its lock status, validity,
    /// readiness, origin, ignored fields and description.
    List {},
    /// Install a skill from a source (the same sources
    /// `daemoneye skill install` takes) under its pipeline's always-asked
    /// approval. `name` selects one skill when the source holds several.
    Install {
        source: String,
        name: Option<String>,
    },
    /// Bring an installed skill up to date with its recorded source. A
    /// `modified` skill is refused unless `force`.
    Update {
        name: String,
        r#ref: Option<String>,
        force: bool,
    },
    /// Remove an installed skill: its directory and its lock entry.
    /// Always asked.
    Remove { name: String },
    /// Write one file of an authored skill into `skills/<name>/`.
    /// Always asked; `path` defaults to `SKILL.md`.
    Write {
        name: String,
        path: Option<String>,
        content: String,
    },
}

/// One tool's arguments: a variant per AI tool, carrying only its own fields.
#[derive(Debug)]
pub enum CallKind {
    /// Load an installed skill's instructions into the chat.
    ActivateSkill {
        name: String,
        arguments: Option<String>,
    },
    /// Fit a sandbox to a scheduled script job by trialling a draft (M49
    /// 07b2).
    TrialSandbox {
        target: String,
        kit_yaml: String,
        profile_toml: String,
    },
    /// Run one command now in a fresh sandbox built from a profile (M50
    /// 04b). Always asked.
    RunSandbox {
        profile: String,
        command: String,
        timeout_secs: Option<u64>,
    },
    /// Bind a fit that passed its trial (M49 09b3).
    ApplySandboxFit {
        target: String,
    },
    /// The skills tools — see [`SkillCall`].
    Skill(SkillCall),
    Foreground {
        cmd: String,
        shell: Option<String>,
        host: Option<String>,
        timeout_secs: Option<u64>,
        /// `run_terminal_command(interactive: true)` (03e): take the launch
        /// path — type the command, return the settled screen — instead of
        /// waiting on the command. Only `Foreground` carries it.
        interactive: bool,
    },
    Background {
        cmd: String,
        host: Option<String>,
    },
    /// The schedule tools — see [`ScheduleCall`].
    Schedule(ScheduleCall),
    /// A call to a known tool whose arguments failed schema validation
    /// (M27 phase-07d, F10). The raw arguments are kept so history shows the
    /// call exactly as the model made it; the executor returns the listed
    /// mistakes as the tool result and runs nothing.
    InvalidArgs {
        name: &'static str,
        arguments: String,
        error: String,
    },
    /// Load a deferred group of tools into the active set for this session.
    LoadTools {
        groups: Vec<String>,
    },
    /// The script, runbook and agent tools — see [`ArtifactCall`].
    Artifact(ArtifactCall),
    /// The config tools — see [`ConfigCall`].
    Config(ConfigCall),
    /// The file tools — see [`FileCall`].
    File(FileCall),
    /// The memory and recall tools — see [`MemoryCall`].
    Memory(MemoryCall),
    GetShellContext {},
    /// Spawn an autonomous Ghost Shell session in the background.
    SpawnGhost {
        /// Name of the runbook in `~/.daemoneye/runbooks/` that governs the ghost.
        runbook: String,
        /// Human-readable description of the problem to investigate.
        message: String,
        /// Optional named agent to use as the executor identity.
        agent: Option<String>,
        /// Host the specialist's commands run on, overriding the runbook's
        /// `ssh_target`: a configured `[hosts]` key or `"local"`.
        host: Option<String>,
    },
    /// The run-log tools — see [`RunLogCall`].
    RunLog(RunLogCall),
    /// A call to an MCP tool named `mcp__<server>__<tool>` discovered at
    /// runtime. The daemon validates the name against the dynamic list.
    Mcp {
        name: String,
        arguments: serde_json::Value,
    },
    /// The shell readers and observers — see [`ShellCall`].
    Shell(ShellCall),
    /// Open a new PTY shell for this session (M22 phase-04a). An empty `host`
    /// opens the shell on the daemon host; a named one must be a configured
    /// `[hosts.<name>]` key (M21 phase-04b), which `open_shell` resolves
    /// before spawning. M28 phase-03c adds `rows`/`cols`: the size the shell
    /// is opened at, `None` for the configured `[shells]` size. M50 phase-03b
    /// adds `sandbox`/`agent`: a fresh sandbox built from the named profile,
    /// optionally running an sbx built-in agent as its workload.
    OpenShell {
        host: Option<String>,
        rows: Option<u64>,
        cols: Option<u64>,
        sandbox: Option<String>,
        agent: Option<String>,
    },
    /// Report what a live sandbox shell's sandbox looks like from sbx's side
    /// (M50 09b). Read-only; no approval, no mutation.
    InspectSandbox {
        shell: String,
    },
    /// Publish a port out of a live sandbox shell's sandbox (M50 09c).
    /// Always asked; no session grant.
    PublishPort {
        shell: String,
        spec: String,
    },
    /// Take a published port away again (M50 09c). Always asked; no session
    /// grant.
    UnpublishPort {
        shell: String,
        spec: String,
    },
    /// Save a live sandbox shell's sandbox as an sbx template (M50 11c).
    /// Always asked; no session grant. The sandbox is stopped first, which
    /// ends every shell in it.
    SaveTemplate {
        shell: String,
        tag: String,
    },
    /// Write text, named keys, or both into a live PTY shell's input (M22
    /// phase-05; M28 phase-02e adds `keys` and `paste`). Approval-gated on
    /// every call; `enter` appends the carriage return (true only by default
    /// for a text-only send).
    SendInput {
        shell: String,
        text: String,
        keys: Vec<String>,
        paste: Option<bool>,
        enter: bool,
    },
}

impl PendingCall {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The name history replays for this call: the real tool name for an MCP
    /// call, the canonical static name otherwise.
    pub fn wire_name(&self) -> &str {
        match &self.kind {
            CallKind::Mcp { name, .. } => name,
            _ => self.tool_name(),
        }
    }

    pub fn thought_signature(&self) -> Option<&str> {
        self.thought_signature.as_deref()
    }

    /// Returns true for silent tools that have no approval prompt or list-panel
    /// response — the executor should emit `ToolStarted`/`ToolFinished` for these.
    pub fn should_emit_tool_feedback(&self) -> bool {
        matches!(
            self.kind,
            CallKind::Schedule(ScheduleCall::CancelSchedule { .. })
                | CallKind::Schedule(ScheduleCall::DeleteSchedule { .. })
                | CallKind::Artifact(ArtifactCall::ReadScript { .. })
                | CallKind::Shell(ShellCall::WatchShell { .. })
                | CallKind::File(FileCall::ReadFile { .. })
                | CallKind::Artifact(ArtifactCall::ReadRunbook { .. })
                | CallKind::Artifact(ArtifactCall::ReadKit { .. })
                | CallKind::Artifact(ArtifactCall::ListKits { .. })
                | CallKind::Memory(
                    MemoryCall::AddMemory { .. }
                        | MemoryCall::UpdateMemory { .. }
                        | MemoryCall::DeleteMemory { .. }
                        | MemoryCall::ReadMemory { .. }
                        | MemoryCall::ListMemories { .. }
                        | MemoryCall::SearchRepository { .. }
                        | MemoryCall::RecallContext { .. }
                        | MemoryCall::AwaitAgentResult { .. },
                )
                | CallKind::GetShellContext { .. }
                | CallKind::Shell(_)
                | CallKind::SpawnGhost { .. }
                | CallKind::Artifact(ArtifactCall::ReadAgent { .. })
                | CallKind::Artifact(ArtifactCall::ListAgents { .. })
                | CallKind::OpenShell { .. }
                | CallKind::InspectSandbox { .. }
                | CallKind::PublishPort { .. }
                | CallKind::UnpublishPort { .. }
                | CallKind::SaveTemplate { .. }
                | CallKind::LoadTools { .. }
                | CallKind::ActivateSkill { .. }
                | CallKind::TrialSandbox { .. }
                | CallKind::RunSandbox { .. }
                | CallKind::Skill(SkillCall::List {})
                | CallKind::RunLog(_)
                | CallKind::Mcp { .. }
                | CallKind::Config(
                    ConfigCall::FindConfigKeys { .. } | ConfigCall::ExplainConfigKey { .. }
                )
        )
    }

    /// Returns the canonical tool name for this call, used for per-turn rate limiting.
    pub fn tool_name(&self) -> &'static str {
        match &self.kind {
            CallKind::Foreground { .. } | CallKind::Background { .. } => "run_terminal_command",
            CallKind::Mcp { .. } => "mcp_call",
            CallKind::Schedule(ScheduleCall::ScheduleCommand { .. }) => "schedule_command",
            CallKind::Schedule(ScheduleCall::ListSchedules { .. }) => "list_schedules",
            CallKind::Schedule(ScheduleCall::CancelSchedule { .. }) => "cancel_schedule",
            CallKind::Schedule(ScheduleCall::DeleteSchedule { .. }) => "delete_schedule",
            CallKind::Schedule(ScheduleCall::UpdateSchedule { .. }) => "update_schedule",
            CallKind::LoadTools { .. } => "load_tools",
            CallKind::ActivateSkill { .. } => "activate_skill",
            CallKind::TrialSandbox { .. } => "trial_sandbox",
            CallKind::RunSandbox { .. } => "run_sandbox",
            CallKind::ApplySandboxFit { .. } => "apply_sandbox_fit",
            CallKind::Skill(SkillCall::List {}) => "list_skills",
            CallKind::Skill(SkillCall::Install { .. }) => "install_skill",
            CallKind::Skill(SkillCall::Update { .. }) => "update_skill",
            CallKind::Skill(SkillCall::Remove { .. }) => "remove_skill",
            CallKind::Skill(SkillCall::Write { .. }) => "write_skill",
            CallKind::Artifact(ArtifactCall::WriteScript { .. }) => "write_script",
            CallKind::Artifact(ArtifactCall::ListScripts { .. }) => "list_scripts",
            CallKind::Artifact(ArtifactCall::ReadScript { .. }) => "read_script",
            CallKind::Artifact(ArtifactCall::DeleteScript { .. }) => "delete_script",
            CallKind::Shell(ShellCall::WatchShell { .. }) => "watch_shell",
            CallKind::SendInput { .. } => "send_input",
            CallKind::Shell(ShellCall::ListShellLogs { .. }) => "list_shell_logs",
            CallKind::Shell(ShellCall::ReadShellLog { .. }) => "read_shell_log",
            CallKind::File(FileCall::ReadFile { .. }) => "read_file",
            CallKind::File(FileCall::EditFile { .. }) => "edit_file",
            CallKind::Artifact(ArtifactCall::WriteRunbook { .. }) => "write_runbook",
            CallKind::Artifact(ArtifactCall::DeleteRunbook { .. }) => "delete_runbook",
            CallKind::Artifact(ArtifactCall::ReadRunbook { .. }) => "read_runbook",
            CallKind::Artifact(ArtifactCall::ListRunbooks { .. }) => "list_runbooks",
            CallKind::Artifact(ArtifactCall::ReadKit { .. }) => "read_kit",
            CallKind::Artifact(ArtifactCall::ListKits { .. }) => "list_kits",
            CallKind::Artifact(ArtifactCall::WriteKit { .. }) => "write_kit",
            CallKind::Artifact(ArtifactCall::DeleteKit { .. }) => "delete_kit",
            CallKind::Memory(MemoryCall::AddMemory { .. }) => "add_memory",
            CallKind::Memory(MemoryCall::UpdateMemory { .. }) => "update_memory",
            CallKind::Memory(MemoryCall::DeleteMemory { .. }) => "delete_memory",
            CallKind::Memory(MemoryCall::ReadMemory { .. }) => "read_memory",
            CallKind::Memory(MemoryCall::ListMemories { .. }) => "list_memories",
            CallKind::Memory(MemoryCall::SearchRepository { .. }) => "search_repository",
            CallKind::Memory(MemoryCall::RecallContext { .. }) => "recall_context",
            CallKind::Memory(MemoryCall::AwaitAgentResult { .. }) => "await_agent_result",
            CallKind::GetShellContext { .. } => "get_shell_context",
            CallKind::Shell(ShellCall::ListShells { .. }) => "list_shells",
            CallKind::OpenShell { .. } => "open_shell",
            CallKind::InspectSandbox { .. } => "inspect_sandbox",
            CallKind::PublishPort { .. } => "publish_port",
            CallKind::UnpublishPort { .. } => "unpublish_port",
            CallKind::SaveTemplate { .. } => "save_template",
            CallKind::Shell(ShellCall::CloseShell { .. }) => "close_shell",
            CallKind::SpawnGhost { .. } => "spawn_ghost_shell",
            CallKind::Artifact(ArtifactCall::CreateAgent(_)) => "create_agent",
            CallKind::Artifact(ArtifactCall::ReadAgent { .. }) => "read_agent",
            CallKind::Artifact(ArtifactCall::ListAgents { .. }) => "list_agents",
            CallKind::Artifact(ArtifactCall::DeleteAgent { .. }) => "delete_agent",
            CallKind::Shell(ShellCall::ReadShell { .. }) => "read_shell",
            CallKind::Shell(ShellCall::ReadShellScreen { .. }) => "read_shell_screen",
            CallKind::Shell(ShellCall::FindInShells { .. }) => "find_in_shells",
            CallKind::RunLog(RunLogCall::RunLogTail { .. }) => "run_log_tail",
            CallKind::RunLog(RunLogCall::RunLogSearch { .. }) => "run_log_search",
            CallKind::RunLog(RunLogCall::GetTurn { .. }) => "get_turn",
            CallKind::Config(ConfigCall::FindConfigKeys { .. }) => "find_config_keys",
            CallKind::Config(ConfigCall::ExplainConfigKey { .. }) => "explain_config_key",
            CallKind::Config(ConfigCall::SetConfig { .. }) => "set_config",
            CallKind::Config(ConfigCall::UnsetConfig { .. }) => "unset_config",
            CallKind::Config(ConfigCall::SetConfigSecret { .. }) => "set_config_secret",
            CallKind::Config(ConfigCall::RestartDaemon { .. }) => "restart_daemon",
            CallKind::InvalidArgs { name, .. } => name,
        }
    }
}

impl PendingCall {
    /// Extract the [`PendingCall`] from a tool [`AiEvent`]. Returns `None` for
    /// `run_terminal_command` (`AiEvent::ToolCall`, whose `wait` and
    /// `interactive` arguments are routed by the chat and ghost loops) and for
    /// non-tool stream events.
    pub(crate) fn from_tool_event(event: AiEvent) -> Option<PendingCall> {
        match event {
            AiEvent::Tool(call) => Some(call),
            AiEvent::ToolCall { .. }
            | AiEvent::Token(_)
            | AiEvent::Error(_)
            | AiEvent::Notice(_)
            | AiEvent::Done(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_read_file(path: &str) -> PendingCall {
        PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::File(FileCall::ReadFile {
                path: path.to_string(),
                offset: None,
                limit: None,
                pattern: None,
                host: None,
            }),
        }
    }

    fn mk_foreground(cmd: &str) -> PendingCall {
        PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::Foreground {
                cmd: cmd.to_string(),
                shell: None,
                host: None,
                timeout_secs: None,
                interactive: false,
            },
        }
    }

    #[test]
    fn should_emit_tool_feedback_silent_tools_true() {
        // All 17 silent tools should return true.
        let cases: &[PendingCall] = &[
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::Schedule(ScheduleCall::CancelSchedule {
                    job_id: "j1".to_string(),
                }),
            },
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::Schedule(ScheduleCall::DeleteSchedule {
                    job_id: "j2".to_string(),
                }),
            },
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::Artifact(ArtifactCall::ReadScript {
                    script_name: "s.sh".to_string(),
                }),
            },
            mk_read_file("/etc/hosts"),
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::Artifact(ArtifactCall::ReadRunbook {
                    name: "rb".to_string(),
                }),
            },
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::Memory(MemoryCall::AddMemory {
                    key: "k".to_string(),
                    value: "v".to_string(),
                    category: "knowledge".to_string(),
                }),
            },
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::Memory(MemoryCall::DeleteMemory {
                    key: "k".to_string(),
                    category: "knowledge".to_string(),
                }),
            },
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::Memory(MemoryCall::ReadMemory {
                    key: "k".to_string(),
                    category: "knowledge".to_string(),
                }),
            },
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::Memory(MemoryCall::ListMemories { category: None }),
            },
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::Memory(MemoryCall::SearchRepository {
                    query: "alert".to_string(),
                    kind: "all".to_string(),
                }),
            },
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::Memory(MemoryCall::RecallContext {
                    query: None,
                    turn_start: None,
                    turn_end: None,
                    scope: None,
                }),
            },
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::GetShellContext {},
            },
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::Shell(ShellCall::ListShells { scope: None }),
            },
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::OpenShell {
                    host: None,
                    rows: None,
                    cols: None,
                    sandbox: None,
                    agent: None,
                },
            },
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::Shell(ShellCall::CloseShell {
                    shell: "s9".to_string(),
                }),
            },
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::SpawnGhost {
                    runbook: "disk-alert".to_string(),
                    message: "investigate".to_string(),
                    agent: None,
                    host: None,
                },
            },
        ];
        for call in cases {
            assert!(
                call.should_emit_tool_feedback(),
                "{} should emit tool feedback",
                call.tool_name()
            );
        }
    }

    #[test]
    fn should_emit_tool_feedback_approval_gated_tools_false() {
        // Approval-gated tools must NOT emit ToolStarted/ToolFinished — they have
        // their own richer ToolCallPrompt UI.
        let cases: &[PendingCall] = &[
            mk_foreground("ls -la"),
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::Background {
                    cmd: "cargo build".to_string(),
                    host: None,
                },
            },
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::Artifact(ArtifactCall::WriteScript {
                    script_name: "check.sh".to_string(),
                    content: "#!/bin/bash".to_string(),
                }),
            },
            PendingCall {
                id: "x".to_string(),
                thought_signature: None,
                kind: CallKind::File(FileCall::EditFile {
                    path: "/tmp/f".to_string(),
                    operation: "edit".to_string(),
                    old_string: None,
                    new_string: None,
                    content: None,
                    dest_path: None,
                    host: None,
                    sudo: None,
                }),
            },
        ];
        for call in cases {
            assert!(
                !call.should_emit_tool_feedback(),
                "{} should NOT emit tool feedback",
                call.tool_name()
            );
        }
    }

    // ── summary() ────────────────────────────────────────────────────────

    #[test]
    fn summary_read_file_path_only() {
        assert_eq!(mk_read_file("/var/log/syslog").summary(), "/var/log/syslog");
    }

    #[test]
    fn summary_read_file_with_offset_and_limit() {
        let call = PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::File(FileCall::ReadFile {
                path: "/var/log/syslog".to_string(),
                offset: Some(100),
                limit: Some(50),
                pattern: None,
                host: None,
            }),
        };
        assert_eq!(call.summary(), "/var/log/syslog lines=100-150");
    }

    #[test]
    fn summary_read_file_with_grep() {
        let call = PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::File(FileCall::ReadFile {
                path: "/etc/hosts".to_string(),
                offset: None,
                limit: None,
                pattern: Some("nameserver".to_string()),
                host: None,
            }),
        };
        assert_eq!(call.summary(), "/etc/hosts grep=\"nameserver\"");
    }

    #[test]
    fn summary_search_repository_truncated() {
        let long_query = "a".repeat(60);
        let call = PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::Memory(MemoryCall::SearchRepository {
                query: long_query,
                kind: "all".to_string(),
            }),
        };
        let s = call.summary();
        // Should be truncated to 40 chars of query inside quotes.
        assert!(s.starts_with('"'));
        assert!(s.ends_with('"'));
        assert_eq!(s.len(), 42); // 40 chars + 2 quotes
    }

    #[test]
    fn summary_memory_key_category() {
        let call = PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::Memory(MemoryCall::ReadMemory {
                key: "api-key".to_string(),
                category: "knowledge".to_string(),
            }),
        };
        assert_eq!(call.summary(), "knowledge/api-key");
    }

    #[test]
    fn char_boundary_search_summary() {
        // B4: a query of 20 CJK chars is 60 bytes; the old byte slice at 40
        // panicked the client handler mid-turn.
        let query = "日".repeat(20);
        let call = PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::Memory(MemoryCall::SearchRepository {
                query,
                kind: "all".to_string(),
            }),
        };
        let s = call.summary();
        let inner = s
            .strip_prefix('"')
            .and_then(|r| r.strip_suffix('"'))
            .expect("quoted summary");
        assert!(
            call_query_prefix_of(inner),
            "summary must be a prefix of the query"
        );
        assert!(
            inner.chars().count() <= 20,
            "cut is by char, never past the query"
        );

        // ASCII still summarizes to its first 40 chars inside quotes.
        let ascii = "a".repeat(50);
        let call = PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::Memory(MemoryCall::SearchRepository {
                query: ascii,
                kind: "all".to_string(),
            }),
        };
        let s = call.summary();
        assert_eq!(s, format!("\"{}\"", "a".repeat(40)));
    }

    #[test]
    fn char_boundary_foreground_summary() {
        // B4: a 20-CJK-char cmd is 60 bytes; the old byte slice at 40 panicked.
        let cmd = "語".repeat(20);
        let prefix_of = cmd.clone();
        let call = PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::Foreground {
                cmd,
                shell: None,
                host: None,
                timeout_secs: None,
                interactive: false,
            },
        };
        let s = call.summary();
        let inner = s
            .strip_prefix('"')
            .and_then(|r| r.strip_suffix('"'))
            .expect("quoted summary");
        assert!(!inner.is_empty(), "cut keeps at least one char");
        assert!(
            prefix_of.starts_with(inner),
            "summary must be a prefix of the cmd"
        );
        assert!(
            inner.chars().count() <= 20,
            "cut is by char, never past the cmd"
        );

        // ASCII keeps its current shape.
        let ascii = "u".repeat(50);
        let call = mk_foreground(&ascii);
        assert_eq!(call.summary(), format!("\"{}\"", "u".repeat(40)));
    }

    /// A prefix of the CJK query: every char of the summary appears in order
    /// at the front of the query (a plain `starts_with` on the rebuilt
    /// String is what this checks directly).
    fn call_query_prefix_of(inner: &str) -> bool {
        let query = "日".repeat(20);
        query.starts_with(inner)
    }

    #[test]
    fn summary_list_memories_all() {
        let call = PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::Memory(MemoryCall::ListMemories { category: None }),
        };
        assert_eq!(call.summary(), "all");
    }

    #[test]
    fn summary_list_memories_category() {
        let call = PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::Memory(MemoryCall::ListMemories {
                category: Some("incident".to_string()),
            }),
        };
        assert_eq!(call.summary(), "incident");
    }

    #[test]
    fn summary_spawn_ghost() {
        let call = PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::SpawnGhost {
                runbook: "disk-alert".to_string(),
                message: "check disk usage".to_string(),
                agent: None,
                host: None,
            },
        };
        assert_eq!(call.summary(), "disk-alert");
    }

    #[test]
    fn summary_foreground_names_the_shell_and_host_it_targets() {
        let mk = |shell: Option<&str>, host: Option<&str>| PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::Foreground {
                cmd: "uptime".to_string(),
                shell: shell.map(|s| s.to_string()),
                host: host.map(|h| h.to_string()),
                timeout_secs: None,
                interactive: false,
            },
        };
        assert_eq!(mk(None, None).summary(), "\"uptime\"");
        assert_eq!(mk(Some("s3"), None).summary(), "\"uptime\" in s3");
        assert_eq!(mk(None, Some("pinky")).summary(), "\"uptime\" on pinky");
        assert_eq!(
            mk(Some("s3"), Some("pinky")).summary(),
            "\"uptime\" in s3 on pinky"
        );
    }

    #[test]
    fn summary_get_shell_context_empty() {
        let call = PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::GetShellContext {},
        };
        assert!(call.summary().is_empty());
    }

    #[test]
    fn summary_read_shell_screen_names_the_wait() {
        let mk = |wait_for: Option<&str>, settle_ms: Option<u64>| PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::Shell(ShellCall::ReadShellScreen {
                shell: "s3".to_string(),
                lines: None,
                scrollback: None,
                pattern: None,
                annotated: false,
                wait_for: wait_for.map(|s| s.to_string()),
                settle_ms,
                timeout_secs: None,
                background: false,
            }),
        };
        assert_eq!(mk(None, None).summary(), "s3");
        assert_eq!(mk(Some("done"), None).summary(), "s3 wait_for=\"done\"");
        assert_eq!(mk(None, Some(1500)).summary(), "s3 settle_ms=1500");
    }

    fn mk_read_shell(filter: Option<String>, lines: Option<u64>) -> PendingCall {
        PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::Shell(ShellCall::ReadShell {
                shell: "s3".to_string(),
                lines,
                since_command: None,
                filter,
            }),
        }
    }

    fn parsed_args(call: &PendingCall) -> serde_json::Value {
        serde_json::from_str(&call.to_tool_call().arguments).unwrap()
    }

    #[test]
    fn to_tool_call_read_shell_omits_none_options() {
        let args = parsed_args(&mk_read_shell(None, None));
        let obj = args.as_object().unwrap();
        assert_eq!(obj.len(), 1);
        assert_eq!(obj["shell"], "s3");
        assert!(!obj.contains_key("filter"));
        assert!(!obj.contains_key("lines"));
    }

    #[test]
    fn to_tool_call_read_shell_preserves_string_null_filter() {
        // A user may legitimately filter for the word "null" — the helper
        // strips JSON nulls, never strings.
        let args = parsed_args(&mk_read_shell(Some("null".to_string()), None));
        assert_eq!(args["filter"], "null");
    }

    #[test]
    fn to_tool_call_read_file_omits_none_options() {
        let args = parsed_args(&mk_read_file("/etc/hosts"));
        let obj = args.as_object().unwrap();
        assert_eq!(obj.len(), 1);
        assert_eq!(obj["path"], "/etc/hosts");
    }

    #[test]
    fn to_tool_call_preserves_present_options() {
        let find = PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::Shell(ShellCall::FindInShells {
                pattern: "error".to_string(),
                scope: Some("all".to_string()),
            }),
        };
        assert_eq!(parsed_args(&find)["scope"], "all");

        let args = parsed_args(&mk_read_shell(None, Some(200)));
        assert_eq!(args["lines"], 200);

        let screen = PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::Shell(ShellCall::ReadShellScreen {
                shell: "s3".to_string(),
                lines: Some(10),
                scrollback: None,
                pattern: None,
                annotated: false,
                wait_for: Some("done".to_string()),
                settle_ms: None,
                timeout_secs: Some(120),
                background: false,
            }),
        };
        let args = parsed_args(&screen);
        assert_eq!(args["lines"], 10);
        assert_eq!(args["wait_for"], "done");
        assert_eq!(args["timeout_secs"], 120);
        assert!(!args.as_object().unwrap().contains_key("settle_ms"));
    }

    /// `to_tool_call` round-trips `interactive` into the arguments JSON, so
    /// the echoed history shows the call the model actually made (03e).
    #[test]
    fn to_tool_call_carries_interactive_into_the_arguments() {
        let interactive = PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::Foreground {
                cmd: "vim".to_string(),
                shell: None,
                host: None,
                timeout_secs: None,
                interactive: true,
            },
        };
        assert_eq!(parsed_args(&interactive)["interactive"], true);
        assert_eq!(parsed_args(&mk_foreground("ls"))["interactive"], false);
    }

    #[test]
    fn to_tool_call_background_omits_credential_when_absent() {
        let mk = || PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::Background {
                cmd: "ls".to_string(),
                host: None,
            },
        };
        let args = parsed_args(&mk());
        assert!(!args.as_object().unwrap().contains_key("credential"));
    }

    #[test]
    fn to_tool_call_carries_move_literal_into_the_arguments() {
        let moved = PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::Config(ConfigCall::SetConfigSecret {
                key: "models.default.api_key".to_string(),
                move_literal: true,
            }),
        };
        let args = parsed_args(&moved);
        assert_eq!(args["move_literal"], true);
        assert_eq!(args["key"], "models.default.api_key");
        let asked = PendingCall {
            id: "x".to_string(),
            thought_signature: None,
            kind: CallKind::Config(ConfigCall::SetConfigSecret {
                key: "models.default.api_key".to_string(),
                move_literal: false,
            }),
        };
        assert_eq!(parsed_args(&asked)["move_literal"], false);
    }

    #[test]
    fn to_tool_call_never_serializes_null() {
        // One instance of every variant, all Option fields None: no arm may
        // serialize a JSON null argument value — models imitate echoed nulls
        // as the string "null" on later calls.
        let x = || "x".to_string();
        let all: Vec<PendingCall> = vec![
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Foreground {
                    cmd: "ls".to_string(),
                    shell: None,
                    host: None,
                    timeout_secs: None,
                    interactive: false,
                },
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Background {
                    cmd: "ls".to_string(),
                    host: None,
                },
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Schedule(ScheduleCall::ScheduleCommand {
                    name: "n".to_string(),
                    command: "c".to_string(),
                    is_script: false,
                    run_at: None,
                    interval: None,
                    runbook: None,
                    ghost_runbook: None,
                    cron: None,
                    tz: None,
                    sandbox: None,
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::InvalidArgs {
                    name: "read_file",
                    arguments: "{}".to_string(),
                    error: "missing required parameter".to_string(),
                },
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::LoadTools {
                    groups: vec!["memory".to_string()],
                },
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Schedule(ScheduleCall::ListSchedules {}),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Schedule(ScheduleCall::CancelSchedule {
                    job_id: "j".to_string(),
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Schedule(ScheduleCall::DeleteSchedule {
                    job_id: "j".to_string(),
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Artifact(ArtifactCall::WriteScript {
                    script_name: "s.sh".to_string(),
                    content: "#!/bin/sh".to_string(),
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Artifact(ArtifactCall::ListScripts {}),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Artifact(ArtifactCall::ReadScript {
                    script_name: "s.sh".to_string(),
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Artifact(ArtifactCall::DeleteScript {
                    script_name: "s.sh".to_string(),
                }),
            },
            mk_read_file("/etc/hosts"),
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::File(FileCall::EditFile {
                    path: "/tmp/f".to_string(),
                    operation: "edit".to_string(),
                    old_string: None,
                    new_string: None,
                    content: None,
                    dest_path: None,
                    host: None,
                    sudo: None,
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Artifact(ArtifactCall::WriteRunbook {
                    name: "rb".to_string(),
                    content: "# RB".to_string(),
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Artifact(ArtifactCall::DeleteRunbook {
                    name: "rb".to_string(),
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Artifact(ArtifactCall::ReadRunbook {
                    name: "rb".to_string(),
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Artifact(ArtifactCall::ListRunbooks {}),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Memory(MemoryCall::AddMemory {
                    key: "k".to_string(),
                    value: "v".to_string(),
                    category: "knowledge".to_string(),
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Memory(MemoryCall::UpdateMemory {
                    key: "k".to_string(),
                    category: "knowledge".to_string(),
                    body: None,
                    append: false,
                    tags: None,
                    summary: None,
                    relates_to: None,
                    expires: None,
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Memory(MemoryCall::DeleteMemory {
                    key: "k".to_string(),
                    category: "knowledge".to_string(),
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Memory(MemoryCall::ReadMemory {
                    key: "k".to_string(),
                    category: "knowledge".to_string(),
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Memory(MemoryCall::ListMemories { category: None }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Memory(MemoryCall::SearchRepository {
                    query: "q".to_string(),
                    kind: "all".to_string(),
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Memory(MemoryCall::RecallContext {
                    query: None,
                    turn_start: None,
                    turn_end: None,
                    scope: None,
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::GetShellContext {},
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Shell(ShellCall::ListShells { scope: None }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::SpawnGhost {
                    runbook: "rb".to_string(),
                    message: "m".to_string(),
                    agent: None,
                    host: None,
                },
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Artifact(ArtifactCall::CreateAgent(Box::new(CreateAgentCall {
                    sandbox: None,
                    name: "a".to_string(),
                    description: Some("d".to_string()),
                    prompt: Some("p".to_string()),
                    model: None,
                    memory_namespace: Some("ns".to_string()),
                    max_turns: None,
                    auto_approve_read_only: Some(false),
                    auto_approve_scripts: Some(vec![]),
                    read_namespaces: None,
                    skills: None,
                    tools_allow: None,
                    tools_deny: None,
                }))),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Artifact(ArtifactCall::ReadAgent {
                    name: "a".to_string(),
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Artifact(ArtifactCall::ListAgents {}),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Artifact(ArtifactCall::DeleteAgent {
                    name: "a".to_string(),
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Memory(MemoryCall::AwaitAgentResult {
                    job_id: "j".to_string(),
                    agent_name: "a".to_string(),
                    timeout_secs: 30,
                }),
            },
            mk_read_shell(None, None),
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Shell(ShellCall::ReadShellScreen {
                    shell: "s3".to_string(),
                    lines: None,
                    scrollback: None,
                    pattern: None,
                    annotated: false,
                    wait_for: None,
                    settle_ms: None,
                    timeout_secs: None,
                    background: false,
                }),
            },
            PendingCall {
                id: x(),
                thought_signature: None,
                kind: CallKind::Shell(ShellCall::FindInShells {
                    pattern: "p".to_string(),
                    scope: None,
                }),
            },
        ];
        for call in &all {
            let args: serde_json::Value =
                serde_json::from_str(&call.to_tool_call().arguments).unwrap();
            for (key, val) in args.as_object().unwrap() {
                assert!(
                    !val.is_null(),
                    "{} serializes null for key '{}'",
                    call.tool_name(),
                    key
                );
            }
        }
    }

    #[test]
    fn invalid_args_pending_call_keeps_the_raw_call() {
        let call = PendingCall {
            id: "tc_9".to_string(),
            thought_signature: Some("sig".to_string()),
            kind: CallKind::InvalidArgs {
                name: "run_terminal_command",
                arguments: r#"{"command":"x","wait":"true"}"#.to_string(),
                error: "parameter 'wait' is string, expected boolean".to_string(),
            },
        };
        assert_eq!(call.tool_name(), "run_terminal_command");
        assert_eq!(call.id(), "tc_9");
        let tool_call = call.to_tool_call();
        assert_eq!(tool_call.name, "run_terminal_command", "the name is kept");
        assert_eq!(
            tool_call.arguments, r#"{"command":"x","wait":"true"}"#,
            "history shows the call exactly as the model made it"
        );
        assert_eq!(tool_call.id, "tc_9");
        assert_eq!(tool_call.thought_signature.as_deref(), Some("sig"));
    }
}
