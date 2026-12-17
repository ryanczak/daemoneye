//! Opening a PTY shell inside a **fresh** sbx sandbox built from a named
//! profile (M50 phase 02a). The engine behind phase 03's
//! `open_shell(sandbox, …)`: every refusal happens before any `sbx` call,
//! the sandbox is minted for this shell alone (`de-shell-<hex>`), and a
//! failed open never leaves a sandbox behind.

use crate::ai::mask_sensitive;
use crate::daemon::executor::client::ToolClient;
use crate::ipc::{Request, Response};
use crate::shell::{Owner, SbxRunner, ShellId, ShellRegistry};
use crate::util::UnpoisonExt;

#[path = "sandbox_run.rs"]
mod run;
pub use run::{SandboxRunReport, run_in_sandbox};

/// The reply a chat user gave to the sandbox-shell prompt (M50 03a).
#[derive(Debug, PartialEq)]
pub enum SandboxShellReply {
    Approved,
    Declined,
    /// A typed message: the open is declined and the turn redirected.
    Redirect(String),
}

/// Ask before opening a sandbox shell: send `SandboxShellPrompt` with the
/// panel's (masked) lines and read one reply under `USER_PROMPT_TIMEOUT`.
/// EOF ends the turn, as every approval read does; a timeout, a reply for
/// another prompt's id, another request kind or an unparseable line is a
/// decline, never an approval.
pub async fn ask_sandbox_shell<C: ToolClient>(
    call_id: &str,
    profile: &str,
    lines: Vec<String>,
    command: Option<&str>,
    action: Option<&str>,
    client: &mut C,
) -> anyhow::Result<SandboxShellReply> {
    let masked: Vec<String> = lines.into_iter().map(|l| mask_sensitive(&l)).collect();
    client
        .send(Response::SandboxShellPrompt {
            id: call_id.to_string(),
            profile: profile.to_string(),
            lines: masked,
            command: command.map(mask_sensitive),
            action: action.map(mask_sensitive),
        })
        .await?;
    let mut line = Vec::new();
    let read_result =
        tokio::time::timeout(super::USER_PROMPT_TIMEOUT, client.read_reply(&mut line)).await;
    match read_result {
        Ok(Ok(0)) => Err(anyhow::anyhow!("EOF")),
        Ok(Ok(_)) => Ok(parse_sandbox_shell_reply(call_id, &line)),
        _ => Ok(SandboxShellReply::Declined),
    }
}

/// The reply line to prompt `id`. A reply for another prompt, a reply of
/// another kind and an unparseable line are all declines, never approvals.
fn parse_sandbox_shell_reply(id: &str, line: &[u8]) -> SandboxShellReply {
    match serde_json::from_slice::<Request>(line) {
        Ok(Request::SandboxShellResponse {
            id: resp_id,
            approved,
            user_message,
        }) if resp_id == id => match user_message {
            Some(text) => SandboxShellReply::Redirect(text),
            None if approved => SandboxShellReply::Approved,
            None => SandboxShellReply::Declined,
        },
        _ => SandboxShellReply::Declined,
    }
}

/// What an open made: the shell, the sandbox it runs in, and the profile and
/// workload the sandbox was built from.
#[derive(Debug, Clone)]
pub struct SandboxShell {
    pub shell_id: ShellId,
    pub sandbox: String,
    pub profile: String,
    pub workload: String,
    /// The profile has `keep = true`, so the sandbox is the profile's
    /// long-lived `de-shell-keep-<profile>` (M50 11b).
    pub kept: bool,
    /// The kept sandbox already existed — a previous shell or daemon left
    /// it, and this open adopted it instead of creating.
    pub reused: bool,
    /// The profile's `clone` value as written, when the profile takes a
    /// clone: the agent works on an in-sandbox clone of that host Git
    /// repository (M50 12a), and the user fetches its commits with a
    /// `git fetch sandbox-<n>` before removing the sandbox.
    pub clone: Option<String>,
}

/// The sbx profile name that means "run unsandboxed on the daemon host".
/// Never a sandbox profile, so a sandbox shell refuses it.
const HOST_PROFILE: &str = "host";

/// True when some shell record in `records` still names `name`'s sandbox:
/// the record's `sandbox` equals `name`, the record is not stamped exited,
/// and `alive(id)` is true. `records` are `(id, sandbox, exited_unix)`
/// tuples, snapshotted from the registry by the caller so this stays a pure
/// function. "Live" covers `close_shell` (which stamps the record exited
/// when it sees the host go), an owner's shells being closed, and a shell
/// whose host died on its own — the flock probe is the liveness oracle.
pub fn shell_sandbox_in_use(
    records: &[(ShellId, Option<String>, Option<u64>)],
    name: &str,
    alive: &dyn Fn(&ShellId) -> bool,
) -> bool {
    records.iter().any(|(id, sandbox, exited)| {
        sandbox.as_deref() == Some(name) && exited.is_none() && alive(id)
    })
}

/// One sandbox the reaper tore down, for the caller's log event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReapedShellSandbox {
    pub name: String,
    pub teardown: super::sbx_lifecycle::Teardown,
}

/// One reaper pass over the `de-shell-*` names in `created`. The candidates
/// are picked first, then each is re-checked under the lifecycle lock
/// immediately before its teardown — the `in_use` probe takes the shell
/// registry's lock in production, so the registry lock and the state's
/// mutexes are never held together (the same shape as the chat reaper).
/// The egress log is read **before** `rm`, because it survives `rm` and
/// accumulates across sandboxes that reuse a name. Returns one
/// [`ReapedShellSandbox`] per teardown that ran, in sorted order.
pub async fn reap_shell_sandboxes_in(
    sandboxes: &super::ghost_sandbox::SandboxState,
    run: &SbxRunner,
    in_use: &(dyn Fn(&str) -> bool + Send + Sync),
) -> Vec<ReapedShellSandbox> {
    let mut candidates: Vec<String> = {
        let created = sandboxes.created.lock().unwrap_or_log();
        created
            .iter()
            .filter(|name| crate::shell::sbx::is_shell_sandbox(name))
            .cloned()
            .collect()
    };
    candidates.sort();
    let mut reaped = Vec::with_capacity(candidates.len());
    for name in candidates {
        let _lifecycle = sandboxes.lifecycle.lock().await;
        if in_use(&name) {
            continue;
        }
        super::ghost_sandbox::record_egress(sandboxes, run, &name).await;
        let teardown = super::ghost_sandbox::forget_and_teardown(sandboxes, run, &name).await;
        crate::daemon::utils::log_event(
            "shell_sandbox_teardown",
            serde_json::json!({ "sandbox": name, "outcome": format!("{:?}", teardown) }),
        );
        reaped.push(ReapedShellSandbox { name, teardown });
    }
    reaped
}

/// The production form: each `in_use` call snapshots the registry records
/// with `with_shells` at that moment, releases the registry lock, and then
/// probes each shell host's flock. The snapshot is taken inside the closure,
/// so the re-check under the lifecycle lock sees a shell that registered
/// while the reaper waited for it. Registry and state locks are never held
/// together.
pub async fn reap_shell_sandboxes(
    sandboxes: &super::ghost_sandbox::SandboxState,
    run: &SbxRunner,
    reg: &ShellRegistry,
) -> Vec<ReapedShellSandbox> {
    reap_shell_sandboxes_in(sandboxes, run, &|name: &str| {
        let records: Vec<(ShellId, Option<String>, Option<u64>)> =
            crate::shell::with_shells(reg, |store| {
                store
                    .values()
                    .map(|r| (r.id.clone(), r.sandbox.clone(), r.exited_unix))
                    .collect()
            });
        shell_sandbox_in_use(&records, name, &|id| {
            crate::shell::host_is_alive(&crate::shell::lock_path(id.as_str()))
        })
    })
    .await
}

/// Every refusal a sandbox shell can give before the user is asked: the
/// sandbox off, the `host` profile, an unknown profile, an agent that is not
/// one of sbx's built-ins, and — last — a cloud profile. `None` means the
/// open may go on to the prompt. The wording is the engine's own refusal
/// wording, unchanged, so a sentence names the same reason whichever path
/// produced it.
pub fn sandbox_shell_refusal(
    cfg: &crate::config::SandboxConfig,
    profile: &str,
    agent: Option<&str>,
) -> Option<String> {
    if !cfg.enabled {
        return Some(
            "sandbox unavailable: [sandbox] enabled = false, and sandbox \
                    shells need the sandbox on"
                .to_string(),
        );
    }
    if profile == HOST_PROFILE {
        return Some(format!(
            "sandbox unavailable: profile {HOST_PROFILE} means running unsandboxed \
             on the daemon host, and a sandbox shell needs a sandbox"
        ));
    }
    if profile != "default" && !cfg.profile.contains_key(profile) {
        let mut names: Vec<&str> = cfg.profile.keys().map(String::as_str).collect();
        names.sort_unstable();
        let listed = if names.is_empty() {
            "(none)".to_string()
        } else {
            names.join(", ")
        };
        return Some(format!(
            "sandbox unavailable: profile {profile:?} is not configured (configured \
             profiles: {listed}), and a sandbox shell runs from a named profile"
        ));
    }
    if let Some(agent) = agent
        && !crate::shell::sbx::is_builtin_agent(agent)
    {
        return Some(format!(
            "sandbox unavailable: agent {agent:?} is not one of sbx's built-in \
             agents (available: {})",
            crate::shell::sbx::BUILTIN_AGENTS.join(", ")
        ));
    }
    let resolved = super::sbx_lifecycle::profile_for(cfg, Some(profile));
    if crate::daemon::executor::sbx::cloud_plan(&resolved).is_ok_and(|p| p.is_some()) {
        return Some(format!(
            "sandbox unavailable: profile {profile:?} is a cloud profile, and \
             sandbox shells run locally"
        ));
    }
    None
}

/// Reuse a kept sandbox when sbx lists one of that name, in any status: the
/// name is adopted into `created`, so `ensure_sandbox` answers at once and
/// the sandbox keeps its files. Runs under the lifecycle lock the caller
/// already holds — it must not take that lock again, because it is a
/// `tokio` mutex and is not re-entrant. `Ok(false)` means nothing is
/// listed: the caller creates it as today.
pub async fn reuse_kept(
    sandboxes: &super::ghost_sandbox::SandboxState,
    run: &SbxRunner,
    name: &str,
) -> Result<bool, String> {
    if let Err(r) = super::sbx_lifecycle::preflight(run).await {
        return Err(crate::shell::sbx::describe_unavailable(&r));
    }
    let listed = run(crate::shell::sbx::ls_args()).await;
    if listed.code.is_none() {
        return Err("sandbox unavailable: sbx ls failed".to_string());
    }
    if listed.code != Some(0) {
        return Err(format!(
            "sandbox unavailable: sbx ls failed: {}",
            listed.stderr.trim()
        ));
    }
    let Some(rows) = crate::shell::sbx::parse_ls_json(&listed.stdout) else {
        return Err("sandbox unavailable: unrecognised sbx ls output".to_string());
    };
    if rows.iter().any(|row| row.name == name) {
        super::ghost_sandbox::adopt_created(sandboxes, name);
        return Ok(true);
    }
    Ok(false)
}

/// The result's kept note, appended to `Opened shell …`: one line naming the
/// kept sandbox, what it keeps, and how to remove it. `None` for a profile
/// without `keep`. Pure.
pub fn kept_note(shell: &SandboxShell) -> Option<String> {
    if !shell.kept {
        return None;
    }
    if shell.reused {
        Some(format!(
            "Reused the kept sandbox {}: it keeps its files, is stopped when no shell uses it, \
             and picks up no profile change until it is removed with `sbx rm {}`.",
            shell.sandbox, shell.sandbox
        ))
    } else {
        Some(format!(
            "The sandbox {} is kept: it is stopped when no shell uses it, and the next sandbox \
             shell of profile {} reuses it; remove it with `sbx rm {}`.",
            shell.sandbox, shell.profile, shell.sandbox
        ))
    }
    .map(|note| match &shell.clone {
        Some(clone) => format!(
            "{note} The agent works on a clone of {clone}: fetch its commits with \
             `git -C {clone} fetch sandbox-<n>` before removing the sandbox."
        ),
        None => note,
    })
}

/// Open a PTY shell in a fresh sandbox built from `profile`, with `agent` (an
/// sbx built-in agent) as the sandbox's workload when given. Generic over the
/// spawn, which takes the shell id and the sandbox name; production passes
/// `spawn_sbx_host`, tests serve the id's socket in-process.
///
/// Every refusal is an `Err` naming the reason, decided before any `sbx`
/// call. Once the sandbox exists, a failure at any later step (the spawn,
/// the ready wait, a registry cap) tears the sandbox down and removes the
/// shell record: a failed open never leaves a sandbox behind.
#[allow(clippy::too_many_arguments)]
pub async fn open_sandbox_shell_with<F, Fut>(
    sandboxes: &super::ghost_sandbox::SandboxState,
    run: &SbxRunner,
    cfg: &crate::config::SandboxConfig,
    reg: &ShellRegistry,
    owner: Owner,
    max_per_owner: u32,
    profile: &str,
    agent: Option<&str>,
    _rows: u16,
    _cols: u16,
    spawn: F,
) -> Result<SandboxShell, String>
where
    F: FnOnce(ShellId, String) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    if let Some(refusal) = sandbox_shell_refusal(cfg, profile, agent) {
        return Err(refusal);
    }

    // A kept profile's sandbox is `de-shell-keep-<profile>`: one long-lived
    // sandbox per profile, reused across shells and daemon restarts. Any
    // other profile mints a fresh unique name, never derived from the shell
    // id: shell ids are reused across daemon restarts, and a restart that
    // reuses `s2` must not adopt this sandbox.
    let keep = super::sbx_lifecycle::profile_for(cfg, Some(profile)).keep;
    let clone = super::sbx_lifecycle::profile_for(cfg, Some(profile)).clone;
    let id = if keep {
        format!("keep-{profile}")
    } else {
        uuid::Uuid::new_v4().simple().to_string()[..12].to_string()
    };
    // `sandbox_name` adds the `de-shell-` prefix itself.
    let sandbox = crate::shell::sbx::sandbox_name(crate::shell::sbx::SandboxKind::Shell, &id);

    // The lifecycle lock spans the create-and-register so a reaper pass
    // running between the create and the record's registration can never see
    // a `de-shell-*` name with no shell and tear it down. Refusals above stay
    // lock-free.
    let _lifecycle = sandboxes.lifecycle.lock().await;

    // A kept sandbox that survives a previous shell or daemon is adopted
    // into `created` here, so `ensure_sandbox` answers at once: no secret
    // set, no create. A listed name in any status is reused; sbx starts a
    // stopped sandbox itself on the first exec.
    let reused = if keep {
        reuse_kept(sandboxes, run, &sandbox).await?
    } else {
        false
    };

    let workload = agent
        .map(str::to_string)
        .unwrap_or_else(|| super::sbx_lifecycle::profile_for(cfg, Some(profile)).kit);

    super::ghost_sandbox::ensure_sandbox(
        sandboxes,
        run,
        cfg,
        crate::shell::sbx::SandboxKind::Shell,
        &id,
        if profile == "default" {
            None
        } else {
            Some(profile)
        },
        agent,
    )
    .await?;

    let shell_id = match crate::shell::spawn_for_in_sandbox(
        reg,
        owner,
        max_per_owner,
        sandbox.clone(),
        false,
        |id| spawn(id, sandbox.clone()),
    )
    .await
    {
        Ok(id) => {
            // The record and the sidecar must agree on the profile: the
            // sidecar is what survives a daemon restart, the record is what
            // the listings read.
            crate::shell::with_shells(reg, |store| {
                if let Some(record) = store.get_mut(id.as_str()) {
                    record.profile = Some(profile.to_string());
                }
            });
            id
        }
        Err(e) => {
            super::ghost_sandbox::forget_and_teardown(sandboxes, run, &sandbox).await;
            return Err(format!(
                "sandbox unavailable: opening the shell failed: {e:#}"
            ));
        }
    };
    let socket = crate::shell::socket_path(shell_id.as_str());
    if let Err(e) = crate::shell::await_ready(
        &socket,
        std::time::Instant::now() + super::shell_exec::SHELL_READY_TIMEOUT,
    )
    .await
    {
        crate::shell::with_shells(reg, |store| {
            store.remove(shell_id.as_str());
        });
        super::ghost_sandbox::forget_and_teardown(sandboxes, run, &sandbox).await;
        return Err(format!(
            "sandbox unavailable: shell {} never became ready within {:?}: {e:#}",
            shell_id.as_str(),
            super::shell_exec::SHELL_READY_TIMEOUT
        ));
    }
    Ok(SandboxShell {
        shell_id,
        sandbox,
        profile: profile.to_string(),
        workload,
        kept: keep,
        reused,
        clone,
    })
}

/// The production open: spawns the detached `daemoneye shell-host` whose
/// child is `sbx exec -it <sandbox> bash`.
#[allow(clippy::too_many_arguments)]
pub async fn open_sandbox_shell(
    sandboxes: &super::ghost_sandbox::SandboxState,
    run: &SbxRunner,
    cfg: &crate::config::SandboxConfig,
    reg: &ShellRegistry,
    owner: Owner,
    max_per_owner: u32,
    profile: &str,
    agent: Option<&str>,
    rows: u16,
    cols: u16,
) -> Result<SandboxShell, String> {
    open_sandbox_shell_with(
        sandboxes,
        run,
        cfg,
        reg,
        owner,
        max_per_owner,
        profile,
        agent,
        rows,
        cols,
        |id, sandbox| async move {
            let exec = crate::shell::sbx::ExecOpts::for_profile_name(cfg, Some(profile));
            crate::shell::spawn_sbx_host(id, &sandbox, Some(profile), &exec, rows, cols).await
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::executor::ghost_sandbox::test_support::{
        CreatedSet, fake, ok_run, push_ready, spawn_in_process_host,
    };
    use crate::shell::with_shells;

    pub(super) fn shell_profile() -> crate::config::SandboxProfile {
        crate::config::SandboxProfile {
            kit: "shell-kit".to_string(),
            mixins: vec!["extra-kit".to_string()],
            ..Default::default()
        }
    }

    pub(super) fn profiled_config(
        profile: &str,
        p: crate::config::SandboxProfile,
    ) -> crate::config::SandboxConfig {
        let mut cfg = crate::daemon::executor::ghost_sandbox::test_support::enabled_sbx();
        cfg.profile.insert(profile.to_string(), p);
        cfg
    }

    async fn refuse_records_nothing(
        cfg: &crate::config::SandboxConfig,
        profile: &str,
        agent: Option<&str>,
        why: &str,
    ) -> String {
        let (_guard, _dir) = crate::test_home();
        let (runner, calls, _canned) = fake();
        let reg = ShellRegistry::default();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();

        let got = open_sandbox_shell_with(
            &sandboxes,
            &runner,
            cfg,
            &reg,
            Owner::User,
            5,
            profile,
            agent,
            24,
            80,
            |id, _sandbox| async move { spawn_in_process_host(id).await },
        )
        .await;

        let err = got.expect_err(why);
        assert!(
            err.starts_with("sandbox unavailable:"),
            "{why}: a refusal starts with the operator prefix: {err}"
        );
        assert!(
            calls.lock().unwrap().is_empty(),
            "{why}: a refusal makes no sbx call: {:?}",
            calls.lock().unwrap()
        );
        err
    }

    #[tokio::test]
    async fn open_refuses_before_any_sbx_call() {
        let disabled = crate::daemon::executor::ghost_sandbox::test_support::sbx_config(false);
        let err = refuse_records_nothing(&disabled, "default", None, "the sandbox is off").await;
        assert!(
            err.contains("enabled = false"),
            "the disabled refusal names the flag: {err}"
        );

        let cfg = crate::daemon::executor::ghost_sandbox::test_support::enabled_sbx();
        let err =
            refuse_records_nothing(&cfg, "host", None, "the host profile is not a sandbox").await;
        assert!(
            err.contains("host"),
            "the host refusal names the profile: {err}"
        );

        let cfg = profiled_config("researcher", shell_profile());
        let err = refuse_records_nothing(&cfg, "nope", None, "an unknown profile is refused").await;
        assert!(
            err.contains("nope"),
            "the unknown-profile refusal names the profile: {err}"
        );

        let err =
            refuse_records_nothing(&cfg, "researcher", Some("vim"), "a non-agent is refused").await;
        assert!(
            err.contains("claude"),
            "the agent refusal lists the built-in agents: {err}"
        );
    }

    /// The cloud refusal is the last of the five pre-prompt refusals: an
    /// unknown profile is refused with the unknown-profile sentence before
    /// the cloud check is reached, and a configured cloud profile is refused
    /// with the cloud sentence — the exact one the dispatch arm wraps in
    /// `Error: ` before the user is asked.
    #[test]
    fn sandbox_shell_refusal_names_a_cloud_profile_last() {
        let mut cfg = crate::daemon::executor::ghost_sandbox::test_support::enabled_sbx();
        cfg.profile.insert(
            "cloudy".into(),
            crate::config::SandboxProfile {
                cloud: Some(crate::config::CloudProfile {
                    ttl: crate::config::ConfigDuration::from_secs(1800),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        assert_eq!(
            sandbox_shell_refusal(&cfg, "cloudy", None),
            Some(
                "sandbox unavailable: profile \"cloudy\" is a cloud profile, \
                 and sandbox shells run locally"
                    .to_string()
            ),
            "a cloud profile is refused with the exact sentence"
        );
        assert!(
            sandbox_shell_refusal(&cfg, "nope", None)
                .expect("an unknown profile is refused")
                .contains("is not configured"),
            "an unknown profile gets the unknown-profile sentence, not the cloud one"
        );
        assert_eq!(
            sandbox_shell_refusal(&cfg, "default", Some("claude")),
            None,
            "everything valid means the open goes on to the prompt"
        );
    }

    #[tokio::test]
    async fn a_minted_sandbox_name_is_de_shell_and_twelve_hex() {
        let (_guard, _dir) = crate::test_home();
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run("")); // the create
        let cfg = profiled_config("researcher", shell_profile());
        let reg = ShellRegistry::default();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();

        let got = open_sandbox_shell_with(
            &sandboxes,
            &runner,
            &cfg,
            &reg,
            Owner::User,
            5,
            "researcher",
            None,
            24,
            80,
            |id, _sandbox| async move { spawn_in_process_host(id).await },
        )
        .await
        .expect("the open creates the sandbox and the shell");

        let hex = got
            .sandbox
            .strip_prefix("de-shell-")
            .unwrap_or_else(|| panic!("the name starts de-shell-: {}", got.sandbox));
        assert_eq!(
            hex.len(),
            12,
            "exactly 12 characters follow the prefix: {}",
            got.sandbox
        );
        assert!(
            hex.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')),
            "every character after the prefix is lowercase hex: {}",
            got.sandbox
        );
        let create = calls
            .lock()
            .unwrap()
            .iter()
            .find(|argv| argv.first().map(String::as_str) == Some("create"))
            .expect("a create ran")
            .clone();
        assert!(
            create.iter().any(|a| a == &got.sandbox),
            "the create names the minted sandbox: {create:?}"
        );

        let _ = crate::daemon::executor::ghost_sandbox::forget_and_teardown(
            &sandboxes,
            &runner,
            &got.sandbox,
        )
        .await;
    }

    #[tokio::test]
    async fn open_creates_the_sandbox_and_registers_a_sandbox_shell() {
        let (_guard, _dir) = crate::test_home();
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run("")); // the create
        let cfg = profiled_config("researcher", shell_profile());
        let reg = ShellRegistry::default();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();

        let got = open_sandbox_shell_with(
            &sandboxes,
            &runner,
            &cfg,
            &reg,
            Owner::User,
            5,
            "researcher",
            None,
            24,
            80,
            |id, _sandbox| async move { spawn_in_process_host(id).await },
        )
        .await
        .expect("the open creates the sandbox and the shell");

        assert!(
            got.sandbox.starts_with("de-shell-"),
            "the sandbox name is a de-shell-* name: {}",
            got.sandbox
        );
        let (record, count) = with_shells(&reg, |store| {
            let record = store
                .get(got.shell_id.as_str())
                .map(|r| (r.sandbox.clone(), r.dedicated));
            (record, store.len())
        });
        let (sandbox_of, dedicated) = record.expect("the shell's record is registered");
        assert_eq!(count, 1, "exactly one shell is registered");
        assert_eq!(
            sandbox_of,
            Some(got.sandbox.clone()),
            "the record names the sandbox it runs in"
        );
        assert!(!dedicated, "a sandbox shell is not dedicated");

        let create = calls
            .lock()
            .unwrap()
            .iter()
            .find(|argv| argv.first().map(String::as_str) == Some("create"))
            .expect("a create ran")
            .clone();
        assert_eq!(
            create.last().map(String::as_str),
            Some("shell-kit"),
            "the profile's kit is the workload: {create:?}"
        );

        let _ = crate::daemon::executor::ghost_sandbox::forget_and_teardown(
            &sandboxes,
            &runner,
            &got.sandbox,
        )
        .await;
    }

    #[tokio::test]
    async fn open_with_an_agent_uses_it_as_the_workload() {
        let (_guard, _dir) = crate::test_home();
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run("")); // the create
        let cfg = profiled_config("researcher", shell_profile());
        let reg = ShellRegistry::default();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();

        let got = open_sandbox_shell_with(
            &sandboxes,
            &runner,
            &cfg,
            &reg,
            Owner::User,
            5,
            "researcher",
            Some("claude"),
            24,
            80,
            |id, _sandbox| async move { spawn_in_process_host(id).await },
        )
        .await
        .expect("the open creates the sandbox and the shell");

        let create = calls
            .lock()
            .unwrap()
            .iter()
            .find(|argv| argv.first().map(String::as_str) == Some("create"))
            .expect("a create ran")
            .clone();
        assert_eq!(
            create.last().map(String::as_str),
            Some("claude"),
            "the agent is the create's workload: {create:?}"
        );
        assert_eq!(got.workload, "claude", "the result names the workload");

        let _ = crate::daemon::executor::ghost_sandbox::forget_and_teardown(
            &sandboxes,
            &runner,
            &got.sandbox,
        )
        .await;
    }

    #[tokio::test]
    async fn a_failed_spawn_tears_the_sandbox_down() {
        let (_guard, _dir) = crate::test_home();
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run("")); // the create
        let cfg = profiled_config("researcher", shell_profile());
        let reg = ShellRegistry::default();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();

        let got: Result<SandboxShell, String> = open_sandbox_shell_with(
            &sandboxes,
            &runner,
            &cfg,
            &reg,
            Owner::User,
            5,
            "researcher",
            None,
            24,
            80,
            |_id, _sandbox| async move { Err(anyhow::anyhow!("the host never started")) },
        )
        .await;

        let err = got.expect_err("a failed spawn must fail the open");
        assert!(
            err.starts_with("sandbox unavailable:"),
            "the failure is operator-facing: {err}"
        );
        let recorded = calls.lock().unwrap().clone();
        let create_at = recorded
            .iter()
            .position(|argv| argv.first().map(String::as_str) == Some("create"))
            .expect("a create ran");
        let rm_at = recorded
            .iter()
            .position(|argv| argv.first().map(String::as_str) == Some("rm"))
            .expect("the teardown ran an rm");
        assert!(rm_at > create_at, "the rm follows the create: {recorded:?}");
        let sandbox = recorded[create_at]
            .iter()
            .position(|a| a.starts_with("de-shell-"))
            .map(|i| recorded[create_at][i].clone())
            .expect("the create names the de-shell-* sandbox");
        assert_eq!(
            recorded[rm_at].last().map(String::as_str),
            Some(sandbox.as_str()),
            "the rm removes the minted sandbox: {:?}",
            recorded[rm_at]
        );
        assert!(
            !crate::daemon::executor::ghost_sandbox::is_created(&sandboxes, &sandbox),
            "the torn-down sandbox is out of the created set"
        );
        assert_eq!(
            with_shells(&reg, |store| store.len()),
            0,
            "no shell record is left behind"
        );
        let _guard = CreatedSet::from_name(&sandbox);
        let _ = sandbox;
    }

    #[test]
    fn a_shell_sandbox_is_in_use_only_with_a_live_unexited_shell() {
        use crate::shell::ShellId;
        let name = "de-shell-aaaaaaaaaaaa";
        let other = "de-shell-bbbbbbbbbbbb";
        let id = ShellId::from_index(1);
        let id2 = ShellId::from_index(2);
        let live = |_: &ShellId| true;
        let dead = |_: &ShellId| false;

        let records = vec![(id.clone(), Some(name.to_string()), None)];
        assert!(
            shell_sandbox_in_use(&records, name, &live),
            "a live unexited shell naming the sandbox holds it"
        );

        let exited = vec![(id.clone(), Some(name.to_string()), Some(1))];
        assert!(
            !shell_sandbox_in_use(&exited, name, &live),
            "a shell stamped exited no longer holds its sandbox"
        );

        let dead_host = vec![(id.clone(), Some(name.to_string()), None)];
        assert!(
            !shell_sandbox_in_use(&dead_host, name, &dead),
            "a shell whose host is dead does not hold its sandbox"
        );

        let only_other = vec![(id2, Some(other.to_string()), None)];
        assert!(
            !shell_sandbox_in_use(&only_other, name, &live),
            "a shell naming another sandbox does not hold this one"
        );
    }

    #[tokio::test]
    async fn reap_tears_down_only_unused_shell_sandboxes() {
        let (_home, _dir) = crate::test_home();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        for name in [
            "de-shell-aaaaaaaaaaaa",
            "de-shell-bbbbbbbbbbbb",
            "de-chat-x",
        ] {
            crate::daemon::executor::ghost_sandbox::adopt_created(&sandboxes, name);
        }
        let (runner, calls, _canned) = fake();
        let in_use = |name: &str| name == "de-shell-bbbbbbbbbbbb";

        let got = reap_shell_sandboxes_in(&sandboxes, &runner, &in_use).await;

        assert_eq!(
            got,
            vec![ReapedShellSandbox {
                name: "de-shell-aaaaaaaaaaaa".to_string(),
                teardown: crate::daemon::executor::sbx_lifecycle::Teardown::Removed,
            }],
            "only the unused shell sandbox is torn down"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                crate::shell::sbx::policy_log_args("de-shell-aaaaaaaaaaaa"),
                crate::shell::sbx::rm_args(&["de-shell-aaaaaaaaaaaa".to_string()]),
            ],
            "the egress log is read first, then the sandbox is force-removed"
        );
        let created = sandboxes.created.lock().unwrap();
        let mut kept: Vec<String> = created.iter().cloned().collect();
        kept.sort();
        assert_eq!(
            kept,
            vec!["de-chat-x".to_string(), "de-shell-bbbbbbbbbbbb".to_string()],
            "the in-use sandbox and the chat sandbox keep their created entries"
        );
    }

    #[tokio::test]
    async fn the_reaper_keeps_a_sandbox_whose_shell_registered_while_it_waited() {
        let (_home, _dir) = crate::test_home();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        let name = "de-shell-dddddddddddd";
        // As `ensure_sandbox` leaves it: the name is created, no shell yet.
        crate::daemon::executor::ghost_sandbox::adopt_created(&sandboxes, name);
        let reg = ShellRegistry::default();
        let (runner, calls, _canned) = fake();
        // The open holds the lifecycle lock across create-and-register.
        let open_guard = sandboxes.lifecycle.lock().await;

        let (got, registered) =
            tokio::join!(reap_shell_sandboxes(&sandboxes, &runner, &reg), async {
                // The reaper is polled first: it picks its candidates and
                // waits on the lock. Then the open registers its shell.
                tokio::task::yield_now().await;
                let id = crate::shell::spawn_for_in_sandbox(
                    &reg,
                    Owner::User,
                    5,
                    name.to_string(),
                    false,
                    |id| async move { spawn_in_process_host(id).await },
                )
                .await;
                drop(open_guard);
                id
            });

        registered.expect("the open registers its shell");
        assert_eq!(
            got,
            Vec::<ReapedShellSandbox>::new(),
            "a sandbox whose shell registered during the wait is kept"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            Vec::<Vec<String>>::new(),
            "no sbx call is made for a sandbox in use"
        );
        assert!(
            crate::daemon::executor::ghost_sandbox::is_created(&sandboxes, name),
            "the sandbox stays in the created set"
        );
    }

    #[tokio::test]
    async fn open_holds_the_lifecycle_lock_across_the_spawn() {
        use std::sync::Arc;
        let (_guard, _dir) = crate::test_home();
        let (runner, _calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run("")); // the create
        let cfg = profiled_config("researcher", shell_profile());
        let reg = ShellRegistry::default();
        let sandboxes = Arc::new(crate::daemon::executor::ghost_sandbox::SandboxState::default());

        let open_state = Arc::clone(&sandboxes);
        let got = open_sandbox_shell_with(
            &sandboxes,
            &runner,
            &cfg,
            &reg,
            Owner::User,
            5,
            "researcher",
            None,
            24,
            80,
            |id, _sandbox| {
                let open_state = Arc::clone(&open_state);
                async move {
                    assert!(
                        open_state.lifecycle.try_lock().is_err(),
                        "the spawn runs while the open holds the lifecycle lock"
                    );
                    spawn_in_process_host(id).await
                }
            },
        )
        .await
        .expect("the open holds the lock across the spawn and still succeeds");

        let _ = crate::daemon::executor::ghost_sandbox::forget_and_teardown(
            &sandboxes,
            &runner,
            &got.sandbox,
        )
        .await;
    }
}

#[cfg(test)]
mod ask_tests {
    use super::parse_sandbox_shell_reply;
    use super::*;
    use crate::daemon::executor::client::StreamClient;
    use std::io::Cursor;

    fn reply(id: &str, approved: bool, msg: Option<&str>) -> Vec<u8> {
        let line = serde_json::to_string(&Request::SandboxShellResponse {
            id: id.to_string(),
            approved,
            user_message: msg.map(str::to_string),
        })
        .expect("reply serialises");
        format!("{line}\n").into_bytes()
    }

    /// One ask round trip through the real `StreamClient` over in-memory
    /// buffers: the sent frame is captured, the canned line is the reply.
    async fn run_ask(
        canned: Vec<u8>,
        lines: Vec<String>,
    ) -> (Vec<Response>, anyhow::Result<SandboxShellReply>) {
        let mut reader = tokio::io::BufReader::new(Cursor::new(canned));
        let mut out: Vec<u8> = Vec::new();
        let mut client = StreamClient::new(&mut out, &mut reader);
        let result = ask_sandbox_shell("c1", "p", lines, None, None, &mut client).await;
        let frames: Vec<Response> = String::from_utf8_lossy(&out)
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        (frames, result)
    }

    #[tokio::test]
    async fn a_run_prompt_masks_its_command() {
        crate::ai::filter::init_masking(&[]);
        let canned = reply("c1", false, None);
        let mut reader = tokio::io::BufReader::new(Cursor::new(canned));
        let mut out: Vec<u8> = Vec::new();
        let mut client = StreamClient::new(&mut out, &mut reader);
        let _ = ask_sandbox_shell(
            "c1",
            "p",
            vec!["profile: p".to_string()],
            Some("echo password=hunter2"),
            None,
            &mut client,
        )
        .await;
        let frames: Vec<Response> = String::from_utf8_lossy(&out)
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        let Some(Response::SandboxShellPrompt { command, .. }) = frames.first() else {
            panic!("expected SandboxShellPrompt, got {frames:?}");
        };
        assert_eq!(
            command,
            &Some(mask_sensitive("echo password=hunter2")),
            "the command goes out masked"
        );
        let sent = command.as_deref().unwrap_or_default();
        assert!(sent.contains("<REDACTED>"), "{sent}");
        assert!(!sent.contains("hunter2"), "{sent}");
    }

    #[tokio::test]
    async fn ask_sandbox_shell_reads_approved_declined_and_redirect() {
        let lines = vec![
            "profile: p".to_string(),
            "secret github (an sbx service secret)".to_string(),
        ];
        let (frames, got) = run_ask(reply("c1", true, None), lines.clone()).await;
        assert_eq!(got.expect("approved"), SandboxShellReply::Approved);
        assert_eq!(frames.len(), 1, "one prompt frame: {frames:?}");
        let Response::SandboxShellPrompt {
            id,
            profile,
            lines: sent,
            ..
        } = &frames[0]
        else {
            panic!("expected SandboxShellPrompt, got {:?}", frames[0]);
        };
        assert_eq!(id, "c1");
        assert_eq!(profile, "p");
        let masked: Vec<String> = lines.iter().map(|l| mask_sensitive(l)).collect();
        assert_eq!(sent, &masked, "the lines go out masked");

        let (_frames, got) = run_ask(reply("c1", false, None), lines.clone()).await;
        assert_eq!(got.expect("declined"), SandboxShellReply::Declined);

        let (_frames, got) =
            run_ask(reply("c1", false, Some("use the default")), lines.clone()).await;
        assert_eq!(
            got.expect("redirect"),
            SandboxShellReply::Redirect("use the default".to_string())
        );

        let (_frames, got) = run_ask(reply("c-other", true, None), lines.clone()).await;
        assert_eq!(
            got.expect("other id declines"),
            SandboxShellReply::Declined,
            "an approval for another prompt is a denial"
        );

        let (_frames, got) = run_ask(b"not json\n".to_vec(), lines.clone()).await;
        assert_eq!(
            got.expect("unparseable declines"),
            SandboxShellReply::Declined
        );

        let (_frames, got) = run_ask(Vec::new(), lines.clone()).await;
        assert!(got.is_err(), "EOF ends the turn with an error");

        let wrong_kind = {
            let line = serde_json::to_string(&Request::TrialResponse {
                id: "c1".to_string(),
                approved: true,
            })
            .expect("serialises");
            format!("{line}\n").into_bytes()
        };
        let (_frames, got) = run_ask(wrong_kind, lines).await;
        assert_eq!(
            got.expect("wrong kind declines"),
            SandboxShellReply::Declined
        );
    }

    #[test]
    fn a_reply_of_another_kind_or_garbage_is_a_decline() {
        let wrong = serde_json::to_vec(&Request::GhostSpawnResponse {
            id: "c1".to_string(),
            approved: true,
        })
        .expect("serialises");
        assert_eq!(
            parse_sandbox_shell_reply("c1", &wrong),
            SandboxShellReply::Declined
        );
        assert_eq!(
            parse_sandbox_shell_reply("c1", b"garbage"),
            SandboxShellReply::Declined
        );
    }
}

#[cfg(test)]
mod profile_tests {
    use super::*;
    use crate::daemon::executor::ghost_sandbox::test_support::{
        fake, ok_run, push_ready, spawn_in_process_host,
    };
    use crate::shell::with_shells;

    /// `open_sandbox_shell_with` with the fake runner and the in-process
    /// host, opened from `profile`, torn down afterwards. The test `HOME`
    /// guard stays alive for the caller: the sidecar lives under it.
    async fn open_from_profile(
        profile: &str,
    ) -> (
        crate::TestHomeGuard,
        tempfile::TempDir,
        crate::shell::ShellRegistry,
        crate::shell::ShellId,
    ) {
        let (guard, dir) = crate::test_home();
        let (runner, _calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run("")); // the create
        let cfg = super::tests::profiled_config(
            profile,
            crate::config::SandboxProfile {
                kit: "shell-kit".to_string(),
                ..Default::default()
            },
        );
        let reg = ShellRegistry::default();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();

        let got = open_sandbox_shell_with(
            &sandboxes,
            &runner,
            &cfg,
            &reg,
            Owner::User,
            5,
            profile,
            None,
            24,
            80,
            |id, _sandbox| async move { spawn_in_process_host(id).await },
        )
        .await
        .expect("the open succeeds");

        let _ = crate::daemon::executor::ghost_sandbox::forget_and_teardown(
            &sandboxes,
            &runner,
            &got.sandbox,
        )
        .await;
        (guard, dir, reg, got.shell_id)
    }

    #[tokio::test]
    async fn an_opened_sandbox_shell_records_its_profile() {
        let (_guard, _home, reg, id) = open_from_profile("researcher").await;

        let profile = with_shells(&reg, |store| {
            store
                .get(id.as_str())
                .expect("the opened shell is registered")
                .profile
                .clone()
        });
        // The sidecar's profile line is written by the production spawn
        // (`spawn_sbx_host`, which needs a real sbx); the sidecar format is
        // pinned by the registry's sidecar tests.
        assert_eq!(profile.as_deref(), Some("researcher"));
    }

    fn kept_profile() -> crate::config::SandboxProfile {
        crate::config::SandboxProfile {
            keep: true,
            ..tests::shell_profile()
        }
    }

    /// The create argv `ensure_sandbox` runs for `de-shell-keep-web` from
    /// the test profile: the same shape the ghost tests pin, with the
    /// profile's kit as the workload.
    fn kept_create_argv() -> Vec<String> {
        crate::daemon::executor::sbx::create_args(
            "de-shell-keep-web",
            &crate::daemon::executor::sbx::NetworkPlan::None,
            &crate::daemon::executor::sbx::CreateShape::Local {
                memory: "1g".to_string(),
                cpus: 2.0,
            },
            "shell-kit",
            &[
                crate::daemon::executor::sbx_lifecycle::resolve_kit_ref(
                    "daemoneye",
                    &crate::config::kits_dir(),
                ),
                crate::daemon::executor::sbx_lifecycle::resolve_kit_ref(
                    "extra-kit",
                    &crate::config::kits_dir(),
                ),
            ],
            &Default::default(),
        )
    }

    #[tokio::test]
    async fn a_kept_profile_reuses_its_listed_sandbox() {
        let (_guard, _dir) = crate::test_home();
        let (runner, calls, canned) = fake();
        // The open's reuse preflight and listing: a healthy preflight, then
        // an ls that lists the kept sandbox as stopped.
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run(
            r#"[{"name": "de-shell-keep-web", "id": "id-keep", "agent": "shell",
                 "status": "stopped", "created_at": "t"}]"#,
        ));
        let cfg = tests::profiled_config("web", kept_profile());
        let reg = ShellRegistry::default();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();

        let got = open_sandbox_shell_with(
            &sandboxes,
            &runner,
            &cfg,
            &reg,
            Owner::User,
            5,
            "web",
            None,
            24,
            80,
            |id, _sandbox| async move { spawn_in_process_host(id).await },
        )
        .await
        .expect("the open reuses the listed kept sandbox");

        assert_eq!(
            (got.sandbox.as_str(), got.kept, got.reused),
            ("de-shell-keep-web", true, true),
            "the kept name, kept, and reused: the listed sandbox was not created"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                crate::daemon::executor::sbx::version_args(),
                crate::daemon::executor::sbx::daemon_status_args(),
                crate::daemon::executor::sbx::ls_args(),
                crate::daemon::executor::sbx::ls_args(),
            ],
            "the reuse preflight and its ls, and no create, no secret set"
        );
        assert!(
            crate::daemon::executor::ghost_sandbox::is_created(&sandboxes, "de-shell-keep-web"),
            "the reused sandbox is adopted into the created set"
        );

        let _ = crate::daemon::executor::ghost_sandbox::forget_and_teardown(
            &sandboxes,
            &runner,
            &got.sandbox,
        )
        .await;
    }

    #[tokio::test]
    async fn a_kept_profile_creates_when_nothing_is_listed() {
        let (_guard, _dir) = crate::test_home();
        let (runner, calls, canned) = fake();
        push_ready(&canned); // the reuse preflight
        canned.lock().unwrap().push(ok_run("[]")); // the reuse ls: empty
        push_ready(&canned); // the create path's own preflight
        canned.lock().unwrap().push(ok_run("")); // the create
        let cfg = tests::profiled_config("web", kept_profile());
        let reg = ShellRegistry::default();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();

        let got = open_sandbox_shell_with(
            &sandboxes,
            &runner,
            &cfg,
            &reg,
            Owner::User,
            5,
            "web",
            None,
            24,
            80,
            |id, _sandbox| async move { spawn_in_process_host(id).await },
        )
        .await
        .expect("the open creates the kept sandbox");

        assert_eq!(
            (got.sandbox.as_str(), got.kept, got.reused),
            ("de-shell-keep-web", true, false),
            "the kept name, kept, and not reused: nothing was listed"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                crate::daemon::executor::sbx::version_args(),
                crate::daemon::executor::sbx::daemon_status_args(),
                crate::daemon::executor::sbx::ls_args(),
                crate::daemon::executor::sbx::ls_args(),
                crate::daemon::executor::sbx::version_args(),
                crate::daemon::executor::sbx::daemon_status_args(),
                crate::daemon::executor::sbx::ls_args(),
                kept_create_argv(),
            ],
            "the reuse preflight and ls, then the create's preflight and the create under the kept name"
        );

        let _ = crate::daemon::executor::ghost_sandbox::forget_and_teardown(
            &sandboxes,
            &runner,
            &got.sandbox,
        )
        .await;
    }

    #[tokio::test]
    async fn the_reaper_stops_a_kept_sandbox_no_shell_uses() {
        let (_home, _dir) = crate::test_home();
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        crate::daemon::executor::ghost_sandbox::adopt_created(&sandboxes, "de-shell-keep-web");
        let (runner, calls, _canned) = fake();
        let in_use = |_name: &str| false;

        let got = reap_shell_sandboxes_in(&sandboxes, &runner, &in_use).await;

        assert_eq!(
            got,
            vec![ReapedShellSandbox {
                name: "de-shell-keep-web".to_string(),
                teardown: crate::daemon::executor::sbx_lifecycle::Teardown::Kept,
            }],
            "the kept sandbox is stopped, never removed"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                crate::shell::sbx::policy_log_args("de-shell-keep-web"),
                crate::shell::sbx::stop_args(&["de-shell-keep-web".to_string()]),
            ],
            "the egress log is read first, then a stop, no rm"
        );
    }

    #[test]
    fn kept_notes_name_the_sandbox() {
        let shell = |kept: bool, reused: bool| SandboxShell {
            shell_id: crate::shell::ShellId::from_index(1),
            sandbox: "de-shell-keep-web".to_string(),
            profile: "web".to_string(),
            workload: "shell-kit".to_string(),
            kept,
            reused,
            clone: None,
        };
        assert_eq!(
            kept_note(&shell(false, false)),
            None,
            "a profile without keep has no note"
        );
        assert_eq!(
            kept_note(&shell(true, true)),
            Some(
                "Reused the kept sandbox de-shell-keep-web: it keeps its files, is stopped when \
                 no shell uses it, and picks up no profile change until it is removed with \
                 `sbx rm de-shell-keep-web`."
                    .to_string()
            ),
            "the reused note names the sandbox and the removal"
        );
        assert_eq!(
            kept_note(&shell(true, false)),
            Some(
                "The sandbox de-shell-keep-web is kept: it is stopped when no shell uses it, and \
                 the next sandbox shell of profile web reuses it; remove it with \
                 `sbx rm de-shell-keep-web`."
                    .to_string()
            ),
            "the new note names the sandbox, the profile and the removal"
        );
    }

    #[test]
    fn kept_notes_name_the_clone() {
        let shell = |kept: bool, reused: bool, clone: Option<&str>| SandboxShell {
            shell_id: crate::shell::ShellId::from_index(1),
            sandbox: "de-shell-keep-web".to_string(),
            profile: "web".to_string(),
            workload: "shell-kit".to_string(),
            kept,
            reused,
            clone: clone.map(str::to_string),
        };
        assert_eq!(
            kept_note(&shell(true, true, Some("~/src/project"))),
            Some(
                "Reused the kept sandbox de-shell-keep-web: it keeps its files, is stopped when \
                 no shell uses it, and picks up no profile change until it is removed with \
                 `sbx rm de-shell-keep-web`. The agent works on a clone of ~/src/project: fetch \
                 its commits with `git -C ~/src/project fetch sandbox-<n>` before removing the \
                 sandbox."
                    .to_string()
            ),
            "the reused note names the clone and the fetch"
        );
        assert_eq!(
            kept_note(&shell(true, false, Some("~/src/project"))),
            Some(
                "The sandbox de-shell-keep-web is kept: it is stopped when no shell uses it, and \
                 the next sandbox shell of profile web reuses it; remove it with \
                 `sbx rm de-shell-keep-web`. The agent works on a clone of ~/src/project: fetch \
                 its commits with `git -C ~/src/project fetch sandbox-<n>` before removing the \
                 sandbox."
                    .to_string()
            ),
            "the new note names the clone and the fetch"
        );
    }
}
