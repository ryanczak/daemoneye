use serde::{Deserialize, Serialize};
use std::time::Duration;

/// How long the daemon waits for a user to approve or deny a foreground or
/// background tool call before it treats the silence as a denial.
pub const APPROVAL_TIMEOUT: Duration = Duration::from_secs(60);

/// How far inside [`APPROVAL_TIMEOUT`] the client's panel deadline sits.
pub const APPROVAL_CLIENT_MARGIN: Duration = Duration::from_secs(5);

/// The client's bound on an approval panel (F7), a margin inside the daemon's
/// wait so the panel's timeout denial lands on a daemon still reading. The
/// daemon's timer starts at send and the client's at receipt, so equal
/// deadlines let the daemon's fire first and close the ask connection:
/// `Broken pipe`, then a false `daemon down` (M37 live check, 2026-11-16).
pub const CLIENT_APPROVAL_TIMEOUT: Duration =
    APPROVAL_TIMEOUT.saturating_sub(APPROVAL_CLIENT_MARGIN);

#[path = "ipc_types.rs"]
mod types;
pub use types::*;

#[path = "ipc_bounded.rs"]
mod bounded;
pub use bounded::*;

pub mod peer;
pub mod run;
pub mod tool_policy;

/// The version of the client↔daemon IPC message set. Bump this when a
/// `Request`/`Response` change is not backward compatible: a renamed or
/// retyped field, a new field without `#[serde(default)]`, or a removed
/// variant that a peer still sends. Adding a variant or a
/// `#[serde(default)]` field does not bump it. A `protocol` of `0` means
/// the peer predates versioning and is always accepted.
pub const PROTOCOL_VERSION: u32 = 1;

/// Messages sent from the CLI client to the daemon.
#[derive(Debug, Serialize, Deserialize)]
pub enum Request {
    /// A simple ping to check if the daemon is alive.
    Ping,
    /// Every configured MCP server, with its state, transport and tools (M44 04b).
    McpList,
    /// Every PTY shell the daemon runs, with its state and last command (M23).
    ShellList,
    /// Write raw bytes into one PTY shell (M23) — typing at it, or answering a
    /// program's stdin prompt.
    ShellInput {
        id: String,
        bytes: Vec<u8>,
    },
    /// Open a PTY shell owned by the user (`/shell [host]`, M23), on the
    /// daemon host or on a configured `[hosts.<name>]` host. Answered with
    /// `Response::ShellOpened`.
    ShellOpen {
        host: Option<String>,
    },
    /// Open a PTY shell owned by the user (`/sandbox <profile> [agent]`, M50
    /// 05b) inside a fresh sandbox built from `[sandbox.profile.<profile>]`,
    /// optionally running the sbx built-in `agent` as its workload.
    /// Answered with `Response::ShellOpened`.
    SandboxOpen {
        profile: String,
        #[serde(default)]
        agent: Option<String>,
    },
    /// Signal one PTY shell's foreground job from attached mode (M23):
    /// `"STOP"` pauses it, `"CONT"` resumes it, `"INT"` interrupts it.
    /// Answered with `Response::ShellSignalled`.
    ShellSignal {
        id: String,
        signal: String,
    },
    /// Resize one PTY shell's terminal (M23).
    ShellResize {
        id: String,
        rows: u16,
        cols: u16,
    },
    /// Watch one PTY shell (M23): its current screen, then — with `follow` —
    /// its live output until the shell exits or the client disconnects.
    ShellTail {
        id: String,
        follow: bool,
    },
    /// The shell recordings on disk, newest first (M23). Each filter is
    /// optional: `since` keeps recordings started at or after that unix time,
    /// `host` a host name (`"local"` for the daemon host), `owner` an owner
    /// kind (`"chat"`, `"ghost"`, `"adopted"`). `limit` caps the rows.
    ShellLogList {
        since: Option<u64>,
        host: Option<String>,
        owner: Option<String>,
        limit: Option<usize>,
    },
    /// One shell recording by its log id (`s3-1788470000`), for `/log` (M23).
    ShellLogRead {
        id: String,
    },
    /// Ask the daemon to shut down cleanly.
    Shutdown,
    /// Ask the daemon to restart itself: spawn `daemoneye daemon --successor`
    /// detached, then shut down through the normal SIGTERM path. The daemon
    /// answers `Response::Restarting { pid }`, or `Response::Error` when it
    /// refuses (a config file with an `Error`, an in-flight ghost run with
    /// `cancel_running` unset, a chat turn still running at the bound, or a
    /// failed successor spawn). With `cancel_running`, in-flight ghost runs
    /// are cancelled first, each recorded `Cancelled`.
    Restart {
        /// Cancel in-flight ghost runs first. Defaulted so an old frame
        /// still decodes as "do not cancel".
        #[serde(default)]
        cancel_running: bool,
    },
    /// Ask the daemon a question, continuing an existing conversation when
    /// `session_id` is set.
    Ask {
        query: String,
        session_id: Option<String>,
        /// Optional prompt override — name of a prompt in ~/.daemoneye/prompts/.
        /// When set, the daemon uses this instead of the configured default.
        prompt: Option<String>,
        /// Width of the chat pane in columns (terminal_width() value from the client).
        /// Passed to the AI so it formats prose for the actual display width.
        #[serde(default)]
        chat_width: Option<usize>,
        /// A `/skill <name> [args]` invocation from the chat client: the
        /// daemon injects the skill's activation text as this turn's user
        /// message. Defaulted so an older client still deserialises.
        #[serde(default)]
        skill: Option<SkillInvocation>,
        /// IPC protocol the sending client was built against. `0` means a
        /// client from before protocol versioning.
        #[serde(default)]
        protocol: u32,
        /// The turn is automatic: the client is submitting a wake the
        /// daemon sent after a background task finished, not a typed
        /// message. Defaulted so an older client — which only ever
        /// sends typed turns — still deserialises as `false`.
        #[serde(default)]
        auto: bool,
    },
    /// Approve or deny a tool call.  When `approved` is false and `user_message`
    /// is `Some`, the daemon discards the pending tool chain and injects the
    /// message as a new user turn so the AI can course-correct.
    ToolCallResponse {
        id: String,
        approved: bool,
        /// Optional corrective message typed at the approval prompt.
        /// Present only when the user wants to redirect the agent.
        #[serde(default)]
        user_message: Option<String>,
    },
    /// User-supplied credential (password / passphrase) in response to
    /// `Response::CredentialPrompt`. The daemon injects it into the background tmux window.
    CredentialResponse {
        id: String,
        credential: Credential,
    },
    /// Re-collect the system context (OS info, memory, processes, history).
    /// Daemon responds with Response::Ok when done.
    Refresh,
    /// Approve or deny a script write proposed by the AI.
    ScriptWriteResponse {
        id: String,
        approved: bool,
    },
    /// Approve or deny a job schedule proposed by the AI.
    ScheduleWriteResponse {
        id: String,
        approved: bool,
    },
    /// Approve or deny a schedule removal (cancel / delete) proposed by the AI.
    ScheduleRemoveResponse {
        id: String,
        approved: bool,
    },
    /// Change one scheduled job's sandbox by its full id (`daemoneye schedule
    /// set <id> --sandbox …`, M48 06d). The daemon applies the same rule as
    /// the `update_schedule` tool and answers `Response::Ok` or
    /// `Response::Error`.
    ScheduleSetSandbox {
        job_id: String,
        sandbox: String,
    },
    /// Approve or deny a ghost shell spawn proposed by the AI.
    GhostSpawnResponse {
        id: String,
        approved: bool,
    },
    /// Approve or deny an MCP tool call (M44). `user_message` redirects the
    /// turn instead, as `ToolCallResponse` does.
    McpCallResponse {
        id: String,
        approved: bool,
        #[serde(default)]
        user_message: Option<String>,
    },
    /// Approve or deny a daemon restart requested through the
    /// `restart_daemon` tool (M46 08f1). There is no session approval: the
    /// user is asked every time.
    RestartResponse {
        id: String,
        approved: bool,
    },
    /// Approve or deny the first trial of a fit target in this session
    /// (M49 07b1). There is no session approval.
    TrialResponse {
        id: String,
        approved: bool,
    },
    /// Approve or deny applying a sandbox fit (M49 09b). The client must ask
    /// yes or no — never a session approval — then return
    /// `Request::ApplyFitResponse`.
    ApplyFitResponse {
        id: String,
        approved: bool,
    },
    /// Approve or deny opening a sandbox shell (M50 03a). The client shows
    /// the profile's panel, may grant the profile for the session, and
    /// returns `Request::SandboxShellResponse`; a typed message declines and
    /// redirects.
    SandboxShellResponse {
        id: String,
        approved: bool,
        #[serde(default)]
        user_message: Option<String>,
    },
    /// Approve or deny a runbook write proposed by the AI.
    RunbookWriteResponse {
        id: String,
        approved: bool,
    },
    /// Approve or deny a runbook delete proposed by the AI.
    RunbookDeleteResponse {
        id: String,
        approved: bool,
    },
    /// Approve or deny a file operation proposed by the AI (edit_file tool).
    EditFileResponse {
        id: String,
        approved: bool,
        #[serde(default)]
        user_message: Option<String>,
    },
    ScriptDeleteResponse {
        id: String,
        approved: bool,
    },
    /// Switch the active model for the given session.
    /// The daemon validates the name against configured models and responds with
    /// `Response::ModelChanged` on success or `Response::Error` if unknown.
    SetModel {
        session_id: String,
        model: String,
    },
    /// List all configured model names and the session's current active model.
    /// The daemon responds with `Response::ModelList`.
    ListModels {
        session_id: String,
    },
    /// Query the daemon's current operational status (F1).
    Status,
    /// Query sandbox runtime health and the containers this daemon owns.
    /// Separate from `Status` because collecting it spawns the container
    /// runtime, which `Status` must not wait on.
    ContainerStatus,
    /// Query the effective limits config and this session's live counters.
    /// The daemon responds with `Response::LimitsInfo`.
    QueryLimits {
        session_id: String,
    },
    /// Save the current session under `name`.
    /// Returns `Response::SessionSaved` on success, `Response::Error` on failure.
    /// Set `force = true` to overwrite an existing session with the same name.
    SaveSession {
        session_id: String,
        name: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        force: bool,
    },
    /// Load a previously saved session into the current session slot.
    /// Returns `Response::SessionLoaded` on success, `Response::Error` on failure.
    /// Fails if the current session has unread changes (`dirty = true`) unless `force = true`.
    LoadSession {
        session_id: String,
        name: String,
        #[serde(default)]
        force: bool,
    },
    /// List all saved sessions.
    /// Returns `Response::SavedSessionList`.
    ListSavedSessions,
    /// Delete a named saved session from disk.
    /// Returns `Response::Ok` on success, `Response::Error` if the name is not found.
    DeleteSavedSession {
        name: String,
    },
    /// Rename a saved session.
    /// Returns `Response::Ok` on success, `Response::Error` on failure.
    RenameSavedSession {
        old_name: String,
        new_name: String,
    },
    /// Cancel the in-flight turn of a session. Sent on a fresh connection
    /// (out-of-band) by the chat client when the user interrupts, so the
    /// streaming connection's reader is never contended.
    Cancel {
        session_id: String,
    },
    /// Resume a finished ghost run from its briefing plus a fresh directive.
    ResumeRun {
        /// The finished run's id, as `daemoneye runs` prints it.
        run_id: String,
        /// What the resumed run should do differently.
        directive: String,
    },
    /// Register this connection as a live chat presence for `session_id` (M27
    /// phase 03). The daemon replies with zero or one `Response::SystemMsg`
    /// (the catch-up brief) and then `Response::Ok`, then holds the
    /// connection until the client closes it. When the last connection for
    /// the session closes, detach state is stamped so a later re-attach can
    /// be briefed.
    ChatAttach {
        session_id: String,
        /// IPC protocol the sending client was built against. `0` means a
        /// client from before protocol versioning.
        #[serde(default)]
        protocol: u32,
    },
    /// The alerts the daemon currently holds as firing, worst first (M37
    /// phase 01). The daemon answers with `Response::AlertState` over the
    /// current snapshot.
    AlertList,
    /// Re-read `~/.daemoneye/etc/config.toml`, swap what is safe to swap at
    /// runtime, and report the keys that changed. The daemon replies with
    /// `Response::Reloaded`, or `Response::Error` when the file is invalid —
    /// an invalid file is refused and the running config stays.
    Reload,
    /// The running values of the keys waiting for a restart (`Response::ConfigRunning`).
    ConfigRunning,
    /// Subscribe this connection to the notice bus.
    Subscribe {
        filter: crate::bus::Filter,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecentCommand {
    pub id: usize,
    pub cmd: String,
    pub timestamp: String,
    pub mode: String,
    pub approval: String,
    pub status: String,
}

/// What kind of approval a `ToolCallPrompt` is asking for, so the client can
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
    /// A ghost shell reaching outside its sandbox.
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
        Some(name) if name.eq_ignore_ascii_case("local") => return Classification::Command,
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

/// Messages sent from the daemon back to the CLI client.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[allow(clippy::large_enum_variant)] // DaemonStatus is large by design; boxing would add indirection to every IPC response match
pub enum Response {
    /// Acknowledgment of a successful request.
    Ok,
    /// Every configured MCP server, with its state, transport and tools (M44 04b).
    McpServers { servers: Vec<McpServerInfo> },
    /// Every PTY shell the daemon runs, with its state and last command (M23).
    ShellList { shells: Vec<ShellInfo> },
    /// The recordings `ShellLogList` matched, newest first and capped at its
    /// limit; `total` counts every match before the cap.
    ShellLogList {
        logs: Vec<ShellLogInfo>,
        total: usize,
    },
    /// The recording `ShellLogRead` named: the terminal size it was recorded
    /// at, its output events in order, and its indexed commands. `truncated`
    /// is true when the oldest events were dropped to fit the size cap.
    ShellLog {
        id: String,
        rows: u16,
        cols: u16,
        events: Vec<LogEvent>,
        commands: Vec<LogCommand>,
        truncated: bool,
    },
    /// The first frame of a `ShellTail`: escape codes that redraw the shell's
    /// current screen, and the shell's terminal size, which those codes assume.
    /// `bytes` is empty when the shell's host is too old to provide a screen.
    ShellScreen {
        bytes: Vec<u8>,
        rows: u16,
        cols: u16,
    },
    /// Live output from a followed shell, after its `ShellScreen`.
    ShellChunk { bytes: Vec<u8> },
    /// The shell `ShellOpen` opened, owned by the user.
    ShellOpened { id: String },
    /// The shell's state once a `ShellSignal` took effect: `"Idle"`,
    /// `"Running"`, `"Paused"` or `"Exited"`. After `INT`, `cancelled_run`
    /// names the run that owned the shell and was cancelled with it.
    ShellSignalled {
        state: String,
        #[serde(default)]
        cancelled_run: Option<String>,
    },
    /// The followed shell has exited; no more frames follow.
    ShellExited,
    /// An error occurred on the daemon side.
    Error(String),
    /// Sent once before streaming begins; carries session state so the client
    /// can display a stable turn counter and context-budget indicator.
    SessionInfo {
        message_count: usize,
        /// Ever-increasing turn number for this session (never reset by compaction).
        #[serde(default)]
        turn_count: usize,
        /// Cumulative cost of this session so far.
        #[serde(default)]
        session_cost_usd: f64,
        /// Whether any AI call in this session had Unknown pricing.
        #[serde(default)]
        has_untracked_cost: bool,
    },
    /// A stream of tokens from the AI.
    Token(String),
    /// A system-level notification from the daemon (sudo alerts, pane-switch
    /// notices, etc.).  Displayed with a distinct amber prefix.
    SystemMsg(String),
    /// A wake (M48 phase 10a): a background task this chat started finished,
    /// and its notice is already in this session's history. `query` is the
    /// text the client submits as the automatic turn. A client that does
    /// not know this frame ignores it.
    Wake {
        /// The automatic turn's text: it names the notice's title and asks
        /// the model to continue from the result above.
        query: String,
    },
    /// A prompt for the user to approve a tool call.
    ToolCallPrompt {
        id: String,
        command: String,
        background: bool,
        /// What kind of approval this is — ordinary, remote, a new host, or a
        /// ghost reaching outside its sandbox. Defaulted so an older client
        /// still deserialises a newer daemon's frame.
        #[serde(default)]
        classification: Classification,
        /// The command is a launch (`interactive: true` or an
        /// auto-upgraded recognised interactive command): it keeps the shell
        /// and nothing waits for it. Defaulted so an older daemon's frame
        /// still deserialises with `false`.
        #[serde(default)]
        interactive: bool,
        /// Where the command runs, as `user@host:sN` — the shell picked
        /// before the prompt, which the approved run is pinned to. `None`
        /// from an older daemon, or for a background prompt.
        #[serde(default)]
        shell_label: Option<String>,
        /// The call types `sudo` at a command position in what the shell
        /// will receive. The daemon decides this from the call's own fields
        /// (`text` with its real newlines plus what the keys type), not from
        /// the panel string, which shows the text Debug-quoted and the keys
        /// as a list — two spellings the panel-based check misses. Defaulted
        /// so an older daemon's frame still deserialises with `false`, and
        /// a `run_terminal_command` prompt keeps the panel-text decision.
        #[serde(default)]
        sudo: bool,
    },
    /// The approved background command requires a credential (sudo password, etc.).
    /// The client MUST prompt the user with echo disabled and return a `CredentialResponse`.
    CredentialPrompt { id: String, prompt: String },
    /// The output captured after an approved tool call completes.
    /// Sent to the client so it can display a dimmed result block.
    /// `tool_call_id` joins this output to the AI tool call that produced it,
    /// and to the matching `tool_results` record in the session JSONL.
    ToolResult {
        tool_call_id: String,
        output: String,
    },
    /// Emitted before the daemon executes a silent tool call (one without an
    /// approval prompt or panel response). Allows the client to display a
    /// one-line history entry and animate an elapsed timer while the tool runs.
    ToolStarted {
        id: String,
        tool: String,
        /// Human-readable argument summary, e.g. `"path=src/foo.rs lines=10-50"`.
        summary: String,
    },
    /// Emitted after a silent tool call returns (when no panel response will
    /// follow). The client replaces the spinner line with a final `⎿` result line.
    ToolFinished {
        id: String,
        ok: bool,
        elapsed_ms: u64,
        #[serde(default)]
        detail: Option<String>,
    },
    /// The AI wants to delete a script; the client MUST confirm with the user,
    /// then return `Request::ScriptDeleteResponse`. `agent: true` marks the
    /// frame as an agent delete (`delete_agent`), so the client answers it
    /// from the `deletes` / `agents` categories rather than `scripts`.
    /// Defaulted so an older daemon's frame still deserialises (as a script
    /// delete).
    ScriptDeletePrompt {
        id: String,
        script_name: String,
        #[serde(default)]
        agent: bool,
    },
    /// The AI wants to write a script; the client MUST show the content and
    /// prompt the user for approval, then return `Request::ScriptWriteResponse`.
    /// `existing_content` is `Some` when the script already exists on disk so
    /// the client can render a diff instead of the raw new content.
    /// `agent: true` marks the frame as an agent config write
    /// (`create_agent`, `script_name: "agents/<name>"`); defaulted so an
    /// older daemon's frame still deserialises (as a script write).
    ScriptWritePrompt {
        id: String,
        script_name: String,
        content: String,
        #[serde(default)]
        existing_content: Option<String>,
        #[serde(default)]
        agent: bool,
    },
    /// The AI wants to schedule a job; the client MUST prompt the user for
    /// approval, then return `Request::ScheduleWriteResponse`.
    ScheduleWritePrompt {
        id: String,
        name: String,
        kind: String,
        action: String,
        /// What is changing about an existing job (e.g. its sandbox); `None`
        /// when the prompt schedules a new job.
        #[serde(default)]
        change: Option<String>,
    },
    /// The AI wants to cancel or delete a scheduled job; the client MUST show
    /// the job's name and whether the call cancels (kept in the list) or
    /// deletes permanently, then return `Request::ScheduleRemoveResponse`.
    ScheduleRemovePrompt {
        id: String,
        job_id: String,
        name: String,
        kind: String,
        action: String,
        delete: bool,
    },
    /// The AI wants to spawn a ghost shell; the client MUST prompt the user
    /// for approval, then return `Request::GhostSpawnResponse`.
    GhostSpawnPrompt {
        id: String,
        runbook: String,
        #[serde(default)]
        agent: Option<String>,
        #[serde(default)]
        host: Option<String>,
        message: String,
    },
    /// The AI asks to restart the daemon to apply the keys
    /// `restart_required` names (M46 08f1); the client MUST prompt the user
    /// — yes or no only, never a session approval — then return
    /// `Request::RestartResponse`. `cancel_runs` names the ghost runs
    /// `cancel_running: true` would cancel.
    RestartPrompt {
        id: String,
        restart_required: Vec<String>,
        cancel_runs: Vec<String>,
    },
    /// The AI asks to run the first trial of a fit target in this session
    /// (M49 07b); the client MUST ask yes or no — never a session approval
    /// — then return `Request::TrialResponse`. `grants` is what the draft
    /// would let the target reach, read or write, one plain-language line
    /// each.
    TrialPrompt {
        id: String,
        target: String,
        grants: Vec<String>,
    },
    /// The AI asks to apply a sandbox fit (M49 09b); the client MUST ask
    /// yes or no — never a session approval — then return
    /// `Request::ApplyFitResponse`. `lines` name every write and every
    /// grant, one plain-language line each.
    ApplyFitPrompt {
        id: String,
        target: String,
        lines: Vec<String>,
    },
    /// The AI wants to open a PTY shell in a sandbox built from `profile`
    /// (M50 03a); the client shows the panel (`lines`, one plain-language
    /// grant each), may grant the profile for the session, then returns
    /// `Request::SandboxShellResponse`.
    SandboxShellPrompt {
        id: String,
        profile: String,
        lines: Vec<String>,
        /// Some(command) when the prompt is `run_sandbox`'s (M50 04b): the
        /// command to run once. Asked every time — no session grant.
        #[serde(default)]
        command: Option<String>,
        /// Some(action) when the prompt is a port tool's (M50 09c): what
        /// the change is, e.g. `publish port 8080 from sandbox …`. Asked
        /// every time — no session grant.
        #[serde(default)]
        action: Option<String>,
    },
    /// The AI wants to call an MCP server's tool (M44); the client MUST
    /// prompt the user, then return `Request::McpCallResponse`. `arguments` is
    /// pretty JSON, masked and cut; the hints are the server's own and
    /// display-only.
    McpCallPrompt {
        id: String,
        server: String,
        tool: String,
        arguments: String,
        #[serde(default)]
        read_only_hint: Option<bool>,
        #[serde(default)]
        destructive_hint: Option<bool>,
    },
    /// The AI wants to write a runbook; the client MUST show the content and
    /// prompt the user for approval, then return `Request::RunbookWriteResponse`.
    /// `existing_content` is `Some` when the runbook already exists on disk —
    /// the file's whole text, frontmatter included, as `content` is — so the
    /// client can render a diff instead of the raw new content.
    RunbookWritePrompt {
        id: String,
        runbook_name: String,
        content: String,
        #[serde(default)]
        existing_content: Option<String>,
    },
    /// The AI wants to delete a runbook; the client MUST show affected jobs and
    /// prompt the user for approval, then return `Request::RunbookDeleteResponse`.
    RunbookDeletePrompt {
        id: String,
        runbook_name: String,
        /// Names of scheduled jobs that reference this runbook.
        active_jobs: Vec<String>,
    },
    /// The alerts the daemon currently holds as firing, worst first (response
    /// to `Request::AlertList`, M37 phase 01). Also pushed over the presence
    /// connection whenever the active-alert record changes.
    AlertState { alerts: Vec<AlertBadge> },
    /// The session's live counters (M37 phase 02b), pushed over the presence
    /// connection whenever they change and once at attach. `background` is
    /// the session's running `wait: false` commands, `ghosts` the daemon-wide
    /// active ghost runs, `shells` the session's open PTY shells, `sandboxes`
    /// the live sandbox shells the session or the user owns (05c). Older
    /// clients that predate `sandboxes` ignore it via `deny_unknown_fields`'
    /// absence; older daemons omit it, and `#[serde(default)]` reads it as 0.
    SessionCounters {
        background: u32,
        ghosts: u32,
        shells: u32,
        #[serde(default)]
        sandboxes: u32,
    },
    /// The AI wants to perform a file operation; the client MUST show a colored
    /// diff and prompt the user for approval, then return `Request::EditFileResponse`.
    ///
    /// `operation` is one of `"edit"` | `"create"` | `"delete"` | `"copy"`.
    /// For `"edit"`: `existing_content` = original file, `new_content` = result after replacement.
    /// For `"create"`: `existing_content` = None, `new_content` = content to write.
    /// For `"delete"`: `existing_content` = current file content, `new_content` = None.
    /// For `"copy"`:  `existing_content` = None, `new_content` = source content,
    ///                `dest_path` = destination path.
    EditFilePrompt {
        id: String,
        path: String,
        operation: String,
        #[serde(default)]
        existing_content: Option<String>,
        #[serde(default)]
        new_content: Option<String>,
        #[serde(default)]
        dest_path: Option<String>,
        /// true = the edit runs as root via the privilege tool; the client
        /// never auto-approves such an edit and says so in the panel.
        #[serde(default)]
        sudo: bool,
        /// true = an edit the client can never auto-approve: no session-wide
        /// file-edit approval and no per-path grant covers it, `[A]` approves
        /// **this** edit only, and the panel says so. Defaulted `false` so an
        /// old frame still decodes.
        #[serde(default)]
        always_asked: bool,
        /// Set only by the config tools: `"live"` when the change applies on
        /// reload, `"restart"` when it needs the next daemon start. The
        /// panel prints the corresponding line. Defaulted so an old frame
        /// still decodes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        takes_effect: Option<String>,
    },

    /// Sent after each AI turn completes, carrying the prompt token count from
    /// that turn. The client uses this to update the context-budget display.
    /// `output_tokens` is the turn's total over every model call in it (M37
    /// phase 02b) — the throughput slot's numerator. Defaulted so a frame
    /// from an older daemon still decodes.
    UsageUpdate {
        prompt_tokens: u32,
        #[serde(default)]
        output_tokens: u32,
    },
    /// Sent periodically while the daemon is waiting for a slow LLM to produce
    /// the next token. The client treats this as a no-op; receiving it resets
    /// the per-token deadline so slow local models don't trigger a timeout.
    KeepAlive,
    /// Confirmation that the session's active model was changed (response to `SetModel`).
    ModelChanged { model: String },
    /// All configured model names and the session's current active model
    /// (response to `ListModels`).
    /// Each entry is `(key_name, model_id)` — e.g. `("opus", "claude-opus-4-6")`.
    ModelList {
        models: Vec<(String, String)>,
        active: String,
    },
    /// Sandbox status snapshot (response to `Request::ContainerStatus`).
    ContainerStatus { report: ContainerStatusReport },
    /// Daemon status snapshot returned in response to `Request::Status` (F1).
    /// The payload's fields live in `DaemonStatusReport`.
    DaemonStatus(DaemonStatusReport),
    /// Confirmation that a session was saved (response to `SaveSession`).
    SessionSaved { name: String },
    /// Confirmation that a session was loaded (response to `LoadSession`).
    /// `banner` is shown to the user as a styled announcement; it also describes
    /// the stale-reference warning the AI should heed.
    SessionLoaded {
        name: String,
        message_count: usize,
        turn_count: usize,
        banner: String,
    },
    /// All saved sessions (response to `ListSavedSessions`).
    SavedSessionList { sessions: Vec<SessionSummary> },

    /// The restart is going ahead (response to `Request::Restart`): `pid` is
    /// the old daemon's PID, and it shuts down through its normal SIGTERM
    /// path after the successor is spawned.
    Restarting {
        /// The restarting (old) daemon's PID.
        pid: u32,
    },

    /// The reload report (response to `Request::Reload`). Both lists name
    /// dotted config keys, sorted, never values.
    Reloaded {
        /// Keys swapped into the running config on this reload.
        applied: Vec<String>,
        /// Keys that changed under a restart-only section and are still held
        /// at their running values until the daemon restarts.
        restart_required: Vec<String>,
        /// The config report's `Warning` diagnostics, in report order.
        /// Empty from a daemon that predates M46 01b (`#[serde(default)]`,
        /// no protocol bump).
        #[serde(default)]
        warnings: Vec<String>,
    },
    /// The answer to `Request::ConfigRunning`: one entry per waiting leaf, sorted.
    ConfigRunning { values: Vec<RunningValue> },

    /// Effective limits config + live session counters (response to `QueryLimits`).
    LimitsInfo {
        /// Effective limits from `config.limits`.
        limits: LimitsSummary,
        /// Number of turns completed so far in this session.
        turn_count: usize,
        /// Cumulative non-approval-gated tool calls executed in this session.
        tool_calls_this_session: usize,
        /// Current number of messages in this session's history.
        history_len: usize,
    },
    /// One notice streamed to a `Subscribe` connection.
    Notice { notice: crate::bus::Notice },
}

#[cfg(test)]
#[path = "ipc_tests.rs"]
mod tests;

#[cfg(test)]
mod counters_wire_tests {
    use super::Response;

    /// A `UsageUpdate` without `output_tokens` — an older daemon — still
    /// decodes, defaulted to 0 (M37 02b).
    #[test]
    fn usage_update_decodes_without_output_tokens() {
        let frame: Response = serde_json::from_str(r#"{"UsageUpdate":{"prompt_tokens":420}}"#)
            .expect("a frame without output_tokens decodes");
        match frame {
            Response::UsageUpdate {
                prompt_tokens,
                output_tokens,
            } => {
                assert_eq!(prompt_tokens, 420);
                assert_eq!(output_tokens, 0, "the field defaults to 0");
            }
            other => panic!("expected UsageUpdate, got {other:?}"),
        }
    }

    /// The turn's output tokens round-trip on the wire.
    #[test]
    fn usage_update_carries_output_tokens() {
        let frame = Response::UsageUpdate {
            prompt_tokens: 420,
            output_tokens: 1_140,
        };
        let wire = serde_json::to_string(&frame).expect("the frame serializes");
        let back: Response = serde_json::from_str(&wire).expect("the frame round-trips");
        match back {
            Response::UsageUpdate {
                prompt_tokens,
                output_tokens,
            } => {
                assert_eq!(prompt_tokens, 420);
                assert_eq!(output_tokens, 1_140);
            }
            other => panic!("expected UsageUpdate, got {other:?}"),
        }
        assert!(
            wire.contains("output_tokens"),
            "the field is on the wire: {wire}"
        );
    }

    /// `SessionCounters` round-trips with its fields, and a frame without
    /// `sandboxes` (02b's shape) reads `sandboxes: 0` (05c).
    #[test]
    fn session_counters_round_trips() {
        let frame = Response::SessionCounters {
            background: 2,
            ghosts: 1,
            shells: 3,
            sandboxes: 0,
        };
        assert_eq!(frame.kind(), "SessionCounters");
        let wire = serde_json::to_string(&frame).expect("the frame serializes");
        assert!(
            wire.contains("\"SessionCounters\""),
            "the wire name: {wire}"
        );
        let back: Response = serde_json::from_str(&wire).expect("the frame round-trips");
        assert_eq!(back, frame);
    }

    #[test]
    fn a_counters_frame_without_sandboxes_deserialises() {
        let frame: Response = serde_json::from_str(
            "{\"SessionCounters\":{\"background\":2,\"ghosts\":1,\"shells\":3}}",
        )
        .expect("the 02b frame parses");
        let Response::SessionCounters {
            background,
            ghosts,
            shells,
            sandboxes,
        } = frame
        else {
            panic!("expected SessionCounters");
        };
        assert_eq!(
            (background, ghosts, shells, sandboxes),
            (2, 1, 3, 0),
            "a frame without sandboxes reads sandboxes: 0"
        );
    }
}

#[cfg(test)]
mod trial_wire_tests {
    use super::{Request, Response};

    /// A `TrialPrompt` serialises and deserialises with its target and
    /// grants intact (M49 07b1).
    #[test]
    fn trial_prompt_and_response_round_trip() {
        let frame = Response::TrialPrompt {
            id: "t1".to_string(),
            target: "job:a1".to_string(),
            grants: vec![
                "host: api.example.com:443".to_string(),
                "mount: /srv/data at /data, read-only".to_string(),
            ],
        };
        assert_eq!(frame.kind(), "TrialPrompt");
        let wire = serde_json::to_string(&frame).expect("the frame serializes");
        let back: Response = serde_json::from_str(&wire).expect("the frame round-trips");
        let Response::TrialPrompt { id, target, grants } = back else {
            panic!("expected TrialPrompt, got {back:?}");
        };
        assert_eq!(id, "t1");
        assert_eq!(target, "job:a1");
        assert_eq!(
            grants,
            vec![
                "host: api.example.com:443".to_string(),
                "mount: /srv/data at /data, read-only".to_string()
            ]
        );

        let reply = Request::TrialResponse {
            id: "c1".to_string(),
            approved: true,
        };
        let wire = serde_json::to_string(&reply).expect("the request serializes");
        let back: Request = serde_json::from_str(&wire).expect("the request round-trips");
        assert!(
            matches!(back, Request::TrialResponse { ref id, approved: true } if id == "c1"),
            "{back:?}"
        );
    }
}

#[cfg(test)]
mod apply_fit_wire_tests {
    use super::{Request, Response};

    /// An `ApplyFitPrompt` serialises and deserialises with its target and
    /// lines intact (M49 09b1).
    #[test]
    fn apply_fit_prompt_and_response_round_trip() {
        let frame = Response::ApplyFitPrompt {
            id: "a1".to_string(),
            target: "job:a1".to_string(),
            lines: vec![
                "profile fit-job-a1: written to config.toml".to_string(),
                "grant: host: api.example.com".to_string(),
            ],
        };
        assert_eq!(frame.kind(), "ApplyFitPrompt");
        let wire = serde_json::to_string(&frame).expect("the frame serializes");
        let back: Response = serde_json::from_str(&wire).expect("the frame round-trips");
        let Response::ApplyFitPrompt { id, target, lines } = back else {
            panic!("expected ApplyFitPrompt, got {back:?}");
        };
        assert_eq!(id, "a1");
        assert_eq!(target, "job:a1");
        assert_eq!(
            lines,
            vec![
                "profile fit-job-a1: written to config.toml".to_string(),
                "grant: host: api.example.com".to_string()
            ]
        );

        let reply = Request::ApplyFitResponse {
            id: "c1".to_string(),
            approved: true,
        };
        let wire = serde_json::to_string(&reply).expect("the request serializes");
        let back: Request = serde_json::from_str(&wire).expect("the request round-trips");
        assert!(
            matches!(back, Request::ApplyFitResponse { ref id, approved: true } if id == "c1"),
            "{back:?}"
        );
    }
}

#[cfg(test)]
mod sandbox_shell_wire_tests {
    use super::{Request, Response};

    /// A `SandboxShellPrompt` serialises and deserialises with its profile
    /// and lines intact (M50 03a).
    #[test]
    fn a_sandbox_shell_prompt_round_trips() {
        let frame = Response::SandboxShellPrompt {
            id: "s1".to_string(),
            profile: "default".to_string(),
            lines: vec![
                "profile: default".to_string(),
                "network: none (no host is reachable)".to_string(),
            ],
            command: None,
            action: None,
        };
        assert_eq!(frame.kind(), "SandboxShellPrompt");
        let wire = serde_json::to_string(&frame).expect("the frame serializes");
        let back: Response = serde_json::from_str(&wire).expect("the frame round-trips");
        let Response::SandboxShellPrompt {
            id,
            profile,
            lines,
            command,
            ..
        } = back
        else {
            panic!("expected SandboxShellPrompt, got {back:?}");
        };
        assert_eq!(id, "s1");
        assert_eq!(profile, "default");
        assert_eq!(command, None, "an open's prompt carries no command");
        assert_eq!(
            lines,
            vec![
                "profile: default".to_string(),
                "network: none (no host is reachable)".to_string()
            ]
        );
    }

    /// A `run_sandbox` prompt carries its command through the wire intact,
    /// and a frame JSON without `command` deserialises to `None` (M50 04b).
    #[test]
    fn a_sandbox_prompt_with_a_command_round_trips() {
        let frame = Response::SandboxShellPrompt {
            id: "s2".to_string(),
            profile: "default".to_string(),
            lines: vec!["profile: default".to_string()],
            command: Some("echo hi".to_string()),
            action: None,
        };
        let wire = serde_json::to_string(&frame).expect("the frame serializes");
        assert!(
            wire.contains("\"command\":\"echo hi\""),
            "the command rides on the wire: {wire}"
        );
        let back: Response = serde_json::from_str(&wire).expect("the frame round-trips");
        let Response::SandboxShellPrompt { command, .. } = back else {
            panic!("expected SandboxShellPrompt, got {back:?}");
        };
        assert_eq!(command.as_deref(), Some("echo hi"));

        let mut bare = serde_json::to_value(&frame).expect("the frame is JSON");
        bare["SandboxShellPrompt"]
            .as_object_mut()
            .expect("a struct variant is an object")
            .remove("command");
        let wire = serde_json::to_string(&bare).expect("the stripped frame serializes");
        let back: Response = serde_json::from_str(&wire).expect("a stripped frame round-trips");
        let Response::SandboxShellPrompt { command, .. } = back else {
            panic!("expected SandboxShellPrompt, got {back:?}");
        };
        assert_eq!(command, None, "a missing command deserialises to None");
    }

    /// A port-tool prompt's `action` round-trips whole, and a frame JSON
    /// without `action` decodes to `None` (M50 09c).
    #[test]
    fn a_sandbox_prompt_with_an_action_round_trips() {
        let frame = Response::SandboxShellPrompt {
            id: "s3".to_string(),
            profile: "web".to_string(),
            lines: vec!["reachable from this machine only (127.0.0.1)".to_string()],
            command: None,
            action: Some("publish port 8080 from sandbox m50-probe-ports (shell s3)".to_string()),
        };
        let value = serde_json::to_value(&frame).expect("the frame is JSON");
        assert_eq!(
            value["SandboxShellPrompt"]["action"],
            serde_json::json!("publish port 8080 from sandbox m50-probe-ports (shell s3)"),
            "the action rides on the wire"
        );
        let wire = serde_json::to_string(&frame).expect("the frame serializes");
        let back: Response = serde_json::from_str(&wire).expect("the frame round-trips");
        assert_eq!(back, frame, "the frame round-trips whole");

        let mut bare = serde_json::to_value(&frame).expect("the frame is JSON");
        bare["SandboxShellPrompt"]
            .as_object_mut()
            .expect("a struct variant is an object")
            .remove("action");
        let wire = serde_json::to_string(&bare).expect("the stripped frame serializes");
        let back: Response = serde_json::from_str(&wire).expect("a stripped frame round-trips");
        let Response::SandboxShellPrompt { action, .. } = back else {
            panic!("expected SandboxShellPrompt, got {back:?}");
        };
        assert_eq!(action, None, "a missing action deserialises to None");
    }

    /// A `SandboxShellResponse` round-trips both ways; a wire form without
    /// `user_message` decodes to `None` (M50 03a).
    #[test]
    fn a_sandbox_shell_response_round_trips() {
        let reply = Request::SandboxShellResponse {
            id: "c1".to_string(),
            approved: true,
            user_message: None,
        };
        let wire = serde_json::to_string(&reply).expect("the request serializes");
        let back: Request = serde_json::from_str(&wire).expect("the request round-trips");
        assert!(
            matches!(back, Request::SandboxShellResponse { ref id, approved: true, user_message: None } if id == "c1"),
            "{back:?}"
        );

        let without_message: Request =
            serde_json::from_str(r#"{"SandboxShellResponse":{"id":"c2","approved":false}}"#)
                .expect("a reply without user_message decodes");
        assert!(matches!(
            without_message,
            Request::SandboxShellResponse { ref id, approved: false, user_message: None } if id == "c2"
        ));

        let redirect = Request::SandboxShellResponse {
            id: "c3".to_string(),
            approved: false,
            user_message: Some("use the default profile".to_string()),
        };
        let wire = serde_json::to_string(&redirect).expect("the request serializes");
        let back: Request = serde_json::from_str(&wire).expect("the request round-trips");
        assert!(
            matches!(
                back,
                Request::SandboxShellResponse {
                    ref id,
                    approved: false,
                    user_message: Some(ref msg)
                } if id == "c3" && msg == "use the default profile"
            ),
            "{back:?}"
        );
    }
}
