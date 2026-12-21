//! Running a chat turn's `run_terminal_command` on the PTY shell substrate,
//! and formatting what it produced for a model.
//!
//! Sequence for one command (F3): annotate ANSI first — it is the sanitiser as
//! well as the annotator, dropping control bytes a mid-token escape could use
//! to split a secret past its regex — then mask, then normalize.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::ai::mask_sensitive;
use crate::daemon::utils::{
    PromptKind, classify_prompt, classify_ssh_prompt, command_has_sudo, in_subshell,
    is_ssh_login_refused, normalize_output, strip_sudo_prompts, sudo_password_prompt, sudo_printed,
    sudo_sentinel, with_pty_prompt_sentinel,
};
use crate::host::connect_argv;
use crate::ipc::{Request, Response};
use crate::shell::PromptReply;
use crate::shell::{
    CommandOutcome, Foreground, MetaIndex, Owner, PROBE_TIMEOUT, ShellId, ShellRegistry,
    await_ready, host_entry_or_bare, marker_shell_name, master_running, meta_path_for, now_unix,
    probe_foreground, run_command, run_command_with_prompts_and_live, shell_for_owner, socket_path,
    spawn_for_on_host, which_ssh, with_shells,
};
use crate::shell::{CommandRecord, marked_inner_range};
use anyhow::Context as _;
use std::sync::atomic::AtomicUsize;

/// Per-invocation sudo sentinel source for the PTY path: a fresh index per
/// command is what makes the exact-match property meaningful.
static PTY_SENTINEL_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// How long a fresh host may take to come up and answer `Status`.
pub(super) const SHELL_READY_TIMEOUT: Duration = Duration::from_secs(15);

/// How long the producer waits for the command's bytes to land in the cast
/// file before giving up on indexing. The host broadcasts a chunk to
/// subscribers before writing it to the cast, so `run_command` may return
/// while the END marker is still only in flight.
const CAST_SETTLE_TIMEOUT: Duration = Duration::from_secs(2);
/// How often the settle loop re-reads the cast file length between polls.
const CAST_SETTLE_POLL: Duration = Duration::from_millis(10);

/// How long `launch_interactive` waits after writing the command before it
/// reads the pre-draw baseline. The echo of the command must be on the screen
/// by then, or the baseline would miss the very bytes the change wait is
/// meant to get past.
const BASELINE_GAP: Duration = Duration::from_millis(100);
/// How long the launch's change wait will wait for the program to draw
/// something before giving up (F1): the launch still returns the settled
/// screen, but the result says the program has drawn nothing yet.
const CHANGE_WAIT_TIMEOUT: Duration = Duration::from_secs(3);
/// The poll interval between two screen reads inside the launch's change
/// wait.
const CHANGE_WAIT_POLL: Duration = Duration::from_millis(100);

/// Default wall-clock cap on one command run in a PTY shell, when the caller
/// gives no `timeout_secs`.
pub(super) const LOCAL_CMD_TIMEOUT: Duration = Duration::from_secs(45);

/// Build the trailing annotation appended to a local command's captured output so
/// the model can see a failure. Returns `None` for unknown (`None`, hook absent)
/// and clean (`Some(0)`) — neither is annotated, so a clean or
/// exit-code-unknown command reads exactly as its output. A non-zero code yields
/// a one-line note.
pub(super) fn exit_status_annotation(exit_status: Option<i32>) -> Option<String> {
    match exit_status {
        Some(code) if code != 0 => Some(format!("\n[command exited with status {code}]")),
        _ => None,
    }
}

/// Annotate, mask, then normalize. The order matters (F3): the annotation step
/// must strip control bytes before masking, or an escape embedded mid-token
/// could split a secret past its regex.
pub(super) fn format_for_model(raw: &str) -> String {
    mask_sensitive(&normalize_output(&crate::process::annotate_output(raw)))
}

/// The plain (no-sudo) foreground run: run to completion, index a run the
/// Ctrl-C interrupt drove to a real outcome, then map the error. Split out of
/// `run_in_shell_core` whole.
#[allow(clippy::too_many_arguments)]
async fn run_plain(
    reg: &ShellRegistry,
    cmd: &str,
    typed: &str,
    id: &ShellId,
    socket: &std::path::Path,
    marker: &str,
    applied_timeout: Duration,
    before: Option<u64>,
    live: Option<&tokio::sync::watch::Sender<Vec<u8>>>,
) -> anyhow::Result<(ShellId, ShellRunResult)> {
    let result = match live {
        Some(live) => {
            crate::shell::run_command_with_prompts_and_live(
                socket,
                typed,
                marker,
                applied_timeout,
                |_: &str| std::future::ready(crate::shell::PromptReply::Wait),
                Some(live),
            )
            .await
        }
        None => run_command(socket, typed, marker, applied_timeout).await,
    };
    match result {
        Ok(outcome) => return finish_run(reg, cmd, id, &outcome, before).await,
        Err(e) => {
            // A timeout that interrupted the command into a real outcome is
            // indexed like any other completed run — the cast carries both
            // markers and the real exit code. Nothing is invented for the
            // `None` case: without the end marker the indexer has no range
            // to point at.
            if let Some(timed_out) = e.downcast_ref::<crate::shell::CommandTimedOut>()
                && let Some(outcome) = &timed_out.interrupted
            {
                index_command_output(reg, cmd, id, outcome, before).await;
            }
            Err(map_run_command_error(e, applied_timeout, id.as_str()))
        }
    }
}

/// The context a command's failure carries when it reaches `map_err`: a
/// `ShellExited` in the chain says the shell died, everything else reads as
/// the command overrunning `applied_timeout`. Named so the mapping is
/// testable without a socket.
pub(super) fn map_run_command_error(
    e: anyhow::Error,
    applied_timeout: Duration,
    shell: &str,
) -> anyhow::Error {
    if e.chain().any(|c| c.is::<crate::shell::ShellExited>()) {
        e.context(format!("shell {shell} exited before the command finished"))
    } else if let Some(timed_out) = e.downcast_ref::<crate::shell::CommandTimedOut>() {
        match &timed_out.interrupted {
            Some(outcome) => {
                let code = outcome.exit_code;
                e.context(format!(
                    "the command in shell {shell} passed its {applied_timeout:#?} limit, \
                     was interrupted with Ctrl-C, and exited with code {code}"
                ))
            }
            None => e.context(format!(
                "the command in shell {shell} passed its {applied_timeout:#?} limit; \
                 Ctrl-C was typed into the shell"
            )),
        }
    } else {
        e.context(format!(
            "command exceeded the {applied_timeout:#?} limit in shell {shell}"
        ))
    }
}

/// What one command produced, already fit for a model.
#[derive(Debug)]
pub(crate) struct ShellRunResult {
    /// Annotated, masked, normalized. Ready to send as the tool result.
    pub text: String,
    pub exit_code: i32,
    /// The command ran in a subshell, so its directory and variables are gone.
    pub subshell: bool,
}

/// The hard ceiling on `run_terminal_command`'s `timeout_secs`, the same cap
/// `watch_shell` applies. 45 s is the default; the cap exists so a stuck
/// command cannot pin a chat turn for an unbounded time.
pub(super) const RUN_MAX_TIMEOUT_SECS: u64 = 3600;

/// The wait one command is given: the caller's `timeout_secs` when given and
/// non-zero, else `LOCAL_CMD_TIMEOUT`, always clamped to `RUN_MAX_TIMEOUT_SECS`.
fn applied_timeout_secs(timeout_secs: Option<u64>) -> Duration {
    let secs = timeout_secs
        .filter(|s| *s > 0)
        .unwrap_or(LOCAL_CMD_TIMEOUT.as_secs())
        .min(RUN_MAX_TIMEOUT_SECS);
    Duration::from_secs(secs)
}

/// The entry point `executor/mod.rs` calls with a pub/sub transport. `cmd` is
/// the plain command: whether it needs a sudo prompt and which sentinel it
/// gets is decided here, and the non-sudo result is byte-identical to the
/// historical no-transport run (`prompts: None`).
///
/// The prompt round-trips `Response::CredentialPrompt` →
/// `Request::CredentialResponse` over the caller's transport, exactly as the
/// tmux path does.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_in_shell_with_prompts<'p, C, F, Fut>(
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
) -> anyhow::Result<(ShellId, ShellRunResult)>
where
    C: super::client::ToolClient + 'p,
    F: FnOnce(ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    run_in_shell_with_prompts_and_live(
        reg,
        owner,
        cmd,
        max_per_owner,
        shell,
        timeout_secs,
        prompt_id,
        client,
        host,
        None,
        spawn,
    )
    .await
}

/// [`run_in_shell_with_prompts`], with the run's output tail published to
/// `live` as it arrives (M52 03a). `None` is `run_in_shell_with_prompts`
/// exactly.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_in_shell_with_prompts_and_live<'p, C, F, Fut>(
    reg: &ShellRegistry,
    owner: Owner,
    cmd: &str,
    max_per_owner: u32,
    shell: Option<&str>,
    timeout_secs: Option<u64>,
    prompt_id: &str,
    client: &'p mut C,
    host: crate::host::HostId,
    live: Option<&tokio::sync::watch::Sender<Vec<u8>>>,
    spawn: F,
) -> anyhow::Result<(ShellId, ShellRunResult)>
where
    C: super::client::ToolClient + 'p,
    F: FnOnce(ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    let has_sudo = command_has_sudo(cmd);
    let prompts = if has_sudo {
        Some(SudoPromptArgs {
            id: prompt_id.to_string(),
            client,
        })
    } else {
        None
    };
    run_in_shell_core::<C, F, Fut>(
        reg,
        owner,
        cmd,
        max_per_owner,
        shell,
        timeout_secs,
        false,
        prompts,
        host,
        live,
        spawn,
    )
    .await
}

/// The launch path (03e) `run_terminal_command(interactive: true)` takes:
/// no prompts and no timeout — the bare command is typed into the shell, the
/// call waits only for the screen to settle (D6), and `run_in_shell_core`
/// marks the run interactive so a non-launching command also takes this door.
pub(crate) async fn run_interactive_in_shell<S, Fut>(
    reg: &ShellRegistry,
    owner: Owner,
    cmd: &str,
    max_per_owner: u32,
    shell: Option<&str>,
    host: crate::host::HostId,
    spawn: S,
) -> anyhow::Result<(ShellId, ShellRunResult)>
where
    S: FnOnce(ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    run_in_shell_core(
        reg,
        owner,
        cmd,
        max_per_owner,
        shell,
        None,
        true,
        None::<SudoPromptArgs<'_, super::client::NoClient>>,
        host,
        None,
        spawn,
    )
    .await
}

/// A sudo command's prompt plumbing. The sentinel is derived and inserted
/// once, inside `run_sudo_command`, so the typed line carries exactly one
/// `SUDO_PROMPT` assignment.
pub(super) struct SudoPromptArgs<'p, C>
where
    C: super::client::ToolClient + 'p,
{
    pub(super) id: String,
    pub(super) client: &'p mut C,
}

/// What `shell?` on `run_terminal_command` resolves to, before the registry
/// is touched. Pure — no await, no lock, no filesystem — so a bad value is
/// rejected before anything runs.
#[derive(Debug)]
pub(super) enum ShellTarget {
    Reuse,
    New,
    Existing(ShellId),
}

pub(super) fn resolve_shell_target(arg: Option<&str>) -> Result<ShellTarget, String> {
    match arg {
        None => Ok(ShellTarget::Reuse),
        Some("new") => Ok(ShellTarget::New),
        Some(value) => match ShellId::parse(value) {
            Ok(id) => Ok(ShellTarget::Existing(id)),
            Err(_) => Err(format!(
                "Error: unknown shell target {value:?}. Accepted forms: \
                 omit `shell` to reuse this session's lowest-numbered open \
                 shell (the default), \"new\" to open a fresh shell for this \
                 command, or a shell id from list_shells such as \"s3\"."
            )),
        },
    }
}

/// The ids the unknown-shell sentences name, kept here so the refusal wording
/// cannot drift between the read tools and this module's target refusals.
fn live_shell_ids(reg: &ShellRegistry) -> Vec<String> {
    with_shells(reg, |store| {
        let mut ids: Vec<String> = store.values().map(|r| r.id.as_str().to_string()).collect();
        ids.sort_by_key(|i| ShellId::parse(i).map(|s| s.index()).unwrap_or(u32::MAX));
        ids
    })
}

/// Wrap a shell-resolution failure in `RefusedBeforeWrite`: the per-owner
/// cap refusal (F7) is raised by `registry.rs` before anything is written,
/// exactly as the busy refusal is, so it must not reach the model wrapped in
/// the generic "may still be running / double-apply" run-error caveat.
fn pre_write(e: anyhow::Error) -> anyhow::Error {
    let cause = if e.chain().any(|c| c.is::<crate::shell::OwnerCapExceeded>()) {
        RefusedBeforeWrite::Cap
    } else {
        RefusedBeforeWrite::SpawnFailure
    };
    anyhow::Error::new(cause).context(e)
}

/// Resolve the shell `(ShellId, socket_path)` from the requested `target`
/// before anything is written to a PTY. `ready_timeout` is how long a freshly
/// spawned host may take to come up — the production caller passes
/// `SHELL_READY_TIMEOUT`; a test passes a short one.
async fn resolve_target_shell<F, Fut>(
    reg: &ShellRegistry,
    owner: Owner,
    max_per_owner: u32,
    target: &ShellTarget,
    host: crate::host::HostId,
    ready_timeout: Duration,
    spawn: F,
) -> anyhow::Result<(ShellId, std::path::PathBuf)>
where
    F: FnOnce(ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    match target {
        ShellTarget::Reuse => {
            shell_for_owner(reg, owner, host, max_per_owner, ready_timeout, spawn)
                .await
                .map_err(pre_write)
        }
        ShellTarget::New => {
            let id = spawn_for_on_host(reg, owner, max_per_owner, host, false, spawn)
                .await
                .map_err(pre_write)?;
            let socket = socket_path(id.as_str());
            if let Err(e) = await_ready(&socket, Instant::now() + ready_timeout).await {
                // A record for a host that never came up would be listed and
                // counted against `[shells] max_per_owner` as a live shell —
                // the same leak `shell_for_owner` and `spawn_dedicated_for`
                // roll back. Remove the record before the error is returned.
                with_shells(reg, |store| {
                    store.remove(id.as_str());
                });
                return Err(pre_write(e)).with_context(|| {
                    format!(
                        "shell {} never became ready at {} within {ready_timeout:?}",
                        id.as_str(),
                        socket.display()
                    )
                });
            }
            Ok((id, socket))
        }
        ShellTarget::Existing(id) => {
            // Compared on `Owner::key()`, never the inner string: a chat
            // session and a ghost job can share an id string, and the kinds
            // are what the cap groups, so they are what this check must use.
            let record_owner = with_shells(reg, |store| {
                store.get(id.as_str()).map(|record| record.owner.key())
            });
            let Some(record_owner) = record_owner else {
                let live = live_shell_ids(reg);
                anyhow::bail!(
                    "Error: shell {} is not in the registry — it has exited or was \
                     closed. Live shell ids: {}. Call list_shells to refresh.",
                    id.as_str(),
                    live.join(", ")
                );
            };
            if !owner.may_drive(&record_owner) {
                anyhow::bail!(
                    "Error: shell {} is not yours (it belongs to {record_owner}), so \
                     this session cannot run a command in it. Run the command in one \
                     of your own shells — omit `shell`, or pass \"new\" — and leave \
                     {} to the session that owns it.",
                    id.as_str(),
                    id.as_str()
                );
            }
            // A dedicated shell (a background run's own PTY) is deliberately
            // unreachable: it exists for exactly one command, and reaching it
            // from the foreground would interleave in its output and break
            // `watch_shell`'s contract.
            let dedicated = with_shells(reg, |store| {
                store.get(id.as_str()).map(|record| record.dedicated)
            });
            if dedicated == Some(true) {
                anyhow::bail!(
                    "Error: shell {} is a dedicated background shell — it exists for \
                     exactly one background command and is not a target for \
                     run_terminal_command. Watch it with watch_shell, read it with \
                     read_shell, or target a shell of your own.",
                    id.as_str()
                );
            }
            if with_shells(reg, |store| {
                store
                    .get(id.as_str())
                    .and_then(|record| record.exited_unix)
                    .is_some()
            }) {
                let live = live_shell_ids(reg);
                anyhow::bail!(
                    "Error: shell {} has exited. Live shell ids: {}. Call list_shells \
                     to refresh.",
                    id.as_str(),
                    live.join(", ")
                );
            }
            // The caller named a host and the shell runs on another one: the
            // command would run somewhere the model did not ask for, the same
            // failure the ownership check above exists to prevent. The record's
            // host is in hand; refuse here, naming both, rather than relocate.
            // With no `host` named the comparison is skipped — `shell: "s3"`
            // alone still runs wherever s3 is, including a remote shell.
            if let crate::host::HostId::Named(requested) = &host {
                let record_host = with_shells(reg, |store| {
                    store.get(id.as_str()).map(|record| record.host.clone())
                });
                if record_host.as_ref() != Some(&host) {
                    let actual = record_host
                        .as_ref()
                        .map(|h| h.as_str().to_string())
                        .unwrap_or_else(|| "local".to_string());
                    anyhow::bail!(
                        "Error: shell {} runs on host {actual}, not {requested}. A \
                         command is never relocated to a different shell's host — \
                         pass host: \"{actual}\" to run it there, omit `shell` to \
                         reuse this session's lowest-numbered open shell on \
                         {requested}, or pass shell: \"new\" for a fresh shell on \
                         {requested}.",
                        id.as_str(),
                    );
                }
            }
            Ok((id.clone(), socket_path(id.as_str())))
        }
    }
}

/// Probe a caller-named existing shell before anything is written to it (D5):
/// a command written into a busy shell would be typed into whatever program
/// holds it.
async fn ensure_existing_shell_at_prompt(
    reg: &ShellRegistry,
    target: &ShellTarget,
) -> anyhow::Result<()> {
    let ShellTarget::Existing(ref id) = *target else {
        return Ok(());
    };
    const RECHECKS: usize = 2;
    const RECHECK_GAP: Duration = Duration::from_millis(150);
    let mut fg = probe_foreground(reg, id, PROBE_TIMEOUT).await;
    for _ in 0..RECHECKS {
        if matches!(fg, Foreground::Prompt) {
            break;
        }
        tokio::time::sleep(RECHECK_GAP).await;
        fg = probe_foreground(reg, id, PROBE_TIMEOUT).await;
    }
    if !matches!(fg, Foreground::Prompt) {
        // D5's wording. For `Unknown` the middle clause names the
        // unreadable state instead of a program, because nothing asserts
        // what holds the terminal.
        let reason = match fg {
            Foreground::Unknown => "the shell's state could not be read".to_string(),
            _ => "a command written there would be typed into it".to_string(),
        };
        // The refusal happened before anything was written, so it must
        // not arrive wrapped in the generic run-error text's "may still
        // be running / double-apply" caveat — that contradicts the
        // refusal. `RefusedBeforeWrite` in the chain is what
        // `shell_run_error_text` keys on (F3).
        let msg = format!(
            "Error: shell {} is {fg}; {reason}. Use send_input to type into \
             that program, read_shell_screen to see it, or shell: \"new\" for \
             a fresh shell.",
            id.as_str()
        );
        return Err(anyhow::Error::new(RefusedBeforeWrite::Busy).context(msg));
    }
    Ok(())
}

/// The single body of the run path. `prompts: None` is the historical
/// behaviour; a transport turns the sudo branch on.
#[allow(clippy::too_many_arguments)]
async fn run_in_shell_core<'p, C, F, Fut>(
    reg: &ShellRegistry,
    owner: Owner,
    cmd: &str,
    max_per_owner: u32,
    shell: Option<&str>,
    timeout_secs: Option<u64>,
    interactive: bool,
    prompts: Option<SudoPromptArgs<'p, C>>,
    host: crate::host::HostId,
    live: Option<&tokio::sync::watch::Sender<Vec<u8>>>,
    spawn: F,
) -> anyhow::Result<(ShellId, ShellRunResult)>
where
    C: super::client::ToolClient + 'p,
    F: FnOnce(ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    // A named host is resolved against `[hosts]` **before any spawn**, with
    // the permissive lookup (`host_entry_or_bare`): an unconfigured host is
    // allowed as its own ssh destination, behind the approval the user has
    // already given. `HostId::parse`'s malformed-name branch is checked by the
    // caller (`mod.rs`), so only the configuration question is answered here.
    if let crate::host::HostId::Named(name) = &host {
        crate::shell::host_entry_or_bare(name)?;
    }
    let target = resolve_shell_target(shell).map_err(anyhow::Error::msg)?;
    let applied_timeout = applied_timeout_secs(timeout_secs);
    let (id, socket) = resolve_target_shell(
        reg,
        owner,
        max_per_owner,
        &target,
        host,
        SHELL_READY_TIMEOUT,
        spawn,
    )
    .await?;
    ensure_existing_shell_at_prompt(reg, &target).await?;
    if interactive || crate::daemon::utils::is_interactive_command(cmd) {
        // The command is launched, not run to completion: the bare command
        // plus `\r` starts the session and the settled screen is what comes
        // back (D6). No markers, no exit wait, no signal to the foreground
        // group — the shell stays busy holding the session, so the reuse
        // rule hands later commands to another shell.
        let result = launch_interactive(reg, &id, &socket, cmd).await?;
        return Ok((id, result));
    }
    let (started_unix, record_host, local_shell, marker) = with_shells(reg, |store| {
        store
            .get(id.as_str())
            .map(|record| {
                (
                    record.started_unix,
                    record.host.clone(),
                    record.host == crate::host::HostId::Local && record.sandbox.is_none(),
                    crate::shell::shell_marker_name(record),
                )
            })
            .unwrap_or_else(|| {
                (
                    0,
                    crate::host::HostId::Local,
                    true,
                    marker_shell_name(&crate::host::HostId::Local),
                )
            })
    });
    // The cast length BEFORE the command runs — the producer window's left
    // edge. Read here, not inside the indexing step: by the time a completed
    // command is in hand the pump thread has usually flushed the whole
    // command into the cast, so a length read any later is past the command
    // and the window is empty.
    let before = std::fs::metadata(crate::shell::resolve_cast(id.as_str(), started_unix))
        .map(|m| m.len())
        .ok();

    // `in_flight` spans the whole run — set now, cleared by the guard's Drop
    // on every way the run ends (outcome, timeout, prompt given up, shell
    // exited, error), so an early `?` cannot leave the mark behind.
    let _in_flight = crate::shell::InFlightGuard::new(reg, id.clone(), cmd, now_unix());

    // What is typed. The index, the logs and `in_flight` keep `cmd` as given.
    let subshell = in_subshell(cmd, &marker);
    let typed = subshell.as_deref().unwrap_or(cmd);
    let marked = |(id, result): (ShellId, ShellRunResult)| {
        let subshell = subshell.is_some();
        (id, ShellRunResult { subshell, ..result })
    };

    // A command without sudo takes the plain path.
    let Some(prompts) = prompts else {
        return run_plain(
            reg,
            cmd,
            typed,
            &id,
            &socket,
            &marker,
            applied_timeout,
            before,
            live,
        )
        .await
        .map(marked);
    };

    let outcome = run_sudo_command(
        &socket,
        typed,
        &marker,
        applied_timeout,
        prompts,
        record_host.as_str(),
        SudoShell::of(local_shell),
        live,
    )
    .await;
    match outcome {
        Ok(outcome) => {
            let finished = finish_run(reg, cmd, &id, &outcome, before).await;
            // After the indexing, which reads this command's bytes out of the
            // recording: the check adds its own. The routing here fails
            // closed, so a command that never names sudo can arrive too; it
            // authorized nothing.
            if cmd.contains("sudo") && !crate::config::current().shells.sudo_window.get().is_zero()
            {
                crate::shell::refresh_sudo_ok(reg, &id).await;
            }
            finished.map(marked)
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

/// Start an interactive command in `id`'s shell and return the settled screen
/// without waiting for the session to end (D6, and F1 from rehearsal 1): the
/// bare command plus `\r`, no marker wrapping, then a change wait — the
/// launch must not call a screen settled while it still shows only what was
/// there before the program started — followed by
/// `read_shell_screen_in`'s settle-and-read, which records the shell's
/// `last_foreground`. The shell stays busy while the session runs — the
/// reuse rule and the named-shell probe see it through `last_foreground`, so
/// later commands land elsewhere.
async fn launch_interactive(
    reg: &ShellRegistry,
    id: &ShellId,
    sock: &Path,
    cmd: &str,
) -> anyhow::Result<ShellRunResult> {
    let bytes: &[u8] = &[cmd.as_bytes(), b"\r"].concat();
    crate::shell::send_input(sock, bytes, Duration::from_secs(5)).await?;
    // The echo of the command is on the screen within ~100 ms, so a read now
    // is the pre-draw baseline: anything the program draws later differs from
    // it. If the read fails (a host that went away) skip the change wait and
    // let the settled read surface the failure.
    tokio::time::sleep(BASELINE_GAP).await;
    let baseline = super::knowledge::screen_text(id.as_str(), super::knowledge::SCREEN_TIMEOUT)
        .await
        .ok();
    let drew = match baseline.as_deref() {
        Some(baseline) => {
            let shell = id.as_str().to_string();
            let read = || {
                let shell = shell.clone();
                async move {
                    super::knowledge::screen_text(&shell, super::knowledge::SCREEN_TIMEOUT).await
                }
            };
            super::knowledge::wait_screen_change(
                read,
                baseline,
                CHANGE_WAIT_TIMEOUT,
                CHANGE_WAIT_POLL,
            )
            .await
        }
        None => false,
    };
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
    // One line, after the header, when three seconds passed and the program
    // has drawn nothing: the settled screen would otherwise read as if the
    // launch had seen the program's own display.
    let screen = if drew {
        screen
    } else {
        format!(
            "{screen}\n[the program has not drawn anything yet; read it again with \
             read_shell_screen]"
        )
    };
    Ok(ShellRunResult {
        text: format!(
            "[Interactive session started] `{cmd}` holds shell {}; nothing waits \
             for it. Type into it with send_input(shell: \"{}\") and read it \
             with read_shell_screen(shell: \"{}\"). Later commands run in \
             another shell while it is busy.\n{screen}",
            id.as_str(),
            id.as_str(),
            id.as_str(),
        ),
        exit_code: 0,
        subshell: false,
    })
}

/// The non-sudo epilogue: index, format, annotate. Shared by the plain and the
/// sudo-aware path so the two can never diverge on what the model sees.
///
/// Reached only with a marker-terminated `CommandOutcome` — the plain path
/// and the sudo path both end here — so the shell is back at its prompt, and
/// the record says so: `last_foreground` is stamped `Prompt` exactly as
/// `probe_foreground` would have. Nothing is stored when the id is not in
/// the registry (it exited under the command and was swept).
async fn finish_run(
    reg: &ShellRegistry,
    cmd: &str,
    id: &ShellId,
    outcome: &CommandOutcome,
    before: Option<u64>,
) -> anyhow::Result<(ShellId, ShellRunResult)> {
    with_shells(reg, |store| {
        if let Some(record) = store.get_mut(id.as_str()) {
            record.last_foreground = Some((Foreground::Prompt, now_unix()));
        }
    });
    index_command_output(reg, cmd, id, outcome, before).await;
    let raw = String::from_utf8_lossy(&outcome.output);
    let mut text = format_for_model(&raw);
    if let Some(note) = exit_status_annotation(Some(outcome.exit_code)) {
        text.push_str(&note);
    }
    Ok((
        id.clone(),
        ShellRunResult {
            text,
            exit_code: outcome.exit_code,
            subshell: false,
        },
    ))
}

/// This command was refused **before anything was written** to the shell.
/// Distinct from a timeout on purpose — the command did not fail, it never
/// started, and the shell is exactly as it was — so
/// `shell_run_error_text` must not wrap it in the "may still be running /
/// double-apply" caveat that contradicts the refusal (F3). The cause names
/// which refusal it was; the wording is shared.
#[derive(Debug)]
pub enum RefusedBeforeWrite {
    /// The busy-shell probe saw a program holding the terminal, so writing
    /// would have typed into it.
    Busy,
    /// The owner already holds its cap of shells (`registry.rs`).
    Cap,
    /// The shell itself could not be resolved or started (ENOENT, a full
    /// process table, a host that never came up).
    SpawnFailure,
}

impl std::fmt::Display for RefusedBeforeWrite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the command was refused before anything was written")
    }
}

impl std::error::Error for RefusedBeforeWrite {}

#[path = "shell_exec_auth.rs"]
mod auth;
// The glob brings in `run_sudo_command`, `index_command_output`, and, for the tests, `drive_connect`.
use auth::*;
pub(super) use auth::{
    back_at_prompt, credential_round_trip, ensure_connected, index_command_output,
    spawn_sudo_command,
};
// `auth` reaches this as `super::USER_PROMPT_TIMEOUT`, through this import.
use super::USER_PROMPT_TIMEOUT;

#[cfg(test)]
#[path = "shell_exec_auth_tests.rs"]
mod auth_tests;
#[cfg(test)]
#[path = "shell_exec_connect_tests.rs"]
mod connect_tests;
#[cfg(test)]
#[path = "shell_exec_tests.rs"]
mod tests;
