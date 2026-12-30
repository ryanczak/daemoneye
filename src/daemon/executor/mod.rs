mod bg_shell;
mod bg_stop;
pub(crate) mod chat_sandbox;
pub(crate) mod client;
mod dispatch_artifacts;
mod dispatch_background;
mod dispatch_config;
mod dispatch_context;
mod dispatch_factory;
mod dispatch_files;
mod dispatch_fit;
mod dispatch_fit_apply;
mod dispatch_foreground;
mod dispatch_mcp;
mod dispatch_memory;
mod dispatch_meta;
mod dispatch_open_shell;
mod dispatch_runs;
mod dispatch_sandboxes;
mod dispatch_schedule;
mod dispatch_send_input;
mod dispatch_shells;
mod dispatch_skills;
mod dispatch_skills_write;
mod file_ops;
pub mod fit_apply_commit;
pub mod fit_ghost;
pub mod fit_trial_ghost;
mod ghost_exec;
pub(crate) mod ghost_remote;
pub mod ghost_sandbox;
pub mod ghost_skill_staging;
mod handoff;
pub(crate) mod host_gate;
// The gate's two public pieces are reachable as `super::…` for this
// module's children (`ghost_exec.rs`, `knowledge/ghost.rs`) and through
// their `use super::*` globs for the dispatch arms.
pub(crate) use host_gate::{
    ghost_host_refusal, refuse_ghost_host, resolve_host, resolve_host_for_self_open,
};
pub(crate) mod knowledge;
#[cfg(test)]
mod mutation_events_tests;
mod route;
pub mod sbx;
pub mod sbx_budget;
pub mod sbx_clone;
pub mod sbx_cloud_ledger;
pub mod sbx_fit;
pub mod sbx_lifecycle;
pub mod sbx_secrets;
pub mod sbx_trial;
pub(crate) mod schedule;
pub(crate) mod shell_exec;
pub mod shell_label;
pub mod shell_sandbox;
pub(crate) mod tool_hint;

mod command_gate;
#[cfg(test)]
pub(crate) use command_gate::approvals_guard;
use command_gate::ask_command_gate;

pub(crate) use handoff::hand_off_now;

use crate::ai::{CallKind, PendingCall, RunLogCall};
use crate::daemon::policy::GhostPolicy;
use crate::daemon::session::{SessionStore, with_sessions};
use crate::ipc::Response;
use crate::scheduler::ScheduleStore;
use crate::shell::Owner;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Session identifiers threaded through the tool-call dispatch chain.
#[derive(Clone, Copy)]
pub struct SessionCtx<'a> {
    pub session_id: Option<&'a str>,
    pub sessions: &'a SessionStore,
    pub shells: &'a crate::shell::ShellRegistry,
    pub bus: &'a Arc<crate::bus::Bus>,
    pub sandboxes: &'a super::executor::ghost_sandbox::SandboxState,
    pub mcp: &'a crate::mcp::McpSupervisor,
    pub cancel: Option<&'a crate::daemon::run::RunCancelSignal>,
    /// The daemon's run registry, for the config tools that refuse or name
    /// in-flight ghost runs (`restart_daemon`).
    pub runs: &'a crate::daemon::run::RunRegistry,
    /// A human is attached to this turn and can answer a gate prompt. False
    /// only for `daemoneye ask --raw` turns.
    pub human: bool,
    /// The whole daemon, for the factory tools. `None` where a test has none.
    pub daemon: Option<&'a Arc<crate::daemon::state::DaemonState>>,
}

/// Ghost shell policy context.
#[derive(Clone, Copy)]
pub(super) struct GhostCtx<'a> {
    pub policy: Option<&'a crate::daemon::policy::GhostPolicy>,
    pub is_ghost: bool,
}

struct ApprovalRequest<'a> {
    id: &'a str,
    cmd: &'a str,
    background: bool,
    /// The `host` argument the call names, verbatim — `None` means the daemon
    /// host. Carried only so the prompt can classify and name the
    /// destination; the call's own host resolution is untouched.
    host: Option<&'a str>,
    /// The user-owned shell (`/shell`) the call is aimed at, if any. Such a
    /// prompt is classified `UserShell`, which no session grant covers.
    user_shell: Option<&'a str>,
    /// The command is a launch (`interactive: true` or an auto-upgraded
    /// recognised interactive command): it keeps the shell and nothing waits
    /// for it. Display-only — the panel names the fact; classification and
    /// the ghost `is_safe` check read the command string alone.
    interactive: bool,
    /// Where the command runs, as `user@host:sN` — the shell picked before
    /// the prompt and pinned for the run. `None` for a background prompt,
    /// which names no shell.
    shell_label: Option<String>,
    /// The chat session the approval is for, as the log lines name it.
    session_id: Option<&'a str>,
    /// The prompt's own sudo fact, from the call's fields, not the panel
    /// string: `send_input` sets it from the text the shell receives; other
    /// arms leave it `None` and the client decides from the command text.
    sudo: Option<bool>,
    /// The call is `send_input` (typing text into a shell), not
    /// `run_terminal_command`: the panel titles it differently and the text
    /// must never reach the gate as an auto-approvable command.
    is_send_input: bool,
    /// The command leaves the chat sandbox for a shell on the host while
    /// chat sandboxing is on: it is asked through the `sandbox_escape` floor
    /// gate.
    escape: bool,
}

/// The outcome of a single tool call execution.
#[derive(Debug, PartialEq)]
pub enum ToolCallOutcome {
    /// Normal result string to feed back to the AI.
    Result(String),
    /// The user typed a corrective message at the approval prompt.
    /// The caller must abort the current tool chain and inject this text as a
    /// new user turn so the AI can course-correct without seeing a synthetic
    /// tool error.
    UserMessage(String),
    /// A ghost shell session was created and is ready to run its turn loop.
    /// The chat consumer (`handle_client`) `tokio::spawn`s
    /// `trigger_ghost_turn` for the returned session ID; a ghost caller
    /// (`execute_ghost_tool_batch`) awaits the turn inline instead.
    SpawnGhostSession {
        session_id: String,
        runbook_name: String,
        /// Message to return to the AI as the tool result.
        tool_result: String,
        /// Job ID of the spawned ghost (same as session_id).
        job_id: String,
    },
}

impl ToolCallOutcome {
    /// Whether this outcome is a successful tool result — the one success
    /// rule every tally feeds from. `None` when the outcome is not a tool
    /// result at all: a `UserMessage` redirect aborts the chain and is not
    /// a call the tool surface answered, so it counts nothing.
    ///
    /// The `Error:` test is a **prefix** test. A result that merely contains
    /// the substring — `grep: found "Error: x"` — is a success; only a
    /// result that *is* an error line is a failure.
    pub fn succeeded(&self) -> Option<bool> {
        match self {
            ToolCallOutcome::Result(s) => {
                Some(!s.starts_with("Error:") && !s.starts_with("error:"))
            }
            ToolCallOutcome::SpawnGhostSession { .. } => Some(true),
            ToolCallOutcome::UserMessage(_) => None,
        }
    }
}

/// Feed one executed tool call's outcome into the run's tally: one tool
/// call, one success when [`ToolCallOutcome::succeeded`] says it succeeded,
/// and one parse failure when the call was refused for malformed arguments
/// (`CallKind::InvalidArgs`). A non-tool outcome — the `UserMessage`
/// redirect — counts nothing at all.
///
/// Only an outcome that came back from `execute_tool_call` belongs here: a
/// call the caps refused **before** dispatching never reaches the executor
/// and must not be tallied.
pub fn tally_tool_outcome(
    m: &mut crate::daemon::run::RunMetrics,
    call: &PendingCall,
    outcome: &ToolCallOutcome,
) {
    let Some(ok) = outcome.succeeded() else {
        return;
    };
    m.tool_calls = m.tool_calls.saturating_add(1);
    if ok {
        m.tool_successes = m.tool_successes.saturating_add(1);
    }
    if matches!(call.kind, CallKind::InvalidArgs { .. }) {
        m.parse_failures = m.parse_failures.saturating_add(1);
    }
}

/// How long a user has to respond to a credential or write prompt (sudo password, schedule, script).
const USER_PROMPT_TIMEOUT: Duration = Duration::from_secs(120);

// ---------------------------------------------------------------------------
// Namespace resolution (shared by executor and prompt builder)
// ---------------------------------------------------------------------------

/// Build the memory namespace list for a session.
/// Ghost shells get agent namespace + read_namespaces + global fallback.
/// Regular sessions get only `&["global"]`.
pub fn build_memory_namespaces(
    session_id: Option<&str>,
    sessions: &SessionStore,
    is_ghost: bool,
) -> Vec<String> {
    if !is_ghost {
        return vec!["global".to_string()];
    }
    let agent_name: Option<String> = session_id.and_then(|sid| {
        with_sessions(sessions, |store| {
            store.get(sid)?.ghost_config()?.agent.clone()
        })
    });
    let mut namespaces: Vec<String> = Vec::new();
    if let Some(name) = agent_name
        && let Ok(agent) = crate::agents::load_agent(&name)
    {
        namespaces.push(agent.memory_namespace.clone());
        for extra in &agent.read_namespaces {
            namespaces.push(extra.clone());
        }
    }
    if !namespaces.iter().any(|s| s == "global") {
        namespaces.push("global".to_string());
    }
    namespaces
}

// ---------------------------------------------------------------------------
// Main tool dispatcher
// ---------------------------------------------------------------------------

/// Everything `execute_tool_call` needs from the session entry, read in one
/// acquisition. Five separate reads of the same entry preceded this.
#[derive(Default)]
struct DispatchSnapshot {
    ghost_policy: Option<GhostPolicy>,
    tool_policy: Option<crate::agents::ToolPolicy>,
    is_ghost_shell: bool,
    spawn_depth: u8,
    effective_parent_job_id: Option<String>,
    saved_name: Option<String>,
    turn_count: usize,
}

use route::{connect_named_host, edit_file_connects_first};
pub(crate) use route::{
    ghost_input_refusal, ghost_may_run_foreground, ghost_may_send_input, ghost_may_type_into,
};

/// What a shell-command failure tells the model. Both PTY arms render the
/// run error through this one helper so they cannot diverge.
///
/// A `ShellExited` in the chain is a different fact from a timeout: the
/// shell's program is gone, so **the command is not running there** and a
/// retry must aim at a live shell — `shell: "new"` or no `shell` at all —
/// rather than into the same dead one.
fn shell_run_error_text(shell_id: &str, e: &anyhow::Error) -> String {
    let chain = error_chain(e);
    if e.chain().any(|c| c.is::<crate::shell::PromptGivenUp>()) {
        format!(
            "Error running command in shell {shell_id}: {chain}. The password prompt \
             was cancelled with Ctrl-C, so the command did not run with elevated \
             privileges. Fix what the error names before retrying."
        )
    } else if e.chain().any(|c| c.is::<shell_exec::RefusedBeforeWrite>()) {
        // The pre-write refusals raised by the run path carry their own
        // `Error: ` prefix (F10); the cap refusal raised by `registry.rs`
        // does not. Strip exactly one leading one so the sentence reads
        // `Error: …` once, whichever refusal produced it.
        let chain = chain.strip_prefix("Error: ").unwrap_or(&chain).to_string();
        format!(
            "Error: {chain}. Nothing was written, so it is safe to act on the \
             message above."
        )
    } else if e.chain().any(|c| c.is::<crate::shell::ShellExited>()) {
        format!(
            "Error running command in shell {shell_id}: {chain}. That shell has \
             exited, so the command is not running there. Omit `shell` (or pass \
             \"new\") to run it in a live shell."
        )
    } else if let Some(timed_out) = e
        .chain()
        .find_map(|c| c.downcast_ref::<crate::shell::CommandTimedOut>())
    {
        match &timed_out.interrupted {
            Some(outcome) => {
                let code = outcome.exit_code;
                format!(
                    "Error running command in shell {shell_id}: {chain}. The command \
                     timed out and was interrupted with Ctrl-C; it then exited with \
                     code {code}. Its output can be read with read_shell(shell: \
                     \"{shell_id}\")."
                )
            }
            None => {
                format!(
                    "Error running command in shell {shell_id}: {chain}. The command \
                     timed out and Ctrl-C was sent to that shell. A command that stops \
                     on Ctrl-C leaves no exit code and returns the shell to its prompt; \
                     one that ignored it may still be running, and retrying could \
                     double-apply its effect. read_shell_screen(shell: \"{shell_id}\") \
                     shows which."
                )
            }
        }
    } else {
        format!(
            "Error running command in shell {shell_id}: {chain}. \
             The command may still be running in that shell — \
             do not assume it failed outright; retrying could \
             double-apply its effect."
        )
    }
}

/// An error chain as one sentence fragment: `{e:#}` with any trailing full
/// stop (and whitespace) removed, so a caller can append `. <guidance>`
/// without printing `..` when the innermost reason already ended a sentence.
fn error_chain(e: &anyhow::Error) -> String {
    let chain = format!("{e:#}");
    chain.trim_end().trim_end_matches('.').to_string()
}

/// Append the shell the command ran in to a waited `run_terminal_command`
/// result, so the model does not have to guess which shell answered. Used
/// only where the tool result is built: the same text feeds remote
/// `read_file`/`edit_file` through `finish_run`, and there it is the file's
/// contents, which a shell line would corrupt.
fn with_shell_line(text: &str, shell_id: &str, launched: bool) -> String {
    if launched {
        text.to_string()
    } else {
        format!("{text}\n[ran in shell {shell_id}]")
    }
}

/// Say that the command's own directory and variables did not outlive it:
/// without this the model would expect its `cd` to hold.
fn with_subshell_note(text: String, subshell: bool) -> String {
    if subshell {
        format!(
            "{text}\n[this command could end the shell, so it ran in a subshell: its \
             directory and variables do not carry over]"
        )
    } else {
        text
    }
}

/// The chat owner every session-less tool call shares. `daemoneye ask` sends
/// no session id, so every one-shot ask would otherwise share the empty
/// string by accident; a named owner keeps them together deliberately. A
/// real session id is 16 hex characters, so `"ask"` cannot collide with one.
pub(crate) const ASK_OWNER: &str = "ask";

/// The one owner rule for chat tool calls: the session's id, or [`ASK_OWNER`]
/// when the call carries no session (`daemoneye ask`). Nothing is refused —
/// an ask may run commands — but its shells are not anonymous. Shells a
/// running daemon already holds under the old empty-string owner are not
/// migrated; they age out through the existing sweep.
pub(crate) fn chat_owner(session_id: Option<&str>) -> Owner {
    Owner::Chat(session_id.unwrap_or(ASK_OWNER).to_string())
}

/// The one owner rule for executor tool calls: a ghost call's shells are
/// owned by `Owner::Ghost(<session id>)`, a chat or ask call's by what
/// [`chat_owner`] gives. The ghost's end-of-run teardown closes only
/// `Owner::Ghost(<id>)` shells, so a shell the ghost opened must be recorded
/// under that owner or it outlives the run. A session-less ghost call is
/// impossible — a ghost always carries its session id — so it keeps the ask
/// owner rather than inventing a fifth case.
pub(crate) fn call_owner(is_ghost: bool, session_id: Option<&str>) -> Owner {
    if is_ghost && let Some(sid) = session_id {
        Owner::Ghost(sid.to_string())
    } else {
        chat_owner(session_id)
    }
}

/// The sandbox gate a ghost's shell-opening calls share: `None` when the call
/// may go on, otherwise the refusal text. The same two conditions the
/// foreground gate fails closed on — the sandbox is enabled (an open shell is
/// a plain host PTY), or the daemon runs on fallback defaults because its
/// startup `Config::load()` failed (bug-19-1). `tool` names the tool in the
/// startup-failure refusal, since the sentence is shared.
pub(crate) fn ghost_shell_open_refusal(
    is_ghost: bool,
    config: &crate::config::Config,
    startup_failed: Option<&anyhow::Error>,
) -> Option<String> {
    if is_ghost && let Some(e) = startup_failed {
        return Some(format!(
            "Error: {tool} is refused because the running configuration is \
             fallback defaults — the configuration could not be read at startup: \
             {e:#}. Fix or remove that file, then restart the daemon; no shell \
             was opened.",
            tool = "open_shell"
        ));
    }
    (!ghost_may_run_foreground(is_ghost, config.sandbox.enabled)).then(|| {
        "Error: open_shell is refused because the shell would not be sandboxed \
         and the container sandbox is enabled. Run the work through the sandbox \
         instead: re-issue the command with `wait: false` so it runs in a \
         container. No shell was opened."
            .to_string()
    })
}

pub async fn execute_tool_call<C>(
    call: &PendingCall,
    client: &mut C,
    ctx: SessionCtx<'_>,
    schedule_store: &Arc<ScheduleStore>,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    let SessionCtx {
        session_id,
        sessions,
        ..
    } = ctx;
    // ── Pre-fetch session state in one acquisition ───────────────────────────
    let snap = route::load_snapshot(session_id, sessions);
    // ── Tool Policy Enforcement (agent-level) ────────────────────────────────
    if let Some(msg) = snap
        .tool_policy
        .as_ref()
        .and_then(|policy| tool_policy_refusal(policy, call))
    {
        log::info!(
            "Tool policy denied '{}' in session {:?}: {}",
            call.wire_name(),
            session_id,
            msg
        );
        client
            .send(Response::ToolResult {
                tool_call_id: call.id().to_string(),
                output: msg.clone(),
            })
            .await?;
        return Ok(ToolCallOutcome::Result(msg));
    }
    // ── A trial ghost's call outside its sandbox is a need (M49 08a) ─────────
    let policy = snap.ghost_policy.as_ref();
    if let Some(out) = fit_ghost::gate(ctx.sandboxes, session_id, call, policy, client).await? {
        return Ok(out);
    }

    // Announce every call that reaches the route: the client shows a
    // history entry and an elapsed timer for gated calls too.
    if let Err(e) = client
        .send(Response::ToolStarted {
            id: call.id().to_string(),
            tool: call.wire_name().to_string(),
            summary: call.summary(),
        })
        .await
    {
        log::debug!("ToolStarted frame not sent: {e}");
    }
    let tool_start = Instant::now();

    let outcome = route::route(call, client, ctx, schedule_store, snap).await?;

    let (ok, detail) = tool_outcome_detail(&outcome);
    if let Err(e) = client
        .send(Response::ToolFinished {
            id: call.id().to_string(),
            ok,
            elapsed_ms: tool_start.elapsed().as_millis() as u64,
            detail,
        })
        .await
    {
        log::debug!("ToolFinished frame not sent: {e}");
    }

    Ok(outcome)
}

/// The agent tool policy's refusal for `call`, keyed on the name the model
/// used: an MCP call is judged by its `mcp__<server>__<tool>` name, never by
/// the `mcp_call` budget bucket.
fn tool_policy_refusal(
    policy: &crate::agents::policy::ToolPolicy,
    call: &PendingCall,
) -> Option<String> {
    (!policy.permits(call.wire_name())).then(|| {
        format!(
            "Tool '{}' is not permitted for this agent.",
            call.wire_name()
        )
    })
}

/// Extract a human-readable result summary from a tool outcome.
fn tool_outcome_detail(outcome: &ToolCallOutcome) -> (bool, Option<String>) {
    // `ok` comes from `succeeded()` so this feedback and the run tally
    // agree by construction (bug-01-1: two copies of the rule drift).
    let ok = outcome.succeeded().unwrap_or(false);
    let detail = match outcome {
        ToolCallOutcome::UserMessage(_) => Some("redirected".into()),
        ToolCallOutcome::SpawnGhostSession { .. } => Some("ghost spawned".into()),
        ToolCallOutcome::Result(s) => {
            let n = s.lines().count();
            if n > 1 {
                Some(format!("{n} lines"))
            } else {
                None
            }
        }
    };
    (ok, detail)
}

// ---------------------------------------------------------------------------
// Approval gate — shared by foreground, background, and write-operations.
// ---------------------------------------------------------------------------

/// Whether this approval is for a launch — a command that keeps the shell it
/// runs in, so nothing waits for it to exit. True when the call asked for
/// `interactive: true` **or** the command itself is a recognised interactive
/// program, so an auto-upgraded `ssh host` is labelled the same way a
/// `claude` the model asked for is. Display-only: classification and the
/// ghost `is_safe` check read the command string alone.
fn is_launch(interactive: bool, cmd: &str) -> bool {
    interactive || crate::daemon::utils::is_interactive_command(cmd)
}

/// Ask the one gate about a non-ghost command or `send_input` call (M51
/// 05a1) and log the outcome.
///
/// Returns `Ok(Ok(cmd_id))` when the gate approves.
/// Returns `Ok(Err(ToolCallOutcome::Result(msg)))` when the gate refuses —
/// the caller should propagate this as the tool result.
/// Returns `Ok(Err(ToolCallOutcome::UserMessage(text)))` when the user typed
/// a corrective message; the caller should abort the tool chain and inject the
/// text as a new user turn.
/// Returns `Err` on connection EOF.
async fn prompt_and_await_approval<C>(
    req: ApprovalRequest<'_>,
    ghost_policy: Option<&GhostPolicy>,
    human: bool,
    sessions: &SessionStore,
    client: &mut C,
) -> anyhow::Result<Result<usize, ToolCallOutcome>>
where
    C: crate::daemon::executor::client::ToolClient,
{
    // The configured host names, read once for the classification. On a load
    // error the map is empty, so every named host classifies as `new_host` —
    // the honest class for "I could not read the host table".
    let known_hosts: Vec<String> = crate::config::current().hosts.keys().cloned().collect();

    if let Some(outcome) = ghost_auto_outcome(&req, ghost_policy, mode(req.background)) {
        return Ok(outcome);
    }

    ask_command_gate(
        &req,
        &known_hosts,
        ghost_policy.is_some(),
        human,
        sessions,
        client,
    )
    .await
}

/// The mode word the approval log and counters speak: `background` or
/// `foreground`.
fn mode(background: bool) -> &'static str {
    if background {
        "background"
    } else {
        "foreground"
    }
}

/// A ghost policy's auto decision for `cmd`: `Some(Ok)` on auto-approve,
/// `Some(Err)` on the sudo refusal, `None` when a chat prompt must open.
fn ghost_auto_outcome(
    req: &ApprovalRequest<'_>,
    ghost_policy: Option<&GhostPolicy>,
    mode: &str,
) -> Option<Result<usize, ToolCallOutcome>> {
    let policy = ghost_policy?;
    let cmd = req.cmd;
    let background = req.background;
    if policy.is_safe(cmd) {
        log::info!("Ghost Shell auto-approved {}: {}", mode, cmd);
        if background {
            crate::daemon::stats::inc_commands_bg_approved();
        } else {
            crate::daemon::stats::inc_commands_fg_approved();
        }
        let cmd_id = crate::daemon::stats::start_command(cmd, mode);
        if cmd.contains(".daemoneye/scripts/") {
            crate::daemon::stats::inc_scripts_executed();
        }
        crate::daemon::utils::log_event(
            "command_approval",
            serde_json::json!({
                "session": req.session_id.unwrap_or("-"),
                "mode": mode,
                "cmd": cmd,
                "decision": "ghost_auto_approved",
            }),
        );
        return Some(Ok(cmd_id));
    }
    log::info!(
        "Ghost Shell auto-denied (sudo command not on whitelist): {} — whitelist={:?} run_with_sudo={}",
        cmd,
        policy.auto_approve_scripts,
        policy.run_with_sudo,
    );
    let msg = format!(
        "Command denied by Ghost Policy (sudo requires a pre-approved script via install-sudoers): {}",
        cmd
    );
    if background {
        crate::daemon::stats::inc_commands_bg_denied();
    } else {
        crate::daemon::stats::inc_commands_fg_denied();
    }
    crate::daemon::utils::log_event(
        "command_approval",
        serde_json::json!({
            "session": req.session_id.unwrap_or("-"),
            "mode": mode,
            "cmd": cmd,
            "decision": "ghost_auto_denied",
        }),
    );
    crate::daemon::utils::log_command(req.session_id, mode, "", cmd, "ghost_denied", "");
    Some(Err(ToolCallOutcome::Result(msg)))
}

#[cfg(test)]
mod approval_oversize_tests {
    use super::{ApprovalRequest, ToolCallOutcome, prompt_and_await_approval};
    use crate::config::approvals::{ApprovalMode, ApprovalsConfig, GateSetting};
    use crate::daemon::executor::command_gate::approvals_guard;
    use crate::daemon::session::{SessionEntry, SessionStore, with_sessions};

    /// An oversized approval reply is refused within the byte budget: the
    /// reader hands out at most `MAX_IPC_MESSAGE_BYTES + 64 KiB` of a 64 MiB
    /// source, and the result is an `Err` whose text says `too large`.
    #[tokio::test]
    async fn approval_refuses_an_oversized_reply_within_budget() {
        let (_guard, _home) = crate::test_home();
        let req = ApprovalRequest {
            id: "t-1",
            cmd: "ls",
            background: false,
            host: None,
            user_shell: None,
            interactive: false,
            shell_label: None,
            session_id: None,
            sudo: None,
            is_send_input: false,
            escape: false,
        };
        let mut rx = tokio::io::BufReader::new(tokio::io::AsyncReadExt::take(
            tokio::io::repeat(b'a'),
            64 << 20,
        ));
        let mut tx = std::io::Cursor::new(Vec::new());
        let mut client = crate::daemon::executor::client::StreamClient::new(&mut tx, &mut rx);
        let sessions = SessionStore::new();
        with_sessions(&sessions, |store| {
            store.insert("sess".to_string(), SessionEntry::new_interactive());
        });
        let cfg = ApprovalsConfig {
            commands: GateSetting::new(ApprovalMode::Ask),
            ..ApprovalsConfig::default()
        };
        let _guard = approvals_guard(cfg);
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            prompt_and_await_approval(req, None, true, &sessions, &mut client),
        )
        .await
        .expect("the reply is refused within 10 s, not read to the end");
        let outcome = result.expect("the gate call must not error");
        let ToolCallOutcome::Result(text) = outcome.unwrap_err() else {
            panic!("an oversized reply is refused, not executed");
        };
        assert!(
            text.contains("too large"),
            "the refusal names the oversized line: {text}"
        );
        let handed_out = (64u64 << 20) - rx.get_ref().limit();
        assert!(
            handed_out <= (crate::ipc::MAX_IPC_MESSAGE_BYTES + (64 << 10)) as u64,
            "at most the cap plus 64 KiB is handed out before the refusal: {handed_out}"
        );
    }
}

// ---------------------------------------------------------------------------
#[cfg(test)]
mod send_input_gate_tests {
    use super::{ghost_input_refusal, ghost_may_send_input, ghost_may_type_into};
    use crate::agents::policy::ToolPolicy;

    #[test]
    fn ghost_may_send_input_requires_an_explicit_allow() {
        assert!(
            ghost_may_send_input(false, None),
            "non-ghost needs no policy"
        );
        assert!(
            !ghost_may_send_input(true, None),
            "a ghost with no policy is denied"
        );
        let deny_list = ToolPolicy {
            allow: None,
            deny: Some(vec!["read_shell".to_string()]),
        };
        // The tool is permitted by the policy, but not *explicitly allowed* —
        // `permits` would get this case wrong.
        assert!(deny_list.permits("send_input"));
        assert!(!ghost_may_send_input(true, Some(&deny_list)));
        let allow_list = ToolPolicy {
            allow: Some(vec!["send_input".to_string()]),
            deny: None,
        };
        assert!(ghost_may_send_input(true, Some(&allow_list)));
    }

    #[test]
    fn ghost_may_type_into_a_program_only_with_allow_tui_input() {
        assert!(
            ghost_may_type_into(&crate::shell::Foreground::Prompt, false),
            "a prompt is always a ghost's typing target"
        );
        assert!(
            ghost_may_type_into(&crate::shell::Foreground::Prompt, true),
            "a prompt is always a ghost's typing target"
        );
        let programs = [
            crate::shell::Foreground::Program {
                cmd: "claude".to_string(),
                tui: true,
            },
            crate::shell::Foreground::Program {
                cmd: "grep".to_string(),
                tui: false,
            },
        ];
        for fg in &programs {
            assert!(
                !ghost_may_type_into(fg, false),
                "{fg} is refused without the runbook opt-in"
            );
            assert!(
                ghost_may_type_into(fg, true),
                "{fg} is allowed when the runbook sets allow_tui_input"
            );
        }
        for fg in [
            crate::shell::Foreground::Paused {
                cmd: "sleep".to_string(),
            },
            crate::shell::Foreground::Exited,
            crate::shell::Foreground::Unknown,
        ] {
            assert!(
                !ghost_may_type_into(&fg, false) && !ghost_may_type_into(&fg, true),
                "{fg} is never a ghost's typing target, opt-in or not"
            );
        }
    }

    #[test]
    fn ghost_input_refusal_names_the_shell_and_what_holds_it() {
        let refusal = ghost_input_refusal(
            "s4",
            &crate::shell::Foreground::Program {
                cmd: "vim".to_string(),
                tui: true,
            },
        );
        assert!(
            refusal.starts_with("Error:"),
            "the refusal is the tool's error form: {refusal}"
        );
        assert!(
            refusal.contains("s4") && refusal.contains("running vim (TUI)"),
            "the refusal names the shell and what holds it: {refusal}"
        );
        assert!(
            refusal.contains("nothing was sent"),
            "the refusal says nothing was sent: {refusal}"
        );
        assert!(
            refusal.contains("allow_tui_input"),
            "the Program refusal names the runbook field that lifts it: {refusal}"
        );
        let paused = ghost_input_refusal(
            "s5",
            &crate::shell::Foreground::Paused {
                cmd: "vim".to_string(),
            },
        );
        assert!(
            !paused.contains("allow_tui_input"),
            "the field does not lift a paused shell, so the refusal names it not: {paused}"
        );
    }
}

#[cfg(test)]
mod ghost_foreground_gate_tests {
    use super::ghost_may_run_foreground;

    #[test]
    fn ghost_may_run_foreground_allows_non_ghosts_with_the_sandbox_on() {
        assert!(ghost_may_run_foreground(false, true));
    }

    #[test]
    fn ghost_may_run_foreground_allows_non_ghosts_with_the_sandbox_off() {
        assert!(ghost_may_run_foreground(false, false));
    }

    #[test]
    fn ghost_may_run_foreground_allows_ghosts_when_the_sandbox_is_off() {
        // Nothing is containerized in this configuration, so foreground
        // execution is no worse for a ghost than any other command.
        assert!(ghost_may_run_foreground(true, false));
    }

    #[test]
    fn ghost_may_run_foreground_denies_ghosts_when_the_sandbox_is_on() {
        assert!(!ghost_may_run_foreground(true, true));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::ScheduleCall;
    use crate::daemon::run::RunMetrics;

    #[test]
    fn chat_owner_gives_a_session_less_call_the_ask_owner() {
        assert!(
            matches!(chat_owner(None), Owner::Chat(o) if o == ASK_OWNER),
            "a session-less call owns its shells as the named ask owner"
        );
        assert!(
            matches!(chat_owner(Some("0123456789abcdef")), Owner::Chat(o) if o == "0123456789abcdef"),
            "a session's call owns its shells as the session id"
        );
    }
    /// The one owner rule: a ghost call's shells are owned by
    /// `Owner::Ghost(<session id>)`, so the end-of-run teardown closes them;
    /// a chat or ask call's owner stays what `chat_owner` gives.
    #[test]
    fn call_owner_gives_a_ghost_call_the_ghost_owner() {
        assert_eq!(
            call_owner(true, Some("gsid-1")),
            Owner::Ghost("gsid-1".to_string()),
            "a ghost call owns its shells as Owner::Ghost(<session id>)"
        );
        assert_eq!(
            call_owner(false, Some("sess-a")),
            chat_owner(Some("sess-a")),
            "a chat call's owner is unchanged"
        );
        assert_eq!(
            call_owner(false, None),
            chat_owner(None),
            "an ask call's owner is unchanged"
        );
    }

    /// A plain result is a success; `Error:` and `error:` prefixes are
    /// failures; the prefix rule does not catch a result that merely
    /// *contains* the substring; a spawned ghost is a success; a
    /// `UserMessage` redirect counts nothing; an `InvalidArgs` call counts
    /// one call and one parse failure but no success.
    #[test]
    fn tally_tool_outcome_classifies_each_outcome() {
        let invalid = PendingCall {
            id: "t-1".to_string(),
            thought_signature: None,
            kind: CallKind::InvalidArgs {
                name: "run_terminal_command",
                arguments: "{\"cmd\":}".to_string(),
                error: "missing value".to_string(),
            },
        };
        let valid = PendingCall {
            id: "t-2".to_string(),
            thought_signature: None,
            kind: CallKind::Schedule(ScheduleCall::ListSchedules {}),
        };

        let mut m = RunMetrics::default();
        tally_tool_outcome(&mut m, &valid, &ToolCallOutcome::Result("ls output".into()));
        assert_eq!(m.tool_calls, 1, "a plain result counts one call");
        assert_eq!(m.tool_successes, 1, "a plain result is a success");
        assert_eq!(m.parse_failures, 0, "a plain result is not a parse failure");

        let mut m = RunMetrics::default();
        tally_tool_outcome(
            &mut m,
            &valid,
            &ToolCallOutcome::Result("Error: no disk".into()),
        );
        assert_eq!(m.tool_calls, 1, "an Error: result still counts one call");
        assert_eq!(m.tool_successes, 0, "an `Error:` result is a failure");
        assert_eq!(
            m.parse_failures, 0,
            "an `Error:` result is not a parse failure"
        );

        let mut m = RunMetrics::default();
        tally_tool_outcome(
            &mut m,
            &valid,
            &ToolCallOutcome::Result("error: bad flag".into()),
        );
        assert_eq!(
            m.tool_successes, 0,
            "a lowercase `error:` result is a failure too"
        );

        let mut m = RunMetrics::default();
        tally_tool_outcome(
            &mut m,
            &valid,
            &ToolCallOutcome::Result("grep: found \"Error: x\"".into()),
        );
        assert_eq!(
            m.tool_successes, 1,
            "the prefix rule is a prefix — a result containing the substring succeeds"
        );

        let mut m = RunMetrics::default();
        tally_tool_outcome(
            &mut m,
            &valid,
            &ToolCallOutcome::SpawnGhostSession {
                session_id: "gs-1".into(),
                runbook_name: "investigate-disk".into(),
                tool_result: "ghost started".into(),
                job_id: "gs-1".into(),
            },
        );
        assert_eq!(
            m.tool_successes, 1,
            "a spawned ghost counts one call and one success"
        );

        let mut m = RunMetrics::default();
        tally_tool_outcome(
            &mut m,
            &valid,
            &ToolCallOutcome::UserMessage("use the other shell".into()),
        );
        assert_eq!(
            (m.tool_calls, m.tool_successes, m.parse_failures),
            (0, 0, 0),
            "a UserMessage redirect is not a tool result and counts nothing"
        );

        let mut m = RunMetrics::default();
        tally_tool_outcome(
            &mut m,
            &invalid,
            &ToolCallOutcome::Result("Error: {\"cmd\":}".into()),
        );
        assert_eq!(m.tool_calls, 1, "an InvalidArgs call counts one call");
        assert_eq!(
            m.tool_successes, 0,
            "an InvalidArgs call with an Error: result counts no success"
        );
        assert_eq!(
            m.parse_failures, 1,
            "an InvalidArgs call counts one parse failure"
        );
    }

    /// PE decision 1, at the tool: a caller outside tmux gets the daemon's own
    /// shells only — no pane blocks, no pane map, no foreground-target line
    /// naming a pane it is not in. Drives the GetShellContext arm of
    /// `execute_tool_call` over a fixture registry.
    #[tokio::test]
    async fn get_shell_context_without_a_pane_is_shells_only() {
        let _guard = crate::test_home_guard();
        let dir = tempfile::tempdir().unwrap();
        unsafe { std::env::set_var("HOME", dir.path()) };
        crate::config::Config::ensure_dirs().ok();
        let reg = crate::shell::ShellRegistry::default();
        crate::shell::with_shells(&reg, |store| {
            store.insert(
                "s0".to_string(),
                crate::shell::ShellRecord {
                    id: crate::shell::ShellId::from_index(0),
                    owner: crate::shell::Owner::Chat("sess-a".to_string()),
                    host: crate::host::HostId::Local,
                    sandbox: None,
                    profile: None,
                    started_unix: 1_788_470_000,
                    dedicated: false,
                    exited_unix: None,
                    last_foreground: None,
                    in_flight: None,
                    last_programs: Vec::new(),
                    sudo_ok_unix: None,
                    last_launch: None,
                },
            );
        });
        let store: SessionStore = SessionStore::new();
        let call = PendingCall {
            id: "t1".to_string(),
            thought_signature: None,
            kind: CallKind::GetShellContext {},
        };
        let (mut daemon_tx, _client_rx) = tokio::io::duplex(64 * 1024);
        let (_client_tx, daemon_rx) = tokio::io::duplex(64 * 1024);
        let mut daemon_rx = tokio::io::BufReader::new(daemon_rx);
        let mut client =
            crate::daemon::executor::client::StreamClient::new(&mut daemon_tx, &mut daemon_rx);
        let outcome = execute_tool_call(
            &call,
            &mut client,
            SessionCtx {
                session_id: Some("sess-a"),
                sessions: &store,
                shells: &reg,
                bus: crate::bus::global(),
                sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState::default(),
                mcp: &crate::mcp::McpSupervisor::new(),
                cancel: None,
                daemon: None,
                runs: &crate::daemon::run::RunRegistry::default(),
                human: true,
            },
            &Arc::new(crate::scheduler::ScheduleStore::new_empty()),
        )
        .await
        .expect("get_shell_context must not error");
        let text = match outcome {
            ToolCallOutcome::Result(t) => t,
            ToolCallOutcome::UserMessage(t) => format!("[redirected] {t}"),
            ToolCallOutcome::SpawnGhostSession { tool_result, .. } => tool_result,
        };
        assert!(
            text.contains("[SHELLS]"),
            "the shells-only block replaces the pane context: {text}"
        );
        assert!(
            !text.contains("PANE %"),
            "no pane data may reach a pane-less caller: {text}"
        );
        assert!(
            !text.contains("[FOREGROUND TARGET]"),
            "no foreground-target line may reach a pane-less caller: {text}"
        );
    }

    /// #73: a silent tool whose arm exits early must still emit `ToolFinished`
    /// after `ToolStarted`, or the client's history entry never gets its ✓/✗
    /// and timing label. `get_shell_context` from outside tmux is one such
    /// early exit — the arm returns the shells-only block straight from the
    /// match. Every frame the daemon wrote is read off the client half of the
    /// pipe: the daemon's write half is dropped first, or the read never sees
    /// EOF and never returns.
    #[tokio::test]
    async fn silent_tool_early_exit_sends_tool_finished() {
        use tokio::io::AsyncReadExt;

        let _guard = crate::test_home_guard();
        let dir = tempfile::tempdir().unwrap();
        unsafe { std::env::set_var("HOME", dir.path()) };
        crate::config::Config::ensure_dirs().ok();
        let reg = crate::shell::ShellRegistry::default();
        let store: SessionStore = SessionStore::new();
        let call = PendingCall {
            id: "t1".to_string(),
            thought_signature: None,
            kind: CallKind::GetShellContext {},
        };
        let (mut daemon_tx, mut client_rx) = tokio::io::duplex(64 * 1024);
        let (_client_tx, daemon_rx) = tokio::io::duplex(64 * 1024);
        let mut daemon_rx = tokio::io::BufReader::new(daemon_rx);
        let mut client =
            crate::daemon::executor::client::StreamClient::new(&mut daemon_tx, &mut daemon_rx);
        let _outcome = execute_tool_call(
            &call,
            &mut client,
            SessionCtx {
                session_id: Some("sess-a"),
                sessions: &store,
                shells: &reg,
                bus: crate::bus::global(),
                sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState::default(),
                mcp: &crate::mcp::McpSupervisor::new(),
                cancel: None,
                daemon: None,
                runs: &crate::daemon::run::RunRegistry::default(),
                human: true,
            },
            &Arc::new(crate::scheduler::ScheduleStore::new_empty()),
        )
        .await
        .expect("get_shell_context must not error");
        drop(daemon_tx);
        let mut raw = Vec::new();
        client_rx
            .read_to_end(&mut raw)
            .await
            .expect("reading the client half of the pipe must not error");
        let events: Vec<(String, String)> = String::from_utf8(raw)
            .expect("the daemon writes UTF-8 frames")
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                serde_json::from_str::<Response>(line)
                    .expect("every frame the daemon wrote is a Response")
            })
            .filter_map(|r| match r {
                Response::ToolStarted { id, .. } => Some(("ToolStarted".to_string(), id)),
                Response::ToolFinished { id, .. } => Some(("ToolFinished".to_string(), id)),
                _ => None,
            })
            .collect();
        assert_eq!(
            events,
            vec![
                ("ToolStarted".to_string(), "t1".to_string()),
                ("ToolFinished".to_string(), "t1".to_string()),
            ],
            "an early exit must still emit ToolFinished after ToolStarted for the \
             call's id; the client saw: {events:?}"
        );
    }

    /// A foreground command the config allows reaches the route and is
    /// bracketed: `ToolStarted`, then `ToolApproved` naming the config, then
    /// `ToolFinished`, all with the call's id, and the `ToolStarted` summary
    /// carries the command.
    #[tokio::test]
    async fn every_call_is_bracketed_by_started_and_finished() {
        use tokio::io::AsyncReadExt;
        let _guard = crate::test_home_guard();
        let _approvals = crate::daemon::executor::command_gate::approvals_guard(
            crate::config::approvals::ApprovalsConfig {
                commands: crate::config::approvals::GateSetting::new(
                    crate::config::approvals::ApprovalMode::Allow,
                ),
                ..crate::config::approvals::ApprovalsConfig::default()
            },
        );
        let dir = tempfile::tempdir().unwrap();
        unsafe { std::env::set_var("HOME", dir.path()) };
        crate::config::Config::ensure_dirs().ok();
        let reg = crate::shell::registry();
        let store: SessionStore = SessionStore::new();
        let sid = "sess-tf-1";
        let _shell = crate::shell::spawn_for(
            reg,
            crate::shell::Owner::Chat(sid.to_string()),
            5,
            false,
            |id| {
                Box::pin(
                    crate::daemon::executor::ghost_sandbox::test_support::spawn_in_process_host(id),
                )
            },
        )
        .await
        .expect("the session's shell opens");
        let call = PendingCall {
            id: "t1".to_string(),
            thought_signature: None,
            kind: CallKind::Foreground {
                cmd: "echo tool-frames-ok".to_string(),
                shell: None,
                host: None,
                timeout_secs: Some(10),
                interactive: false,
            },
        };
        let (mut daemon_tx, mut client_rx) = tokio::io::duplex(64 * 1024);
        let (_client_tx, daemon_rx) = tokio::io::duplex(64 * 1024);
        let mut daemon_rx = tokio::io::BufReader::new(daemon_rx);
        let mut client =
            crate::daemon::executor::client::StreamClient::new(&mut daemon_tx, &mut daemon_rx);
        let outcome = execute_tool_call(
            &call,
            &mut client,
            SessionCtx {
                session_id: Some("sess-tf-1"),
                sessions: &store,
                shells: reg,
                bus: crate::bus::global(),
                sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState::default(),
                mcp: &crate::mcp::McpSupervisor::new(),
                cancel: None,
                daemon: None,
                runs: &crate::daemon::run::RunRegistry::default(),
                human: true,
            },
            &Arc::new(crate::scheduler::ScheduleStore::new_empty()),
        )
        .await
        .expect("an allowed command must not error");
        assert!(
            matches!(outcome, ToolCallOutcome::Result(ref t) if t.contains("tool-frames-ok")),
            "the command ran: {outcome:?}"
        );
        drop(daemon_tx);
        let mut raw = Vec::new();
        client_rx
            .read_to_end(&mut raw)
            .await
            .expect("reading the client half of the pipe must not error");
        let frames: Vec<Response> = String::from_utf8(raw)
            .expect("the daemon writes UTF-8 frames")
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                serde_json::from_str::<Response>(line)
                    .expect("every frame the daemon wrote is a Response")
            })
            .collect();
        let kinds: Vec<&str> = frames
            .iter()
            .filter_map(|f| match f {
                Response::ToolStarted { .. } => Some("ToolStarted"),
                Response::ToolApproved { .. } => Some("ToolApproved"),
                Response::ToolFinished { .. } => Some("ToolFinished"),
                _ => None,
            })
            .collect();
        assert_eq!(
            kinds,
            vec!["ToolStarted", "ToolApproved", "ToolFinished"],
            "one bracketed run, in order: {frames:?}"
        );
        for frame in &frames {
            match frame {
                Response::ToolStarted { id, summary, .. } => {
                    assert_eq!(id, "t1", "the call's id on every frame");
                    assert!(
                        summary.contains("echo tool-frames-ok"),
                        "the summary names the command: {summary:?}"
                    );
                }
                Response::ToolApproved { id, .. } | Response::ToolFinished { id, .. } => {
                    assert_eq!(id, "t1", "the call's id on every frame");
                }
                _ => {}
            }
        }
        let (id, source, where_label, lines) = match &frames[1] {
            Response::ToolApproved {
                id,
                source,
                where_label,
                lines,
            } => (
                id.clone(),
                source.clone(),
                where_label.clone(),
                lines.clone(),
            ),
            other => panic!("second frame is ToolApproved, got {other:?}"),
        };
        assert_eq!(id, "t1");
        assert_eq!(source, "config");
        assert_eq!(
            summary_of_tool_started(&frames[0]),
            "\"echo tool-frames-ok\"",
            "the summary quotes the command"
        );
        assert!(
            where_label.is_some(),
            "the panel's where label: {where_label:?}"
        );
        assert!(!lines.is_empty(), "the panel's lines: {lines:?}");
    }

    fn summary_of_tool_started(frame: &Response) -> String {
        match frame {
            Response::ToolStarted { summary, .. } => summary.clone(),
            other => panic!("expected ToolStarted, got {other:?}"),
        }
    }

    /// A gated call starts before it asks: `ToolStarted`, then the
    /// `ApprovalPrompt`, then a failed `ToolFinished`, and no
    /// `ToolApproved` — nobody auto-approved anything.
    #[tokio::test]
    async fn a_gated_call_starts_before_it_asks() {
        use tokio::io::AsyncReadExt;
        let _guard = crate::test_home_guard();
        let dir = tempfile::tempdir().unwrap();
        unsafe { std::env::set_var("HOME", dir.path()) };
        crate::config::Config::ensure_dirs().ok();
        let _approvals = crate::daemon::executor::command_gate::approvals_guard(
            crate::config::approvals::ApprovalsConfig {
                commands: crate::config::approvals::GateSetting::new(
                    crate::config::approvals::ApprovalMode::Ask,
                ),
                ..crate::config::approvals::ApprovalsConfig::default()
            },
        );
        let reg = crate::shell::ShellRegistry::default();
        let store: SessionStore = SessionStore::new();
        let call = PendingCall {
            id: "t2".to_string(),
            thought_signature: None,
            kind: CallKind::Foreground {
                cmd: "echo denied-early".to_string(),
                shell: None,
                host: None,
                timeout_secs: Some(10),
                interactive: false,
            },
        };
        let (mut daemon_tx, mut client_rx) = tokio::io::duplex(64 * 1024);
        let (client_tx, daemon_rx) = tokio::io::duplex(64 * 1024);
        // A client that denies the prompt.
        let deny = serde_json::to_string(&crate::ipc::Request::ApprovalResponse {
            id: "t2".to_string(),
            answer: crate::ipc::ApprovalAnswer::Deny,
        })
        .expect("the reply serialises");
        tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            let mut client_tx = client_tx;
            client_tx
                .write_all(deny.as_bytes())
                .await
                .expect("write the deny");
            client_tx.write_all(b"\n").await.expect("end the line");
        });
        let mut daemon_rx = tokio::io::BufReader::new(daemon_rx);
        let mut client =
            crate::daemon::executor::client::StreamClient::new(&mut daemon_tx, &mut daemon_rx);
        let outcome = execute_tool_call(
            &call,
            &mut client,
            SessionCtx {
                session_id: Some("sess-a"),
                sessions: &store,
                shells: &reg,
                bus: crate::bus::global(),
                sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState::default(),
                mcp: &crate::mcp::McpSupervisor::new(),
                cancel: None,
                daemon: None,
                runs: &crate::daemon::run::RunRegistry::default(),
                human: true,
            },
            &Arc::new(crate::scheduler::ScheduleStore::new_empty()),
        )
        .await
        .expect("a denied call must not error");
        assert!(
            matches!(outcome, ToolCallOutcome::Result(ref t) if t.contains("Error")),
            "the denial reaches the tool result: {outcome:?}"
        );
        drop(daemon_tx);
        let mut raw = Vec::new();
        client_rx
            .read_to_end(&mut raw)
            .await
            .expect("reading the client half of the pipe must not error");
        let frames: Vec<Response> = String::from_utf8(raw)
            .expect("the daemon writes UTF-8 frames")
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                serde_json::from_str::<Response>(line)
                    .expect("every frame the daemon wrote is a Response")
            })
            .collect();
        let kinds: Vec<&str> = frames
            .iter()
            .filter_map(|f| match f {
                Response::ToolStarted { .. } => Some("ToolStarted"),
                Response::ApprovalPrompt(_) => Some("ApprovalPrompt"),
                Response::ToolFinished { .. } => Some("ToolFinished"),
                Response::ToolApproved { .. } => Some("ToolApproved"),
                _ => None,
            })
            .collect();
        assert_eq!(
            kinds,
            vec!["ToolStarted", "ApprovalPrompt", "ToolFinished"],
            "the call starts before it asks: {frames:?}"
        );
        assert!(
            matches!(&frames[2], Response::ToolFinished { ok: false, .. }),
            "a denial finishes not-ok: {:?}",
            frames[2]
        );
    }

    /// The real path classifies a call before the gate: a call into the
    /// user's own shell goes through `user_shell` even when `commands` is
    /// `allow`, a plain call through `commands`, and a call to a
    /// configured host through `remote_commands`.
    #[tokio::test]
    async fn prompt_classification_marks_the_users_shell() {
        use crate::config::approvals::{ApprovalMode, ApprovalsConfig, GateSetting};
        use crate::daemon::executor::command_gate::approvals_guard;
        use crate::daemon::executor::command_gate::tests::{
            drive, one_session, plain_req, prompt_frames,
        };
        // `drive` calls `prompt_and_await_approval`, the real path.
        let (_guard, _home) = crate::test_home();
        std::fs::write(
            crate::config::etc_dir().join("config.toml"),
            "[hosts.web-1]\nssh = \"web-1\"\n",
        )
        .expect("writing the host table");
        let gate_of = |frames: &[crate::ipc::Response]| -> Vec<String> {
            prompt_frames(frames)
                .iter()
                .map(|f| f.gate.clone())
                .collect()
        };

        {
            let _guard = approvals_guard(ApprovalsConfig {
                commands: GateSetting::new(ApprovalMode::Allow),
                ..ApprovalsConfig::default()
            });
            let req = ApprovalRequest {
                user_shell: Some("s7"),
                ..plain_req("ls")
            };
            let run = drive(&one_session(), req, None).await;
            assert_eq!(
                gate_of(&run.frames),
                vec!["user_shell".to_string()],
                "a call into the user's shell is asked through user_shell"
            );
        }

        let _guard = approvals_guard(ApprovalsConfig {
            commands: GateSetting::new(ApprovalMode::Ask),
            ..ApprovalsConfig::default()
        });
        let run = drive(&one_session(), plain_req("ls"), None).await;
        assert_eq!(gate_of(&run.frames), vec!["commands".to_string()]);

        let req = ApprovalRequest {
            host: Some("web-1"),
            ..plain_req("ls")
        };
        let run = drive(&one_session(), req, None).await;
        assert_eq!(gate_of(&run.frames), vec!["remote_commands".to_string()]);
    }

    #[test]
    fn namespaces_non_ghost_is_global_only() {
        let store: SessionStore = SessionStore::new();
        let ns = build_memory_namespaces(Some("any-sid"), &store, false);
        assert_eq!(ns, vec!["global".to_string()]);
    }

    #[test]
    fn namespaces_ghost_excludes_foreign_namespace() {
        use crate::agents::AgentConfig;
        use crate::daemon::session::SessionEntry;

        let _guard = crate::test_home_guard();
        let tmp = std::env::temp_dir().join(format!("de_ns_test_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let old = std::env::var("HOME").ok();
        unsafe {
            std::env::set_var("HOME", &tmp);
        }

        crate::agents::save_agent(&AgentConfig {
            name: "analyst".to_string(),
            description: String::new(),
            prompt: String::new(),
            model: None,
            sandbox: None,
            memory_namespace: "analyst".to_string(),
            max_turns: None,
            auto_approve_read_only: false,
            auto_approve_scripts: Vec::new(),
            read_namespaces: vec!["shared".to_string()],
            skills: Vec::new(),
            tools: None,
        })
        .unwrap();

        let entry = SessionEntry::new_ghost(
            "test",
            crate::ipc::GhostConfig {
                agent: Some("analyst".to_string()),
                ..Default::default()
            },
            crate::daemon::ghost::GhostTrigger::Webhook,
            vec![],
        );
        let store: SessionStore = SessionStore::new();
        with_sessions(&store, |s| {
            s.insert("gsid".to_string(), entry);
        });

        let ns = build_memory_namespaces(Some("gsid"), &store, true);

        match old {
            Some(v) => unsafe {
                std::env::set_var("HOME", v);
            },
            None => unsafe {
                std::env::remove_var("HOME");
            },
        }
        let _ = std::fs::remove_dir_all(&tmp);

        assert!(
            ns.iter().any(|n| n == "analyst"),
            "own namespace present: {ns:?}"
        );
        assert!(
            ns.iter().any(|n| n == "shared"),
            "declared read_namespace present: {ns:?}"
        );
        assert!(
            ns.iter().any(|n| n == "global"),
            "global fallback present: {ns:?}"
        );
        assert!(
            !ns.iter().any(|n| n == "victim"),
            "agent must NOT reach an unrelated namespace it was never granted: {ns:?}"
        );
    }

    #[test]
    fn build_memory_namespaces_does_not_hold_the_lock_across_load_agent() {
        use crate::agents::AgentConfig;
        use crate::daemon::session::SessionEntry;

        let _guard = crate::test_home_guard();
        let tmp = std::env::temp_dir().join(format!("de_lock_test_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let old = std::env::var("HOME").ok();
        unsafe {
            std::env::set_var("HOME", &tmp);
        }

        crate::agents::save_agent(&AgentConfig {
            name: "test-agent".to_string(),
            description: String::new(),
            prompt: String::new(),
            model: None,
            sandbox: None,
            memory_namespace: "test-agent-ns".to_string(),
            max_turns: None,
            auto_approve_read_only: false,
            auto_approve_scripts: Vec::new(),
            read_namespaces: vec![],
            skills: Vec::new(),
            tools: None,
        })
        .unwrap();

        let entry = SessionEntry::new_ghost(
            "test",
            crate::ipc::GhostConfig {
                agent: Some("test-agent".to_string()),
                ..Default::default()
            },
            crate::daemon::ghost::GhostTrigger::Webhook,
            vec![],
        );
        let store: SessionStore = SessionStore::new();
        with_sessions(&store, |s| {
            s.insert("gsid".to_string(), entry);
        });

        let ns = build_memory_namespaces(Some("gsid"), &store, true);

        // The lock must be released after the call — try_lock must succeed.
        assert!(
            store.try_lock().is_ok(),
            "store should be immediately lockable after build_memory_namespaces returns"
        );

        // Result still contains "global" as the fallback.
        assert!(
            ns.iter().any(|n| n == "global"),
            "global fallback present: {ns:?}"
        );

        match old {
            Some(v) => unsafe {
                std::env::set_var("HOME", v);
            },
            None => unsafe {
                std::env::remove_var("HOME");
            },
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    // ── shell-exit detection (M21 phase-08b) ─────────────────────────────────

    /// The model must never be told a command "may still be running" when the
    /// shell it was sent to has exited — that caveat would invite a retry into
    /// a dead shell. The timeout wording keeps it: for a real timeout the
    /// command genuinely may still be running.
    #[test]
    fn a_dead_shell_error_does_not_say_the_command_may_still_be_running() {
        let exited = anyhow::Error::new(crate::shell::ShellExited {
            cmd: "echo hi".to_string(),
        });
        let text = shell_run_error_text("s7", &exited);
        assert!(
            text.contains("s7"),
            "the text names the shell the command was sent to: {text}"
        );
        assert!(text.contains("exited"), "the text says exited: {text}");
        assert!(
            !text.contains("may still be running"),
            "a dead shell runs nothing; the caveat must be gone: {text}"
        );
        assert!(
            text.contains("shell"),
            "the text points at the shell to retry in: {text}"
        );

        let timeout =
            anyhow::anyhow!("timed out after 45s waiting for command output: \"sleep 60\"");
        let text = shell_run_error_text("s7", &timeout);
        assert!(
            text.contains("may still be running"),
            "a real timeout keeps the may-still-be-running caveat: {text}"
        );
        assert!(
            !text.contains("has exited"),
            "a real timeout is not an exit: {text}"
        );
    }

    /// The timeout branch of `shell_run_error_text` names the shell and what
    /// happened: the interrupted form carries the real exit code and points
    /// at `read_shell`; the still-running form keeps the caveat and points at
    /// `read_shell_screen`.
    #[test]
    fn timeout_text_names_the_shell_and_the_interrupt() {
        let shell_id = "s12";
        let inner = crate::shell::CommandTimedOut {
            timeout: Duration::from_secs(45),
            cmd: "\"sleep 60\"".to_string(),
            interrupted: Some(crate::shell::CommandOutcome {
                output: Vec::new(),
                exit_code: 3,
                nonce: crate::shell::Nonce::new(),
            }),
        };
        let e = anyhow::Error::new(inner).context("ran in shell s12");
        let text = shell_run_error_text(shell_id, &e);
        assert!(text.contains(shell_id), "the text names the shell: {text}");
        assert!(
            text.contains("Ctrl-C"),
            "the text names the interrupt: {text}"
        );
        assert!(
            text.contains('3'),
            "the text carries the real exit code: {text}"
        );
        assert!(
            text.contains("read_shell(shell: \"s12\")"),
            "the text points at read_shell: {text}"
        );
        assert!(
            !text.contains("may still be running"),
            "an interrupted command has an outcome, so nothing may be running: {text}"
        );
        assert!(
            !text.contains("read_shell_screen"),
            "there is nothing to disambiguate: {text}"
        );

        let inner = crate::shell::CommandTimedOut {
            timeout: Duration::from_secs(45),
            cmd: "\"sleep 60\"".to_string(),
            interrupted: None,
        };
        let e = anyhow::Error::new(inner).context("ran in shell s12");
        let text = shell_run_error_text(shell_id, &e);
        assert!(text.contains(shell_id), "the text names the shell: {text}");
        assert!(
            text.contains("Ctrl-C"),
            "the text names the interrupt: {text}"
        );
        assert!(
            text.contains("may still be running"),
            "a command that ignored Ctrl-C may still be running: {text}"
        );
        assert!(
            text.contains("read_shell_screen(shell: \"s12\")"),
            "the screen read is how the model disambiguates: {text}"
        );
    }

    #[test]
    fn a_given_up_prompt_error_does_not_say_the_command_may_still_be_running() {
        let gave_up = anyhow::Error::new(crate::shell::PromptGivenUp {
            reason: "nobody is attached to answer it".to_string(),
        })
        .context("the password prompt in shell s7 was cancelled");
        let text = shell_run_error_text("s7", &gave_up);
        assert!(
            text.contains("s7"),
            "the text names the shell the command was sent to: {text}"
        );
        assert!(
            text.contains("cancelled"),
            "the text says the prompt was cancelled: {text}"
        );
        assert!(
            text.contains("nobody is attached to answer it"),
            "the give-up reason reaches the model verbatim: {text}"
        );
        assert!(
            !text.contains("may still be running"),
            "a cancelled prompt runs nothing; the caveat must be gone: {text}"
        );
    }

    /// A give-up reason that itself ends with a full stop must not come out
    /// doubled (`..`) when the guidance follows it — in any of the three
    /// branches.
    #[test]
    fn a_run_error_never_doubles_its_full_stop() {
        let exited = anyhow::Error::new(crate::shell::ShellExited {
            cmd: "echo hi".to_string(),
        });
        let timeout =
            anyhow::anyhow!("timed out after 45s waiting for command output: \"sleep 60\"");
        let gave_up = anyhow::Error::new(crate::shell::PromptGivenUp {
            reason: "nobody is attached to answer it — run it from a chat session.".to_string(),
        })
        .context("the password prompt in shell s7 was cancelled");

        for e in [&exited, &timeout, &gave_up] {
            let text = shell_run_error_text("s7", e);
            assert!(
                !text.contains(".."),
                "no run error doubles its full stop: {text}"
            );
        }
        let text = shell_run_error_text("s7", &gave_up);
        assert!(
            text.contains("chat session. The password prompt"),
            "the reason's sentence survives once and the guidance follows it: {text}"
        );
    }

    /// A busy-shell refusal happened before anything was written, so it must
    /// not arrive wrapped in the generic run-error caveat ("may still be
    /// running … retrying could double-apply") that contradicts the refusal
    /// (F3).
    #[test]
    fn a_busy_refusal_says_nothing_was_written() {
        let refused = anyhow::Error::new(shell_exec::RefusedBeforeWrite::Busy).context(
            "Error: shell s1 is running claude (TUI); a command written there \
             would be typed into it. Use send_input to type into that program, \
             read_shell_screen to see it, or shell: \"new\" for a fresh shell.",
        );
        let text = shell_run_error_text("s1", &refused);
        assert!(
            text.contains("Nothing was written"),
            "the refusal says nothing was written: {text}"
        );
        assert!(
            text.contains("running claude"),
            "the refusal still names the program holding the terminal: {text}"
        );
        assert!(
            !text.contains("double-apply"),
            "nothing was written, so there is no double-apply risk to warn about: {text}"
        );
        assert!(
            !text.contains("may still be running"),
            "nothing was written, so nothing may still be running: {text}"
        );
    }

    /// F7: the per-owner shell-cap refusal is raised by `registry.rs` before
    /// anything is written, so it takes the same pre-write text as the busy
    /// refusal — and, having never touched a shell, must not name one.
    #[test]
    fn a_cap_refusal_says_nothing_was_written_and_names_no_shell() {
        let refused = anyhow::Error::new(shell_exec::RefusedBeforeWrite::Cap)
            .context("owner 'chat:x' already holds 5 shells (cap 5)");
        let text = shell_run_error_text("s1", &refused);
        assert!(
            text.contains("Nothing was written"),
            "the cap refusal says nothing was written: {text}"
        );
        assert!(
            text.contains("cap 5"),
            "the cap refusal names the cap and the count held: {text}"
        );
        assert!(
            !text.contains("double-apply"),
            "nothing was written, so there is no double-apply risk to warn about: {text}"
        );
        assert!(
            !text.contains("s1"),
            "the refusal names no shell it never used: {text}"
        );
    }

    /// F10: the busy refusal's own message already starts with `Error: `, so
    /// the pre-write branch must not print a second one. A pre-write refusal
    /// whose chain has no prefix (the cap refusal) still gets exactly one.
    #[test]
    fn a_refusal_starts_with_exactly_one_error_prefix() {
        let busy = anyhow::Error::new(shell_exec::RefusedBeforeWrite::Busy).context(
            "Error: shell s1 is running claude (TUI); a command written there \
             would be typed into it. Use send_input to type into that program, \
             read_shell_screen to see it, or shell: \"new\" for a fresh shell.",
        );
        let text = shell_run_error_text("s1", &busy);
        assert!(
            text.starts_with("Error: shell s1"),
            "the busy refusal opens with the shell it refuses: {text}"
        );
        assert!(
            !text.contains("Error: Error:"),
            "the refusal must not double its Error prefix: {text}"
        );

        let cap = anyhow::Error::new(shell_exec::RefusedBeforeWrite::Cap)
            .context("owner 'chat:x' already holds 5 shells (cap 5)");
        let text = shell_run_error_text("s1", &cap);
        assert!(
            text.starts_with("Error: owner"),
            "an unprefixed pre-write refusal still gets exactly one: {text}"
        );
        assert!(
            !text.contains("Error: Error:"),
            "the cap refusal must not double its Error prefix either: {text}"
        );
    }

    /// D6's panel: the launch fact is `interactive: true` **or** a command
    /// `is_interactive_command` recognises — so an auto-upgraded `ssh host`
    /// is labelled a launch the same way a `claude` the model asked for is.
    #[test]
    fn a_launch_is_the_flag_or_a_recognised_interactive_command() {
        assert!(
            is_launch(true, "vim"),
            "the explicit flag alone makes it a launch"
        );
        assert!(
            is_launch(false, "ssh host"),
            "a recognised interactive command is a launch without the flag"
        );
        assert!(
            !is_launch(false, "ls"),
            "an ordinary command is not a launch"
        );
        assert!(!is_launch(false, ""), "an empty command is not a launch");
    }

    #[test]
    fn a_result_from_a_subshell_says_so() {
        let text = with_subshell_note("hi".to_string(), true);
        assert!(
            text.starts_with("hi\n[") && text.contains("subshell"),
            "{text}"
        );
        assert!(text.contains("do not carry over"), "{text}");
        assert_eq!(with_subshell_note("hi".to_string(), false), "hi");
    }

    #[test]
    fn a_waited_result_names_its_shell() {
        assert_eq!(
            with_shell_line("hi\n[command exited with status 3]", "s2", false),
            "hi\n[command exited with status 3]\n[ran in shell s2]",
            "the shell line follows the exit-status note"
        );
        assert_eq!(
            with_shell_line("hi", "s1", false),
            "hi\n[ran in shell s1]",
            "a bare output gets the shell line as its final line"
        );
        assert_eq!(
            with_shell_line("[Interactive session started] …", "s1", true),
            "[Interactive session started] …",
            "a launch already names its shell and is returned unchanged"
        );
    }
}

#[cfg(test)]
mod edit_file_connects_first_tests {
    use super::edit_file_connects_first;

    // ── bug-08e-2: a ghost's edit_file never connects ───────────────────────

    /// The decision the EditFile arm consults: a ghost is refused inside
    /// `run_edit_file`, so its call must never reach the connect step for
    /// any host argument at all — including a name that is not configured
    /// (the BatchMode ControlMaster bug-08e-2 describes) and including a
    /// well-formed one. Chat connects first for every well-formed name.
    #[test]
    fn a_ghost_edit_file_never_connects() {
        for host in [None, Some("nope"), Some("pinky"), Some("local")] {
            assert!(
                !edit_file_connects_first(true, host),
                "a ghost's edit_file never connects: host = {host:?}"
            );
        }
    }

    #[test]
    fn a_chat_edit_file_connects_first_for_a_well_formed_name() {
        assert!(edit_file_connects_first(false, Some("pinky")));
        assert!(edit_file_connects_first(false, Some("not-configured")));
        // `None` and `"local"` are the daemon host — nothing to connect to.
        assert!(!edit_file_connects_first(false, None));
        assert!(!edit_file_connects_first(false, Some("local")));
        // A malformed name passes through; the operation refuses it with
        // HostId::parse's own wording.
        assert!(!edit_file_connects_first(false, Some("../etc")));
    }
}

#[cfg(test)]
mod tool_policy_wire_name_tests {
    use super::*;
    use crate::agents::policy::ToolPolicy;

    fn mcp_call(name: &str) -> PendingCall {
        PendingCall {
            id: "mc-1".to_string(),
            thought_signature: None,
            kind: CallKind::Mcp {
                name: name.to_string(),
                arguments: serde_json::json!({}),
            },
        }
    }

    #[test]
    fn tool_policy_refusal_uses_the_wire_name() {
        let deny = ToolPolicy {
            allow: None,
            deny: Some(vec!["mcp__srv__echo".to_string()]),
        };
        let msg = tool_policy_refusal(&deny, &mcp_call("mcp__srv__echo"))
            .expect("a deny-list naming the tool refuses it");
        assert!(msg.contains("mcp__srv__echo"), "{msg}");
        assert!(
            tool_policy_refusal(&deny, &mcp_call("mcp__srv__ping")).is_none(),
            "another MCP tool is not denied"
        );
        let allow = ToolPolicy {
            allow: Some(vec!["mcp_call".to_string()]),
            deny: None,
        };
        assert!(
            tool_policy_refusal(&allow, &mcp_call("mcp__srv__echo")).is_some(),
            "the budget bucket does not allow an MCP tool"
        );
    }
}
