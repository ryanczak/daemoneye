//! The chat sandbox for `run_terminal_command`'s foreground arm (M52
//! 09f3). While chat sandboxing is on (`[sandbox] enabled` and `chat`), a
//! chat's foreground command on the daemon host runs in a shell inside the
//! session's one chat sandbox — the same `de-chat-<session>` sandbox its
//! `wait: false` commands use. A shell the session opened on the host stays
//! reachable by its id, but a command there leaves the chat sandbox and is
//! asked through the `sandbox_escape` floor gate. A child module of
//! `dispatch_foreground.rs`.

use std::time::Duration;

use crate::shell::{Owner, ShellId, ShellRegistry};
use crate::util::UnpoisonExt;

/// The chat sandbox a foreground call runs in, or `None` when it runs where
/// it always has: chat sandboxing off, a ghost, no session, or a configured
/// host.
pub(super) fn chat_sandbox_for(
    cfg: &crate::config::SandboxConfig,
    session_id: Option<&str>,
    host: &crate::host::HostId,
    is_ghost: bool,
) -> Option<String> {
    let session = session_id?;
    let local = matches!(host, crate::host::HostId::Local);
    (local && !is_ghost && super::super::chat_sandbox::chat_sandbox_enabled(cfg))
        .then(|| super::super::sbx::sandbox_name(super::super::sbx::SandboxKind::Chat, session))
}

/// The shell a foreground call is pinned to, whether it leaves the chat
/// sandbox, and the approval panel's where-label.
pub(super) struct Pick {
    pub(super) picked: Option<ShellId>,
    pub(super) escape: bool,
    pub(super) label: String,
    pub(super) in_chat_sandbox: bool,
}

/// Pick the call's shell before the prompt: in the session's chat sandbox
/// while chat sandboxing is on, else by the host's reuse rule. A ghost never
/// reaches here. A call with no shell
/// picked in the chat sandbox is labelled as a new shell there. `Err` is
/// the refusal, given before any prompt.
pub(super) async fn pick_and_label(
    shells: &ShellRegistry,
    host: &crate::host::HostId,
    shell_arg: Option<&str>,
    session_id: Option<&str>,
    cmd: &str,
    cfg: &crate::config::SandboxConfig,
) -> Result<Pick, String> {
    let chat_box = chat_sandbox_for(cfg, session_id, host, false);
    let chat_box = chat_box.as_deref();
    let picked = match chat_box {
        Some(sandbox) => {
            pick_in_chat_sandbox(shells, shell_arg, &super::chat_owner(session_id), sandbox)?
        }
        None => super::pick_shell_for_run(shells, host, shell_arg, session_id, cmd).await?,
    };
    let escape = leaves_chat_sandbox(chat_box, shells, picked.as_ref());
    let label = match (chat_box, &picked) {
        (Some(_), None) => super::shell_label::profile_sandbox_label(cfg, &cfg.chat_profile, None),
        _ => super::build_shell_label(shells, host, picked.as_ref()),
    };
    Ok(Pick {
        picked,
        escape,
        label,
        in_chat_sandbox: chat_box.is_some(),
    })
}

/// The shell the prompt's label names inside the chat sandbox, picked
/// before the prompt and never created here: an explicit id names itself,
/// `"new"` picks none, and otherwise the owner's lowest-numbered live,
/// non-dedicated shell in `sandbox`.
pub(super) fn pick_in_chat_sandbox(
    shells: &ShellRegistry,
    shell_arg: Option<&str>,
    owner: &Owner,
    sandbox: &str,
) -> Result<Option<ShellId>, String> {
    match super::shell_exec::resolve_shell_target(shell_arg)? {
        super::shell_exec::ShellTarget::New => Ok(None),
        super::shell_exec::ShellTarget::Existing(id) => Ok(Some(id)),
        super::shell_exec::ShellTarget::Reuse => Ok(reusable_in(shells, owner, sandbox)),
    }
}

fn reusable_in(shells: &ShellRegistry, owner: &Owner, sandbox: &str) -> Option<ShellId> {
    let key = owner.key();
    crate::shell::with_shells(shells, |store| {
        store
            .values()
            .filter(|r| {
                r.owner.key() == key
                    && !r.dedicated
                    && r.exited_unix.is_none()
                    && r.sandbox.as_deref() == Some(sandbox)
            })
            .map(|r| r.id.clone())
            .min_by_key(|id| id.index())
    })
}

/// Whether a call picked in the chat sandbox `chat_box` leaves it: it names
/// a shell on the host itself. An unknown id does not — the run refuses it
/// with its own wording — and nothing leaves when chat sandboxing is off.
pub(super) fn leaves_chat_sandbox(
    chat_box: Option<&str>,
    shells: &ShellRegistry,
    picked: Option<&ShellId>,
) -> bool {
    chat_box.is_some() && picked.is_some_and(|id| is_host_shell(shells, id))
}

fn is_host_shell(shells: &ShellRegistry, id: &ShellId) -> bool {
    crate::shell::with_shells(shells, |store| {
        store.get(id.as_str()).is_some_and(|r| r.sandbox.is_none())
    })
}

/// A new shell for the approved run inside the session's chat sandbox (the
/// pick found none to reuse, or the call asked for `"new"`): the sandbox
/// made sure of — created behind the fail-closed preflight on first use —
/// then the shell spawned in it. `Err` is the reason to hand the model; the
/// command never falls back to the host.
pub(super) async fn chat_sandbox_shell(
    sandboxes: &super::super::ghost_sandbox::SandboxState,
    shells: &ShellRegistry,
    owner: Owner,
    session: &str,
    max_per_owner: u32,
) -> Result<ShellId, String> {
    let cfg = crate::config::current().sandbox.clone();
    let run = sandboxes
        .sbx_runner
        .lock()
        .unwrap_or_log()
        .clone()
        .unwrap_or_else(|| {
            crate::shell::real_runner(
                crate::shell::which_sbx().unwrap_or_else(|_| "sbx".to_string()),
            )
        });
    let exec = crate::shell::sbx::ExecOpts::for_profile_name(&cfg, Some(&cfg.chat_profile));
    chat_sandbox_shell_with(
        ChatShellAsk {
            sandboxes,
            run: &run,
            cfg: &cfg,
            shells,
            owner,
            session,
            max_per_owner,
            ready_timeout: super::shell_exec::SHELL_READY_TIMEOUT,
        },
        move |id, sandbox| {
            let (rows, cols) = crate::shell::spawn_size();
            async move { crate::shell::spawn_sbx_host(id, &sandbox, None, &exec, rows, cols).await }
        },
    )
    .await
}

/// [`chat_sandbox_shell`]'s inputs, with the runner and the ready timeout a
/// test injects.
pub(super) struct ChatShellAsk<'a> {
    pub(super) sandboxes: &'a super::super::ghost_sandbox::SandboxState,
    pub(super) run: &'a crate::shell::SbxRunner,
    pub(super) cfg: &'a crate::config::SandboxConfig,
    pub(super) shells: &'a ShellRegistry,
    pub(super) owner: Owner,
    pub(super) session: &'a str,
    pub(super) max_per_owner: u32,
    pub(super) ready_timeout: Duration,
}

/// [`chat_sandbox_shell`] with the spawn injected: `spawn(id, sandbox)`
/// starts the shell's host process inside `sandbox`.
pub(super) async fn chat_sandbox_shell_with<F, Fut>(
    ask: ChatShellAsk<'_>,
    spawn: F,
) -> Result<ShellId, String>
where
    F: FnOnce(ShellId, String) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let sandbox = super::super::chat_sandbox::ensure_chat_sandbox(
        ask.sandboxes,
        ask.run,
        ask.cfg,
        ask.session,
        now,
    )
    .await
    .map_err(|reason| {
        format!("{reason} (set [sandbox] chat = false to run chat commands on the host)")
    })?;
    let place = sandbox.clone();
    let id = crate::shell::spawn_for_in_sandbox(
        ask.shells,
        ask.owner,
        ask.max_per_owner,
        sandbox,
        false,
        move |id: ShellId| spawn(id, place),
    )
    .await
    .map_err(|e| format!("Error: {e:#}"))?;
    let socket = crate::shell::socket_path(id.as_str());
    if let Err(e) =
        crate::shell::await_ready(&socket, std::time::Instant::now() + ask.ready_timeout).await
    {
        // A record for a host that never came up would count against
        // `[shells] max_per_owner` as a live shell: remove it first.
        crate::shell::with_shells(ask.shells, |store| {
            store.remove(id.as_str());
        });
        return Err(format!(
            "Error: shell {} never became ready: {e:#}",
            id.as_str()
        ));
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::super::super::ghost_sandbox::test_support::{CreatedSet, fake, push_ready};
    use super::super::super::ghost_sandbox::{SandboxState, test_sandboxes};
    use super::super::super::sbx::{self, SandboxKind};
    use super::*;
    use anyhow::Context;
    use std::sync::Arc;

    /// An in-process shell host on the configured socket for `id`, holding
    /// its per-id lock, so `await_ready` and the liveness probes see a live
    /// host. The caller's `test_home` guard must be held.
    async fn in_process_host(id: ShellId) -> anyhow::Result<()> {
        let dir = tempfile::tempdir().context("tempdir for cast")?;
        let cast = dir.path().join(format!("{}.cast", id.as_str()));
        let backend = crate::shell::PtyBackend::spawn("bash", &[], 24, 80, 100, &cast, 0)
            .context("spawning bash")?;
        let lock = crate::instance::InstanceLock::acquire(&crate::shell::lock_path(id.as_str()))
            .context("holding the per-id lock")?;
        let listener = crate::shell::bind(&crate::shell::socket_path(id.as_str())).await?;
        tokio::spawn(crate::shell::serve(listener, Arc::clone(&backend)));
        std::mem::forget(lock);
        std::mem::forget(dir);
        Ok(())
    }

    fn sandboxed() -> crate::config::SandboxConfig {
        crate::config::SandboxConfig {
            enabled: true,
            ..Default::default()
        }
    }

    fn creates(calls: &std::sync::Mutex<Vec<Vec<String>>>) -> usize {
        calls
            .lock()
            .unwrap_or_log()
            .iter()
            .filter(|argv| argv.iter().any(|a| a == "create"))
            .count()
    }

    #[tokio::test]
    async fn a_foreground_command_runs_in_the_chat_sandbox() {
        let (_home, _dir) = crate::test_home();
        let session = "fg-chat-box";
        let name = sbx::sandbox_name(SandboxKind::Chat, session);
        let _created = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        let reg = ShellRegistry::default();
        let owner = Owner::Chat(session.into());
        let cfg = sandboxed();

        let chat_box = chat_sandbox_for(&cfg, Some(session), &crate::host::HostId::Local, false);
        assert_eq!(
            chat_box.as_deref(),
            Some(name.as_str()),
            "a local chat call is boxed"
        );
        let off = crate::config::SandboxConfig {
            chat: false,
            ..sandboxed()
        };
        assert_eq!(
            chat_sandbox_for(&off, Some(session), &crate::host::HostId::Local, false),
            None,
            "chat = false keeps the call on the host"
        );
        assert_eq!(
            pick_in_chat_sandbox(&reg, None, &owner, &name)
                .map(|p| p.map(|id| id.as_str().to_string())),
            Ok(None),
            "no shell in the chat sandbox yet: the run opens one"
        );

        let first = chat_sandbox_shell_with(
            ChatShellAsk {
                sandboxes: test_sandboxes(),
                run: &runner,
                cfg: &cfg,
                shells: &reg,
                owner: owner.clone(),
                session,
                max_per_owner: 5,
                ready_timeout: Duration::from_secs(15),
            },
            |id, _sandbox| in_process_host(id),
        )
        .await
        .expect("the chat sandbox's shell starts");
        let place = crate::shell::with_shells(&reg, |store| {
            store
                .get(first.as_str())
                .map(|r| (r.sandbox.clone(), r.dedicated))
        });
        assert_eq!(
            place,
            Some((Some(name.clone()), false)),
            "the shell runs in the chat sandbox and is the session's to reuse"
        );
        assert_eq!(creates(&calls), 1, "the first call creates the sandbox");

        assert_eq!(
            pick_in_chat_sandbox(&reg, None, &owner, &name)
                .map(|p| p.map(|id| id.as_str().to_string())),
            Ok(Some(first.as_str().to_string())),
            "the second call reuses the shell"
        );
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let again = super::super::super::chat_sandbox::ensure_chat_sandbox(
            test_sandboxes(),
            &runner,
            &cfg,
            session,
            now,
        )
        .await;
        assert_eq!(
            again,
            Ok(name.clone()),
            "wait: false lands in the same sandbox"
        );
        assert_eq!(creates(&calls), 1, "and no second create reaches sbx");
        test_sandboxes()
            .memory
            .lock()
            .expect("memory")
            .remove(&name);
    }

    #[tokio::test]
    async fn a_host_shell_command_asks_through_sandbox_escape() {
        use crate::daemon::approval::gate::Gate;
        let (_home, _dir) = crate::test_home();
        let session = "fg-escape";
        let reg = ShellRegistry::default();
        let owner = Owner::Chat(session.into());
        let host_shell =
            crate::shell::spawn_for(&reg, owner.clone(), 5, false, |_| async { Ok(()) })
                .await
                .expect("a host shell record");
        let boxed_shell = crate::shell::spawn_for_in_sandbox(
            &reg,
            owner,
            5,
            sbx::sandbox_name(SandboxKind::Chat, session),
            false,
            |_| async { Ok(()) },
        )
        .await
        .expect("a sandbox shell record");

        let gate_for = |cfg: &crate::config::SandboxConfig, picked: &ShellId| {
            let chat_box = chat_sandbox_for(cfg, Some(session), &crate::host::HostId::Local, false);
            let req = super::super::super::ApprovalRequest {
                id: "c1",
                cmd: "ls",
                background: false,
                host: Some("local"),
                user_shell: None,
                interactive: false,
                shell_label: None,
                session_id: Some(session),
                sudo: None,
                is_send_input: false,
                escape: leaves_chat_sandbox(chat_box.as_deref(), &reg, Some(picked)),
            };
            let class = super::super::super::command_gate::classify_request(&req, false, &[]);
            super::super::super::command_gate::gate_request_for(&class, false, Some("ls")).gate
        };
        assert_eq!(
            gate_for(&sandboxed(), &host_shell),
            Gate::SandboxEscape,
            "a host shell leaves the chat sandbox"
        );
        assert_eq!(
            gate_for(&sandboxed(), &boxed_shell),
            Gate::Commands,
            "a shell in the chat sandbox is an ordinary command"
        );
        let off = crate::config::SandboxConfig {
            chat: false,
            ..sandboxed()
        };
        assert_eq!(
            gate_for(&off, &host_shell),
            Gate::Commands,
            "with chat = false the host shell is the commands gate's"
        );
    }

    #[tokio::test]
    async fn the_reaper_spares_a_chat_sandbox_a_foreground_shell_holds() {
        let (_home, _dir) = crate::test_home();
        let session = "fg-reaper";
        let name = sbx::sandbox_name(SandboxKind::Chat, session);
        let state = SandboxState::default();
        state
            .last_used
            .lock()
            .unwrap_or_log()
            .insert(name.clone(), 1_000);
        let (runner, calls, _canned) = fake();
        let reg = ShellRegistry::default();
        let shell = crate::shell::spawn_for_in_sandbox(
            &reg,
            Owner::Chat(session.into()),
            5,
            name.clone(),
            false,
            |_| async { Ok(()) },
        )
        .await
        .expect("a foreground shell in the chat sandbox");

        let reaped = super::super::super::chat_sandbox::reap_idle_chat_sandboxes(
            &state, &runner, &reg, 1_000_000,
        )
        .await;
        assert!(
            reaped.is_empty(),
            "a sandbox a foreground shell holds is spared"
        );
        assert!(
            calls.lock().unwrap_or_log().is_empty(),
            "no sbx call for a spared sandbox"
        );

        crate::shell::with_shells(&reg, |store| {
            store.remove(shell.as_str());
        });
        let reaped = super::super::super::chat_sandbox::reap_idle_chat_sandboxes(
            &state, &runner, &reg, 1_000_000,
        )
        .await;
        assert_eq!(
            reaped.iter().map(|r| r.name.clone()).collect::<Vec<_>>(),
            vec![name],
            "once no shell holds it the idle sandbox is reaped"
        );
    }
}

#[cfg(test)]
mod label_tests {
    use super::*;

    /// A call with no shell picked in the chat sandbox is titled as a new
    /// shell there, naming the chat profile's user as the shell's own label
    /// will once it exists.
    #[tokio::test]
    async fn a_new_chat_sandbox_shell_reads_like_a_host() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let local = crate::host::HostId::Local;
        let mut cfg = crate::config::SandboxConfig {
            enabled: true,
            ..Default::default()
        };
        let pick = pick_and_label(&reg, &local, None, Some("sess"), "true", &cfg)
            .await
            .expect("the chat sandbox pick");
        assert!(pick.in_chat_sandbox && pick.picked.is_none());
        assert_eq!(pick.label, "agent@sbx-chat:new");

        cfg.profile.insert(
            "chat".to_string(),
            crate::config::SandboxProfile {
                user: Some("dev".to_string()),
                ..Default::default()
            },
        );
        let pick = pick_and_label(&reg, &local, None, Some("sess"), "true", &cfg)
            .await
            .expect("the chat sandbox pick");
        assert_eq!(pick.label, "dev@sbx-chat:new", "the chat profile's user");
    }
}
