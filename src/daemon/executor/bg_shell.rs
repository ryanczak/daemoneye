//! A chat turn's `run_terminal_command(wait: false)` on the PTY shell
//! substrate (M24 phase 05b): start the command on a **dedicated** shell and
//! return immediately, then deliver its real exit code later as a
//! `[Background Task Completed]` message injected into the session.
//!
//! The ghost background path (`ghost_exec::run_background`), for
//! a ghost session, keeps using it. This module is the
//! chat `wait: false` engine — and, like `shell_exec`,
//! takes no `tx`/`rx`, so every part of it is testable against a real
//! in-process PTY host.

use anyhow::Context;
use std::time::Duration;

use super::bg_stop;
use super::client::AskWindows;
use super::shell_exec;
use crate::daemon::run::{
    RunId, RunKind, RunState, TurnLogEvent, TurnLogRecord, append_turn_event,
};
use crate::daemon::session::{SessionStore, with_sessions};
use crate::daemon::utils::log_shell_command;
use crate::shell::{
    CommandHandle, CommandOutcome, Owner, ShellId, ShellRegistry, login_shell, spawn_command,
    spawn_dedicated_for, with_shells,
};

/// How long a started background command may run before its reader task gives
/// up and reports it incomplete. Deliberately **not** the 45-second
/// foreground timeout: a background command is *expected* to outlive the turn
/// that started it — a build, a test suite, a data copy. The ceiling exists
/// only so a wedged command cannot leak its reader task forever; the outcome
/// it would have carried is reported as "did not complete" with the
/// may-still-be-running warning.
pub(super) const BACKGROUND_CMD_TIMEOUT: Duration = Duration::from_secs(3600);

/// The ids a started background run hands back to the model, plus what
/// `await_and_notify` needs to index the outcome: the run's dedicated
/// shell's registry and the cast length the snapshot was taken at.
#[derive(Debug, Clone)]
pub(super) struct BackgroundStart {
    pub run_id: RunId,
    pub shell_id: ShellId,
    pub reg: ShellRegistry,
    pub before: Option<u64>,
}

/// How a background command asks for a password: the relay to whoever answers
/// and the prompt id the client echoes.
struct Asks {
    relay: super::client::RelayClient,
    prompt_id: String,
}

/// How long the tool call listens for a password prompt of a background
/// command. What comes later than this gets no password, since the call has
/// returned.
const PROMPT_WINDOWS: AskWindows = AskWindows {
    // The shell is new: it reads its startup files before the command.
    first: Duration::from_secs(30),
    next: Duration::from_secs(2),
    // PAM waits about two seconds after a wrong password, three at most,
    // before sudo asks again.
    answered: Duration::from_secs(4),
};

/// [`start_dedicated`], and for a command that uses sudo, pass its password
/// prompts to the user for as long as `windows` say.
async fn start_background_asking<C, F, Fut>(
    reg: &ShellRegistry,
    owner: Owner,
    cmd: &str,
    max_per_owner: u32,
    prompts: shell_exec::SudoPromptArgs<'_, C>,
    windows: AskWindows,
    spawn: F,
) -> anyhow::Result<(BackgroundStart, CommandHandle)>
where
    C: super::client::ToolClient,
    F: FnOnce(ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    if !crate::daemon::utils::command_has_sudo(cmd) {
        return start_dedicated(reg, owner, cmd, max_per_owner, None, spawn).await;
    }
    let (relay, server) = super::client::relay_client();
    let asks = Asks {
        relay,
        prompt_id: prompts.id,
    };
    let started = start_dedicated(reg, owner, cmd, max_per_owner, Some(asks), spawn).await?;
    server.serve(prompts.client, windows).await;
    Ok(started)
}

/// Start `cmd` on a **dedicated** shell for `owner` and return without
/// awaiting it. Registers the run and writes `RunStarted` to its turn log.
///
/// The spawn step is injected: `spawn_detached_host` re-invokes
/// `current_exe()` and cannot run under a test binary (07b F4).
///
/// An interactive command (`ssh`, `mosh`, …) is refused here, not started:
/// a background ssh/mosh session can never be typed into, so starting it
/// would strand an open session with no input path. Run it in the foreground
/// instead.
///
/// With `asks` its password prompts are answered as long as the relay is
/// served. sudo keeps an authorization per terminal, so the session shell's
/// does not count in this one.
async fn start_dedicated<F, Fut>(
    reg: &ShellRegistry,
    owner: Owner,
    cmd: &str,
    max_per_owner: u32,
    asks: Option<Asks>,
    spawn: F,
) -> anyhow::Result<(BackgroundStart, CommandHandle)>
where
    F: FnOnce(ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    if crate::daemon::utils::is_interactive_command(cmd) {
        anyhow::bail!(
            "`{cmd}` is an interactive command and cannot run with `wait: false` — \
             a background ssh/mosh session can never be typed into. Run it \
             without `wait: false` instead."
        );
    }
    let run_id = RunId::new();
    // A cap error propagates unchanged: a background command that would
    // exceed `[shells] max_per_owner` must fail loudly, not silently borrow
    // the owner's foreground shell.
    let (shell_id, socket) = spawn_dedicated_for(
        reg,
        owner.clone(),
        max_per_owner,
        shell_exec::SHELL_READY_TIMEOUT,
        spawn,
    )
    .await?;
    finish_start(reg, owner, run_id, shell_id, socket, cmd, asks).await
}

/// Start `cmd` on a dedicated shell in the chat session's own sbx sandbox,
/// and return without awaiting it. The sandbox is created behind a
/// fail-closed preflight (a failure is an `Err` and the command never runs on
/// the host), a staged-script invocation is re-staged from the operator's
/// copy on every call, and the shell's child runs `sbx exec -it <sandbox>`
/// so the command executes inside the VM.
///
/// An interactive command (`ssh`, `mosh`, …) is refused here for the same
/// reason [`start_dedicated`] refuses it, before any spawn: the shell
/// and the sandbox are never created for a command that cannot run.
pub(super) async fn start_background_sandboxed(
    sandboxes: &super::ghost_sandbox::SandboxState,
    reg: &ShellRegistry,
    owner: Owner,
    session: &str,
    cmd: &str,
    max_per_owner: u32,
) -> anyhow::Result<(BackgroundStart, CommandHandle)> {
    let cfg = crate::config::current().sandbox.clone();
    let program = crate::shell::which_sbx().unwrap_or_else(|_| "sbx".to_string());
    let run = crate::shell::real_runner(program);
    let sandbox = super::chat_sandbox::ensure_chat_sandbox(
        sandboxes,
        &run,
        &cfg,
        session,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
    )
    .await
    .map_err(anyhow::Error::msg)?;
    let cmd_to_run = match crate::daemon::executor::sbx::script_invocation(cmd, |n| {
        crate::scripts::resolve_script(n).is_ok()
    }) {
        Some((name, args_tail)) => {
            let host_path = crate::config::scripts_dir().join(&name);
            super::ghost_sandbox::stage_script(&run, &sandbox, &name, &host_path.to_string_lossy())
                .await
                .map(|_| crate::daemon::executor::sbx::staged_script_command(&name, &args_tail))
                .map_err(anyhow::Error::msg)?
        }
        None => cmd.to_string(),
    };
    start_background_in_sandbox_with(
        reg,
        owner,
        &cmd_to_run,
        max_per_owner,
        &sandbox,
        |shell_id| {
            let (rows, cols) = crate::shell::spawn_size();
            let s = sandbox.clone();
            let exec = crate::shell::sbx::ExecOpts::for_profile_name(&cfg, Some(&cfg.chat_profile));
            async move { crate::shell::spawn_sbx_host(shell_id, &s, None, &exec, rows, cols).await }
        },
    )
    .await
}

/// Start `cmd` on a **dedicated** shell inside the sbx sandbox `sandbox`, and
/// return without awaiting it. The steps of [`start_dedicated`] with
/// `spawn_for_in_sandbox` in place of `spawn_for` and the same
/// spawn-then-ready-with-rollback shape: a record for a host that never came
/// up is removed before the error is returned.
pub(super) async fn start_background_in_sandbox_with<F, Fut>(
    reg: &ShellRegistry,
    owner: Owner,
    cmd: &str,
    max_per_owner: u32,
    sandbox: &str,
    spawn: F,
) -> anyhow::Result<(BackgroundStart, CommandHandle)>
where
    F: FnOnce(ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    if crate::daemon::utils::is_interactive_command(cmd) {
        anyhow::bail!(
            "`{cmd}` is an interactive command and cannot run with `wait: false` — \
             a background ssh/mosh session can never be typed into. Run it \
             without `wait: false` instead."
        );
    }
    let run_id = RunId::new();
    let id = crate::shell::spawn_for_in_sandbox(
        reg,
        owner.clone(),
        max_per_owner,
        sandbox.to_string(),
        true,
        spawn,
    )
    .await?;
    let socket = crate::shell::socket_path(id.as_str());
    if let Err(e) = crate::shell::await_ready(
        &socket,
        std::time::Instant::now() + shell_exec::SHELL_READY_TIMEOUT,
    )
    .await
    {
        with_shells(reg, |store| {
            store.remove(id.as_str());
        });
        return Err(e).with_context(|| {
            format!(
                "shell {} never became ready at {} within {:?}",
                id.as_str(),
                socket.display(),
                shell_exec::SHELL_READY_TIMEOUT
            )
        });
    }
    finish_start(reg, owner, run_id, id, socket, cmd, None).await
}

/// The tail both starts share: the `RunStarted` record, the marker name the
/// record dictates, and the command's dispatch. Takes the marker from
/// [`crate::shell::shell_marker_name`] so a sandbox record's marker is POSIX
/// `$?` while a host record's is today's value.
/// The session a background run's `RunStarted` names: a chat's plain
/// session id, as its turns name it (`top` prints `chat:<8>`); any other
/// owner by its key. Pure.
fn run_session(owner: &Owner) -> String {
    match owner {
        Owner::Chat(session) => session.clone(),
        other => other.key(),
    }
}

async fn finish_start(
    reg: &ShellRegistry,
    owner: Owner,
    run_id: RunId,
    shell_id: ShellId,
    socket: std::path::PathBuf,
    cmd: &str,
    asks: Option<Asks>,
) -> anyhow::Result<(BackgroundStart, CommandHandle)> {
    append_turn_event(&TurnLogRecord {
        timestamp: chrono::Utc::now().to_rfc3339(),
        run_id: run_id.clone(),
        event: TurnLogEvent::RunStarted {
            kind: RunKind::Chat {
                session: run_session(&owner),
            },
        },
    });
    let marker_name = with_shells(reg, |store| {
        store
            .get(shell_id.as_str())
            .map(crate::shell::shell_marker_name)
    })
    .unwrap_or_else(login_shell);
    // The cast length before the command runs — the producer window's left
    // edge, the same snapshot the foreground path takes. Read before
    // `spawn_command`: once the completed command is in hand the pump has
    // usually flushed the whole command into the cast.
    let started_unix = with_shells(reg, |store| {
        store
            .get(shell_id.as_str())
            .map(|record| record.started_unix)
            .unwrap_or(0)
    });
    let before = std::fs::metadata(crate::shell::resolve_cast(shell_id.as_str(), started_unix))
        .map(|m| m.len())
        .ok();
    // An `exit` in the command would end the shell before the end marker, and
    // its exit code would be lost.
    let subshell = crate::daemon::utils::in_subshell(cmd, &marker_name);
    let typed = subshell.as_deref().unwrap_or(cmd);
    let started = match asks {
        None => spawn_command(&socket, typed, &marker_name, BACKGROUND_CMD_TIMEOUT).await,
        // This one connects in its task, so a dead host is looked for here.
        Some(Asks { relay, prompt_id }) => {
            crate::shell::status(&socket, crate::shell::PROBE_TIMEOUT)
                .await
                .map(|_| {
                    shell_exec::spawn_sudo_command(
                        &socket,
                        typed,
                        &marker_name,
                        BACKGROUND_CMD_TIMEOUT,
                        prompt_id,
                        relay,
                    )
                })
        }
    };
    let handle = match started {
        Ok(handle) => handle,
        Err(e) => {
            // No completion watcher will ever be started for this run, so
            // nothing else closes the shell: its host would stay up and its
            // dedicated record would stay live — counting against
            // `max_per_owner` and, on the sandboxed path, pinning the sandbox
            // from reaping. Roll back the way the spawn-then-ready paths do;
            // a best-effort close whose own failure is not this error's story.
            let _ = crate::shell::close_or_term(&socket, BACKGROUND_CMD_TIMEOUT).await;
            with_shells(reg, |store| {
                store.remove(shell_id.as_str());
            });
            return Err(e).with_context(|| {
                format!(
                    "background command could not be sent to shell {} at {}",
                    shell_id.as_str(),
                    socket.display()
                )
            });
        }
    };
    // The dedicated shell carries the command until `await_and_notify` sees
    // its outcome: the session counters' `background` is `dedicated &&
    // in_flight` over the registry (M37 live check — ⏳ never showed).
    crate::shell::set_in_flight(reg, &shell_id, cmd, crate::shell::now_unix());
    Ok((
        BackgroundStart {
            run_id,
            shell_id,
            reg: reg.clone(),
            before,
        },
        handle,
    ))
}

/// The production form: [`start_background_asking`] with the real spawn. The
/// PTY geometry is `[shells] rows`/`cols` via [`crate::shell::spawn_size`],
/// the same geometry `shell_exec`'s host spawn reads.
pub(super) async fn start_background(
    reg: &ShellRegistry,
    owner: Owner,
    cmd: &str,
    max_per_owner: u32,
    prompts: shell_exec::SudoPromptArgs<'_, impl super::client::ToolClient>,
) -> anyhow::Result<(BackgroundStart, CommandHandle)> {
    let windows = PROMPT_WINDOWS;
    start_background_asking(reg, owner, cmd, max_per_owner, prompts, windows, |id| {
        let (rows, cols) = crate::shell::spawn_size();
        crate::shell::spawn_detached_host(id, &[], rows, cols)
    })
    .await
}

/// The completion message of a run that passed its timeout and then exited
/// on the Ctrl-C the timeout typed: it has a real exit code, so nothing is
/// still running and the output is shown, as for a finished run.
fn interrupted_message(
    cmd: &str,
    run_id: &RunId,
    shell_id: &ShellId,
    outcome: &CommandOutcome,
) -> String {
    format!(
        "Background command `{cmd}` (run {run_id}, shell {shell_id}) passed its \
         {BACKGROUND_CMD_TIMEOUT:?} timeout and was interrupted with Ctrl-C; it \
         exited with code {}. read_shell(shell: \"{shell_id}\") reads its \
         recorded output.\n{}",
        outcome.exit_code,
        output_block(outcome)
    )
}

/// A finished command's output as the model sees it. Same annotate → mask →
/// normalize order `format_for_model` applies (F3): the annotation strips
/// control bytes before masking, or an escape embedded mid-token could split
/// a secret past its regex.
fn output_block(o: &CommandOutcome) -> String {
    let text = shell_exec::format_for_model(&String::from_utf8_lossy(&o.output));
    if text.is_empty() {
        "(no output)".to_string()
    } else {
        format!("<output>\n{text}\n</output>")
    }
}

/// The `[Background Task Completed]` body for a finished background run.
/// Pure: no locks, no IO, no clock.
///
/// The caller prefixes `[Background Task Completed]\n` — that literal is the
/// title the `Background` notice carries, so the catch-up brief and any
/// other journal reader see the same tagged line.
pub(super) fn completion_message(
    cmd: &str,
    run_id: &RunId,
    shell_id: &ShellId,
    outcome: &Result<CommandOutcome, String>,
) -> String {
    let head = match outcome {
        Ok(o) => format!(
            "Background command `{cmd}` (run {run_id}, shell {shell_id}) finished with exit code {}.",
            o.exit_code
        ),
        Err(e) => format!(
            "Background command `{cmd}` (run {run_id}, shell {shell_id}) did not complete: {e}."
        ),
    };
    let body = match outcome {
        Ok(o) => output_block(o),
        Err(_) => format!(
            "The command may still be running in shell {shell_id} — do not assume it \
             failed outright; retrying could double-apply its effect. Its output so \
             far, if any, can be read from the shell's log."
        ),
    };
    format!("{head}\n{body}")
}

/// The body for a run `/stop` ended: it was stopped, and its output so far
/// is in the shell's log. Unlike a run that did not complete for another
/// reason, its fate is known, so nothing says it may still be running.
/// Pure.
fn stopped_message(cmd: &str, run_id: &RunId, shell_id: &ShellId) -> String {
    format!(
        "Background command `{cmd}` (run {run_id}, shell {shell_id}) was stopped with \
         /stop before it finished.\nIts output so far is in shell {shell_id}'s log \
         (read_shell)."
    )
}

/// The body for a run whose password prompt was cancelled. After that, sudo-rs
/// ends the whole line, and the original sudo lets the rest of it go on.
fn prompt_message(
    cmd: &str,
    run_id: &RunId,
    shell_id: &ShellId,
    outcome: &Result<CommandOutcome, String>,
    at_prompt: bool,
) -> String {
    let why = outcome.as_ref().err().map_or("", String::as_str);
    let rest = if at_prompt {
        "The other parts of the command line may have run.".to_string()
    } else {
        format!(
            "The rest of the command line may still be running in shell {shell_id}: \
             look with read_shell_screen(shell: \"{shell_id}\")."
        )
    };
    format!(
        "Background command `{cmd}` (run {run_id}, shell {shell_id}) got no valid \
         password at a prompt, so its sudo did not run: {}.\n{rest}",
        why.trim_end_matches('.')
    )
}

/// Whether the shell of a cancelled prompt comes back to its own prompt soon.
async fn is_back_at_prompt(shell_id: &ShellId) -> bool {
    let socket = crate::shell::socket_path(shell_id.as_str());
    for _ in 0..5 {
        if shell_exec::back_at_prompt(&socket).await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    false
}

/// The `Background` notice a finished background run publishes: severity
/// follows the outcome (`Info` on exit 0, `Error` otherwise), the session
/// field targets the run's own chat, the title carries the `[Background
/// Task Completed]` literal, and the body is the completion or interrupted
/// message, so `history_text()` equals the content 2.9.0 delivered — the
/// line the catch-up brief lists from the journal. Pure so the mapping is
/// testable without a bus.
pub(super) fn background_notice(
    session_id: &str,
    run_id: &RunId,
    shell_id: &ShellId,
    body: String,
    exit_code: Option<i32>,
) -> crate::bus::Notice {
    let severity = if exit_code == Some(0) {
        crate::bus::Severity::Info
    } else {
        crate::bus::Severity::Error
    };
    let mut notice = crate::bus::Notice::new(
        severity,
        crate::bus::Source::Background,
        run_id.as_str(),
        "[Background Task Completed]",
    )
    .source_id(run_id.as_str())
    .session(session_id)
    .body(body)
    .label("shell", shell_id.as_str());
    if let Some(code) = exit_code {
        notice = notice.label("exit_code", code.to_string());
    }
    notice
}

/// Await the run's outcome, write `RunFinished` to its turn log, and publish
/// the completion on the bus. Runs detached; never returns to the turn.
///
/// `RunFinished` is `Complete` whenever the handle delivered an outcome —
/// whatever the exit code, a command that ran and exited 1 *completed* — and
/// `HardFail` when the handle resolved to `Err`.
///
/// **A producer must not publish while holding the `SessionStore` lock**: the
/// history sink takes that lock, and the bus lock is held across inline
/// delivery — the two would deadlock. The session-gone check runs under the
/// lock; the publish happens after it is released.
///
/// Returns whether the run's outcome is known: the handle delivered a
/// finished command, or the timeout's Ctrl-C ended it. The session-gone early
/// return reports the same fact. A caller that closes the shell on `true`
/// keeps a shell whose run said "may still be running".
pub(super) async fn await_and_notify(
    bus: std::sync::Arc<crate::bus::Bus>,
    sessions: SessionStore,
    session_id: String,
    cmd: String,
    start: BackgroundStart,
    handle: CommandHandle,
) -> bool {
    let BackgroundStart {
        run_id,
        shell_id,
        reg,
        before,
    } = start;
    // An interrupted run — past its timeout, then exited on the Ctrl-C — has
    // a real outcome. It is indexed and gets its own completion message, but
    // it did not finish on its own, so it still reports as a failure.
    let mut known = false;
    let mut interrupted: Option<CommandOutcome> = None;
    let mut no_password = false;
    let reader = handle.reader.clone();
    let awaited = async {
        match handle.outcome.await {
            Ok(Ok(inner)) => {
                shell_exec::index_command_output(&reg, &cmd, &shell_id, &inner, before).await;
                known = true;
                Ok(inner)
            }
            Ok(Err(e)) => match e.downcast::<crate::shell::CommandTimedOut>() {
                Ok(timed_out) => {
                    let text = timed_out.to_string();
                    if let Some(inner) = timed_out.interrupted {
                        shell_exec::index_command_output(&reg, &cmd, &shell_id, &inner, before)
                            .await;
                        interrupted = Some(inner);
                        known = true;
                    }
                    Err(text)
                }
                Err(e) => {
                    no_password = e.chain().any(|c| c.is::<crate::shell::PromptGivenUp>());
                    known = no_password && is_back_at_prompt(&shell_id).await;
                    Err(format!("{e:#}"))
                }
            },
            Err(_) => {
                Err("the command's reader task ended without delivering an outcome".to_string())
            }
        }
    };
    let (outcome, stopped) = bg_stop::watch_stops(&run_id, &shell_id, awaited).await;
    // Whatever the command did, the daemon's run of it is over.
    crate::shell::clear_in_flight(&reg, &shell_id);
    // A stop resolved the run: the interrupted command will never print its
    // end marker (the wrapped list was aborted whole), so its outcome is the
    // stop itself. Its reader ends now: left to its deadline, it would type a
    // Ctrl-C into whatever the shell is running by then.
    if stopped == bg_stop::StopOutcome::Stopped
        && let Some(reader) = &reader
    {
        reader.abort();
    }
    let outcome = match stopped {
        bg_stop::StopOutcome::Completed => outcome.unwrap_or_else(|| {
            Err("the command's reader task ended without delivering an outcome".to_string())
        }),
        bg_stop::StopOutcome::Stopped => Err(format!(
            "stopped with /stop before it finished; its output so far is in shell {shell_id}'s log"
        )),
    };
    if stopped == bg_stop::StopOutcome::Stopped {
        known = true;
    }
    let state = finished_state(&outcome, &stopped);
    record_command_completion(&session_id, &cmd, &shell_id, &outcome);

    // Phase 1 (locked): the session entry disappearing before the await is a
    // silent return, exactly as `notify_session` does.
    let existed = with_sessions(&sessions, |store| store.contains_key(&session_id));
    if !existed {
        append_turn_event(&TurnLogRecord {
            timestamp: chrono::Utc::now().to_rfc3339(),
            run_id: run_id.clone(),
            event: TurnLogEvent::RunFinished { state },
        });
        return known;
    }

    // Phase 2 (unlocked): pure formatting, then the publish — the history
    // sink takes the SessionStore lock, so the publish must happen after the
    // lock is released.
    let body = match &interrupted {
        Some(o) => interrupted_message(&cmd, &run_id, &shell_id, o),
        None if stopped == bg_stop::StopOutcome::Stopped => {
            stopped_message(&cmd, &run_id, &shell_id)
        }
        None if no_password => prompt_message(&cmd, &run_id, &shell_id, &outcome, known),
        None => completion_message(&cmd, &run_id, &shell_id, &outcome),
    };
    bus.publish(background_notice(
        &session_id,
        &run_id,
        &shell_id,
        body,
        outcome.as_ref().ok().map(|o| o.exit_code),
    ));

    // Phase 3 (unlocked): the run's own record.
    append_turn_event(&TurnLogRecord {
        timestamp: chrono::Utc::now().to_rfc3339(),
        run_id,
        event: TurnLogEvent::RunFinished { state },
    });
    known
}

/// The `command` record of a finished background run: where the exit code is
/// first known. The launch record (`dispatch_background.rs`) carries no exit
/// code — it says the command was approved — and this record says what
/// actually happened. A run whose outcome is `Err` did not complete, so its
/// status is `failed` and no exit code is reported.
fn record_command_completion(
    session_id: &str,
    cmd: &str,
    shell_id: &ShellId,
    outcome: &Result<CommandOutcome, String>,
) {
    let (status, exit) = match outcome {
        Ok(o) => ("completed", Some(o.exit_code)),
        Err(_) => ("failed", None),
    };
    log_shell_command(
        Some(session_id),
        shell_id.as_str(),
        false,
        cmd,
        status,
        exit,
        "",
    );
}

/// [`await_and_notify`] to completion, then `close(shell_id)`: a sandboxed
/// background shell is single-use, and the command's completion message has
/// landed by the time this runs, so the shell is done for good. The close
/// comes **after** the message lands — closing first would hang the command
/// up before its reader has drained it.
pub(super) async fn await_notify_and_close<F, Fut>(
    bus: std::sync::Arc<crate::bus::Bus>,
    sessions: SessionStore,
    session_id: String,
    cmd: String,
    start: BackgroundStart,
    handle: CommandHandle,
    close: F,
) where
    F: FnOnce(ShellId) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let shell_id = start.shell_id.clone();
    await_and_notify(bus, sessions, session_id, cmd, start, handle).await;
    close(shell_id).await;
}

/// [`await_and_notify`] to completion, then `close(shell_id)` only when the
/// run's outcome is known. A host shell's run can report "the command may
/// still be running in shell …" — the reader ended with no outcome, or the
/// timeout's Ctrl-C did not end the command — and that must stay true, so
/// the shell stays open.
pub(super) async fn await_notify_and_close_when_done<F, Fut>(
    bus: std::sync::Arc<crate::bus::Bus>,
    sessions: SessionStore,
    session_id: String,
    cmd: String,
    start: BackgroundStart,
    handle: CommandHandle,
    close: F,
) where
    F: FnOnce(ShellId) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let shell_id = start.shell_id.clone();
    let known = await_and_notify(bus, sessions, session_id, cmd, start, handle).await;
    if known {
        close(shell_id).await;
    }
}

/// The `RunFinished` state a resolved (or dropped) handle reports.
/// A finished background run's state: a `/stop` is a deliberate cancel,
/// never a failure for `top`'s NEEDS YOU (M53 05a); otherwise
/// [`report_state`]. Pure.
fn finished_state(
    outcome: &Result<CommandOutcome, String>,
    stopped: &bg_stop::StopOutcome,
) -> RunState {
    if *stopped == bg_stop::StopOutcome::Stopped {
        RunState::Cancelled {
            stage: "stopped with /stop".to_string(),
            turns: 0,
        }
    } else {
        report_state(outcome)
    }
}

fn report_state(outcome: &Result<CommandOutcome, String>) -> RunState {
    match outcome {
        Ok(_) => RunState::Complete,
        Err(e) => RunState::HardFail(crate::daemon::run::Briefing::new(
            format!("background command on the shell substrate did not complete: {e}"),
            None,
            Vec::new(),
            Vec::new(),
            Some(e.clone()),
            None,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Severity;
    use crate::daemon::notice_sinks;
    use crate::daemon::session::SessionEntry;
    use crate::shell::{Nonce, PtyBackend, bind, lock_path, serve, socket_path};
    use anyhow::Context;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    const ROWS: u16 = 24;
    const COLS: u16 = 80;

    /// Live-close finding 6: a `/stop` completion says the run was stopped
    /// and where its output is, and never that it may still be running.
    #[test]
    fn a_stopped_run_is_reported_as_stopped() {
        let run_id = RunId::parse("3d21cf6743b04dfd").expect("a valid id");
        let shell = ShellId::parse("s0").expect("a valid shell id");
        let body = stopped_message("sleep 90", &run_id, &shell);
        assert!(body.contains("was stopped with /stop"), "{body}");
        assert!(body.contains("shell s0's log"), "{body}");
        assert!(!body.contains("may still be running"), "{body}");
        assert!(!body.contains("double-apply"), "{body}");
        // The run ends cancelled, not failed: `top` lists no failure for it.
        let stopped = Err("stopped with /stop".to_string());
        assert!(matches!(
            finished_state(&stopped, &bg_stop::StopOutcome::Stopped),
            RunState::Cancelled { .. }
        ));
        assert!(matches!(
            finished_state(&stopped, &bg_stop::StopOutcome::Completed),
            RunState::HardFail(_)
        ));
    }

    /// Live-close finding 4: a chat's background run names the plain session
    /// id, as the chat's own turns do, so `top` prints `chat:<8>` once.
    #[test]
    fn a_chat_background_run_names_the_plain_session() {
        assert_eq!(
            run_session(&Owner::Chat("6b6e086be0719337".into())),
            "6b6e086be0719337"
        );
        assert_eq!(run_session(&Owner::Ghost("g1".into())), "ghost:g1");
    }

    /// The last line of today's event segment: the record the code under
    /// test just wrote. The `command` events land in the dated segment,
    /// which `log_event` creates on first write — so a missing segment
    /// means the record was never written.
    fn last_written_event_record() -> serde_json::Value {
        let seg = crate::config::current_event_segment_path();
        let content = std::fs::read_to_string(&seg)
            .expect("today's event segment exists — the record was never written");
        let last = content.lines().last().expect("at least one line");
        serde_json::from_str(last).expect("the last line is valid JSON")
    }

    /// A spawn substitute whose cast the producer can resolve through the
    /// ordinary path — `cast_path` under the test `HOME`'s `shell_logs_dir`,
    /// the shape `resolve_cast` + `meta_path_for` operate on in production,
    /// as `spawn_in_logs_dir` in `shell_exec_tests.rs` does.
    async fn spawn_in_logs_dir(id: ShellId) -> anyhow::Result<()> {
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let cast = crate::shell::cast_path(id.as_str(), started);
        std::fs::create_dir_all(cast.parent().context("cast has a parent")?)
            .context("creating the logs dir")?;
        let backend = PtyBackend::spawn("bash", &[], ROWS, COLS, 100, &cast, started)
            .context("spawning bash into the logs dir")?;
        let lock = crate::daemon::instance::InstanceLock::acquire(&lock_path(id.as_str()))
            .context("holding the per-id instance lock")?;
        let socket = socket_path(id.as_str());
        let listener = bind(&socket)
            .await
            .context("binding the in-process host's socket")?;
        tokio::spawn(serve(listener, Arc::clone(&backend)));
        std::mem::forget(lock);
        std::mem::forget(cast);
        Ok(())
    }

    /// The production spawn substitute: a real in-process PTY host serving
    /// the configured socket for `id`, a bash session whose `.cast` the
    /// returned path points at. `spawn_detached_host` cannot run under a test
    /// (07b F4).
    async fn spawn_with_cast(id: ShellId) -> anyhow::Result<PathBuf> {
        let dir = tempfile::tempdir().context("tempdir for cast")?;
        let cast = dir.path().join(format!("{}.cast", id.as_str()));
        let backend =
            PtyBackend::spawn("bash", &[], ROWS, COLS, 100, &cast, 0).context("spawning bash")?;
        let lock = crate::daemon::instance::InstanceLock::acquire(&lock_path(id.as_str()))
            .context("holding the per-id instance lock")?;
        let socket = socket_path(id.as_str());
        let listener = bind(&socket)
            .await
            .context("binding the in-process host's socket")?;
        tokio::spawn(serve(listener, Arc::clone(&backend)));
        std::mem::forget(lock);
        std::mem::forget(dir);
        Ok(cast)
    }

    /// The spawn step `start_background_with` takes in tests, paired with the
    /// host that serves the id's socket.
    async fn spawn_in_process_host(id: ShellId) -> anyhow::Result<()> {
        let cast = spawn_with_cast(id.clone()).await?;
        std::mem::forget(cast);
        Ok(())
    }

    async fn start_background_with<F, Fut>(
        reg: &ShellRegistry,
        owner: Owner,
        cmd: &str,
        max_per_owner: u32,
        spawn: F,
    ) -> anyhow::Result<(BackgroundStart, CommandHandle)>
    where
        F: FnOnce(ShellId) -> Fut,
        Fut: std::future::Future<Output = anyhow::Result<()>>,
    {
        start_dedicated(reg, owner, cmd, max_per_owner, None, spawn).await
    }

    /// A shell function in the place of the real program: it reads a password
    /// under its prompt and prints the password's length.
    const FAKE_SUDO: &str = r#"f=su; f+=do; eval "$f() { read -rs -p \"\$SUDO_PROMPT\" pw || return 1; echo; echo GOT_\${#pw}; }""#;

    /// The same, but the first password is wrong, and PAM makes it wait.
    const RETRYING_SUDO: &str = r#"f=su; f+=do; eval "$f() { read -rs -p \"\$SUDO_PROMPT\" pw || return 1; echo; sleep 2.5; echo Sorry; read -rs -p \"\$SUDO_PROMPT\" pw || return 1; echo; echo GOT_\${#pw}; }""#;

    /// The original sudo ends on a Ctrl-C by itself, so the shell goes on with
    /// the line.
    const CLASSIC_SUDO: &str = r#"f=su; f+=do; eval "$f() { bash -c 'trap \"exit 1\" INT; read -rs -p \"\$SUDO_PROMPT\" pw; echo GOT'; }""#;

    /// The production waits, short where a test has to sit them out.
    const SHORT: AskWindows = AskWindows {
        next: Duration::from_millis(300),
        answered: Duration::from_millis(300),
        ..PROMPT_WINDOWS
    };

    /// A user who answers every question with `s3cret`.
    #[derive(Default)]
    struct User {
        asked: Vec<String>,
    }

    impl super::super::client::ToolClient for User {
        async fn send(&mut self, response: crate::ipc::Response) -> anyhow::Result<()> {
            if let crate::ipc::Response::CredentialPrompt { prompt, .. } = response {
                self.asked.push(prompt);
            }
            Ok(())
        }

        async fn read_reply(&mut self, line: &mut Vec<u8>) -> std::io::Result<usize> {
            let answer = crate::ipc::Request::CredentialResponse {
                id: "call-1".to_string(),
                credential: "s3cret".to_string().into(),
            };
            let answer = serde_json::to_vec(&answer).expect("it serialises");
            line.extend_from_slice(&answer);
            Ok(answer.len())
        }
    }

    /// Start `cmd` for `user` the way a chat does.
    async fn start_for(
        user: &mut User,
        session_id: &str,
        cmd: &str,
        windows: AskWindows,
    ) -> (BackgroundStart, CommandHandle) {
        let prompts = shell_exec::SudoPromptArgs {
            id: "call-1".to_string(),
            client: user,
        };
        let owner = Owner::Chat(session_id.to_string());
        let reg = ShellRegistry::default();
        start_background_asking(&reg, owner, cmd, 5, prompts, windows, spawn_busy_host)
            .await
            .expect("the command starts")
    }

    /// A host whose shell is busy with its startup files for a second.
    async fn spawn_busy_host(id: ShellId) -> anyhow::Result<()> {
        spawn_in_process_host(id.clone()).await?;
        crate::shell::send_input(
            &socket_path(id.as_str()),
            b"sleep 1\n",
            Duration::from_secs(5),
        )
        .await
    }

    async fn output_of(handle: CommandHandle) -> (String, i32) {
        let outcome = handle.outcome.await.expect("an outcome").expect("it ran");
        let output = String::from_utf8_lossy(&outcome.output);
        (output.trim().to_string(), outcome.exit_code)
    }

    /// The shell is not ready when the wait begins, as after a slow `.bashrc`.
    #[tokio::test]
    async fn a_background_sudo_asks_for_its_password() {
        let (_home, _dir) = crate::test_home();
        let mut user = User::default();
        let cmd = format!("{FAKE_SUDO}; sudo true");
        let (start, handle) = start_for(&mut user, "bg-asks", &cmd, SHORT).await;
        let (output, code) = output_of(handle).await;
        assert_eq!(user.asked.len(), 1, "{:?}", user.asked);
        assert_eq!(output, "GOT_6", "the password arrived, and no prompt");
        assert_eq!(code, 0);
        close_shell_in_process(start.shell_id).await;
    }

    /// A sudo that needs no password holds the call for a moment, not for as
    /// long as it runs.
    #[tokio::test]
    async fn a_background_sudo_without_a_password_starts_at_once() {
        let (_home, _dir) = crate::test_home();
        let mut user = User::default();
        let cmd = r#"f=su; f+=do; eval "$f() { \"\$@\"; }"; sudo sleep 4"#;
        let (start, mut handle) = start_for(&mut user, "bg-free", cmd, SHORT).await;
        assert!(
            handle.outcome.try_recv().is_err(),
            "the start waited for it"
        );
        assert_eq!(output_of(handle).await.1, 0);
        close_shell_in_process(start.shell_id).await;
    }

    #[tokio::test]
    async fn a_wrong_password_is_asked_for_again() {
        let (_home, _dir) = crate::test_home();
        let mut user = User::default();
        let cmd = format!("{RETRYING_SUDO}; sudo true");
        let (start, handle) = start_for(&mut user, "bg-retry", &cmd, PROMPT_WINDOWS).await;
        let (output, _) = output_of(handle).await;
        assert_eq!(user.asked.len(), 2, "{:?}", user.asked);
        assert!(output.ends_with("GOT_6"), "{output}");
        close_shell_in_process(start.shell_id).await;
    }

    /// Run `cmd` for a chat until its completion is told. Returns that text and
    /// whether the shell was closed.
    async fn told_about(session_id: &str, cmd: &str) -> (String, bool) {
        let sessions = store_with_entry(session_id);
        let mut user = User::default();
        let (start, handle) = start_for(&mut user, session_id, cmd, SHORT).await;
        let shell_id = start.shell_id.clone();
        let closed = Arc::new(Mutex::new(false));
        let close_log = Arc::clone(&closed);
        await_notify_and_close_when_done(
            notice_sinks::test_bus(sessions.clone(), Severity::Warning),
            sessions.clone(),
            session_id.to_string(),
            "the command".to_string(),
            start,
            handle,
            move |_| async move { *close_log.lock().expect("close log lock") = true },
        )
        .await;
        close_shell_in_process(shell_id).await;
        assert!(user.asked.is_empty(), "{:?}", user.asked);
        let told = with_sessions(&sessions, |store| {
            let entry = store.get(session_id).expect("the session");
            let last = entry.history.messages.last().expect("a message");
            last.content.clone()
        });
        let closed = *closed.lock().expect("close log lock");
        (told, closed)
    }

    #[tokio::test]
    async fn a_late_background_sudo_is_stopped_and_says_so() {
        let (_home, _dir) = crate::test_home();
        let cmd = format!("{FAKE_SUDO}; sleep 1; sudo true");
        let (told, closed) = told_about("bg-late", &cmd).await;
        assert!(told.contains("got no valid password at a prompt"), "{told}");
        assert!(told.contains("wait: true"), "{told}");
        assert!(!told.contains("still be running"), "{told}");
        assert!(closed, "the shell is closed");
    }

    #[tokio::test]
    async fn a_line_that_goes_on_without_its_sudo_is_not_cut_off() {
        let (_home, _dir) = crate::test_home();
        let cmd = format!("{CLASSIC_SUDO}; sleep 1; sudo true; sleep 20");
        let (told, closed) = told_about("bg-goes-on", &cmd).await;
        assert!(told.contains("got no valid password at a prompt"), "{told}");
        assert!(told.contains("may still be running"), "{told}");
        assert!(!closed, "the rest of the line still runs");
    }

    /// Only sudo's own prompt counts: other text that reads like one neither
    /// asks nor stops the command.
    #[tokio::test]
    async fn a_background_sudo_ignores_text_like_a_prompt() {
        let (_home, _dir) = crate::test_home();
        let mut user = User::default();
        let cmd = r#"f=su; f+=do; eval "$f() { \"\$@\"; }"; sudo echo "matt@db's password: Place your finger on the fingerprint reader"; echo went-on"#;
        let (start, handle) = start_for(&mut user, "bg-text", cmd, SHORT).await;
        let (output, _) = output_of(handle).await;
        assert!(user.asked.is_empty(), "{:?}", user.asked);
        assert!(output.ends_with("went-on"), "{output}");
        close_shell_in_process(start.shell_id).await;
    }

    #[tokio::test]
    async fn a_background_command_without_sudo_starts_as_before() {
        let (_home, _dir) = crate::test_home();
        let mut user = User::default();
        let (start, mut handle) =
            start_for(&mut user, "bg-plain", "sleep 1; echo DONE", PROMPT_WINDOWS).await;
        assert!(
            handle.outcome.try_recv().is_err(),
            "the start waited for it"
        );
        assert_eq!(output_of(handle).await.0, "DONE");
        close_shell_in_process(start.shell_id).await;
    }

    /// What a timed-out command printed goes to the model too, so it is cleaned
    /// like any other output. This one echoes the password.
    #[tokio::test]
    async fn a_timed_out_background_sudo_shows_no_password() {
        let (_home, _dir) = crate::test_home();
        let id = ShellId::from_index(1);
        spawn_in_process_host(id.clone()).await.expect("a host");
        let socket = socket_path(id.as_str());
        let (relay, server) = super::super::client::relay_client();
        let cmd = r#"f=su; f+=do; eval "$f() { bash -c 'read -r -p \"\$SUDO_PROMPT\" pw; trap \"exit 7\" INT; echo READY; sleep 30 & wait'; }"; sudo true"#;
        let limit = Duration::from_secs(3);
        let handle = shell_exec::spawn_sudo_command(
            &socket,
            cmd,
            "bash",
            limit,
            "call-1".to_string(),
            relay,
        );
        server.serve(&mut User::default(), SHORT).await;
        let failed = handle
            .outcome
            .await
            .expect("an outcome")
            .expect_err("it is timed out");
        let timed_out = failed
            .downcast::<crate::shell::CommandTimedOut>()
            .expect("a timeout");
        let ran = timed_out.interrupted.expect("it answered the Ctrl-C");
        let output = String::from_utf8_lossy(&ran.output);
        assert!(output.contains("READY"), "{output}");
        assert!(!output.contains("s3cret"), "{output}");
        assert!(!output.contains("de-sudo-prompt"), "{output}");
        close_shell_in_process(id).await;
    }

    #[tokio::test]
    async fn a_dead_host_fails_the_start_of_a_background_sudo() {
        let (_home, _dir) = crate::test_home();
        let (relay, _server) = super::super::client::relay_client();
        let asks = Asks {
            relay,
            prompt_id: "call-1".to_string(),
        };
        let gone = PathBuf::from("/nonexistent/s1.sock");
        let reg = ShellRegistry::default();
        let owner = Owner::Chat("bg-dead".to_string());
        let id = ShellId::from_index(1);
        let failed = finish_start(&reg, owner, RunId::new(), id, gone, "sudo true", Some(asks));
        let failed = failed.await.expect_err("nothing serves the socket");
        assert!(
            failed.to_string().contains("could not be sent"),
            "{failed:#}"
        );
    }

    /// A fresh `SessionStore` holding one live entry for `session_id`, built
    /// with every field the struct requires (there is no `Default`).
    fn store_with_entry(session_id: &str) -> SessionStore {
        let sessions = SessionStore::new();
        let entry = SessionEntry::new_interactive();
        with_sessions(&sessions, |store| {
            store.insert(session_id.to_string(), entry);
        });
        sessions
    }

    // ── completion_message — pure, no host needed ────────────────────────────

    #[test]
    fn bg_completion_names_the_run_the_shell_and_the_exit_code() {
        let run_id = RunId::new();
        let shell_id = ShellId::from_index(3);
        let outcome = crate::shell::CommandOutcome {
            output: b"BODY\n".to_vec(),
            exit_code: 7,
            nonce: Nonce::new(),
        };
        let msg = completion_message("cargo build", &run_id, &shell_id, &Ok(outcome));
        let first = msg.lines().next().expect("at least one line");
        assert_eq!(
            first,
            &format!(
                "Background command `cargo build` (run {run_id}, shell {shell_id}) finished with exit code 7."
            ),
            "the first line must be the exact succeeded sentence"
        );
        assert!(
            !msg.contains("did not complete"),
            "a completed run's message must not carry the failure sentence: {msg:?}"
        );
        assert!(
            first.contains(&format!("run {run_id}")),
            "the run id must be in the first line: {first:?}"
        );
        assert!(
            first.contains(&format!("shell {shell_id}")),
            "the shell id must be in the first line: {first:?}"
        );
    }

    #[test]
    fn bg_completion_wraps_the_output_in_output_tags() {
        let run_id = RunId::new();
        let shell_id = ShellId::from_index(1);
        let outcome = crate::shell::CommandOutcome {
            output: b"BUILD SUCCEEDED\n".to_vec(),
            exit_code: 0,
            nonce: Nonce::new(),
        };
        let msg = completion_message("make", &run_id, &shell_id, &Ok(outcome));
        let start = msg
            .find("<output>")
            .expect("the output must be inside <output> tags");
        let end = msg
            .find("</output>")
            .expect("the closing tag must be present");
        assert!(start < end, "tags must wrap the output: {msg:?}");
        let inner = &msg[start + "<output>".len()..end];
        assert!(
            inner.contains("BUILD SUCCEEDED"),
            "the command's bytes must appear between the tags: {inner:?}"
        );
    }

    #[test]
    fn bg_completion_masks_a_secret_in_the_output() {
        let run_id = RunId::new();
        let shell_id = ShellId::from_index(2);
        let outcome = crate::shell::CommandOutcome {
            output: b"key=AKIAIOSFODNN7EXAMPLE\n".to_vec(),
            exit_code: 0,
            nonce: Nonce::new(),
        };
        let msg = completion_message("env", &run_id, &shell_id, &Ok(outcome));
        assert!(
            !msg.contains("AKIAIOSFODNN7EXAMPLE"),
            "a secret in the output must not reach the model: {msg:?}"
        );
        assert!(msg.contains("<AWS_KEY>"), "the mask marker must: {msg:?}");
    }

    #[test]
    fn bg_completion_on_failure_warns_the_command_may_still_run() {
        let run_id = RunId::new();
        let shell_id = ShellId::from_index(4);
        let msg = completion_message(
            "cargo test",
            &run_id,
            &shell_id,
            &Err("command timed out".to_string()),
        );
        let first = msg.lines().next().expect("at least one line");
        assert!(
            first.starts_with(&format!(
                "Background command `cargo test` (run {run_id}, shell {shell_id}) did not complete:"
            )),
            "the failure first line must say the command did not complete: {first:?}"
        );
        assert!(
            !first.contains("finished with exit code"),
            "a failure must not claim an exit code: {first:?}"
        );
        assert!(
            msg.contains("may still be running"),
            "the failure must carry the may-still-be-running warning: {msg:?}"
        );
    }

    // ── start_background_with — real PTY host ────────────────────────────────

    #[tokio::test]
    async fn bg_start_returns_before_the_command_finishes() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let (start, mut handle) = start_background_with(
            &reg,
            Owner::Chat("bg-returns".into()),
            "sleep 1; printf 'LATE\\n'",
            5,
            spawn_in_process_host,
        )
        .await
        .expect("starting a normal command succeeds");
        let pending = handle
            .outcome
            .try_recv()
            .expect_err("a still-running command must not have resolved yet");
        assert!(
            matches!(pending, tokio::sync::oneshot::error::TryRecvError::Empty),
            "the call must return while the command still runs: {pending:?}"
        );

        let outcome = handle
            .outcome
            .await
            .expect("the reader task stays alive to deliver")
            .expect("the command finishes inside the timeout");
        let text = String::from_utf8_lossy(&outcome.output);
        assert!(
            text.contains("LATE"),
            "the late bytes must still arrive after the start returned: {text:?}"
        );
        assert!(
            start.shell_id.as_str().starts_with('s'),
            "a real shell id was allocated: {:?}",
            start.shell_id
        );
    }

    /// `exit` in the command would close the shell before the end marker.
    #[tokio::test]
    async fn bg_reports_the_code_of_a_command_that_exits() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let (_start, handle) = start_background_with(
            &reg,
            Owner::Chat("bg-exits".into()),
            "echo LAST; exit 3",
            5,
            spawn_in_process_host,
        )
        .await
        .expect("starting the command succeeds");
        let outcome = handle
            .outcome
            .await
            .expect("the reader task stays alive to deliver")
            .expect("the command ends with its marker");
        assert_eq!(outcome.exit_code, 3);
        assert!(String::from_utf8_lossy(&outcome.output).contains("LAST"));
    }

    /// M37 live check: the status bar's ⏳ reads `dedicated && in_flight`
    /// over the registry, and a `wait: false` command never showed — the
    /// background start did not mark its shell. It does now, until the
    /// outcome lands.
    #[tokio::test]
    async fn bg_start_marks_the_dedicated_shell_in_flight_until_the_outcome_lands() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let session_id = "bg-in-flight".to_string();
        let sessions = store_with_entry(&session_id);
        let cmd = "sleep 1; printf 'FLIGHT\\n'";
        let (start, handle) = start_background_with(
            &reg,
            Owner::Chat(session_id.clone()),
            cmd,
            5,
            spawn_in_process_host,
        )
        .await
        .expect("the command starts");
        let shell_id = start.shell_id.clone();

        let marked = with_shells(&reg, |store| {
            let record = store
                .get(shell_id.as_str())
                .expect("the dedicated shell is registered");
            (
                record.dedicated,
                record.in_flight.as_ref().map(|f| f.cmd.clone()),
            )
        });
        assert_eq!(
            marked,
            (true, Some(cmd.to_string())),
            "a started background command is in flight on its dedicated shell"
        );
        let counters = crate::daemon::counters::counters_for_session(&reg, &session_id, 0);
        assert_eq!(counters.background, 1, "the session's ⏳ counts it");

        await_and_notify(
            notice_sinks::test_bus(sessions.clone(), Severity::Warning),
            sessions,
            session_id.clone(),
            cmd.to_string(),
            start,
            handle,
        )
        .await;

        let after = with_shells(&reg, |store| {
            store
                .get(shell_id.as_str())
                .and_then(|r| r.in_flight.clone())
        });
        assert!(
            after.is_none(),
            "the mark clears once the outcome lands: {after:?}"
        );
        let counters = crate::daemon::counters::counters_for_session(&reg, &session_id, 0);
        assert_eq!(counters.background, 0, "⏳ is back to nothing");
    }

    #[tokio::test]
    async fn bg_start_uses_a_dedicated_shell_not_the_owners_existing_one() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let owner = Owner::Chat("bg-dedicated".into());
        // Give the owner a live reusable shell first, exactly as the
        // foreground path would have. (This is *setup* — the whole point of
        // the test is that the engine does NOT reuse it.)
        let (foreground_id, _) = crate::shell::shell_for_owner(
            &reg,
            owner.clone(),
            crate::host::HostId::Local,
            5,
            shell_exec::SHELL_READY_TIMEOUT,
            spawn_in_process_host,
        )
        .await
        .expect("the owner's first shell comes up");

        let (start, _handle) = start_background_with(
            &reg,
            owner,
            "echo BACKGROUND_ONLY",
            5,
            spawn_in_process_host,
        )
        .await
        .expect("playing both roles is what a background command is");

        assert_ne!(
            foreground_id.as_str(),
            start.shell_id.as_str(),
            "the background command must get its own shell, not the owner's"
        );
        let guard = reg.try_lock().expect("registry test peek");
        let record = guard
            .get(start.shell_id.as_str())
            .expect("the background shell's record is registered");
        assert!(
            record.dedicated,
            "the fresh record must be marked dedicated"
        );
    }

    #[tokio::test]
    async fn bg_start_removes_the_dedicated_shell_when_the_command_cannot_be_sent() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let owner = Owner::Chat("bg-send-leak".into());

        // A host that becomes ready and then cannot take a command: the
        // spawn closure binds and serves exactly one `Status` round-trip,
        // then drops the listener and removes the socket file, so
        // `await_ready` succeeds and the `spawn_command` connect that
        // follows fails.
        let result = start_background_with(&reg, owner, "echo GONE", 5, |id| async move {
            let socket = socket_path(id.as_str());
            std::fs::create_dir_all(socket.parent().expect("the socket has a parent"))
                .expect("creating the socket dir");
            let listener = bind(&socket).await.expect("binding the one-shot host");
            let cast = crate::shell::cast_path(id.as_str(), 0);
            std::fs::create_dir_all(cast.parent().expect("the cast has a parent"))
                .expect("creating the logs dir");
            let backend = PtyBackend::spawn("bash", &[], ROWS, COLS, 100, &cast, 0)
                .expect("spawning the one-shot bash");
            let lock = crate::daemon::instance::InstanceLock::acquire(&lock_path(id.as_str()))
                .expect("holding the per-id instance lock");
            tokio::spawn(async move {
                let (stream, _) = listener.accept().await.expect("accepting one connection");
                let (reader, mut writer) = stream.into_split();
                let mut reader = tokio::io::BufReader::new(reader);
                let mut line = String::new();
                tokio::io::AsyncBufReadExt::read_line(&mut reader, &mut line)
                    .await
                    .expect("reading one request line");
                let reply = crate::shell::encode(crate::shell::ShellResponse::Status {
                    state: crate::shell::ShellState::Idle,
                    rows: ROWS,
                    cols: COLS,
                    pid: std::process::id(),
                    raw_mode: None,
                    alt_screen: None,
                    foreground: None,
                    programs: Vec::new(),
                })
                .expect("encoding one Status reply");
                tokio::io::AsyncWriteExt::write_all(&mut writer, reply.as_bytes())
                    .await
                    .expect("writing one Status reply");
                tokio::io::AsyncWriteExt::flush(&mut writer)
                    .await
                    .expect("flushing the reply");
                drop(lock);
            });
            std::mem::forget(backend);
            std::mem::forget(cast);
            Ok(())
        })
        .await;

        let err = result.expect_err("a command that cannot be sent must Err");
        let msg = format!("{err:#}");
        assert!(
            msg.contains("bg-send-leak") || msg.contains("shell s"),
            "the error must name the shell: {msg}"
        );
        let guard = reg.try_lock().expect("registry test peek");
        assert!(
            guard.is_empty(),
            "the dedicated shell's record must be removed when the command \
                 cannot be sent, not left as a live shell holding the cap and, \
                 on the sandboxed path, pinning the sandbox"
        );
    }

    #[tokio::test]
    async fn bg_start_refuses_an_interactive_command() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let result = start_background_with(
            &reg,
            Owner::Chat("bg-interactive".into()),
            "ssh nowhere.invalid",
            5,
            spawn_in_process_host,
        )
        .await;
        let err = result.expect_err("an interactive command must be refused, not started");
        let msg = format!("{err:#}");
        assert!(
            msg.contains("without `wait: false`"),
            "the refusal must name the wait-free alternative: {msg}"
        );
        let guard = reg.try_lock().expect("registry test peek");
        assert!(
            guard.is_empty(),
            "no shell is allocated for a refused command"
        );
    }

    // ── await_and_notify — real PTY host + a real SessionStore ───────────────

    #[tokio::test]
    async fn bg_notify_pushes_a_completion_message_carrying_the_real_exit_code() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let session_id = "bg-notify-session".to_string();
        let sessions = store_with_entry(&session_id);
        let (start, handle) = start_background_with(
            &reg,
            Owner::Chat(session_id.clone()),
            "printf 'DONE\\n'; sh -c 'exit 4'",
            5,
            spawn_in_process_host,
        )
        .await
        .expect("the command starts");

        await_and_notify(
            notice_sinks::test_bus(sessions.clone(), Severity::Warning),
            sessions.clone(),
            session_id.clone(),
            "printf 'DONE\\n'; sh -c 'exit 4'".to_string(),
            start,
            handle,
        )
        .await;

        let (role, content) = with_sessions(&sessions, |store| {
            let entry = store.get(&session_id).expect("the session entry is back");
            let last = entry
                .history
                .messages
                .last()
                .expect("a completion was pushed");
            (last.role.clone(), last.content.clone())
        });
        assert_eq!(role, "user", "the completion is injected as the user role");
        assert!(
            content.starts_with("[Background Task Completed]"),
            "the prefixed literal leads: {content:?}"
        );
        assert!(
            content.contains("exit code 4"),
            "the real exit code from the marker must reach the session: {content:?}"
        );
        assert!(
            content.contains("DONE"),
            "the command's own output must reach the session: {content:?}"
        );
    }

    /// bug-16-1: a background run that passed its timeout and answered the
    /// Ctrl-C by exiting has a real exit code, so its completion message
    /// names that code and `read_shell`, and never carries the "may still be
    /// running" caveat a run with no outcome gets.
    #[tokio::test]
    async fn bg_interrupted_completion_names_the_exit_not_still_running() {
        let (_home, _dir) = crate::test_home();
        let session_id = "bg-interrupted-session".to_string();
        let sessions = store_with_entry(&session_id);
        let shell_id = ShellId::from_index(7);
        let (tx, rx) = tokio::sync::oneshot::channel();
        tx.send(Err(crate::shell::CommandTimedOut {
            timeout: Duration::from_secs(1),
            cmd: "trap 'exit 130' INT; sleep 30".to_string(),
            interrupted: Some(CommandOutcome {
                output: b"TRAPPED".to_vec(),
                exit_code: 130,
                nonce: crate::shell::Nonce::new(),
            }),
        }
        .into()))
            .expect("the receiver is alive");
        let start = BackgroundStart {
            run_id: RunId::new(),
            shell_id: shell_id.clone(),
            reg: ShellRegistry::default(),
            before: None,
        };
        let handle = CommandHandle {
            outcome: rx,
            reader: None,
        };

        await_and_notify(
            notice_sinks::test_bus(sessions.clone(), Severity::Warning),
            sessions.clone(),
            session_id.clone(),
            "trap 'exit 130' INT; sleep 30".to_string(),
            start,
            handle,
        )
        .await;

        let content = with_sessions(&sessions, |store| {
            let entry = store.get(&session_id).expect("the session entry is back");
            entry
                .history
                .messages
                .last()
                .expect("a completion was pushed")
                .content
                .clone()
        });
        assert!(
            content.starts_with("[Background Task Completed]"),
            "the prefixed literal leads: {content:?}"
        );
        assert!(content.contains("130"), "the real exit code: {content:?}");
        assert!(content.contains("Ctrl-C"), "the interrupt: {content:?}");
        assert!(
            content.contains(&format!("read_shell(shell: \"{shell_id}\")")),
            "where the output is read: {content:?}"
        );
        assert!(
            !content.contains("may still be running"),
            "an exited command is not still running: {content:?}"
        );
        assert!(!content.contains(".."), "no doubled full stop: {content:?}");
    }

    #[tokio::test]
    async fn bg_completion_records_the_commands_exit_code() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let session_id = "bg-record-session".to_string();
        let sessions = store_with_entry(&session_id);
        let (start, handle) = start_background_with(
            &reg,
            Owner::Chat(session_id.clone()),
            "printf 'DONE\\n'; sh -c 'exit 4'",
            5,
            spawn_in_process_host,
        )
        .await
        .expect("the command starts");

        await_and_notify(
            notice_sinks::test_bus(sessions.clone(), Severity::Warning),
            sessions.clone(),
            session_id.clone(),
            "printf 'DONE\\n'; sh -c 'exit 4'".to_string(),
            start,
            handle,
        )
        .await;

        let record = last_written_event_record();
        assert_eq!(
            record["event"], "command",
            "the completion writes a command record"
        );
        assert_eq!(record["status"], "completed", "a finished run is completed");
        assert_eq!(record["wait"], false, "the run was wait: false");
        assert_eq!(record["shell"], "s0", "the record names the shell");
        assert_eq!(record["exit"], 4, "the command's real exit code");
    }

    /// Hang the run's shell up before its outcome is awaited: the reader task
    /// then ends without an end marker and the handle resolves to `Err`, the
    /// shape of a completion that failed.
    async fn close_shell_in_process(shell_id: ShellId) {
        let socket = crate::shell::socket_path(shell_id.as_str());
        let _ = crate::shell::close_or_term(&socket, std::time::Duration::from_secs(5)).await;
    }

    /// A finished background run is indexed on its dedicated shell: the
    /// `.meta.json` gains one record with the run's real exit code, and
    /// `read_shell` returns what the command printed. This is the finding
    /// B9 fix -- before it, a `wait: false` run saved no index and its
    /// dedicated shell reported a missing command index on `read_shell`.
    #[tokio::test]
    async fn background_outcome_is_indexed() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let session_id = "bg-indexed-session".to_string();
        let sessions = store_with_entry(&session_id);
        let (start, handle) = start_background_with(
            &reg,
            Owner::Chat(session_id.clone()),
            "echo hi",
            5,
            spawn_in_logs_dir,
        )
        .await
        .expect("the command starts");

        await_and_notify(
            notice_sinks::test_bus(sessions.clone(), Severity::Warning),
            sessions.clone(),
            session_id.clone(),
            "echo hi".to_string(),
            start.clone(),
            handle,
        )
        .await;

        let started = crate::shell::with_shells(&reg, |store| {
            store
                .get(start.shell_id.as_str())
                .map(|r| r.started_unix)
                .unwrap_or(0)
        });
        let cast = crate::shell::resolve_cast(start.shell_id.as_str(), started);
        let meta = crate::shell::MetaIndex::load(&crate::shell::meta_path_for(&cast))
            .expect("the background run was indexed");
        assert_eq!(
            meta.commands.len(),
            1,
            "one indexed record for the one background command: {:?}",
            meta.commands
        );
        assert_eq!(
            meta.commands[0].exit_code, 0,
            "the record carries the run's real exit code: {:?}",
            meta.commands[0]
        );
        let out = crate::daemon::executor::knowledge::read_shell(
            &reg,
            start.shell_id.as_str(),
            None,
            None,
            None,
        );
        assert!(
            out.contains("hi"),
            "read_shell returns the command's output: {out}"
        );
    }

    /// Hang the run's shell up before its outcome is awaited: the reader task
    /// then ends without an end marker and the handle resolves to `Err`, the
    /// shape of a completion that failed. The command sleeps first so it is
    /// still running when the hang-up lands — a bare `printf` finished
    /// before `close_shell_in_process` two runs in five, and the record then
    /// read `completed`.
    #[tokio::test]
    async fn bg_completion_on_a_failed_outcome_records_status_failed() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let session_id = "bg-record-failed-session".to_string();
        let sessions = store_with_entry(&session_id);
        let cmd = "sleep 30; printf 'ORPHAN\\n'";
        let (start, handle) = start_background_with(
            &reg,
            Owner::Chat(session_id.clone()),
            cmd,
            5,
            spawn_in_process_host,
        )
        .await
        .expect("the command starts");
        with_sessions(&sessions, |store| {
            store.remove(&session_id);
        });
        close_shell_in_process(start.shell_id.clone()).await;

        await_and_notify(
            notice_sinks::test_bus(sessions.clone(), Severity::Warning),
            sessions.clone(),
            session_id.clone(),
            cmd.to_string(),
            start,
            handle,
        )
        .await;

        let record = last_written_event_record();
        assert_eq!(
            record["event"], "command",
            "the completion writes a command record"
        );
        assert_eq!(
            record["status"], "failed",
            "an Err outcome is a failed record"
        );
        assert_eq!(
            record["exit"],
            serde_json::Value::Null,
            "no exit code is known"
        );
    }

    #[tokio::test]
    async fn bg_notify_on_a_vanished_session_is_a_silent_return() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let session_id = "bg-vanished-session".to_string();
        let sessions = store_with_entry(&session_id);
        let (start, handle) = start_background_with(
            &reg,
            Owner::Chat(session_id.clone()),
            "printf 'ORPHAN\\n'",
            5,
            spawn_in_process_host,
        )
        .await
        .expect("the command starts");
        with_sessions(&sessions, |store| {
            store.remove(&session_id);
        });

        await_and_notify(
            notice_sinks::test_bus(sessions.clone(), Severity::Warning),
            sessions.clone(),
            session_id.clone(),
            "printf 'ORPHAN\\n'".to_string(),
            start,
            handle,
        )
        .await;

        let count = with_sessions(&sessions, |store| store.len());
        assert_eq!(
            count, 0,
            "a vanished session must stay vanished — no entry resurrected"
        );
    }

    // ── the sandboxed background start — real PTY host ───────────────────────

    #[tokio::test]
    async fn bg_start_in_sandbox_places_a_dedicated_sandbox_shell() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let (start, handle) = start_background_in_sandbox_with(
            &reg,
            Owner::Chat("bg-sbx".into()),
            "echo IN_SANDBOX",
            5,
            "de-chat-bg-sbx",
            spawn_in_process_host,
        )
        .await
        .expect("the sandbox shell starts");

        let record = with_shells(&reg, |store| {
            store
                .get(start.shell_id.as_str())
                .map(|r| (r.sandbox.clone(), r.dedicated, r.owner.key()))
        })
        .expect("the shell's record is registered");
        assert_eq!(
            record.0,
            Some("de-chat-bg-sbx".to_string()),
            "the record must name the sandbox it runs in"
        );
        assert!(record.1, "a background shell must be dedicated");
        assert_eq!(record.2, "chat:bg-sbx", "the shell belongs to the session");

        let outcome = handle
            .outcome
            .await
            .expect("the reader task stays alive to deliver")
            .expect("the command finishes inside the timeout");
        let text = String::from_utf8_lossy(&outcome.output);
        assert!(
            text.contains("IN_SANDBOX"),
            "the command's bytes must arrive through the sandbox shell: {text:?}"
        );
    }

    #[tokio::test]
    async fn bg_start_in_sandbox_refuses_an_interactive_command() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let result = start_background_in_sandbox_with(
            &reg,
            Owner::Chat("bg-sbx-interactive".into()),
            "ssh example.com",
            5,
            "de-chat-bg-sbx-interactive",
            spawn_in_process_host,
        )
        .await;
        let err = result.expect_err("an interactive command must be refused, not started");
        let msg = format!("{err:#}");
        assert!(
            msg.contains("interactive"),
            "the refusal must name the interactive problem: {msg}"
        );
        let guard = reg.try_lock().expect("registry test peek");
        assert!(
            guard.is_empty(),
            "the refusal comes before any spawn: no shell, no record"
        );
    }

    // ── await_notify_and_close — real PTY host + a real SessionStore ─────────

    #[tokio::test]
    async fn bg_notify_and_close_closes_after_the_message_lands() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let session_id = "bg-close".to_string();
        let sessions = store_with_entry(&session_id);
        let (start, handle) = start_background_with(
            &reg,
            Owner::Chat(session_id.clone()),
            "echo DONE",
            5,
            spawn_in_process_host,
        )
        .await
        .expect("the command starts");

        let closed: Arc<Mutex<Vec<(String, bool)>>> = Arc::new(Mutex::new(Vec::new()));
        let close_log = Arc::clone(&closed);
        await_notify_and_close(
            notice_sinks::test_bus(sessions.clone(), Severity::Warning),
            sessions.clone(),
            session_id.clone(),
            "echo DONE".to_string(),
            start.clone(),
            handle,
            move |id: ShellId| {
                let close_log = Arc::clone(&close_log);
                async move {
                    let message_there =
                        with_sessions(&sessions, |store| {
                            store
                                .get(&session_id)
                                .map(|entry| {
                                    entry.history.messages.iter().any(|m| {
                                        m.content.starts_with("[Background Task Completed]")
                                    })
                                })
                                .unwrap_or(false)
                        });
                    close_log
                        .lock()
                        .expect("close log lock")
                        .push((id.as_str().to_string(), message_there));
                }
            },
        )
        .await;

        let log = closed.lock().expect("close log lock");
        assert_eq!(
            log.len(),
            1,
            "the close step runs exactly once, after the await: {log:?}"
        );
        assert_eq!(
            log[0].0,
            start.shell_id.as_str(),
            "the close step is handed the run's own shell id: {log:?}"
        );
        assert!(
            log[0].1,
            "the [Background Task Completed] message must already be in the \
             session when the close runs: {log:?}"
        );
    }

    #[tokio::test]
    async fn bg_host_run_closes_its_shell_after_the_message_lands() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let session_id = "bg-host-close".to_string();
        let sessions = store_with_entry(&session_id);
        let (start, handle) = start_background_with(
            &reg,
            Owner::Chat(session_id.clone()),
            "echo DONE",
            5,
            spawn_in_process_host,
        )
        .await
        .expect("the command starts");

        let closed: Arc<Mutex<Vec<(String, bool)>>> = Arc::new(Mutex::new(Vec::new()));
        let close_log = Arc::clone(&closed);
        await_notify_and_close_when_done(
            notice_sinks::test_bus(sessions.clone(), Severity::Warning),
            sessions.clone(),
            session_id.clone(),
            "echo DONE".to_string(),
            start.clone(),
            handle,
            move |id: ShellId| {
                let close_log = Arc::clone(&close_log);
                async move {
                    let message_there =
                        with_sessions(&sessions, |store| {
                            store
                                .get(&session_id)
                                .map(|entry| {
                                    entry.history.messages.iter().any(|m| {
                                        m.content.starts_with("[Background Task Completed]")
                                    })
                                })
                                .unwrap_or(false)
                        });
                    close_log
                        .lock()
                        .expect("close log lock")
                        .push((id.as_str().to_string(), message_there));
                }
            },
        )
        .await;

        let log = closed.lock().expect("close log lock");
        assert_eq!(
            log.len(),
            1,
            "a completed run's close step runs exactly once, after the await: {log:?}"
        );
        assert_eq!(
            log[0].0,
            start.shell_id.as_str(),
            "the close step is handed the run's own shell id: {log:?}"
        );
        assert!(
            log[0].1,
            "the [Background Task Completed] message must already be in the \
             session when the close runs: {log:?}"
        );
    }

    #[tokio::test]
    async fn bg_host_run_that_did_not_complete_keeps_its_shell() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let session_id = "bg-host-keep".to_string();
        let sessions = store_with_entry(&session_id);
        let (start, _) = start_background_with(
            &reg,
            Owner::Chat(session_id.clone()),
            "sleep 30",
            20,
            spawn_in_process_host,
        )
        .await
        .expect("the command starts");

        let (tx, rx) = tokio::sync::oneshot::channel::<Result<CommandOutcome, anyhow::Error>>();
        drop(tx);
        let handle = crate::shell::CommandHandle {
            outcome: rx,
            reader: None,
        };

        let closed: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let close_log = Arc::clone(&closed);
        await_notify_and_close_when_done(
            notice_sinks::test_bus(sessions.clone(), Severity::Warning),
            sessions.clone(),
            session_id.clone(),
            "sleep 30".to_string(),
            start.clone(),
            handle,
            move |id: ShellId| {
                let close_log = Arc::clone(&close_log);
                async move {
                    close_log
                        .lock()
                        .expect("close log lock")
                        .push(id.as_str().to_string());
                }
            },
        )
        .await;

        assert!(
            closed.lock().expect("close log lock").is_empty(),
            "the reader ended with no outcome, so the message says the command \
             may still be running — the shell must stay open"
        );
        let message_there = with_sessions(&sessions, |store| {
            store
                .get(&session_id)
                .map(|entry| {
                    entry.history.messages.iter().any(|m| {
                        m.content.starts_with("[Background Task Completed]")
                            && m.content.contains("may still be running in shell")
                    })
                })
                .unwrap_or(false)
        });
        assert!(
            message_there,
            "the session still gets its [Background Task Completed] notice, \
             saying the command may still be running"
        );

        close_shell_in_process(start.shell_id.clone()).await;
    }

    #[test]
    fn background_notice_targets_its_session() {
        let run_id = RunId::new();
        let shell_id = ShellId::from_index(3);
        let body =
            "Background command `sleep 2` (run r, shell s) finished with exit code 0.".to_string();
        let n = background_notice("bg-session", &run_id, &shell_id, body.clone(), Some(0));
        assert_eq!(
            n.session.as_deref(),
            Some("bg-session"),
            "the session field"
        );
        assert_eq!(n.source, crate::bus::Source::Background, "the source");
        assert_eq!(n.title, "[Background Task Completed]", "the title");
        assert_eq!(
            n.history_text(),
            format!("[Background Task Completed]\n{body}"),
            "history_text equals the content 2.9.0 delivered"
        );
        assert_eq!(n.name, run_id.as_str(), "the name is the run id");
        assert_eq!(n.source_id, run_id.as_str(), "the source_id is the run id");
        assert_eq!(
            n.labels.get("shell").map(String::as_str),
            Some(shell_id.as_str()),
            "the shell label"
        );
        assert_eq!(
            n.labels.get("exit_code").map(String::as_str),
            Some("0"),
            "the exit_code label when known"
        );
    }

    #[test]
    fn background_notice_severity_follows_the_outcome() {
        let run_id = RunId::new();
        let shell_id = ShellId::from_index(1);
        let ok = background_notice("s", &run_id, &shell_id, "done".to_string(), Some(0));
        assert_eq!(ok.severity, crate::bus::Severity::Info, "exit 0 is Info");
        assert_eq!(
            ok.labels.get("exit_code").map(String::as_str),
            Some("0"),
            "exit 0 keeps its label"
        );
        let failed = background_notice("s", &run_id, &shell_id, "boom".to_string(), Some(1));
        assert_eq!(
            failed.severity,
            crate::bus::Severity::Error,
            "exit 1 is Error"
        );
        assert_eq!(
            failed.labels.get("exit_code").map(String::as_str),
            Some("1"),
            "exit 1 keeps its label"
        );
        let unknown = background_notice("s", &run_id, &shell_id, "interrupted".to_string(), None);
        assert_eq!(
            unknown.severity,
            crate::bus::Severity::Error,
            "an interrupted run (no exit code) is Error"
        );
        assert!(
            !unknown.labels.contains_key("exit_code"),
            "no exit code label when the code is unknown"
        );
    }

    #[tokio::test]
    async fn background_completion_skips_other_sessions() {
        let (_home, _dir) = crate::test_home();
        let session_id = "bg-only-session".to_string();
        let other = "bg-other-session".to_string();
        let sessions = store_with_entry(&session_id);
        with_sessions(&sessions, |store| {
            store.insert(other.clone(), SessionEntry::new_interactive());
        });
        let reg = ShellRegistry::default();
        let (start, handle) = start_background_with(
            &reg,
            Owner::Chat(session_id.clone()),
            "echo DONE",
            5,
            spawn_in_process_host,
        )
        .await
        .expect("the command starts");

        await_and_notify(
            notice_sinks::test_bus(sessions.clone(), Severity::Warning),
            sessions.clone(),
            session_id.clone(),
            "echo DONE".to_string(),
            start,
            handle,
        )
        .await;

        let count = |id: &str| {
            with_sessions(&sessions, |store| {
                store.get(id).map(|e| e.history.messages.len()).unwrap_or(0)
            })
        };
        assert_eq!(
            count(&session_id),
            1,
            "the run's session gains the completion"
        );
        assert_eq!(count(&other), 0, "the other session does not");
    }
}
