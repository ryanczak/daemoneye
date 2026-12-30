//! `execute_tool_call`'s `run_terminal_command` foreground arm
//! (`CallKind::Foreground`), split into its stages: the gates and the
//! approval (`dispatch`), the approved run (`run_approved`), the named-host
//! path (`run_on_named_host`) and the reply (`finish_run`). A child module of
//! `src/daemon/executor/mod.rs`.

use super::handoff::handoff_for;
use super::*;

#[path = "dispatch_foreground_chat.rs"]
mod dispatch_foreground_chat;

/// The gate's verdict for a foreground call: the refusal text to send when
/// the call may not go on, `None` when it may. `startup_failed` says the
/// daemon fell back to defaults because its startup `Config::load()` failed
/// (bug-19-1): a ghost running on defaults is an unsandboxed command on the
/// host, so the gate fails closed there and names the load error — a
/// non-ghost keeps the fallback-defaults behaviour every request had before
/// the handle (M32 phase-01 for the sandbox arm).
fn ghost_foreground_refusal(
    is_ghost: bool,
    config: &crate::config::Config,
    startup_failed: Option<&anyhow::Error>,
) -> Option<String> {
    if is_ghost && let Some(e) = startup_failed {
        // `{e:#}` prints the whole chain: a startup load wraps the parse
        // error in a `parsing <path>` context, and `{e}` alone would show
        // only that outer layer, dropping the error the operator needs.
        return Some(format!(
            "Error: foreground execution is refused because the running \
             configuration is fallback defaults — the configuration could \
             not be read at startup: {e:#}. Fix or remove that file, then \
             restart the daemon; nothing was run."
        ));
    }
    (!ghost_may_run_foreground(is_ghost, config.sandbox.enabled)).then(|| {
        "Foreground execution is not sandboxed and is denied for ghost \
                 shells while the container sandbox is enabled. Re-issue this \
                 command with `wait: false` so it runs in a container."
            .to_string()
    })
}

/// The approved call, carried whole so each stage keeps a short parameter
/// list. Every field is a borrow or a copy, so stages pass it by value.
#[derive(Clone, Copy)]
struct ApprovedRun<'a> {
    id: &'a String,
    cmd: &'a String,
    shell: &'a Option<String>,
    timeout_secs: &'a Option<u64>,
    interactive: &'a bool,
    cmd_id: usize,
    session_id: Option<&'a str>,
    max_per_owner: u32,
    /// The run lands in the session's chat sandbox (09f3): a `"new"` shell
    /// is spawned there, never on the host.
    in_chat_sandbox: bool,
    sandboxes: &'a super::ghost_sandbox::SandboxState,
    /// The hand-off (M53): `Some` hands a long command off instead of
    /// interrupting it.
    handoff: Option<&'a super::handoff::HandOff>,
}

/// The shell the prompt's label names, picked **before** the prompt and
/// pinned for the run. An explicit `shell` id names itself; `"new"` picks
/// none; otherwise the reuse rule picks the session's idle shell on `host`
/// — the same rule `shell_for_owner` runs, so the label can never be a
/// guess the run contradicts. A sudo command with no `shell` argument is
/// first offered the session's shell whose sudo session is still live
/// (`[shells] sudo_window`): sudo caches the credential per tty, so the
/// shell that just authenticated is the one that will not ask again. The
/// pick never creates a shell and never connects to a host: a denied
/// prompt leaves the registry as it found it. A value that can never be a
/// shell is `Err` with `resolve_shell_target`'s own wording: it is refused
/// before the prompt, as a malformed host is, never put to the user and
/// never run.
async fn pick_shell_for_run(
    shells: &crate::shell::ShellRegistry,
    host: &crate::host::HostId,
    shell_arg: Option<&str>,
    session_id: Option<&str>,
    cmd: &str,
) -> Result<Option<crate::shell::ShellId>, String> {
    match shell_exec::resolve_shell_target(shell_arg)? {
        shell_exec::ShellTarget::New => Ok(None),
        shell_exec::ShellTarget::Existing(id) => Ok(Some(id)),
        shell_exec::ShellTarget::Reuse => {
            let owner = chat_owner(session_id);
            let picked = if crate::daemon::utils::command_has_sudo(cmd) {
                authorized_shell(shells, &owner, host).await
            } else {
                None
            };
            // The reuse rule is the fallback only: it probes every candidate,
            // so it runs when the live-sudo pick found nothing.
            match picked {
                Some(id) => Ok(Some(id)),
                None => {
                    Ok(crate::shell::reusable_shell_for_owner(shells, owner, host.clone()).await)
                }
            }
        }
    }
}

/// `owner`'s idle shell on `host` where sudo is still authorized, if any:
/// the first pick for anything that needs sudo there. `[shells] sudo_window`
/// at 0 turns it off.
pub(super) async fn authorized_shell(
    shells: &crate::shell::ShellRegistry,
    owner: &Owner,
    host: &crate::host::HostId,
) -> Option<crate::shell::ShellId> {
    let window = crate::config::current().shells.sudo_window.get().as_secs();
    if window == 0 {
        return None;
    }
    crate::shell::live_sudo_shell_for_owner(
        shells,
        owner.clone(),
        host.clone(),
        crate::shell::now_unix(),
        window,
    )
    .await
}

/// The `shell` argument the approved run is pinned to: the picked id, or
/// `"new"` when nothing was picked. Never `None` — `None` would re-run the
/// reuse rule after approval, and a shell that fell idle while the prompt
/// was open could then take a command the label said would open a new one.
fn pinned_shell(picked: Option<&crate::shell::ShellId>) -> String {
    picked.map_or_else(|| "new".to_string(), |id| id.as_str().to_string())
}

/// The label the approval panel is titled with: where the command runs and
/// which shell the approved run is pinned to (`user@host:sN`, `host:sN`
/// without a user, `…:new` when nothing was picked; a picked sandbox shell
/// reads `user@sbx-<profile>:sN`), through `shell_label_for`: the facts are
/// copied from the record under the registry lock, and the label (which may
/// read the passwd database) is built after it.
fn build_shell_label(
    shells: &crate::shell::ShellRegistry,
    host: &crate::host::HostId,
    picked: Option<&crate::shell::ShellId>,
) -> String {
    if let Some(id) = picked {
        let facts = crate::shell::with_shells(shells, |store| {
            store
                .get(id.as_str())
                .map(|r| (r.host.clone(), r.sandbox.clone(), r.profile.clone()))
        });
        if let Some((record_host, sandbox, profile)) = facts {
            return super::shell_label::shell_label_for(
                &record_host,
                sandbox.as_deref(),
                profile.as_deref(),
                Some(id.as_str()),
            );
        }
    }
    super::shell_label::shell_label_for(host, None, None, picked.map(|s| s.as_str()))
}

/// Refuse the call before anything runs: the `ToolResult` frame carrying
/// `msg`, then the same text as the outcome. Shared by the pre-prompt gates
/// (a malformed host, a ghost's forbidden host, an unparseable shell).
async fn refuse_before_prompt<C>(
    client: &mut C,
    id: &str,
    msg: String,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    client
        .send(Response::ToolResult {
            tool_call_id: id.to_string(),
            output: msg.clone(),
        })
        .await?;
    Ok(ToolCallOutcome::Result(msg))
}

pub(super) async fn dispatch<C>(
    call: &PendingCall,
    client: &mut C,
    ctx: SessionCtx<'_>,
    ghost_policy: &Option<GhostPolicy>,
    is_ghost: bool,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let session_id = ctx.session_id;
    let sessions = ctx.sessions;
    let shells = ctx.shells;
    let id = &call.id;
    match &call.kind {
        CallKind::Foreground {
            cmd,
            shell,
            host,
            timeout_secs,
            interactive,
            ..
        } => {
            // Ghost gate — a ghost has no unsandboxed door out (M19 phase-03).
            // The handle feeds both this gate and the approved run's
            // `max_per_owner`; a reload of `[sandbox]`/`[shells]` takes
            // effect at the next call. When the daemon started on fallback
            // defaults because its startup load failed, a ghost is refused
            // here (bug-19-1): the defaults carry `sandbox.enabled = false`.
            let config = crate::config::current();
            if let Some(r) =
                ghost_foreground_refusal(is_ghost, &config, crate::config::startup_error().as_ref())
            {
                return Ok(ToolCallOutcome::Result(r));
            }

            // The host is parsed **before** the approval prompt: a malformed
            // name is refused here, without asking — a name that can never be
            // a host is not a decision to put to the user. The parsed id feeds
            // both the prompt's classification and the run, so the name is
            // parsed once. An *unconfigured* well-formed name is not refused
            // here; it classifies as `new_host` and is asked (06b), then
            // connects on approval using the bare name (06c).
            let host_arg = host.as_deref();
            let host = match resolve_host(host_arg) {
                Ok(host) => host,
                Err(msg) => return refuse_before_prompt(client, id, format!("Error: {msg}")).await,
            };
            // A runbook's `hosts:` list is a boundary, not advice: a ghost
            // reaching a host its runbook did not name is refused here, with
            // the allowed set named so the model can correct itself.
            if let Some(policy) = ghost_policy.as_ref()
                && let Some(msg) =
                    refuse_ghost_host(policy, &host, "run_terminal_command", session_id)
            {
                return refuse_before_prompt(client, id, msg).await;
            }
            // The PTY shell substrate, the only substrate. A ghost session
            // falls through to `refuse_foreground`, which refuses.
            if !is_ghost && session_id.is_some() {
                // The shell the label names, picked before the prompt: an
                // explicit id names itself, "new" picks none, and the reuse
                // rule picks the owner's idle shell on this host. The run is
                // then pinned to exactly this id (or "new").
                // While chat sandboxing is on, a local command is picked in
                // the session's chat sandbox, and a host shell named by id
                // leaves it: that call is asked through `sandbox_escape`.
                let dispatch_foreground_chat::Pick {
                    picked,
                    escape,
                    label: shell_label,
                    in_chat_sandbox,
                } = match dispatch_foreground_chat::pick_and_label(
                    shells,
                    &host,
                    host_arg,
                    shell.as_deref(),
                    session_id,
                    cmd,
                    &config.sandbox,
                )
                .await
                {
                    Ok(pick) => pick,
                    Err(msg) => return refuse_before_prompt(client, id, msg).await,
                };
                let run_shell = Some(pinned_shell(picked.as_ref()));
                match prompt_and_await_approval(
                    ApprovalRequest {
                        id,
                        cmd,
                        background: false,
                        host: Some(host.as_str()),
                        user_shell: shell
                            .as_deref()
                            .filter(|s| crate::shell::is_user_shell(shells, s)),
                        interactive: is_launch(*interactive, cmd),
                        shell_label: Some(shell_label),
                        sudo: None,
                        is_send_input: false,
                        escape,
                        session_id,
                    },
                    ghost_policy.as_ref(),
                    ctx.human,
                    sessions,
                    client,
                )
                .await?
                {
                    Err(outcome) => return Ok(outcome),
                    Ok(cmd_id) => {
                        let handoff = handoff_for(&config, *timeout_secs, is_ghost, &ctx);
                        let run = ApprovedRun {
                            id,
                            cmd,
                            shell: &run_shell,
                            timeout_secs,
                            interactive,
                            cmd_id,
                            session_id,
                            max_per_owner: config.shells.max_per_owner,
                            in_chat_sandbox,
                            sandboxes: ctx.sandboxes,
                            handoff: handoff.as_ref(),
                        };
                        let outcome = run_approved(run, host, shells, client).await?;
                        return Ok(ToolCallOutcome::Result(outcome));
                    }
                }
            }

            ghost_exec::refuse_foreground(
                ghost_exec::FgArgs { id, cmd },
                ctx,
                GhostCtx {
                    policy: ghost_policy.as_ref(),
                    is_ghost,
                },
                client,
            )
            .await
        }

        _ => anyhow::bail!(
            "{} is not run_terminal_command's foreground arm",
            call.tool_name()
        ),
    }
}

/// The approved run: the owner, the post-approval host lookup, then the
/// local or named host's run. Returns the tool result's text.
async fn run_approved<C>(
    a: ApprovedRun<'_>,
    host: crate::host::HostId,
    shells: &crate::shell::ShellRegistry,
    client: &mut C,
) -> anyhow::Result<String>
where
    C: super::client::ToolClient,
{
    let ApprovedRun {
        id,
        cmd,
        shell,
        timeout_secs,
        interactive,
        session_id,
        max_per_owner,
        ..
    } = a;
    let owner = chat_owner(session_id);
    // `host` is already parsed above, before the prompt. A named host's
    // permissive lookup runs once, after approval, in `run_on_named_host`.
    // The two arms spawn different programs, so their closure
    // types differ and each calls `run_in_shell_with_prompts`
    // itself (the same split `open_shell` makes). An
    // `interactive: true` call takes `run_interactive_in_shell`
    // instead, after the same approval: the launch path waits
    // only for the screen to settle, and `wait: false` on it
    // is ignored (03e).
    let outcome = match &host {
        crate::host::HostId::Local => {
            // The chat sandbox's new shell is spawned before the run, so the
            // run reuses it by id and never spawns one on the host.
            let boxed = match (a.in_chat_sandbox, session_id, shell.as_deref()) {
                (true, Some(session), Some("new")) => Some(
                    dispatch_foreground_chat::chat_sandbox_shell(
                        a.sandboxes,
                        shells,
                        owner.clone(),
                        session,
                        max_per_owner,
                    )
                    .await,
                ),
                _ => None,
            };
            let target = match &boxed {
                Some(Ok(id)) => Some(id.as_str().to_string()),
                _ => shell.clone(),
            };
            let run = if let Some(Err(reason)) = boxed {
                Err(anyhow::Error::msg(reason))
            } else if *interactive {
                shell_exec::run_interactive_in_shell(
                    shells,
                    owner.clone(),
                    cmd,
                    max_per_owner,
                    target.as_deref(),
                    crate::host::HostId::Local,
                    |id| {
                        let (rows, cols) = crate::shell::spawn_size();
                        crate::shell::spawn_detached_host(id, &[], rows, cols)
                    },
                )
                .await
            } else {
                // The loop owns the client, so a long command, with sudo or
                // without, is never silent. The run's own error is `run`'s: it
                // still becomes a tool result.
                let (mut relay_client, relay_server) = super::client::relay_client();
                super::client::drive_run(
                    client,
                    relay_server,
                    super::handoff::run_in_shell_handing_off(
                        shells,
                        owner.clone(),
                        cmd,
                        max_per_owner,
                        target.as_deref(),
                        *timeout_secs,
                        id.as_str(),
                        &mut relay_client,
                        crate::host::HostId::Local,
                        |id| {
                            let (rows, cols) = crate::shell::spawn_size();
                            crate::shell::spawn_detached_host(id, &[], rows, cols)
                        },
                        a.handoff.cloned(),
                    ),
                )
                .await?
            };
            finish_run(run, owner, a, shells, client).await?
        }
        crate::host::HostId::Named(name) => {
            run_on_named_host(a, name, &host, owner, shells, client).await?
        }
    };
    Ok(outcome)
}

/// A named host's run: the permissive lookup, the connect, then the run
/// over ssh. Returns the tool result's text.
async fn run_on_named_host<C>(
    a: ApprovedRun<'_>,
    name: &str,
    host: &crate::host::HostId,
    owner: Owner,
    shells: &crate::shell::ShellRegistry,
    client: &mut C,
) -> anyhow::Result<String>
where
    C: super::client::ToolClient,
{
    let ApprovedRun {
        id,
        cmd,
        shell,
        timeout_secs,
        interactive,
        cmd_id,
        session_id,
        max_per_owner,
        ..
    } = a;
    // The permissive lookup: an unconfigured host
    // is its own ssh destination behind the
    // approval above; only "local" and an
    // empty-ssh half-written entry refuse here.
    if let Err(e) = crate::shell::host_entry_or_bare(name) {
        let msg = format!("Error: {e}");
        client
            .send(Response::ToolResult {
                tool_call_id: id.to_string(),
                output: msg.clone(),
            })
            .await?;
        crate::daemon::stats::finish_command(cmd_id, 1);
        crate::daemon::utils::log_shell_command(
            session_id,
            "s?",
            true,
            cmd,
            "host-error",
            Some(-1),
            &msg,
        );
        return Ok(msg);
    }
    if let Err(msg) = shell_exec::ensure_connected(name, false, id.as_str(), client).await {
        let msg = format!("Error: {msg}");
        client
            .send(Response::ToolResult {
                tool_call_id: id.to_string(),
                output: msg.clone(),
            })
            .await?;
        crate::daemon::stats::finish_command(cmd_id, 1);
        crate::daemon::utils::log_shell_command(
            session_id,
            "s?",
            true,
            cmd,
            "host-error",
            Some(-1),
            &msg,
        );
        return Ok(msg);
    }
    let run = if *interactive {
        shell_exec::run_interactive_in_shell(
            shells,
            owner.clone(),
            cmd,
            max_per_owner,
            shell.as_deref(),
            host.clone(),
            |id| {
                let (rows, cols) = crate::shell::spawn_size();
                crate::shell::spawn_ssh_host(id, name, rows, cols)
            },
        )
        .await
    } else {
        // The loop owns the client, so a long command, with sudo or
        // without, is never silent. The run's own error is `run`'s: it
        // still becomes a tool result.
        let (mut relay_client, relay_server) = super::client::relay_client();
        super::client::drive_run(
            client,
            relay_server,
            super::handoff::run_in_shell_handing_off(
                shells,
                owner.clone(),
                cmd,
                max_per_owner,
                shell.as_deref(),
                *timeout_secs,
                id.as_str(),
                &mut relay_client,
                host.clone(),
                |id| {
                    let (rows, cols) = crate::shell::spawn_size();
                    crate::shell::spawn_ssh_host(id, name, rows, cols)
                },
                a.handoff.cloned(),
            ),
        )
        .await?
    };
    finish_run(run, owner, a, shells, client).await
}

/// The reply for a finished run, local or named: the result text with its
/// shell line, the stats, the `ToolResult` frame and the shell log line.
async fn finish_run<C>(
    run: anyhow::Result<(crate::shell::ShellId, shell_exec::ShellRunResult)>,
    owner: Owner,
    a: ApprovedRun<'_>,
    shells: &crate::shell::ShellRegistry,
    client: &mut C,
) -> anyhow::Result<String>
where
    C: super::client::ToolClient,
{
    let ApprovedRun {
        id,
        cmd,
        interactive,
        cmd_id,
        session_id,
        ..
    } = a;
    let text = match run {
        Ok((shell_id, result)) => {
            let text = with_subshell_note(result.text, result.subshell);
            let text = match tool_hint::tool_hint(cmd) {
                Some(hint) => format!("{text}\n[{hint}]"),
                None => text,
            };
            let text = match tool_hint::sandbox_note(
                tool_hint::ran_in_chat_sandbox(shells, &shell_id),
                result.exit_code,
            ) {
                Some(note) => format!("{text}\n[{note}]"),
                None => text,
            };
            let text = with_shell_line(&text, shell_id.as_str(), *interactive);
            crate::daemon::stats::finish_command(cmd_id, result.exit_code);
            client
                .send(Response::ToolResult {
                    tool_call_id: id.to_string(),
                    output: text.clone(),
                })
                .await?;
            let (status, exit) = command_record_status(result.handed_off, result.exit_code);
            crate::daemon::utils::log_shell_command(
                session_id,
                shell_id.as_str(),
                true,
                cmd,
                status,
                exit,
                &text,
            );
            text
        }
        Err(e) => {
            let shell_id = crate::shell::registry_lookup(shells, &owner, |id| id.to_string())
                .unwrap_or_else(|| "s?".to_string());
            let msg = shell_run_error_text(shell_id.as_str(), &e);
            crate::daemon::stats::finish_command(cmd_id, 1);
            client
                .send(Response::ToolResult {
                    tool_call_id: id.to_string(),
                    output: msg.clone(),
                })
                .await?;
            crate::daemon::utils::log_shell_command(
                session_id,
                &shell_id,
                true,
                cmd,
                "shell-error",
                Some(-1),
                &msg,
            );
            msg
        }
    };
    Ok(text)
}

/// The `command` event's status and exit code for a run that returned. A
/// handed-off command has not exited (M53): no exit code yet, which the
/// completion's own `command` event records later.
fn command_record_status(handed_off: bool, exit_code: i32) -> (&'static str, Option<i32>) {
    if handed_off {
        ("handed_off", None)
    } else {
        ("approved", Some(exit_code))
    }
}

#[cfg(test)]
mod command_record_tests {
    use super::command_record_status;

    #[test]
    fn a_handed_off_run_records_no_exit_code() {
        assert_eq!(command_record_status(true, 0), ("handed_off", None));
        assert_eq!(command_record_status(false, 3), ("approved", Some(3)));
    }
}

#[cfg(test)]
mod ghost_foreground_gate_tests {
    use super::ghost_foreground_refusal;

    fn readable(sandbox_enabled: bool) -> crate::config::Config {
        let mut c = crate::config::Config::default();
        c.sandbox.enabled = sandbox_enabled;
        c
    }

    /// A startup load failure as `Config::load` wraps it: the parse error
    /// under a `parsing <path>` context.
    fn startup_failure() -> anyhow::Error {
        anyhow::anyhow!("expected `=`, found newline at line 3")
            .context("parsing /home/op/.daemoneye/etc/config.toml")
    }

    fn refusal(
        is_ghost: bool,
        config: &crate::config::Config,
        startup_failed: Option<&anyhow::Error>,
    ) -> Option<String> {
        ghost_foreground_refusal(is_ghost, config, startup_failed)
    }

    #[test]
    fn ghost_foreground_refusal_refuses_a_ghost_when_the_sandbox_is_on() {
        let r = refusal(true, &readable(true), None);
        assert!(
            r.is_some(),
            "a ghost is refused foreground while the sandbox is enabled"
        );
    }

    #[test]
    fn ghost_foreground_refusal_allows_a_ghost_when_the_sandbox_is_off() {
        assert_eq!(
            refusal(true, &readable(false), None),
            None,
            "with the sandbox off, foreground is no worse for a ghost than any other command"
        );
    }

    /// bug-19-1: while the daemon runs on fallback defaults because its
    /// startup load failed, a ghost foreground call is refused and the
    /// refusal names the load error.
    #[test]
    fn ghost_foreground_is_refused_while_the_daemon_runs_on_fallback_defaults() {
        let e = startup_failure();
        let r = refusal(true, &readable(false), Some(&e));
        let text = r.expect("a ghost on fallback defaults is refused");
        assert!(
            text.contains("expected `=`, found newline at line 3"),
            "the refusal must name the load error, got: {text}"
        );
        assert!(
            text.contains("/home/op/.daemoneye/etc/config.toml"),
            "the refusal must name the file under its context, got: {text}"
        );
        assert!(
            text.contains("fallback defaults"),
            "the refusal must say the daemon is on defaults, got: {text}"
        );
        assert!(
            text.starts_with("Error:"),
            "refusals read as errors: {text}"
        );
    }

    /// bug-19-1: the load-error condition is ghost-only — a non-ghost call is
    /// not refused for it, keeping the fallback-defaults behaviour every
    /// request had before the handle.
    #[test]
    fn a_non_ghost_call_is_not_refused_while_the_daemon_runs_on_fallback_defaults() {
        let e = startup_failure();
        assert_eq!(
            refusal(false, &readable(false), Some(&e)),
            None,
            "a non-ghost keeps the fallback-defaults behaviour; only the ghost gate fails closed"
        );
    }

    /// The gate's load-error arm fires only on a real startup failure: with
    /// the file read successfully the sandbox arm decides, as on the happy
    /// path.
    #[test]
    fn ghost_foregate_gate_needs_no_startup_failure_to_refuse_a_ghost_when_the_sandbox_is_on() {
        let r = refusal(true, &readable(true), None);
        assert!(r.is_some(), "sandbox-on alone refuses a ghost");
    }
}

#[cfg(test)]
mod approved_path_tests {
    use super::*;
    use crate::ipc::Request;
    use tokio::io::AsyncReadExt as _;

    /// A real in-process PTY host for `id`: bash on a PTY, serving the id's
    /// socket under the test `HOME`. `spawn_detached_host` cannot run under a
    /// test binary, so the session's shell is opened here first and the
    /// approved run reuses it.
    async fn spawn_in_process_host(id: crate::shell::ShellId) -> anyhow::Result<()> {
        use anyhow::Context as _;
        let dir = tempfile::tempdir().context("tempdir for cast")?;
        let cast = dir.path().join(format!("{}.cast", id.as_str()));
        let backend = crate::shell::PtyBackend::spawn("bash", &[], 24, 80, 100, &cast, 0)
            .context("spawning bash")?;
        let lock =
            crate::daemon::instance::InstanceLock::acquire(&crate::shell::lock_path(id.as_str()))
                .context("holding the per-id instance lock")?;
        let listener = crate::shell::bind(&crate::shell::socket_path(id.as_str()))
            .await
            .context("binding the in-process host's socket")?;
        tokio::spawn(crate::shell::serve(listener, Arc::clone(&backend)));
        std::mem::forget(lock);
        std::mem::forget(dir);
        Ok(())
    }

    /// One `run_terminal_command` call through `execute_tool_call` for
    /// session `sid`, with `reply` as everything the client sends back.
    /// Returns the frames the daemon wrote, in order.
    async fn drive(sid: &str, call: &PendingCall, reply: &str) -> Vec<Response> {
        // `commands` defaults to `allow`; the gate would approve without a
        // prompt, so these tests ask for one.
        let _ask = crate::daemon::executor::command_gate::approvals_guard(
            crate::config::approvals::ApprovalsConfig {
                commands: crate::config::approvals::GateSetting::new(
                    crate::config::approvals::ApprovalMode::Ask,
                ),
                ..crate::config::approvals::ApprovalsConfig::default()
            },
        );
        let store = SessionStore::new();
        let (mut daemon_tx, mut client_rx) = tokio::io::duplex(64 * 1024);
        let mut daemon_rx = std::io::Cursor::new(reply.as_bytes().to_vec());
        let mut client =
            crate::daemon::executor::client::StreamClient::new(&mut daemon_tx, &mut daemon_rx);
        execute_tool_call(
            call,
            &mut client,
            SessionCtx {
                session_id: Some(sid),
                sessions: &store,
                shells: crate::shell::registry(),
                bus: crate::bus::global(),
                sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState::default(),
                mcp: &crate::mcp::McpSupervisor::new(),
                cancel: None,
                daemon: None,
                runs: &crate::daemon::run::RunRegistry::default(),
                human: true,
            },
            &Arc::new(ScheduleStore::new_empty()),
        )
        .await
        .expect("run_terminal_command must not error");
        drop(daemon_tx);
        let mut raw = Vec::new();
        client_rx
            .read_to_end(&mut raw)
            .await
            .expect("reading the client half of the pipe");
        String::from_utf8(raw)
            .expect("the daemon writes UTF-8 frames")
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str::<Response>(line).expect("every frame is a Response"))
            .filter(|r| {
                !matches!(
                    r,
                    Response::ToolStarted { .. }
                        | Response::ToolFinished { .. }
                        | Response::ToolApproved { .. }
                )
            })
            .collect()
    }

    /// A real bash runs `echo one; sleep 2; echo two` through the foreground
    /// arm; no `Response::ToolOutput` frame goes out, and the `ToolResult`
    /// carries `one` and `two`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_foreground_command_sends_no_tool_output() {
        let (_home, _dir) = crate::test_home();
        let sid = "sess-03a-live";
        let id = crate::shell::spawn_for(
            crate::shell::registry(),
            Owner::Chat(sid.to_string()),
            5,
            false,
            |id| Box::pin(spawn_in_process_host(id)),
        )
        .await
        .expect("the session's shell opens");
        let reply = approval_reply("fg-83");
        let frames = drive(
            sid,
            &foreground_call("echo one; sleep 2; echo two", None, 20),
            &reply,
        )
        .await;
        assert!(
            !frames
                .iter()
                .any(|f| matches!(f, Response::ToolOutput { .. })),
            "no ToolOutput frame goes out: {frames:?}"
        );
        let out = tool_result(&frames);
        assert!(
            out.contains("one") && out.contains("two"),
            "the result carries both lines: {out}"
        );
        assert!(
            out.contains(&format!("[ran in shell {}]", id.as_str())),
            "the result names the shell it ran in: {out}"
        );
    }

    /// A run that fails is a tool result, not an error of the call: that ends
    /// the whole turn.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_command_that_passes_its_limit_still_gives_a_result() {
        let (_home, _dir) = crate::test_home();
        let sid = "sess-03a-limit";
        crate::shell::spawn_for(
            crate::shell::registry(),
            Owner::Chat(sid.to_string()),
            5,
            false,
            |id| Box::pin(spawn_in_process_host(id)),
        )
        .await
        .expect("the session's shell opens");
        let call = foreground_call("sleep 20", None, 1);
        let frames = drive(sid, &call, &approval_reply("fg-83")).await;
        let out = tool_result(&frames);
        assert!(out.contains("passed its 1s limit"), "{out}");
    }

    fn foreground_call(cmd: &str, host: Option<&str>, timeout_secs: u64) -> PendingCall {
        PendingCall {
            id: "fg-83".to_string(),
            thought_signature: None,
            kind: CallKind::Foreground {
                cmd: cmd.to_string(),
                shell: None,
                host: host.map(str::to_string),
                timeout_secs: Some(timeout_secs),
                interactive: false,
            },
        }
    }

    fn tool_result(frames: &[Response]) -> &str {
        frames
            .iter()
            .find_map(|f| match f {
                Response::ToolResult { output, .. } => Some(output.as_str()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("a ToolResult frame: {frames:?}"))
    }

    /// #83: an approved local call runs in the session's PTY shell. The
    /// frames are the prompt, then a result carrying the command's output
    /// and naming the shell it ran in.
    #[tokio::test]
    async fn an_approved_local_command_runs_in_the_sessions_shell() {
        let (_home, _dir) = crate::test_home();
        let sid = "sess-83-run";
        let id = crate::shell::spawn_for(
            crate::shell::registry(),
            Owner::Chat(sid.to_string()),
            5,
            false,
            |id| Box::pin(spawn_in_process_host(id)),
        )
        .await
        .expect("the session's shell opens");
        let mut reply = serde_json::to_string(&Request::ApprovalResponse {
            id: "fg-83".to_string(),
            answer: crate::ipc::ApprovalAnswer::Once,
        })
        .expect("ApprovalResponse serialises");
        reply.push('\n');
        let frames = drive(
            sid,
            &foreground_call("echo DE-M32-83-$((40+3))", None, 20),
            &reply,
        )
        .await;
        assert!(
            frames.first().is_some_and(|f| matches!(
                f,
                Response::ApprovalPrompt(p)
                    if !p.lines.iter().any(|l| l == "wait: false — runs in a dedicated shell")
            )),
            "the first frame asks for approval of a waited command: {frames:?}"
        );
        let out = tool_result(&frames);
        assert!(
            out.contains("DE-M32-83-43"),
            "the result carries the command's output: {out}"
        );
        assert!(
            out.contains(&format!("[ran in shell {}]", id.as_str())),
            "the result names the shell it ran in: {out}"
        );
    }

    /// A command that could end the shell, or drop its typed line, comes back
    /// with its exit code and says it ran in a subshell. The last one takes
    /// the sudo path: that detector fails closed on a command word it cannot
    /// read.
    #[tokio::test]
    async fn a_command_that_could_end_the_shell_says_it_ran_in_a_subshell() {
        let (_home, _dir) = crate::test_home();
        let sid = "sess-subshell-note";
        let id = crate::shell::spawn_for(
            crate::shell::registry(),
            Owner::Chat(sid.to_string()),
            5,
            false,
            |id| Box::pin(spawn_in_process_host(id)),
        )
        .await
        .expect("the session's shell opens");
        let mut reply = serde_json::to_string(&Request::ApprovalResponse {
            id: "fg-83".to_string(),
            answer: crate::ipc::ApprovalAnswer::Once,
        })
        .expect("ApprovalResponse serialises");
        reply.push('\n');
        for (cmd, code) in [
            ("exit 3", 3),
            ("set -u; echo $DE_NOPE", 1),
            ("S=:; $S; exit 4", 4),
        ] {
            let frames = drive(sid, &foreground_call(cmd, None, 10), &reply).await;
            let out = tool_result(&frames);
            assert!(out.contains(&format!("status {code}")), "{cmd}: {out}");
            assert!(out.contains("ran in a subshell"), "{cmd}: {out}");
            assert!(
                out.ends_with(&format!("[ran in shell {}]", id.as_str())),
                "{cmd}: {out}"
            );
        }
    }

    /// Issue #1 bug 2: a foreground command that runs longer than the
    /// client's 120 s silence budget must not silence the connection — the
    /// wait sends `Response::KeepAlive` frames while the command runs, so the
    /// client never abandons it and the turn is never silently dropped. One
    /// keep-alive period (15 s) plus the command's own runtime, by design.
    #[tokio::test]
    async fn a_long_foreground_command_sends_keepalives_while_it_runs() {
        let (_home, _dir) = crate::test_home();
        let sid = "sess-83-keepalive";
        crate::shell::spawn_for(
            crate::shell::registry(),
            Owner::Chat(sid.to_string()),
            5,
            false,
            |id| Box::pin(spawn_in_process_host(id)),
        )
        .await
        .expect("the session's shell opens");
        let mut reply = serde_json::to_string(&Request::ApprovalResponse {
            id: "fg-83".to_string(),
            answer: crate::ipc::ApprovalAnswer::Once,
        })
        .expect("ApprovalResponse serialises");
        reply.push('\n');
        let frames = drive(
            sid,
            &foreground_call("sleep 16; echo de-ka-done", None, 30),
            &reply,
        )
        .await;
        let prompt = frames
            .iter()
            .position(|f| matches!(f, Response::ApprovalPrompt(_)))
            .expect("the command is put to the user");
        let result = frames
            .iter()
            .position(|f| matches!(f, Response::ToolResult { .. }))
            .expect("the command produces a result");
        let keepalives = frames[prompt + 1..result]
            .iter()
            .filter(|f| matches!(f, Response::KeepAlive))
            .count();
        assert!(
            keepalives >= 1,
            "at least one KeepAlive frame must lie between the ApprovalPrompt \
             and the ToolResult while a 16 s command runs: {frames:?}"
        );
        let out = tool_result(&frames);
        assert!(
            out.contains("de-ka-done"),
            "the result carries the command's output: {out}"
        );
    }

    /// #83: a malformed host name is refused before the prompt — no
    /// `ApprovalPrompt` is written, and the refusal names the rule.
    #[tokio::test]
    async fn a_malformed_host_is_refused_without_asking() {
        let (_home, _dir) = crate::test_home();
        let frames = drive(
            "sess-83-host",
            &foreground_call("true", Some("db 01"), 20),
            "",
        )
        .await;
        assert!(
            !frames
                .iter()
                .any(|f| matches!(f, Response::ApprovalPrompt(_))),
            "a name that can never be a host is not put to the user: {frames:?}"
        );
        let out = tool_result(&frames);
        assert!(
            out.starts_with("Error: host name \"db 01\""),
            "the refusal names the host: {out}"
        );
        assert!(
            out.contains("[A-Za-z0-9._-]"),
            "the refusal names the rule: {out}"
        );
    }

    use crate::ipc::Response as R;

    /// Extract an `ApprovalPrompt` frame's `where_label` (the shell label
    /// the run is pinned to) and its body lines.
    fn prompt_label(frames: &[R]) -> Option<String> {
        frames
            .iter()
            .find_map(|f| match f {
                R::ApprovalPrompt(frame) => Some(frame.where_label.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("an ApprovalPrompt frame: {frames:?}"))
    }

    fn prompt_lines(frames: &[R]) -> Vec<String> {
        frames
            .iter()
            .find_map(|f| match f {
                R::ApprovalPrompt(frame) => Some(frame.lines.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("an ApprovalPrompt frame: {frames:?}"))
    }

    fn approval_reply(id: &str) -> String {
        let mut reply = serde_json::to_string(&crate::ipc::Request::ApprovalResponse {
            id: id.to_string(),
            answer: crate::ipc::ApprovalAnswer::Once,
        })
        .expect("ApprovalResponse serialises");
        reply.push('\n');
        reply
    }

    fn denial_reply(id: &str) -> String {
        let mut reply = serde_json::to_string(&crate::ipc::Request::ApprovalResponse {
            id: id.to_string(),
            answer: crate::ipc::ApprovalAnswer::Deny,
        })
        .expect("ApprovalResponse serialises");
        reply.push('\n');
        reply
    }

    fn call_with_shell(cmd: &str, shell: Option<&str>) -> PendingCall {
        PendingCall {
            id: "fg-83".to_string(),
            thought_signature: None,
            kind: CallKind::Foreground {
                cmd: cmd.to_string(),
                shell: shell.map(str::to_string),
                host: None,
                timeout_secs: Some(20),
                interactive: false,
            },
        }
    }

    fn session_shell_count(sid: &str) -> usize {
        crate::shell::with_shells(crate::shell::registry(), |store| {
            store
                .values()
                .filter(|r| r.owner.key() == Owner::Chat(sid.to_string()).key())
                .count()
        })
    }

    /// The prompt names the shell the run lands in: the session already has
    /// an idle shell, the label ends in `:<that id>`, and the approved run's
    /// result names the same shell.
    #[tokio::test]
    async fn the_prompt_names_the_shell_the_run_lands_in() {
        let (_home, _dir) = crate::test_home();
        let sid = "sess-10-label";
        let id = crate::shell::spawn_for(
            crate::shell::registry(),
            Owner::Chat(sid.to_string()),
            5,
            false,
            |id| Box::pin(spawn_in_process_host(id)),
        )
        .await
        .expect("the session's shell opens");

        let frames = drive(
            sid,
            &call_with_shell("echo DE-P10-LABEL", None),
            &approval_reply("fg-83"),
        )
        .await;
        assert!(
            !prompt_lines(&frames)
                .iter()
                .any(|l| l == "wait: false — runs in a dedicated shell"),
            "a foreground prompt: {frames:?}"
        );
        let label = prompt_label(&frames).expect("a foreground prompt carries a shell label");
        assert!(
            label.ends_with(&format!(":{}", id.as_str())),
            "the label ends in the shell the run lands in: {label:?} vs {id}"
        );

        let out = tool_result(&frames);
        assert!(
            out.contains(&format!("[ran in shell {}]", id.as_str())),
            "the approved run names the same shell: {out}"
        );
    }

    /// A session with no shell is labelled `:new`; the denied call leaves the
    /// registry holding no shell for the session — the pick never creates one.
    #[tokio::test]
    async fn a_session_without_a_shell_is_labelled_new() {
        let (_home, _dir) = crate::test_home();
        let sid = "sess-10-new";

        let frames = drive(
            sid,
            &call_with_shell("echo DE-P10-NEW", None),
            &denial_reply("fg-83"),
        )
        .await;
        let label = prompt_label(&frames).expect("a foreground prompt carries a shell label");
        assert!(label.ends_with(":new"), "no pick reads `new`: {label:?}");

        assert_eq!(
            session_shell_count(sid),
            0,
            "a denied prompt leaves no shell behind"
        );
    }

    /// A value that can never be a shell is refused before the prompt: no
    /// `ApprovalPrompt`, the `unknown shell target` wording, and no shell
    /// opened for the session — nothing was asked and nothing ran.
    #[tokio::test]
    async fn an_unparseable_shell_target_is_refused_without_asking() {
        let (_home, _dir) = crate::test_home();
        let sid = "sess-10-bogus";

        let frames = drive(
            sid,
            &call_with_shell("echo DE-P10-BOGUS", Some("bogus")),
            &approval_reply("fg-83"),
        )
        .await;
        assert!(
            !frames.iter().any(|f| matches!(f, R::ApprovalPrompt(_))),
            "a value that can never be a shell is not put to the user: {frames:?}"
        );
        let out = tool_result(&frames);
        assert!(
            out.contains("unknown shell target"),
            "the refusal is resolve_shell_target's own wording: {out}"
        );
        assert_eq!(session_shell_count(sid), 0, "nothing ran, no shell opened");
    }

    /// The run is pinned even when nothing was picked: a `None` pick gives
    /// the run `"new"`, never `None` (which would re-run the reuse rule).
    #[test]
    fn an_unpicked_run_is_pinned_to_a_new_shell() {
        assert_eq!(pinned_shell(None), "new");
        let id = crate::shell::ShellId::parse("s4").expect("s4 parses");
        assert_eq!(pinned_shell(Some(&id)), "s4", "a picked id pins itself");
    }

    /// A sandbox shell reads like a remote host: `<user>@sbx-<place>:<id>`.
    /// A chat sandbox with no profile names its `[sandbox] chat_profile`; a
    /// profile with a `user` names it.
    #[tokio::test]
    async fn a_sandbox_shell_label_names_the_sandbox() {
        let (_home, _dir) = crate::test_home();
        let reg = crate::shell::ShellRegistry::default();
        let id = crate::shell::spawn_for_in_sandbox(
            &reg,
            Owner::User,
            5,
            "de-shell-0123456789ab".to_string(),
            false,
            |_id| async { Ok(()) },
        )
        .await
        .expect("the sandbox shell registers");
        let local = crate::host::HostId::Local;
        crate::shell::with_shells(&reg, |store| {
            store.get_mut(id.as_str()).unwrap().profile = Some("dev".to_string());
        });
        assert_eq!(
            build_shell_label(&reg, &local, Some(&id)),
            format!("agent@sbx-dev:{}", id.as_str())
        );
        crate::config::Config::ensure_dirs().ok();
        std::fs::write(
            crate::config::etc_dir().join("config.toml"),
            "[sandbox.profile.dev]\nuser = \"dev\"\n",
        )
        .expect("write config.toml");
        assert_eq!(
            build_shell_label(&reg, &local, Some(&id)),
            format!("dev@sbx-dev:{}", id.as_str())
        );

        let chat = crate::shell::spawn_for_in_sandbox(
            &reg,
            Owner::User,
            5,
            crate::shell::sbx::sandbox_name(crate::shell::sbx::SandboxKind::Chat, "sess")
                .to_string(),
            false,
            |_id| async { Ok(()) },
        )
        .await
        .expect("the chat sandbox shell registers");
        assert_eq!(
            build_shell_label(&reg, &local, Some(&chat)),
            format!("agent@sbx-chat:{}", chat.as_str()),
            "no profile in a de-chat-* sandbox: the chat profile's name"
        );
        std::fs::write(
            crate::config::etc_dir().join("config.toml"),
            "[sandbox.profile.chat]\nuser = \"dev\"\n",
        )
        .expect("write config.toml");
        assert_eq!(
            build_shell_label(&reg, &local, Some(&chat)),
            format!("dev@sbx-chat:{}", chat.as_str()),
            "a de-chat-* shell names the chat profile's user, as its :new label does"
        );

        let bare = crate::shell::spawn_for_in_sandbox(
            &reg,
            Owner::User,
            5,
            "de-run-0123456789ab".to_string(),
            false,
            |_id| async { Ok(()) },
        )
        .await
        .expect("the run sandbox shell registers");
        assert_eq!(
            build_shell_label(&reg, &local, Some(&bare)),
            format!("agent@sbx-de-run-0123456789ab:{}", bare.as_str()),
            "no profile outside a chat sandbox: the sandbox's own name"
        );
    }

    /// An explicit shell id labels itself.
    #[tokio::test]
    async fn an_explicit_shell_id_labels_itself() {
        let (_home, _dir) = crate::test_home();
        let sid = "sess-10-explicit";
        let id = crate::shell::spawn_for(
            crate::shell::registry(),
            Owner::Chat(sid.to_string()),
            5,
            false,
            |id| Box::pin(spawn_in_process_host(id)),
        )
        .await
        .expect("the session's shell opens");

        let frames = drive(
            sid,
            &call_with_shell("echo DE-P10-EXPLICIT", Some(id.as_str())),
            &approval_reply("fg-83"),
        )
        .await;
        let label = prompt_label(&frames).expect("a foreground prompt carries a shell label");
        assert!(
            label.ends_with(&format!(":{}", id.as_str())),
            "an explicit id names itself: {label:?}"
        );

        let out = tool_result(&frames);
        assert!(
            out.contains(&format!("[ran in shell {}]", id.as_str())),
            "the approved run lands in the named shell: {out}"
        );
    }
}
