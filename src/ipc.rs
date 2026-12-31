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

mod factory;
pub use factory::*;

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
pub const PROTOCOL_VERSION: u32 = 2;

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
    ShellInput { id: String, bytes: Vec<u8> },
    /// Open a PTY shell owned by the user (`/shell [host]`, M23), on the
    /// daemon host or on a configured `[hosts.<name>]` host. Answered with
    /// `Response::ShellOpened`.
    ShellOpen { host: Option<String> },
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
    ShellSignal { id: String, signal: String },
    /// Resize one PTY shell's terminal (M23).
    ShellResize { id: String, rows: u16, cols: u16 },
    /// Watch one PTY shell (M23): its current screen, then — with `follow` —
    /// its live output until the shell exits or the client disconnects.
    ShellTail { id: String, follow: bool },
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
    ShellLogRead { id: String },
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
        /// The turn has no human attached: the client is `daemoneye ask
        /// --raw`, whose stdout is consumed by another program. The gate
        /// never prompts; an ask becomes the no-human refusal. Defaulted so
        /// an older client still deserialises as `false`.
        #[serde(default)]
        unattended: bool,
    },
    /// User-supplied credential (password / passphrase) in response to
    /// `Response::CredentialPrompt`. The daemon injects it into the background tmux window.
    CredentialResponse { id: String, credential: Credential },
    /// The one approval gate's reply to a `Response::ApprovalPrompt` (M51
    /// 04a). The old per-tool responses keep working until phase 06.
    ApprovalResponse { id: String, answer: ApprovalAnswer },
    /// Re-collect the system context (OS info, memory, processes, history).
    /// Daemon responds with Response::Ok when done.
    Refresh,
    /// Change one scheduled job's sandbox by its full id (`daemoneye schedule
    /// set <id> --sandbox …`, M48 06d). The daemon applies the same rule as
    /// the `update_schedule` tool and answers `Response::Ok` or
    /// `Response::Error`.
    ScheduleSetSandbox { job_id: String, sandbox: String },
    /// Switch the active model for the given session.
    /// The daemon validates the name against configured models and responds with
    /// `Response::ModelChanged` on success or `Response::Error` if unknown.
    SetModel { session_id: String, model: String },
    /// List all configured model names and the session's current active model.
    /// The daemon responds with `Response::ModelList`.
    ListModels { session_id: String },
    /// Query the daemon's current operational status (F1).
    Status,
    /// Query sandbox runtime health and the containers this daemon owns.
    /// Separate from `Status` because collecting it spawns the container
    /// runtime, which `Status` must not wait on.
    ContainerStatus,
    /// Query the effective limits config and this session's live counters.
    /// The daemon responds with `Response::LimitsInfo`.
    QueryLimits { session_id: String },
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
    DeleteSavedSession { name: String },
    /// Rename a saved session.
    /// Returns `Response::Ok` on success, `Response::Error` on failure.
    RenameSavedSession { old_name: String, new_name: String },
    /// Cancel the in-flight turn of a session. Sent on a fresh connection
    /// (out-of-band) by the chat client when the user interrupts, so the
    /// streaming connection's reader is never contended.
    Cancel { session_id: String },
    /// Hand off the session's running foreground command now, without
    /// waiting for the hand-off point. Sent on a fresh connection
    /// (out-of-band) like `Cancel`, so there is no protocol bump. The
    /// daemon answers `Response::Ok` whether or not anything was running.
    HandOffNow { session_id: String },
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
    Subscribe { filter: crate::bus::Filter },
    /// Run one `/approvals <args>` command against a session's approval
    /// state (M51 07a). Answered with `Response::Approvals`.
    Approvals {
        /// The chat session whose approval state the command acts on.
        session_id: String,
        /// The command's arguments, e.g. `""`, `"file_edits on"`, `"yolo off"`.
        args: String,
    },
    /// The live chat rows and the runs in flight, for `top` (M52 09b1).
    /// Read-only; answered with `Response::TopState`.
    TopState,
    /// Start a factory run for `milestone` in `repo` (M54 06b). The client
    /// resolves `repo` to an absolute path; a relative path is refused.
    /// With a `goal`, `milestone` is empty and the architect plans one (M54
    /// 10b2). Answered with `Response::FactoryStarted`, or `Response::Error`.
    FactoryStart {
        repo: String,
        #[serde(default)]
        milestone: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        goal: Option<String>,
    },
    /// Try each factory role's model with one small call (M54 09). `repo`, an
    /// absolute path, is the repository whose `rexymcp.toml` names the
    /// executor's model when the configuration does not. Answered with
    /// `Response::FactoryKeys`.
    FactoryCheck {
        #[serde(default)]
        repo: Option<String>,
    },
    /// Every factory project with the run that says where it stands (M54
    /// 10a). Answered with `Response::FactoryProjects`.
    FactoryProjects,
    /// One factory project's page, by the project's name or a run's id (M54
    /// 10d2). Answered with `Response::FactoryView`, or `Response::Error`.
    FactoryView { project: String },
    /// Where the factory runs stand (M54 06b). With `run`, only that run, or
    /// the runs of the project of that name; an unknown one is refused.
    /// Answered with `Response::FactoryRuns`.
    FactoryStatus {
        #[serde(default)]
        run: Option<String>,
    },
    /// Answer a factory run's open park (M54 06b). `answer` is `approve`,
    /// `reject` or `stop`; any other word is refused with `Response::Error`
    /// naming the three. Answered with `Response::FactoryDone`.
    FactoryAnswer {
        run: String,
        #[serde(default)]
        park: Option<String>,
        answer: String,
        #[serde(default)]
        note: Option<String>,
    },
    /// Stop a factory run (M54 06b): a live run stops after its current
    /// step, a parked or queued run finishes at once. A person's stop
    /// finishes the run, so a restart never resumes it. Answered with
    /// `Response::FactoryDone`.
    FactoryStop { run: String },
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

/// Messages sent from the daemon back to the CLI client.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[allow(clippy::large_enum_variant)] // DaemonStatus is large by design; boxing would add indirection to every IPC response match
pub enum Response {
    /// Acknowledgment of a successful request.
    Ok,
    /// Every configured MCP server, with its state, transport and tools (M44 04b).
    McpServers { servers: Vec<McpServerInfo> },
    /// The `/approvals` panel (M51 07a): the command's lines and the
    /// session's resulting approval state.
    Approvals {
        /// The panel lines, confirmations first, then the list.
        lines: Vec<String>,
        /// The session's approval state after the command ran.
        state: ApprovalState,
    },
    /// The session's approval state pushed to the status bar (M51 07c): one
    /// frame whenever the daemon records or clears a grant, or YOLO changes.
    ApprovalState {
        /// The session's current approval state.
        state: ApprovalState,
    },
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
    /// The one approval gate's prompt (M51 04a). The client's panel is
    /// phase 04b; until then a client answers it `Deny`.
    ApprovalPrompt(ApprovalPromptFrame),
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
    /// Emitted when a tool call was approved without anyone being asked —
    /// by a `safe` classification, a session grant, the config or YOLO.
    /// `source` names which (`"safe"`, `"session"`, `"config"` or `"yolo"`),
    /// and `where_label` / `lines` are the gate call's own, the same facts
    /// the approval panel shows. Not sent when a person was asked: the
    /// client showed that panel itself.
    ToolApproved {
        id: String,
        source: String,
        #[serde(default)]
        where_label: Option<String>,
        #[serde(default)]
        lines: Vec<String>,
    },
    /// The last whole lines of a foreground command that is still running
    /// (M52 03a). Kept on the wire so an older peer still decodes it: this
    /// daemon no longer sends it, and the chat ignores it — the `ToolResult`
    /// that follows carries the whole output.
    ToolOutput {
        tool_call_id: String,
        lines: Vec<String>,
    },
    /// The alerts the daemon currently holds as firing, worst first (response
    /// to `Request::AlertList`, M37 phase 01). Also pushed over the presence
    /// connection whenever the active-alert record changes.
    AlertState { alerts: Vec<AlertBadge> },
    /// The factory's counts, pushed over the presence connection at attach
    /// and whenever they change (M54 10d1).
    FactoryCounts(FactoryCounts),
    /// The session's live counters (M37 phase 02b), pushed over the presence
    /// connection whenever they change and once at attach. `background` is
    /// the session's running `wait: false` commands, `ghosts` the daemon-wide
    /// active ghost runs, `shells` the session's open PTY shells, `sandboxes`
    /// the live sandbox shells the session or the user owns (05c). Older
    /// clients that predate `sandboxes` ignore it via `deny_unknown_fields`'
    /// absence; older daemons omit them, and `#[serde(default)]` reads the
    /// counts as 0 and `running` as empty.
    SessionCounters {
        background: u32,
        ghosts: u32,
        shells: u32,
        #[serde(default)]
        sandboxes: u32,
        #[serde(default)]
        running: Vec<types::BackgroundRun>,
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
    /// The live chat rows and the runs in flight (response to
    /// `Request::TopState`, M52 09b1).
    TopState(TopState),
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
    /// A factory run started (response to `Request::FactoryStart`, M54 06b).
    /// `queued` is true when the run waits for a free slot rather than
    /// running now.
    /// `note` is what the person should know of how it works.
    FactoryStarted {
        run: String,
        queued: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// The factory runs (response to `Request::FactoryStatus`, M54 06b),
    /// newest first.
    FactoryRuns { runs: Vec<FactoryRunSummary> },
    /// Whether each factory role's model answers (response to
    /// `Request::FactoryCheck`, M54 09).
    FactoryKeys { probes: Vec<FactoryKeyProbe> },
    /// The factory's projects by name (response to
    /// `Request::FactoryProjects`, M54 10a).
    FactoryProjects { projects: Vec<FactoryProject> },
    /// One factory project's page (response to `Request::FactoryView`, M54
    /// 10d2).
    FactoryView { view: Box<FactoryView> },
    /// A factory control completed (response to `Request::FactoryAnswer`
    /// and `Request::FactoryStop`, M54 06b): one sentence naming what
    /// happened.
    FactoryDone { message: String },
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

    /// `SessionCounters` round-trips with its fields, a frame carrying
    /// `running` round-trips the list (M52 03d1), and an old frame without
    /// `running` (02b's shape) decodes with the list empty and `sandboxes: 0`.
    #[test]
    fn session_counters_carry_the_running_list() {
        let frame = Response::SessionCounters {
            background: 2,
            ghosts: 1,
            shells: 3,
            sandboxes: 0,
            running: vec![crate::ipc::BackgroundRun {
                shell: "s5".to_string(),
                where_label: "matt@pinky:s5".to_string(),
                command: "cargo build".to_string(),
                started_unix: 1_700_000_000,
            }],
        };
        assert_eq!(frame.kind(), "SessionCounters");
        let wire = serde_json::to_string(&frame).expect("the frame serializes");
        assert!(
            wire.contains("\"SessionCounters\""),
            "the wire name: {wire}"
        );
        let back: Response = serde_json::from_str(&wire).expect("the frame round-trips");
        assert_eq!(back, frame, "the running list round-trips");

        let old: Response = serde_json::from_str(
            "{\"SessionCounters\":{\"background\":2,\"ghosts\":1,\"shells\":3}}",
        )
        .expect("the 02b frame parses");
        let Response::SessionCounters {
            background,
            ghosts,
            shells,
            sandboxes,
            running,
        } = old
        else {
            panic!("expected SessionCounters");
        };
        assert_eq!(
            (background, ghosts, shells, sandboxes),
            (2, 1, 3, 0),
            "a frame without sandboxes reads sandboxes: 0"
        );
        assert!(
            running.is_empty(),
            "a frame from an older daemon decodes with the list empty"
        );

        // A 2.24.0 run carries no `where_label` (M53 05b): it decodes empty,
        // and the chat shows the bare shell id.
        let run: crate::ipc::BackgroundRun =
            serde_json::from_str("{\"shell\":\"s5\",\"command\":\"make\",\"started_unix\":1}")
                .expect("a run without where_label parses");
        assert_eq!(run.where_label, "", "no label from an older daemon");
    }

    /// `ToolApproved` round-trips with all its fields, and a frame without
    /// `where_label` and `lines` still decodes.
    #[test]
    fn tool_approved_round_trips() {
        let frame = Response::ToolApproved {
            id: "t1".to_string(),
            source: "session".to_string(),
            where_label: Some("matt@pinky:s0".to_string()),
            lines: vec!["echo hi".to_string()],
        };
        assert_eq!(frame.kind(), "ToolApproved");
        let wire = serde_json::to_string(&frame).expect("the frame serializes");
        assert!(wire.contains("\"ToolApproved\""), "the wire name: {wire}");
        let back: Response = serde_json::from_str(&wire).expect("the frame round-trips");
        assert_eq!(back, frame);

        let old: Response = serde_json::from_str(r#"{"ToolApproved":{"id":"t1","source":"yolo"}}"#)
            .expect("a frame without where_label and lines decodes");
        match old {
            Response::ToolApproved {
                id,
                source,
                where_label,
                lines,
            } => {
                assert_eq!(id, "t1");
                assert_eq!(source, "yolo");
                assert_eq!(where_label, None, "where_label defaults to none");
                assert!(lines.is_empty(), "lines defaults to empty");
            }
            other => panic!("expected ToolApproved, got {other:?}"),
        }
    }
}
