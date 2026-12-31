//! A ghost's command on a resolved host, run in a PTY shell there.
//!
//! Phase 08c: when a ghost runbook's `ssh_target` resolved to a configured
//! `[hosts]` entry (08a), the command runs on a PTY shell **on that host** —
//! the same substrate chat uses — instead of being wrapped in
//! `ssh <target> <cmd>` in a tmux window. The shell is owned by the ghost
//! (`Owner::Ghost(<session id>)`), reused for its later commands on that
//! host, and opened with `-o BatchMode=yes` so ssh never prompts: a host
//! that wants a password or an unknown key fails in milliseconds (08b's
//! exit detection reports it, 08f's wording names the unanswerable prompt).
//! An `ssh_target` that did not resolve is refused by the executor's tail
//! (phase 05): no tmux wrap exists any more.
//!
//! A **local** ghost (no `ssh_target`) runs the same way on the daemon host
//! when the sandbox is off ([`ghost_local_pty`]), so its shell is one
//! `/agents` can attach to.

use crate::daemon::policy::GhostPolicy;
use crate::host::HostId;
use crate::shell::{Owner, ShellRegistry};

/// How long a ghost's remote command may run: the ghost turn budget
/// (`GHOST_TURN_TIMEOUT_SECS` in `daemon/ghost.rs`). PE 2026-09-27.
pub(super) const GHOST_REMOTE_TIMEOUT_SECS: u64 = 300;

/// The host a ghost's command runs on through this module, or `None` to keep
/// the 1.x tmux wrap.
///
/// Pure. The sandbox is deliberately **not** an input: the PTY branch runs
/// before the sandboxed local dispatch, and a remote ghost command never
/// executes on the daemon host — the runbook's `hosts:` list is the fence.
pub(super) fn ghost_remote_host(is_ghost: bool, policy: Option<&GhostPolicy>) -> Option<HostId> {
    if !is_ghost {
        return None;
    }
    policy.and_then(|p| p.remote_host.clone())
}

/// Whether a ghost's command runs in a PTY shell on the **daemon host**.
///
/// Pure. True for a ghost with no `ssh_target` whose command runs on the
/// **daemon host**: with the sandbox off, or with the [`super::ghost_sandbox::HOST_PROFILE`]
/// profile (`unsandboxed`). A resolved `ssh_target` took
/// [`ghost_remote_host`]'s branch already; an unresolved one is refused by
/// the executor's tail, which names the target. A sandboxed local command
/// takes [`ghost_sandbox_pty`]'s branch instead.
pub(super) fn ghost_local_pty(
    is_ghost: bool,
    sandbox_enabled: bool,
    policy: Option<&GhostPolicy>,
    unsandboxed: bool,
) -> bool {
    is_ghost && (!sandbox_enabled || unsandboxed) && policy.is_some_and(|p| p.ssh_target.is_none())
}

/// Run one approved ghost command in a PTY shell on `host`, synchronously.
///
/// The shell is looked up (or spawned) under `owner` and **reused** for the
/// ghost's later commands on that host, exactly as chat's arm does. The
/// transport is [`super::client::NoClient`] — a ghost never answers a prompt,
/// whatever the caller's client is, so a password prompt is cancelled at
/// once with 08f's honest message and the shell stays usable.
///
/// `spawn` is the spawn step, bound by the caller to the host the ghost
/// reaches (`spawn_ghost_ssh_host` in production).
/// One command's PTY outcome: the rendered text, the exit code, and whether
/// the command never started — a [`super::shell_exec::RefusedBeforeWrite`] of
/// any cause in the error chain. Ghost callers read `text`/`exit_code`; the
/// scheduled run also reads `not_started`, because a job whose shell never
/// started is not a failed script.
#[derive(Debug, Clone)]
pub struct ShellRunOutcome {
    pub text: String,
    pub exit_code: i32,
    pub not_started: bool,
}

impl ShellRunOutcome {
    pub fn as_tuple(&self) -> (String, i32) {
        (self.text.clone(), self.exit_code)
    }
}

pub async fn run_ghost_remote<F, Fut>(
    reg: &ShellRegistry,
    owner: Owner,
    host: HostId,
    cmd: &str,
    call_id: &str,
    spawn: F,
) -> ShellRunOutcome
where
    F: FnOnce(crate::shell::ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    let max_per_owner = crate::config::current().shells.max_per_owner;
    let outcome = super::shell_exec::run_in_shell_with_prompts(
        reg,
        owner.clone(),
        cmd,
        max_per_owner,
        None,
        Some(GHOST_REMOTE_TIMEOUT_SECS),
        call_id,
        &mut super::client::NoClient,
        host,
        spawn,
    )
    .await;
    match outcome {
        Ok((_, result)) => ShellRunOutcome {
            text: result.text,
            exit_code: result.exit_code,
            not_started: false,
        },
        Err(e) => {
            let shell_id = crate::shell::registry_lookup(reg, &owner, |id| id.to_string())
                .unwrap_or_else(|| "s?".to_string());
            let not_started = e
                .chain()
                .any(|c| c.is::<super::shell_exec::RefusedBeforeWrite>());
            ShellRunOutcome {
                text: super::shell_run_error_text(&shell_id, &e),
                exit_code: 1,
                not_started,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{Owner, ShellRegistry, ShellResponse, ShellState, socket_path, status};
    use anyhow::Context;
    use std::sync::Arc;

    /// The PTY geometry every shell host is spawned with, matching the
    /// detached `spawn_detached_host` production spawn (24×80).
    const ROWS: u16 = 24;
    /// The PTY geometry every shell host is spawned with.
    const COLS: u16 = 80;

    /// A real in-process PTY host serving the configured socket for `id`: a
    /// bash session whose `.cast` the returned path points at. The
    /// detached `spawn_ghost_ssh_host` cannot run under a test binary
    /// (07b F4: `launch::spawn_detached` re-invokes `current_exe()`).
    async fn spawn_with_cast(id: crate::shell::ShellId) -> anyhow::Result<std::path::PathBuf> {
        let dir = tempfile::tempdir().context("tempdir for cast")?;
        let cast = dir.path().join(format!("{}.cast", id.as_str()));
        let backend = crate::shell::PtyBackend::spawn("bash", &[], ROWS, COLS, 100, &cast, 0)
            .context("spawning bash")?;
        let lock =
            crate::daemon::instance::InstanceLock::acquire(&crate::shell::lock_path(id.as_str()))
                .context("holding the per-id instance lock")?;
        let socket = socket_path(id.as_str());
        let listener = crate::shell::bind(&socket)
            .await
            .context("binding the in-process host's socket")?;
        tokio::spawn(crate::shell::serve(listener, Arc::clone(&backend)));
        std::mem::forget(lock);
        std::mem::forget(dir);
        Ok(cast)
    }

    /// The spawn step `run_in_shell_with_prompts` takes, in-process.
    async fn spawn_in_process_host(id: crate::shell::ShellId) -> anyhow::Result<()> {
        let cast = spawn_with_cast(id).await?;
        std::mem::forget(cast);
        Ok(())
    }

    /// A policy whose `ssh_target` resolved to `db01` (08a's stamp).
    fn resolved_policy() -> GhostPolicy {
        GhostPolicy {
            remote_host: Some(HostId::parse("db01").unwrap()),
            ..GhostPolicy::from_config(&crate::ipc::GhostConfig::default())
        }
    }

    #[test]
    fn a_ghost_reaches_the_remote_pty_only_on_a_resolved_host() {
        let policy = resolved_policy();
        let unresolved = GhostPolicy {
            remote_host: None,
            ..GhostPolicy::from_config(&crate::ipc::GhostConfig::default())
        };
        let got = ghost_remote_host(true, Some(&policy));
        assert_eq!(
            got,
            Some(HostId::parse("db01").unwrap()),
            "a ghost with a resolved host takes the branch"
        );
        let got = ghost_remote_host(true, Some(&unresolved));
        assert_eq!(got, None, "an unresolved ssh_target takes no remote branch");
        let got = ghost_remote_host(false, Some(&policy));
        assert_eq!(got, None, "chat never routes through this module");
        let got = ghost_remote_host(true, None);
        assert_eq!(got, None, "no policy, no remote host");
    }

    #[tokio::test]
    async fn a_ghost_remote_command_runs_in_a_ghost_owned_shell_on_that_host() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let owner = Owner::Ghost("g1".into());
        let outcome = run_ghost_remote(
            &reg,
            owner.clone(),
            HostId::Named("e2e-host".into()),
            "echo REMOTE_OK",
            "c1",
            spawn_in_process_host,
        )
        .await;
        let (text, exit_code) = (outcome.text, outcome.exit_code);
        assert_eq!(exit_code, 0, "the command ran cleanly: {text:?}");
        assert!(
            text.contains("REMOTE_OK"),
            "the command's output must come back: {text:?}"
        );
        let (count, owner_key, host) = crate::shell::with_shells(&reg, |store| {
            (
                store.len(),
                store.values().next().map(|r| r.owner.key()),
                store.values().next().map(|r| r.host.clone()),
            )
        });
        assert_eq!(count, 1, "exactly one shell record: {count}");
        assert_eq!(
            owner_key.as_deref(),
            Some("ghost:g1"),
            "the shell is the ghost's, not chat's: {owner_key:?}"
        );
        assert_eq!(
            host,
            Some(HostId::Named("e2e-host".into())),
            "the record names the host the command runs on: {host:?}"
        );
    }

    #[test]
    fn a_local_ghost_reaches_the_pty_only_unsandboxed_and_unresolved() {
        let local = GhostPolicy::from_config(&crate::ipc::GhostConfig::default());
        assert!(
            ghost_local_pty(true, false, Some(&local), false),
            "a local ghost with the sandbox off takes the branch"
        );
        assert!(
            !ghost_local_pty(true, true, Some(&local), false),
            "the sandbox takes its own branch, not this one"
        );
        assert!(
            !ghost_local_pty(false, false, Some(&local), false),
            "chat never routes through this module"
        );
        assert!(
            !ghost_local_pty(true, false, None, false),
            "no policy, no shell"
        );
        let unresolved = GhostPolicy {
            ssh_target: Some("matt@db01.lan".to_string()),
            ..GhostPolicy::from_config(&crate::ipc::GhostConfig::default())
        };
        assert!(
            !ghost_local_pty(true, false, Some(&unresolved), false),
            "an unresolved ssh_target is refused, not run locally"
        );
    }

    #[test]
    fn a_host_profile_ghost_routes_to_the_local_pty() {
        let local = GhostPolicy::from_config(&crate::ipc::GhostConfig::default());
        let enabled = crate::config::SandboxConfig {
            enabled: true,
            ..Default::default()
        };
        assert!(
            !super::super::ghost_sandbox::ghost_sandbox_pty(true, &enabled, Some(&local), true),
            "a host-profile ghost does not take the sandbox branch"
        );
        assert!(
            ghost_local_pty(true, true, Some(&local), true),
            "a host-profile ghost runs on the daemon host even with the sandbox enabled"
        );
        let unresolved = GhostPolicy {
            ssh_target: Some("matt@db01.lan".to_string()),
            ..GhostPolicy::from_config(&crate::ipc::GhostConfig::default())
        };
        assert!(
            !ghost_local_pty(true, true, Some(&unresolved), true),
            "an unresolved ssh_target is still refused, not run locally"
        );
    }

    #[tokio::test]
    async fn a_local_ghost_command_runs_in_a_ghost_owned_shell_on_the_daemon_host() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let owner = Owner::Ghost("g-local".into());
        let outcome = run_ghost_remote(
            &reg,
            owner.clone(),
            HostId::Local,
            "echo LOCAL_OK",
            "c1",
            spawn_in_process_host,
        )
        .await;
        let (text, exit_code) = (outcome.text, outcome.exit_code);
        let (owner_key, host) = crate::shell::with_shells(&reg, |store| {
            (
                store.values().next().map(|r| r.owner.key()),
                store.values().next().map(|r| r.host.clone()),
            )
        });
        crate::daemon::executor::knowledge::close_owner_shells(
            &reg,
            &owner,
            std::time::Duration::from_secs(5),
        )
        .await;
        assert_eq!(exit_code, 0, "the command ran cleanly: {text:?}");
        assert!(
            text.contains("LOCAL_OK"),
            "the command's output must come back: {text:?}"
        );
        assert_eq!(
            owner_key.as_deref(),
            Some("ghost:g-local"),
            "the shell is the ghost's: {owner_key:?}"
        );
        assert_eq!(host, Some(HostId::Local), "the shell is on the daemon host");
    }

    #[tokio::test]
    async fn a_ghost_reuses_its_shell_for_later_commands_on_that_host() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let owner = Owner::Ghost("g1".into());
        let outcome = run_ghost_remote(
            &reg,
            owner.clone(),
            HostId::Named("e2e-host".into()),
            "export DE_REUSE=kept",
            "c1",
            spawn_in_process_host,
        )
        .await;
        let (first, first_exit) = (outcome.text, outcome.exit_code);
        assert_eq!(first_exit, 0, "the export ran cleanly: {first:?}");
        // On a slow machine the shell can look busy for longer than the reuse
        // rule waits, and the next command rightly gets a new one.
        let host = HostId::Named("e2e-host".into());
        let give_up = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
        while crate::shell::reusable_shell_for_owner(&reg, owner.clone(), host.clone())
            .await
            .is_none()
        {
            assert!(tokio::time::Instant::now() < give_up, "it is never free");
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let outcome = run_ghost_remote(
            &reg,
            owner.clone(),
            HostId::Named("e2e-host".into()),
            "echo \"v=$DE_REUSE\"",
            "c2",
            spawn_in_process_host,
        )
        .await;
        let (second, second_exit) = (outcome.text, outcome.exit_code);
        assert_eq!(second_exit, 0, "the echo ran cleanly: {second:?}");
        assert!(
            second.contains("v=kept"),
            "the same shell served the second command, so the export held: {second:?}"
        );
        let count = crate::shell::with_shells(&reg, |store| store.len());
        assert_eq!(count, 1, "the second command reused, not spawned: {count}");
    }

    #[tokio::test]
    async fn a_ghost_remote_password_prompt_fails_fast_and_says_nobody_can_answer() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let owner = Owner::Ghost("g1".into());
        // The fake, byte-for-byte as `shell_exec.rs` defines it: every `\$`
        // matters, so the typed line carries the classifier's sentinel.
        const PROMPTING: &str = r#"f=su; f+=do; eval "$f() { [ \"\$1\" = -n ] && return 1; local pw=; while [ -z \"\$pw\" ]; do read -rs -p \"\$SUDO_PROMPT\" pw || return 1; echo; done; echo GOT_\${#pw}; }""#;
        let outcome = run_ghost_remote(
            &reg,
            owner.clone(),
            HostId::Named("e2e-host".into()),
            PROMPTING,
            "c0",
            spawn_in_process_host,
        )
        .await;
        let (seed, seed_exit) = (outcome.text, outcome.exit_code);
        assert_eq!(seed_exit, 0, "the fake program was defined: {seed:?}");
        let started = std::time::Instant::now();
        let outcome = run_ghost_remote(
            &reg,
            owner.clone(),
            HostId::Named("e2e-host".into()),
            "sudo true",
            "c1",
            spawn_in_process_host,
        )
        .await;
        let (text, exit_code) = (outcome.text, outcome.exit_code);
        let elapsed = started.elapsed();
        assert!(
            elapsed < std::time::Duration::from_secs(5),
            "the give-up must be fast, not a timeout: {elapsed:?}"
        );
        assert_eq!(
            exit_code, 1,
            "the prompt was cancelled, the command ran not: {text:?}"
        );
        assert!(
            text.contains("nobody is attached"),
            "the reason names the real problem: {text:?}"
        );
        assert!(
            text.contains("cancelled"),
            "the wording says the prompt was cancelled: {text:?}"
        );
        let outcome = run_ghost_remote(
            &reg,
            owner.clone(),
            HostId::Named("e2e-host".into()),
            "echo AFTER",
            "c2",
            spawn_in_process_host,
        )
        .await;
        let (after, after_exit) = (outcome.text, outcome.exit_code);
        assert_eq!(after_exit, 0, "the shell is still usable: {after:?}");
        assert!(
            after.contains("AFTER"),
            "the next command ran in the same shell: {after:?}"
        );
    }

    /// Live: a ghost's command runs on the configured host `pinky` through a
    /// real `ssh` PTY shell opened with `-o BatchMode=yes`, and the shell is
    /// closed when the ghost ends. Needs `pinky` reachable over ssh.
    #[tokio::test]
    #[ignore = "requires the configured host `pinky` reachable over ssh"]
    async fn a_ghost_command_runs_on_pinky_over_a_batchmode_shell() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let owner = Owner::Ghost("g1".into());
        let spawn_pinky = |id: crate::shell::ShellId| async move {
            let control = crate::config::ssh_dir();
            std::fs::create_dir_all(&control)
                .with_context(|| format!("creating {}", control.display()))?;
            let entry = crate::config::HostEntry {
                ssh: "pinky".into(),
                ..Default::default()
            };
            let argv = crate::host::ghost_ssh_argv(&entry, &control);
            let program = crate::shell::which_ssh()?;
            let dir = tempfile::tempdir().context("tempdir for cast")?;
            let cast = dir.path().join(format!("{}.cast", id.as_str()));
            let backend =
                crate::shell::PtyBackend::spawn(&program, &argv, ROWS, COLS, 100, &cast, 0)
                    .context("spawning ssh to pinky")?;
            let lock = crate::daemon::instance::InstanceLock::acquire(&crate::shell::lock_path(
                id.as_str(),
            ))
            .context("holding the per-id instance lock")?;
            let socket = socket_path(id.as_str());
            let listener = crate::shell::bind(&socket)
                .await
                .context("binding the in-process host's socket")?;
            tokio::spawn(crate::shell::serve(
                listener,
                std::sync::Arc::clone(&backend),
            ));
            std::mem::forget(lock);
            std::mem::forget(dir);
            Ok(())
        };
        let started = std::time::Instant::now();
        let outcome = run_ghost_remote(
            &reg,
            owner.clone(),
            HostId::Named("pinky".into()),
            "hostname",
            "c1",
            spawn_pinky,
        )
        .await;
        let (text, exit_code) = (outcome.text, outcome.exit_code);
        println!(
            "pinky `hostname`: {:?} (exit {exit_code})",
            started.elapsed()
        );
        assert_eq!(exit_code, 0, "hostname ran on pinky: {text:?}");
        assert!(text.contains("pinky"), "pinky answered: {text:?}");
        let started = std::time::Instant::now();
        let outcome = run_ghost_remote(
            &reg,
            owner.clone(),
            HostId::Named("pinky".into()),
            "sudo -k",
            "c2",
            spawn_pinky,
        )
        .await;
        let (_, sudo_exit) = (outcome.text, outcome.exit_code);
        println!(
            "pinky `sudo -k`: {:?} (exit {sudo_exit})",
            started.elapsed()
        );
        assert_eq!(sudo_exit, 0, "sudo -k ran: exit {sudo_exit}");
        let started = std::time::Instant::now();
        let closed = crate::daemon::executor::knowledge::close_owner_shells(
            &reg,
            &owner,
            std::time::Duration::from_secs(5),
        )
        .await;
        println!("pinky close: {:?} ({closed:?})", started.elapsed());
        assert_eq!(closed.len(), 1, "the ghost's one shell closed: {closed:?}");
        let mut exited = false;
        for _ in 0..40 {
            let state = status(
                &socket_path(closed[0].0.as_str()),
                std::time::Duration::from_millis(100),
            )
            .await;
            exited = matches!(state, Ok(ShellResponse::Exited { .. }))
                || matches!(&state,
                    Ok(ShellResponse::Status { state, .. }) if *state == ShellState::Exited);
            if exited {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(exited, "the closed shell reports Exited within 2 s");
    }
}
