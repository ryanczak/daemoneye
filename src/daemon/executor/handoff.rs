//! The foreground hand-off (M53 phase 01a). In an interactive chat with a
//! chat client attached, a foreground `run_terminal_command` that is still
//! running at the hand-off point is not interrupted: the call returns at
//! once with the shell id and its screen, the command keeps running in the
//! same shell, and `bg_shell::await_and_notify` (the `wait: false` watcher)
//! delivers its result later as a `[Background Task Completed]` notice. A
//! child module of `src/daemon/executor/mod.rs`.

use std::path::Path;

use crate::shell::{CommandOutcome, PromptReply, run_command_with_prompts};
use crate::util::UnpoisonExt;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use super::bg_shell::{self, BACKGROUND_CMD_TIMEOUT, BackgroundStart};
use super::shell_exec::{self, RUN_MAX_TIMEOUT_SECS, ShellRunResult, SudoPromptArgs, SudoShell};
use crate::daemon::run::{RunId, RunKind, TurnLogEvent, TurnLogRecord, append_turn_event};
use crate::daemon::session::{SessionStore, with_sessions};
use crate::shell::{CommandHandle, InFlightGuard, Owner, ShellId, ShellRegistry, spawn_command};
use std::sync::atomic::{AtomicBool, Ordering};

/// How many of the shell's screen rows a hand-off result carries.
pub(super) const SCREEN_TAIL_LINES: usize = 20;

/// What a foreground run needs to hand its command off: where the
/// completion notice goes, and when the hand-off happens.
#[derive(Clone)]
pub(crate) struct HandOff {
    pub bus: Arc<crate::bus::Bus>,
    pub sessions: SessionStore,
    pub session_id: String,
    /// How long the call waits before handing the command off.
    pub after: Duration,
    /// The reader's deadline for the whole run, from the start: past it the
    /// reader gives up with a Ctrl-C. `BACKGROUND_CMD_TIMEOUT`; tests shorten it.
    pub reader_deadline: Duration,
    /// The session's wake-up, so a `Request::HandOffNow` can resolve this
    /// race before the point.
    pub wake: SessionWake,
}

/// The hand-off for one foreground call, or `None` for today's
/// wait-then-Ctrl-C: a ghost, a call with no session, `[shells]
/// handoff_secs = 0`, or a session no chat client is attached to (a
/// `daemoneye ask` turn has nobody to wake). The point is the call's own
/// `timeout_secs` when given, else `handoff_secs`, capped like the run.
pub(super) fn handoff_for(
    config: &crate::config::Config,
    timeout_secs: Option<u64>,
    is_ghost: bool,
    ctx: &super::SessionCtx<'_>,
) -> Option<HandOff> {
    handoff_in(
        config.shells.handoff_secs,
        timeout_secs,
        is_ghost,
        ctx.session_id,
        ctx.sessions,
        ctx.bus,
    )
}

/// [`handoff_for`] over its parts: the seam the tests drive.
pub(super) fn handoff_in(
    handoff_secs: u32,
    timeout_secs: Option<u64>,
    is_ghost: bool,
    session_id: Option<&str>,
    sessions: &SessionStore,
    bus: &Arc<crate::bus::Bus>,
) -> Option<HandOff> {
    if is_ghost || handoff_secs == 0 {
        return None;
    }
    let session_id = session_id?;
    let attached = with_sessions(sessions, |store| {
        store
            .get(session_id)
            .and_then(|entry| entry.as_interactive())
            .is_some_and(|i| i.chat_attached)
    });
    if !attached {
        return None;
    }
    let secs = timeout_secs
        .filter(|s| *s > 0)
        .unwrap_or(u64::from(handoff_secs))
        .min(RUN_MAX_TIMEOUT_SECS);
    Some(HandOff {
        bus: bus.clone(),
        sessions: sessions.clone(),
        session_id: session_id.to_string(),
        after: Duration::from_secs(secs),
        reader_deadline: BACKGROUND_CMD_TIMEOUT,
        wake: wake_for(session_id),
    })
}

/// The result a handed-off call returns: `secs` is how long the command
/// has run, `output` its own output so far. Pure.
pub(super) fn handoff_text(shell: &str, secs: u64, run_id: &RunId, output: &str) -> String {
    let head = format!(
        "still running in {shell} after {secs}s; its result will arrive as a \
         [Background Task Completed] message — do not poll it. To stop it: \
         /stop {run_id}."
    );
    if output.trim().is_empty() {
        head
    } else {
        format!("{head} Its output so far:\n{output}")
    }
}

/// The rows of a running command's screen that are its own output: those
/// after the last begin-marker row (`DE_BEG <nonce>`, which only the
/// marker's `printf` draws — the echoed wrapper splits the word as
/// `DE_''BEG`). With no marker row on screen it has scrolled off, and
/// every row is the command's. Pure.
pub(super) fn output_since_begin(screen: &str) -> String {
    let rows: Vec<&str> = screen.lines().collect();
    match rows.iter().rposition(|row| is_begin_row(row)) {
        Some(at) => rows[at + 1..].join("\n"),
        None => screen.to_string(),
    }
}

/// A screen row the begin marker drew: `DE_BEG` and an alphanumeric nonce.
fn is_begin_row(row: &str) -> bool {
    row.trim()
        .trim_matches('\u{1f}')
        .strip_prefix("DE_BEG ")
        .is_some_and(|nonce| !nonce.is_empty() && nonce.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// When the command in `id`'s shell started, from its run mark.
fn in_flight_started(reg: &ShellRegistry, id: &ShellId) -> Option<u64> {
    crate::shell::with_shells(reg, |store| {
        store
            .get(id.as_str())
            .and_then(|record| record.in_flight.as_ref())
            .map(|f| f.started_unix)
    })
}

/// The result a full-screen hand-off returns. Pure.
pub(super) fn handoff_screen_text(shell: &str, run_id: &RunId, screen: &str) -> String {
    format!(
        "the command took the full screen in {shell}; its result will arrive as a \
         [Background Task Completed] message when it exits. Read it with \
         read_shell_screen(shell: \"{shell}\") and type into it with \
         send_input(shell: \"{shell}\"). To stop it: /stop {run_id}.\n{screen}"
    )
}

/// The last [`SCREEN_TAIL_LINES`] non-blank-trailing rows of `text`. Pure.
pub(super) fn tail_lines(text: &str) -> String {
    let rows: Vec<&str> = text.trim_end().lines().collect();
    let from = rows.len().saturating_sub(SCREEN_TAIL_LINES);
    rows[from..].join("\n")
}

/// Which session's `Request::HandOffNow` a hand-off race listens for.
/// Nothing is registered until a race is actually waiting: see [`Waiting`].
#[derive(Clone, Debug)]
pub(crate) struct SessionWake {
    session_id: String,
}

/// The wake-ups of the sessions with a hand-off race waiting right now, with
/// how many races wait on each. An entry exists only while a race waits, so
/// a request with nothing waiting finds none and reaches no later call.
static SESSION_WAKES: LazyLock<Mutex<HashMap<String, WakeEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// A session's wake-up and how many of its races wait on it.
type WakeEntry = (Arc<tokio::sync::Notify>, usize);

/// The session a call's hand-off race would listen for.
fn wake_for(session_id: &str) -> SessionWake {
    SessionWake {
        session_id: session_id.to_string(),
    }
}

/// One race waiting in `due()`: entered when the wait starts, and its drop
/// takes the session's entry away once no race waits on it.
struct Waiting {
    session_id: String,
    wake: Arc<tokio::sync::Notify>,
}

impl Waiting {
    fn enter(wake: &SessionWake) -> Self {
        let mut wakes = SESSION_WAKES.lock().unwrap_or_log();
        let entry = wakes
            .entry(wake.session_id.clone())
            .or_insert_with(|| (Arc::new(tokio::sync::Notify::new()), 0));
        entry.1 += 1;
        Self {
            session_id: wake.session_id.clone(),
            wake: Arc::clone(&entry.0),
        }
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let mut wakes = SESSION_WAKES.lock().unwrap_or_log();
        if let Some(entry) = wakes.get_mut(&self.session_id) {
            entry.1 = entry.1.saturating_sub(1);
            if entry.1 == 0 {
                wakes.remove(&self.session_id);
            }
        }
    }
}

/// Whether the session has an entry in the wake map (tests).
#[cfg(test)]
pub(super) fn session_is_waiting(session_id: &str) -> bool {
    SESSION_WAKES
        .lock()
        .unwrap_or_log()
        .contains_key(session_id)
}

/// `Request::HandOffNow` (M53 03a): wake every hand-off race the session is
/// waiting in now, without waiting for the hand-off point. `true` when a
/// race was waiting. `notify_waiters` only, never a stored permit, and the
/// session has no entry at all while nothing waits: a request with nothing
/// waiting does nothing and never reaches a later call.
pub(crate) fn hand_off_now(session_id: &str) -> bool {
    let wake = {
        let wakes = SESSION_WAKES.lock().unwrap_or_log();
        wakes
            .get(session_id)
            .filter(|(_, waiting)| *waiting > 0)
            .map(|(wake, _)| Arc::clone(wake))
    };
    let Some(wake) = wake else {
        log::info!("hand-off request for session {session_id}: nothing waiting");
        return false;
    };
    log::info!("hand-off request for session {session_id}: handing off");
    wake.notify_waiters();
    true
}

/// [`shell_exec::run_in_shell_with_prompts`] with a hand-off: a command
/// without sudo is handed off at `handoff.after` when it is still running.
/// `None` is exactly `run_in_shell_with_prompts`.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_in_shell_handing_off<'p, C, F, Fut>(
    reg: &ShellRegistry,
    owner: Owner,
    cmd: &str,
    max_per_owner: u32,
    shell: Option<&str>,
    timeout_secs: Option<u64>,
    prompt_id: &str,
    client: &'p mut C,
    host: crate::host::HostId,
    spawn: F,
    handoff: Option<HandOff>,
) -> anyhow::Result<(ShellId, ShellRunResult)>
where
    C: super::client::ToolClient + 'p,
    F: FnOnce(ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    let prompts = crate::daemon::utils::command_has_sudo(cmd).then(|| SudoPromptArgs {
        id: prompt_id.to_string(),
        client,
    });
    shell_exec::run_in_shell_core::<C, F, Fut>(
        reg,
        owner,
        cmd,
        max_per_owner,
        shell,
        timeout_secs,
        false,
        prompts,
        host,
        spawn,
        handoff,
    )
    .await
}

/// The shell a plain run types into and what it types.
pub(super) struct PlainRun<'a> {
    pub reg: &'a ShellRegistry,
    pub cmd: &'a str,
    pub typed: &'a str,
    pub id: &'a ShellId,
    pub socket: &'a Path,
    pub marker: &'a str,
    pub applied_timeout: Duration,
    pub before: Option<u64>,
}

/// The plain (no-sudo) foreground run, handed off at `handoff.after` when
/// there is a hand-off, else run to completion as it always was: index a run
/// the timeout's Ctrl-C drove to a real outcome, then map the error.
pub(super) async fn run_plain_or_hand_off(
    run: PlainRun<'_>,
    handoff: Option<HandOff>,
    in_flight: InFlightGuard<'_>,
) -> anyhow::Result<(ShellId, ShellRunResult)> {
    let PlainRun {
        reg,
        cmd,
        typed,
        id,
        socket,
        marker,
        applied_timeout,
        before,
    } = run;
    if let Some(handoff) = handoff {
        return run_or_hand_off(
            reg, cmd, typed, id, socket, marker, before, handoff, in_flight,
        )
        .await;
    }
    let never_answer = |_: &str| std::future::ready(PromptReply::Wait);
    let result =
        run_command_with_prompts(socket, typed, marker, applied_timeout, never_answer).await;
    settle_plain(reg, cmd, id, before, result, applied_timeout).await
}

/// A plain run's outcome as the model sees it, shared by the run to
/// completion and the hand-off's early finish.
async fn settle_plain(
    reg: &ShellRegistry,
    cmd: &str,
    id: &ShellId,
    before: Option<u64>,
    result: anyhow::Result<CommandOutcome>,
    applied_timeout: Duration,
) -> anyhow::Result<(ShellId, ShellRunResult)> {
    match result {
        Ok(outcome) => shell_exec::finish_run(reg, cmd, id, &outcome, before).await,
        Err(e) => {
            // A timeout that interrupted the command into a real outcome is
            // indexed like any other completed run — the cast carries both
            // markers and the real exit code. Nothing is invented for the
            // `None` case: without the end marker the indexer has no range
            // to point at.
            if let Some(timed_out) = e.downcast_ref::<crate::shell::CommandTimedOut>()
                && let Some(outcome) = &timed_out.interrupted
            {
                shell_exec::index_command_output(reg, cmd, id, outcome, before).await;
            }
            Err(shell_exec::map_run_command_error(
                e,
                applied_timeout,
                id.as_str(),
            ))
        }
    }
}

/// How often a hand-off that is due checks the shell's status for a
/// full-screen program.
const SCREEN_POLL: Duration = Duration::from_millis(300);

/// One status probe of `id`'s shell host, `true` when the screen model says
/// the foreground program owns the alternate screen. `None` (an old host) is
/// false. A probe that fails reads as false: the race keeps waiting.
async fn shell_is_alt_screen(sock: &Path, timeout: Duration) -> bool {
    match crate::shell::status(sock, timeout).await {
        Ok(crate::shell::ShellResponse::Status { alt_screen, .. }) => alt_screen == Some(true),
        _ => false,
    }
}

/// What the race in a run with a hand-off ended on.
enum Due {
    /// The hand-off point passed: hand the command off as it is.
    Timer,
    /// The command took the alternate screen: hand it off now, as a
    /// full-screen program.
    Screen,
}

/// The "due" future a hand-off race waits on: the hand-off timer, or the
/// first status poll that shows the command on the alternate screen. It
/// tells the race which.
async fn due(socket: &Path, after: Duration, wake: &SessionWake) -> Due {
    let sleep = tokio::time::sleep(after);
    tokio::pin!(sleep);
    let status_timeout = SCREEN_POLL.min(Duration::from_secs(1));
    let waiting = Waiting::enter(wake);
    let handed_off = waiting.wake.notified();
    tokio::pin!(handed_off);
    loop {
        tokio::select! {
            biased;
            _ = &mut sleep => return Due::Timer,
            _ = &mut handed_off => return Due::Timer,
            _ = tokio::time::sleep(SCREEN_POLL) => {
                if shell_is_alt_screen(socket, status_timeout).await {
                    return Due::Screen;
                }
            }
        }
    }
}

/// The plain run with a hand-off: start the command, then either its
/// outcome arrives first (settled as the plain path settles it) or the
/// hand-off point (or the alternate screen) does, and the command goes to
/// the `wait: false` watcher.
#[allow(clippy::too_many_arguments)]
async fn run_or_hand_off(
    reg: &ShellRegistry,
    cmd: &str,
    typed: &str,
    id: &ShellId,
    socket: &Path,
    marker: &str,
    before: Option<u64>,
    handoff: HandOff,
    in_flight: InFlightGuard<'_>,
) -> anyhow::Result<(ShellId, ShellRunResult)> {
    let deadline = handoff.reader_deadline;
    let handle = spawn_command(socket, typed, marker, deadline).await?;
    let reader = handle.reader;
    let mut outcome = handle.outcome;
    let wake = handoff.wake.clone();
    let ended = due(socket, handoff.after, &wake);
    tokio::pin!(ended);
    tokio::select! {
        biased;
        result = &mut outcome => {
            let result = result.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "the command's reader task ended without delivering an outcome"
                ))
            });
            return settle_plain(reg, cmd, id, before, result, deadline).await;
        }
        due = &mut ended => {
            if let Due::Screen = due {
                let handle = CommandHandle { outcome, reader };
                return hand_off(
                    reg,
                    cmd,
                    id,
                    before,
                    handoff,
                    handle,
                    in_flight,
                    ScreenHandOff::Full,
                )
                .await;
            }
        }
    }
    hand_off(
        reg,
        cmd,
        id,
        before,
        handoff,
        CommandHandle { outcome, reader },
        in_flight,
        ScreenHandOff::Timed,
    )
    .await
}

/// Whether the hand-off happened because the point passed or because the
/// command took the full screen. Only the result text differs.
enum ScreenHandOff {
    /// The hand-off point passed.
    Timed,
    /// The command took the alternate screen: the call returns its settled
    /// screen at once.
    Full,
}

/// Give a running command to the `wait: false` watcher and build the result:
/// shared by the plain and the sudo hand-off. `ScreenHandOff::Full` returns
/// the settled, masked screen and names `read_shell_screen` / `send_input`;
/// `Timed` keeps the still-running text of 01a.
#[allow(clippy::too_many_arguments)]
async fn hand_off(
    reg: &ShellRegistry,
    cmd: &str,
    id: &ShellId,
    before: Option<u64>,
    handoff: HandOff,
    handle: CommandHandle,
    in_flight: InFlightGuard<'_>,
    kind: ScreenHandOff,
) -> anyhow::Result<(ShellId, ShellRunResult)> {
    // The run belongs to the watcher now: the mark stays until it clears it,
    // marked as handed off so the session sees it as a background line. Its start
    // is the command's own, read before the guard clears the mark, so the
    // background line and the result count from when the command began.
    let started_unix = in_flight_started(reg, id).unwrap_or_else(crate::shell::now_unix);
    drop(in_flight);
    crate::shell::set_in_flight_handed_off(reg, id, cmd, started_unix, true);
    let ran_secs = crate::shell::now_unix().saturating_sub(started_unix);
    let run_id = RunId::new();
    append_turn_event(&TurnLogRecord {
        timestamp: chrono::Utc::now().to_rfc3339(),
        run_id: run_id.clone(),
        event: TurnLogEvent::RunStarted {
            kind: RunKind::Chat {
                session: handoff.session_id.clone(),
            },
        },
    });
    tokio::spawn(bg_shell::await_and_notify(
        handoff.bus,
        handoff.sessions,
        handoff.session_id,
        cmd.to_string(),
        BackgroundStart {
            run_id: run_id.clone(),
            shell_id: id.clone(),
            reg: reg.clone(),
            before,
        },
        handle,
    ));
    match kind {
        ScreenHandOff::Timed => {
            let screen =
                super::knowledge::screen_text(id.as_str(), super::knowledge::SCREEN_TIMEOUT)
                    .await
                    .map(|text| {
                        shell_exec::format_for_model(&tail_lines(&output_since_begin(&text)))
                    })
                    .unwrap_or_default();
            Ok((
                id.clone(),
                ShellRunResult {
                    text: handoff_text(id.as_str(), ran_secs, &run_id, &screen),
                    exit_code: 0,
                    subshell: false,
                    handed_off: true,
                },
            ))
        }
        ScreenHandOff::Full => {
            let screen = super::knowledge::read_shell_screen_in(
                reg,
                id.as_str(),
                None,
                None,
                None,
                false,
                None,
                Some(500),
                Some(5),
                super::knowledge::SCREEN_TIMEOUT,
            )
            .await;
            Ok((
                id.clone(),
                ShellRunResult {
                    text: handoff_screen_text(id.as_str(), &run_id, &screen),
                    exit_code: 0,
                    subshell: false,
                    handed_off: true,
                },
            ))
        }
    }
}

/// A sudo run: the plain run's shell and command, plus where it runs.
pub(super) struct SudoRun<'a> {
    pub plain: PlainRun<'a>,
    pub host: &'a str,
    pub shell: SudoShell,
}

/// The sudo foreground run (M53 01b3). With no hand-off, as it always was.
/// With one: the run asks for its password through the call's own client
/// while the call lasts, and is handed off at the first moment past
/// `handoff.after` with no credential prompt open. A prompt that comes after
/// the hand-off finds nobody to answer and is cancelled.
pub(super) async fn run_sudo_or_hand_off<'p, C>(
    run: SudoRun<'_>,
    prompts: SudoPromptArgs<'p, C>,
    handoff: Option<HandOff>,
    in_flight: InFlightGuard<'_>,
) -> anyhow::Result<(ShellId, ShellRunResult)>
where
    C: super::client::ToolClient + 'p,
{
    let SudoRun {
        plain:
            PlainRun {
                reg,
                cmd,
                typed,
                id,
                socket,
                marker,
                applied_timeout,
                before,
            },
        host,
        shell,
    } = run;
    let Some(handoff) = handoff else {
        let outcome = shell_exec::run_sudo_command(
            socket,
            typed,
            marker,
            applied_timeout,
            prompts,
            host,
            shell,
        )
        .await;
        return settle_sudo(reg, cmd, id, before, outcome, applied_timeout).await;
    };
    let open = Arc::new(AtomicBool::new(false));
    let (relay, server) = super::client::relay_client();
    let watched = PromptWatch {
        inner: relay,
        open: Arc::clone(&open),
    };
    let deadline = handoff.reader_deadline;
    let SudoPromptArgs {
        id: prompt_id,
        client,
    } = prompts;
    let handle = shell_exec::spawn_sudo_command_as(
        socket, typed, marker, deadline, prompt_id, watched, host, shell,
    );
    let reader = handle.reader.clone();
    let after = handoff.after;
    let wake = handoff.wake.clone();
    let raced = super::client::drive_run(client, server, async move {
        let mut outcome = handle.outcome;
        let ended = due(socket, after, &wake);
        tokio::pin!(ended);
        let mut past = false;
        let mut screen = false;
        loop {
            tokio::select! {
                biased;
                result = &mut outcome => return Raced::Done(result),
                due = &mut ended, if !past && !screen => match due {
                    Due::Timer => past = true,
                    Due::Screen => screen = true,
                },
                _ = tokio::time::sleep(PROMPT_POLL), if past || screen => {
                    if !open.load(Ordering::SeqCst) {
                        return Raced::HandOff(outcome, screen);
                    }
                }
            }
        }
    })
    .await;
    match raced {
        Ok(Raced::Done(result)) => {
            let outcome = result.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "the command's reader task ended without delivering an outcome"
                ))
            });
            settle_sudo(reg, cmd, id, before, outcome, deadline).await
        }
        Ok(Raced::HandOff(outcome, screen)) => {
            let handle = CommandHandle { outcome, reader };
            hand_off(
                reg,
                cmd,
                id,
                before,
                handoff,
                handle,
                in_flight,
                if screen {
                    ScreenHandOff::Full
                } else {
                    ScreenHandOff::Timed
                },
            )
            .await
        }
        Err(e) => {
            if let Some(reader) = &reader {
                reader.abort();
            }
            Err(e)
        }
    }
}

/// How often a hand-off that is due checks whether a prompt is still open.
const PROMPT_POLL: Duration = Duration::from_millis(100);

/// What the sudo race ended on.
enum Raced {
    Done(Result<anyhow::Result<CommandOutcome>, tokio::sync::oneshot::error::RecvError>),
    HandOff(
        tokio::sync::oneshot::Receiver<anyhow::Result<CommandOutcome>>,
        bool,
    ),
}

/// The run's side of the relay, noting whether a credential prompt is
/// waiting for its answer: set when the prompt is sent, cleared when the
/// reply read returns.
struct PromptWatch {
    inner: super::client::RelayClient,
    open: Arc<AtomicBool>,
}

impl super::client::ToolClient for PromptWatch {
    async fn send(&mut self, response: crate::ipc::Response) -> anyhow::Result<()> {
        if matches!(response, crate::ipc::Response::CredentialPrompt { .. }) {
            self.open.store(true, Ordering::SeqCst);
        }
        self.inner.send(response).await
    }

    async fn read_reply(&mut self, line: &mut Vec<u8>) -> std::io::Result<usize> {
        let read = self.inner.read_reply(line).await;
        self.open.store(false, Ordering::SeqCst);
        read
    }
}

/// A sudo run's outcome as the model sees it.
async fn settle_sudo(
    reg: &ShellRegistry,
    cmd: &str,
    id: &ShellId,
    before: Option<u64>,
    outcome: anyhow::Result<CommandOutcome>,
    applied_timeout: Duration,
) -> anyhow::Result<(ShellId, ShellRunResult)> {
    match outcome {
        Ok(outcome) => {
            let finished = shell_exec::finish_run(reg, cmd, id, &outcome, before).await;
            // After the indexing, which reads this command's bytes out of the
            // recording: the check adds its own. The routing here fails
            // closed, so a command that never names sudo can arrive too; it
            // authorized nothing.
            if cmd.contains("sudo") && !crate::config::current().shells.sudo_window.get().is_zero()
            {
                crate::shell::refresh_sudo_ok(reg, id).await;
            }
            finished
        }
        Err(e) => {
            // The give-up reason must reach the AI: surface it through the same
            // structured error the command's own timeout takes.
            let ctx = if e.chain().any(|c| c.is::<crate::shell::PromptGivenUp>()) {
                format!("the password prompt in shell {} was cancelled", id.as_str())
            } else if e.chain().any(|c| c.is::<crate::shell::ShellExited>()) {
                format!("shell {} exited before the command finished", id.as_str())
            } else {
                format!(
                    "sudo in shell {} did not complete within the {applied_timeout:#?} limit",
                    id.as_str()
                )
            };
            Err(e.context(ctx))
        }
    }
}

#[cfg(test)]
#[path = "handoff_tests.rs"]
mod tests;
