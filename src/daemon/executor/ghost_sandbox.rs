//! A local ghost's commands run in **its own** sbx sandbox: created on the
//! ghost's first command behind a fail-closed preflight, reached through a
//! sandbox shell opened in that sandbox, and torn down when the ghost exits.
//! The created-sandbox set is process-wide, so one ghost run creates at most
//! one sandbox however many turns and commands it has.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::daemon::executor::sbx::{SandboxKind, script_name_is_safe, stage_cp_args};
use crate::shell::{Owner, SbxRunner, ShellRegistry};
use crate::util::UnpoisonExt;

/// The daemon's per-sandbox bookkeeping, held in
/// [`crate::daemon::state::DaemonState::sandboxes`]: the sandboxes this
/// daemon created or adopted, when each chat sandbox was last handed out,
/// and the lock that serialises a chat sandbox's create-and-stamp against
/// the reaper's teardown.
#[derive(Default)]
pub struct SandboxState {
    pub(super) created: std::sync::Mutex<std::collections::HashSet<String>>,
    pub(super) last_used: std::sync::Mutex<std::collections::HashMap<String, u64>>,
    /// The memory each local sandbox this daemon created holds, in bytes,
    /// recorded when its create succeeds and dropped when it is torn down:
    /// the running set the memory budget reads (`sbx_budget`). A sandbox
    /// the daemon holds but never recorded (one adopted at startup) counts
    /// at `[sandbox.limits] memory` instead.
    pub(crate) memory: std::sync::Mutex<std::collections::HashMap<String, u64>>,
    /// The budget gate (`sbx_budget`): taken across check → create →
    /// record on every local create path, so two creates cannot both pass
    /// on the same headroom. Tokio's `Mutex`, because the check sits
    /// between awaits; not the lifecycle lock, which some callers (chat,
    /// sandbox shell) already hold and which is not re-entrant.
    pub(crate) budget: tokio::sync::Mutex<()>,
    pub(super) lifecycle: tokio::sync::Mutex<()>,
    /// The stdin-carrying runner `ensure_sandbox` uses to set a `from_env`
    /// secret: the value goes to sbx on stdin, never in an argv. `None`
    /// means a profile without secrets, or tests that never set one —
    /// production wires `real_stdin_runner(which_sbx()?)` when the resolved
    /// profile declares secrets.
    pub(crate) secret_runner: std::sync::Mutex<Option<crate::shell::SbxStdinRunner>>,
    /// The `sbx` runner a scheduled script job uses. `None` in production,
    /// which wires `real_runner(which_sbx…)`; a test sets a fake, so no test
    /// reaches the real `sbx`, which starts a daemon for each temp `HOME`.
    pub(crate) sbx_runner: std::sync::Mutex<Option<SbxRunner>>,
    /// The trial ghosts (M49 08a), by ghost session id: the trial sandbox
    /// each runs in and the needs it hit (`super::fit_ghost`).
    pub(super) fit_ghosts:
        std::sync::Mutex<std::collections::HashMap<String, super::fit_ghost::FitGhost>>,
    /// The runner a runbook trial starts its ghost with (M49 08b1),
    /// installed by `run_daemon`; `None` in tests and in CLI processes.
    pub(crate) trial_ghost_runner:
        std::sync::Mutex<Option<super::fit_trial_ghost::TrialGhostRunner>>,
    /// The startup-sweep gate (M49 10c): `true` from the moment the daemon
    /// decides to sweep until `startup_sandbox_sweep` finishes, so no
    /// creator makes sandbox state the sweep's snapshot never saw. A fresh
    /// state (every test's) starts open; a daemon with the sandbox off
    /// never closes it.
    startup_gate_closed: std::sync::atomic::AtomicBool,
    /// Wakes the waiters `wait_for_startup_sweep` parks on the gate.
    startup_gate: tokio::sync::Notify,
}

/// How long a sandbox creator waits for the startup sweep before refusing.
pub const STARTUP_SWEEP_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

/// Opens its `SandboxState`'s startup-sweep gate when dropped
/// ([`SandboxState::open_gate_on_drop`]).
pub struct StartupGateGuard(Arc<SandboxState>);

impl Drop for StartupGateGuard {
    fn drop(&mut self) {
        self.0.open_startup_gate();
    }
}

impl SandboxState {
    /// The trial-ghost runner the daemon installed, if any.
    pub fn trial_ghost_runner(&self) -> Option<super::fit_trial_ghost::TrialGhostRunner> {
        self.trial_ghost_runner.lock().unwrap_or_log().clone()
    }

    /// Install the trial-ghost runner `run`.
    pub fn set_trial_ghost_runner(&self, run: super::fit_trial_ghost::TrialGhostRunner) {
        *self.trial_ghost_runner.lock().unwrap_or_log() = Some(run);
    }

    /// The `sbx` runner: the override when one is set, the real `sbx` on
    /// `PATH` otherwise.
    pub(crate) fn sbx_runner(&self) -> SbxRunner {
        if let Some(run) = &*self.sbx_runner.lock().unwrap_or_log() {
            return Arc::clone(run);
        }
        let program = crate::shell::which_sbx().unwrap_or_else(|_| "sbx".to_string());
        crate::shell::real_runner(program)
    }

    /// Install the `sbx` runner override. A test sets a fake here, so no
    /// test reaches the real `sbx`.
    #[cfg(test)]
    pub(crate) fn set_sbx_runner(&self, run: SbxRunner) {
        *self.sbx_runner.lock().unwrap_or_log() = Some(run);
    }

    /// Close the startup-sweep gate: no sandbox creator may make state
    /// until the startup sweep has run.
    pub fn close_startup_gate(&self) {
        self.startup_gate_closed.store(true, Ordering::SeqCst);
    }

    /// Open the startup-sweep gate and wake every waiter.
    pub fn open_startup_gate(&self) {
        self.startup_gate_closed.store(false, Ordering::SeqCst);
        self.startup_gate.notify_waiters();
    }

    /// A guard that opens the startup-sweep gate when it drops: on the
    /// sweep's normal end and on a panic that unwinds it alike, so a sweep
    /// that dies never leaves every sandbox create waiting out its limit.
    pub fn open_gate_on_drop(self: &Arc<Self>) -> StartupGateGuard {
        StartupGateGuard(Arc::clone(self))
    }

    /// Wait at most `limit` for the startup sweep to finish. `Ok` at once
    /// when the gate is already open; `Err` — an operator-facing reason
    /// starting `sandbox unavailable:` — when the limit runs out first.
    pub async fn wait_for_startup_sweep(&self, limit: std::time::Duration) -> Result<(), String> {
        // Register for the notification before checking the flag, or an
        // open that lands between the two is lost.
        let notified = self.startup_gate.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if !self.startup_gate_closed.load(Ordering::SeqCst) {
            return Ok(());
        }
        match tokio::time::timeout(limit, notified).await {
            Ok(()) => Ok(()),
            Err(_) => Err(
                "sandbox unavailable: the startup sandbox sweep has not finished; try again shortly"
                    .to_string(),
            ),
        }
    }
}

#[cfg(test)]
static TEST_SANDBOXES: std::sync::OnceLock<SandboxState> = std::sync::OnceLock::new();

/// The unit tests' shared sandbox state, standing in for the daemon's
/// `DaemonState.sandboxes`: the same process-wide maps the old statics gave,
/// reached through one state. Tests that call a changed sandbox function
/// pass this; tests that read the maps read the accessors.
///
/// The auto budget reads the host's `/proc/meminfo`, so a state holding
/// records can refuse an unrelated test's create: a test that seeds the
/// shared state drops its records before it ends, and the budget-refusal
/// tests pass a fresh state instead (bug-09f4-1).
#[cfg(test)]
pub(crate) fn test_sandboxes() -> &'static SandboxState {
    TEST_SANDBOXES.get_or_init(SandboxState::default)
}

#[cfg(test)]
pub(crate) fn created() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    &test_sandboxes().created
}

/// The profile name that means "run unsandboxed on the daemon host", for a
/// runbook's `profile:`, an agent's `sandbox` and a job's `sandbox` alike.
pub const HOST_PROFILE: &str = "host";

/// True when `ghost`'s profile is [`HOST_PROFILE`]: its commands run on the
/// daemon host, outside sbx, even with the sandbox enabled.
pub fn ghost_unsandboxed(ghost: Option<&crate::ipc::GhostConfig>) -> bool {
    ghost.is_some_and(|g| g.sandbox_profile.as_deref() == Some(HOST_PROFILE))
}

/// True for a ghost whose command runs locally (no `ssh_target`) while the
/// sandbox is enabled and its profile is not [`HOST_PROFILE`]: its shell
/// lives inside the sbx sandbox. The runtime field is ignored: an enabled
/// sandbox always runs on sbx.
pub fn ghost_sandbox_pty(
    is_ghost: bool,
    sandbox: &crate::config::SandboxConfig,
    policy: Option<&crate::daemon::policy::GhostPolicy>,
    unsandboxed: bool,
) -> bool {
    is_ghost && sandbox.enabled && !unsandboxed && policy.is_some_and(|p| p.ssh_target.is_none())
}

/// Whether `state`'s created set holds `name`: true for every sandbox
/// `ensure_sandbox` created or adopted in this daemon.
pub fn is_created(state: &SandboxState, name: &str) -> bool {
    state.created.lock().unwrap_or_log().contains(name)
}

/// Test-only: record `name` in `state`'s created set, as `ensure_sandbox`
/// does, for a test of a caller outside this module.
#[cfg(test)]
pub(crate) fn mark_created(state: &SandboxState, name: &str) {
    adopt_created(state, name);
}

/// Record `name` in `state`'s created set: the startup path's adoption of a
/// sandbox a previous daemon made and this daemon still has a live reason to
/// keep (a surviving shell names it). Adopted names are `is_created`, so
/// `record_egress` runs for them and the sweep's teardown covers them. The
/// memory budget reads the record written beside it (`sbx_budget`): the
/// sandbox's profile is unknown at adoption, so it counts at the limits
/// memory.
pub fn adopt_created(state: &SandboxState, name: &str) {
    state
        .created
        .lock()
        .unwrap_or_log()
        .insert(name.to_string());
    crate::daemon::executor::sbx_budget::record_created(
        state,
        name,
        crate::config::current().sandbox.limits.memory.get(),
    );
}

/// Read `name`'s egress log and log a `sandbox_egress` event. Call it before
/// the teardown, while the log is still this sandbox's own: the log survives
/// `rm` and accumulates across sandboxes that reuse a name. A sandbox this
/// daemon never created is skipped, so a run that had no sandbox gets no
/// "no network requests" record. The audit is returned for a caller that
/// also notes it in a turn log.
pub async fn record_egress(
    state: &SandboxState,
    run: &SbxRunner,
    name: &str,
) -> Option<crate::daemon::executor::sbx::EgressAudit> {
    if !is_created(state, name) {
        return None;
    }
    let audit = crate::daemon::executor::sbx_lifecycle::read_egress(run, name).await?;
    crate::daemon::utils::log_event(
        "sandbox_egress",
        crate::daemon::executor::sbx::egress_event(name, &audit),
    );
    Some(audit)
}

/// `ensure_sandbox`'s refusal of a trial-sandbox kind.
const FIT_REFUSAL: &str =
    "sandbox unavailable: a trial sandbox (de-fit-*) is made only by the trial engine";

/// Make sure the sandbox of `kind` for `id` exists, and return its name. The
/// first call runs preflight and creates the sandbox; later calls in the same
/// daemon return at once. `Err` is an operator-facing reason, ready to hand
/// to the model, starting `sandbox unavailable:`.
pub async fn ensure_sandbox(
    sandboxes: &SandboxState,
    run: &SbxRunner,
    cfg: &crate::config::SandboxConfig,
    kind: SandboxKind,
    id: &str,
    profile: Option<&str>,
    workload: Option<&str>,
) -> Result<String, String> {
    // A trial sandbox is made only by the trial engine (`sbx_trial`), which
    // tears it down itself; a `de-fit-*` name here would sit in `created`
    // with nothing to clear it.
    if kind == SandboxKind::Fit {
        return Err(FIT_REFUSAL.to_string());
    }
    let resolved = crate::daemon::executor::sbx_lifecycle::profile_for(cfg, profile);
    // The profile's location decides the name, and the name decides
    // `--cloud` on every later argv, so it is settled before any sbx call.
    let kind = match crate::daemon::executor::sbx::cloud_plan(&resolved) {
        Err(reason) => return Err(format!("sandbox unavailable: {reason}")),
        Ok(None) => kind,
        Ok(Some(_)) => match kind {
            SandboxKind::Ghost | SandboxKind::CloudGhost => SandboxKind::CloudGhost,
            SandboxKind::Chat => {
                return Err(format!(
                    "sandbox unavailable: profile {:?} is a cloud profile \
                     (it has a `cloud = {{ … }}` table), and chat sandboxes run locally",
                    profile.unwrap_or_default()
                ));
            }
            SandboxKind::Shell => {
                return Err(format!(
                    "sandbox unavailable: profile {:?} is a cloud profile \
                     (it has a `cloud = {{ … }}` table), and sandbox shells run locally",
                    profile.unwrap_or_default()
                ));
            }
            SandboxKind::Run => {
                return Err(format!(
                    "sandbox unavailable: profile {:?} is a cloud profile \
                     (it has a `cloud = {{ … }}` table), and sandbox runs are local",
                    profile.unwrap_or_default()
                ));
            }
            SandboxKind::Fit => return Err(FIT_REFUSAL.to_string()),
        },
    };
    // The mount pre-check sits right after the cloud/chat kind block and
    // before the `created` lookup: a refused mount makes no preflight, no
    // secret set and no create. The same `mount_home()` as `create_sandbox`,
    // so the pre-check and the create give one verdict.
    if let Err(r) = crate::daemon::executor::sbx_lifecycle::resolve_mounts(
        &resolved,
        &crate::daemon::executor::sbx_lifecycle::mount_home(),
    ) {
        return Err(format!("sandbox unavailable: {r}"));
    }
    let name = crate::daemon::executor::sbx::sandbox_name(kind, id);
    if sandboxes.created.lock().unwrap_or_log().contains(&name) {
        return Ok(name);
    }
    // The budget gate spans check → create → record, so two creates cannot
    // both pass on the same headroom: the second reads the running set only
    // after the first has recorded its own memory. A create the created set
    // already answers (the reuse above) is not a new create and is never
    // refused.
    let budget_gate = crate::daemon::executor::sbx_budget::budget_gate(sandboxes).await;
    if let Some(reason) = crate::daemon::executor::sbx_budget::create_refusal(
        cfg,
        &name,
        &resolved,
        crate::daemon::executor::sbx_budget::meminfo().as_deref(),
        &crate::daemon::executor::sbx_budget::running_memory(sandboxes),
    ) {
        drop(budget_gate);
        return Err(reason);
    }
    // The sweep's snapshot was taken before this daemon served: anything it
    // did not see is removed. Wait until the sweep has run (or has been
    // skipped by a failed preflight) before leaving state behind.
    sandboxes.wait_for_startup_sweep(STARTUP_SWEEP_WAIT).await?;
    let preflight = if kind == SandboxKind::CloudGhost {
        crate::daemon::executor::sbx_lifecycle::cloud_preflight(run).await
    } else {
        crate::daemon::executor::sbx_lifecycle::preflight(run).await
    };
    if let Err(r) = preflight {
        drop(budget_gate);
        return Err(crate::daemon::executor::sbx::describe_unavailable(&r));
    }
    // Cloud names are account-wide: the ledger is how this daemon's sweep
    // tells its own from another machine's, so the name is in it before the
    // first call that can leave state behind (the secret set, the create).
    if kind == SandboxKind::CloudGhost {
        crate::daemon::executor::sbx_cloud_ledger::record(&name);
    }
    if !resolved.secrets.is_empty() {
        let stdin_runner = match &*sandboxes.secret_runner.lock().unwrap_or_log() {
            Some(runner) => Arc::clone(runner),
            None => match crate::shell::which_sbx() {
                Ok(program) => crate::shell::real_stdin_runner(program),
                Err(e) => {
                    drop(budget_gate);
                    return Err(format!("sandbox unavailable: {e:#}"));
                }
            },
        };
        if let Err(e) = crate::daemon::executor::sbx_secrets::apply_secrets(
            run,
            &stdin_runner,
            &name,
            &resolved.secrets,
            &|var: &str| std::env::var(var).ok(),
        )
        .await
        {
            drop(budget_gate);
            return Err(e);
        }
    }
    if let Err(reason) = finish_create(
        run, cfg, sandboxes, profile, kind, id, workload, &name, &resolved,
    )
    .await
    {
        drop(budget_gate);
        return Err(reason);
    }
    drop(budget_gate);
    Ok(name)
}

/// The create and its records: `create_sandbox`, then the created-set entry
/// and the memory record (`sbx_budget`) — on a success and on an sbx
/// "already exists" answer alike, so a reused sandbox counts. A failed
/// create cleans the scope's secrets and refuses. Runs under the budget
/// gate `ensure_sandbox` holds; splitting it out keeps `ensure_sandbox`
/// under its cap.
#[allow(clippy::too_many_arguments)]
async fn finish_create(
    run: &SbxRunner,
    cfg: &crate::config::SandboxConfig,
    sandboxes: &SandboxState,
    profile: Option<&str>,
    kind: SandboxKind,
    id: &str,
    workload: Option<&str>,
    name: &str,
    resolved: &crate::config::SandboxProfile,
) -> Result<(), String> {
    match crate::daemon::executor::sbx_lifecycle::create_sandbox(
        run,
        cfg,
        profile,
        kind,
        id,
        &crate::config::kits_dir(),
        workload,
    )
    .await
    {
        Ok(_) => {
            sandboxes
                .created
                .lock()
                .unwrap_or_log()
                .insert(name.to_string());
            record_local_memory(sandboxes, name, cfg, resolved);
            Ok(())
        }
        Err(e) => {
            let detail = format!("{e:#}");
            if detail.contains("already exists") {
                sandboxes
                    .created
                    .lock()
                    .unwrap_or_log()
                    .insert(name.to_string());
                record_local_memory(sandboxes, name, cfg, resolved);
                return Ok(());
            }
            // A failed create leaves this sandbox's scoped secrets behind
            // (sbx `rm` removes them only for a sandbox that existed), so
            // the refusal cleans the scope before it returns. A profile
            // with no secrets set none, and makes no extra call.
            if !resolved.secrets.is_empty()
                && let Err(cleanup) =
                    crate::daemon::executor::sbx_secrets::remove_scoped_secrets(run, name).await
            {
                log::warn!("cleaning up secrets scoped to {name} after a failed create: {cleanup}");
            }
            Err(format!("sandbox unavailable: {detail}"))
        }
    }
}

/// Record `name`'s memory in the budget's running set: a local sandbox only,
/// at its profile's memory or the limits memory.
fn record_local_memory(
    sandboxes: &SandboxState,
    name: &str,
    cfg: &crate::config::SandboxConfig,
    resolved: &crate::config::SandboxProfile,
) {
    if !crate::daemon::executor::sbx::is_cloud_sandbox(name) {
        crate::daemon::executor::sbx_budget::record_created(
            sandboxes,
            name,
            crate::daemon::executor::sbx_budget::create_memory(&cfg.limits.memory, resolved),
        );
    }
}

/// Make sure the ghost run `session` has its sandbox; returns the sandbox
/// name. The first call runs preflight and creates the sandbox; later calls
/// in the same daemon return at once. `Err` is an operator-facing reason,
/// ready to hand to the model, starting `sandbox unavailable:`.
///
/// The profile is the one the run's agent names (`ghost_profile`), never one
/// named like the agent; a dangling reference refuses before any sbx call.
/// A registered trial ghost (`fit_ghost`) gets its trial sandbox at once: the
/// trial engine made it, so nothing is resolved, checked or created here.
pub async fn ensure_ghost_sandbox(
    sandboxes: &SandboxState,
    run: &SbxRunner,
    cfg: &crate::config::SandboxConfig,
    session: &str,
    ghost: Option<&crate::ipc::GhostConfig>,
) -> Result<String, String> {
    if let Some(name) = super::fit_ghost::sandbox_of(sandboxes, session) {
        return Ok(name);
    }
    let profile = ghost_profile(ghost, cfg)?;
    ensure_sandbox(
        sandboxes,
        run,
        cfg,
        SandboxKind::Ghost,
        session,
        profile.as_deref(),
        None,
    )
    .await
}

/// The exec options a ghost's sandbox shell is spawned with: those of the
/// profile its sandbox was built from. A registered trial ghost's sandbox
/// was built from the trial's draft (`fit_ghost`), as in
/// [`ensure_ghost_sandbox`]'s short-circuit; every other ghost's from
/// [`ghost_profile`].
pub fn ghost_exec_opts(
    sandboxes: &SandboxState,
    session: &str,
    ghost: Option<&crate::ipc::GhostConfig>,
    cfg: &crate::config::SandboxConfig,
) -> crate::shell::sbx::ExecOpts {
    if let Some(exec) = super::fit_ghost::exec_of(sandboxes, session) {
        return exec;
    }
    let profile = ghost_profile(ghost, cfg).ok().flatten();
    crate::shell::sbx::ExecOpts::for_profile_name(cfg, profile.as_deref())
}

/// The sandbox profile a ghost run uses: the one its runbook's `profile:`
/// frontmatter or its agent names with `sandbox = "<profile>"`
/// (`GhostConfig.sandbox_profile`), or `None` for the default profile. A name
/// with no `[sandbox.profile.<name>]` is an `Err` naming the profile and the
/// agent, so the run never falls back to the default.
pub fn ghost_profile(
    ghost: Option<&crate::ipc::GhostConfig>,
    cfg: &crate::config::SandboxConfig,
) -> Result<Option<String>, String> {
    let Some(name) = ghost.and_then(|g| g.sandbox_profile.as_deref()) else {
        return Ok(None);
    };
    if cfg.profile.contains_key(name) {
        return Ok(Some(name.to_string()));
    }
    let agent = ghost.and_then(|g| g.agent.as_deref()).unwrap_or("(none)");
    Err(format!(
        "sandbox unavailable: sandbox profile {name} is not configured \
         (named by the runbook's profile: or agent {agent}'s sandbox)"
    ))
}

/// Remove `name` from the created set, then tear the sandbox down. The
/// single place that forgets a sandbox, so a name the daemon stops tracking
/// is the same name it stops running.
pub async fn forget_and_teardown(
    sandboxes: &SandboxState,
    run: &SbxRunner,
    name: &str,
) -> crate::daemon::executor::sbx_lifecycle::Teardown {
    sandboxes.created.lock().unwrap_or_log().remove(name);
    sandboxes.memory.lock().unwrap_or_log().remove(name);
    if crate::daemon::executor::sbx::is_kept_sandbox(name) {
        let stopped = run(crate::daemon::executor::sbx::stop_args(&[name.to_string()])).await;
        return match stopped.code {
            Some(0) => crate::daemon::executor::sbx_lifecycle::Teardown::Kept,
            _ => crate::daemon::executor::sbx_lifecycle::Teardown::Failed {
                error: stopped.stderr.trim().to_string(),
            },
        };
    }
    let got = crate::daemon::executor::sbx_lifecycle::teardown_sandbox(run, name).await;
    // Any other outcome keeps a cloud name in the ledger, for the sweep.
    if got == crate::daemon::executor::sbx_lifecycle::Teardown::Removed
        && crate::daemon::executor::sbx::is_cloud_sandbox(name)
    {
        crate::daemon::executor::sbx_cloud_ledger::forget(name);
    }
    got
}

/// Tear the ghost run's sandbox down and forget it. A ghost that never ran a
/// sandboxed command gets `rm` of a missing sandbox, which
/// [`sbx_lifecycle::Teardown::Removed`] covers, so this is harmless for it.
/// A registered trial ghost gets `None` and no sbx call: the trial engine
/// reads its sandbox's policy log and tears it down after the ghost ends.
pub async fn teardown_ghost_sandbox(
    sandboxes: &SandboxState,
    run: &SbxRunner,
    session: &str,
) -> Option<crate::daemon::executor::sbx_lifecycle::Teardown> {
    if super::fit_ghost::sandbox_of(sandboxes, session).is_some() {
        return None;
    }
    let name = run_sandbox_name(sandboxes, session);
    Some(forget_and_teardown(sandboxes, run, &name).await)
}

/// The sandbox name of the ghost run or scheduled job `id`: its
/// `de-cloud-` name when this daemon created that one (a cloud profile),
/// otherwise its `de-ghost-` name — the name a run that created nothing
/// tears down, as before cloud sandboxes existed.
pub fn run_sandbox_name(sandboxes: &SandboxState, id: &str) -> String {
    let cloud = crate::daemon::executor::sbx::sandbox_name(SandboxKind::CloudGhost, id);
    if is_created(sandboxes, &cloud) {
        cloud
    } else {
        crate::daemon::executor::sbx::sandbox_name(SandboxKind::Ghost, id)
    }
}

/// `run_ghost_remote`, in this ghost's sandbox shell. The richer
/// [`ShellRunOutcome`] return lets the scheduler tell a shell that never
/// started from a script that failed; the ghost caller reads the
/// `(text, exit_code)` pair through [`ShellRunOutcome::as_tuple`].
pub async fn run_ghost_in_sandbox<F, Fut>(
    reg: &ShellRegistry,
    owner: Owner,
    sandbox: &str,
    cmd: &str,
    call_id: &str,
    spawn: F,
) -> crate::daemon::executor::ghost_remote::ShellRunOutcome
where
    F: FnOnce(crate::shell::ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    let max_per_owner = crate::config::current().shells.max_per_owner;
    let opened = crate::shell::shell_for_owner_in_sandbox(
        reg,
        owner.clone(),
        sandbox,
        max_per_owner,
        std::time::Duration::from_secs(15),
        spawn,
    )
    .await;
    let (id, _socket) = match opened {
        Ok(opened) => opened,
        Err(e) => {
            return crate::daemon::executor::ghost_remote::ShellRunOutcome {
                text: format!("Error: could not open a shell in sandbox {sandbox}: {e:#}"),
                exit_code: 1,
                not_started: false,
            };
        }
    };
    let outcome = super::shell_exec::run_in_shell_with_prompts(
        reg,
        owner,
        cmd,
        max_per_owner,
        Some(id.as_str()),
        Some(super::ghost_remote::GHOST_REMOTE_TIMEOUT_SECS),
        call_id,
        &mut super::client::NoClient,
        crate::host::HostId::Local,
        |_id| async { Ok(()) },
    )
    .await;
    match outcome {
        Ok((_, result)) => crate::daemon::executor::ghost_remote::ShellRunOutcome {
            text: result.text,
            exit_code: result.exit_code,
            not_started: false,
        },
        Err(e) => {
            let not_started = e
                .chain()
                .any(|c| c.is::<super::shell_exec::RefusedBeforeWrite>());
            crate::daemon::executor::ghost_remote::ShellRunOutcome {
                text: super::shell_run_error_text(id.as_str(), &e),
                exit_code: 1,
                not_started,
            }
        }
    }
}

/// Copy the approved script `name` into `sandbox` at [`sbx::STAGED_SCRIPTS_DIR`],
/// every time it is invoked: the agent can overwrite its copy, so the
/// operator's version is re-staged per command. The target directory exists
/// before the copy — the daemon's `daemoneye` mixin creates `/de/scripts` at
/// create time — so staging is one `cp`. Fails closed: `Err` is an
/// operator-facing reason, and the caller must not run the command.
pub async fn stage_script(
    run: &crate::shell::SbxRunner,
    sandbox: &str,
    name: &str,
    host_path: &str,
) -> Result<(), String> {
    if !script_name_is_safe(name) {
        return Err(format!(
            "sandbox staging failed for `{name}`: `{name}` is not a stageable script name"
        ));
    }
    let out = run(stage_cp_args(
        host_path,
        sandbox,
        &format!(
            "{}/{name}",
            crate::daemon::executor::sbx::STAGED_SCRIPTS_DIR
        ),
    ))
    .await;
    if out.code != Some(0) {
        return Err(format!(
            "sandbox staging failed for `{name}`: {}",
            out.stderr.trim()
        ));
    }
    // A cloud `cp` drops the mode (measured: a 0700 script arrives 0644 and
    // fails with exit 126), so the copy is made executable again in place.
    if crate::daemon::executor::sbx::is_cloud_sandbox(sandbox) {
        let target = format!(
            "{}/{name}",
            crate::daemon::executor::sbx::STAGED_SCRIPTS_DIR
        );
        let chmod = run(crate::daemon::executor::sbx::exec_args(
            sandbox,
            &["chmod", "700", &target],
        ))
        .await;
        if chmod.code != Some(0) {
            return Err(format!(
                "sandbox staging failed for `{name}`: chmod: {}",
                chmod.stderr.trim()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod test_support {
    //! Fixtures shared by `ghost_sandbox.rs`'s and `chat_sandbox.rs`'s test
    //! modules. `chat_sandbox.rs` tests the same lifecycle against the same
    //! fake `sbx`, so both must drive one shared definition or a copied one
    //! drifts. The created set is process-wide and libtest runs tests in
    //! parallel, so every test also gets a `CreatedSet` guard naming its
    //! sandboxes.

    use super::created;
    use crate::shell::{SbxRunner, VmRun};
    use crate::util::UnpoisonExt;
    use futures_util::FutureExt;
    use std::sync::{Arc, Mutex};

    pub(crate) type CannedRuns = Arc<Mutex<Vec<VmRun>>>;

    /// The fake runner, byte-for-byte as `sbx_lifecycle.rs` tests define it:
    /// every argv is recorded, runs come off a FIFO queue and a drained
    /// queue answers `Some(0)` with empty output.
    pub(crate) fn fake_runner(
        canned: CannedRuns,
        calls: Arc<Mutex<Vec<Vec<String>>>>,
    ) -> SbxRunner {
        fake_runner_with(canned, calls, std::time::Duration::ZERO)
    }

    /// The fake runner with a pause on every create argv: the concurrency
    /// test's two creates overlap, so both reach the budget check before
    /// either records (`two_creates_cannot_pass_on_the_same_headroom`).
    pub(crate) fn fake_runner_with(
        canned: CannedRuns,
        calls: Arc<Mutex<Vec<Vec<String>>>>,
        create_pause: std::time::Duration,
    ) -> SbxRunner {
        Arc::new(move |argv: Vec<String>| {
            calls.lock().unwrap().push(argv.clone());
            let mut queue = canned.lock().unwrap();
            let run = if queue.is_empty() {
                queue.last().cloned().unwrap_or_else(|| VmRun {
                    code: Some(0),
                    stdout: String::new(),
                    stderr: String::new(),
                })
            } else {
                queue.remove(0)
            };
            if create_pause != std::time::Duration::ZERO
                && argv.first().map(String::as_str) == Some("create")
            {
                std::thread::sleep(create_pause);
            }
            async move { run }.boxed()
        })
    }

    /// A runner plus the handles a test reads: every argv in order, and the
    /// FIFO queue of runs the fake hands back (a drained queue answers
    /// `Some(0)` with empty output, so late teardowns succeed by default).
    pub(crate) fn fake() -> (SbxRunner, Arc<Mutex<Vec<Vec<String>>>>, CannedRuns) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let canned: CannedRuns = Arc::new(Mutex::new(Vec::new()));
        let runner = fake_runner(Arc::clone(&canned), Arc::clone(&calls));
        (runner, calls, canned)
    }

    pub(crate) fn run(code: Option<i32>, stdout: &str, stderr: &str) -> VmRun {
        VmRun {
            code,
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
        }
    }

    pub(crate) fn ok_run(stdout: &str) -> VmRun {
        run(Some(0), stdout, "")
    }

    pub(crate) fn ok_daemon_running() -> VmRun {
        ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.54.1/daemon-status-running.json"
        ))
    }

    /// The three healthy preflight answers from the captured sbx v0.54.1
    /// fixtures: `version.txt`, `daemon-status-running.json` and
    /// `ls-empty.json`. Every test whose preflight should succeed pushes
    /// this instead of the per-probe pushes, so the queue stays aligned when
    /// preflight gains a probe.
    pub(crate) fn push_ready(canned: &CannedRuns) {
        let mut queue = canned.lock().unwrap();
        queue.push(ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.54.1/version.txt"
        )));
        queue.push(ok_daemon_running());
        queue.push(ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.54.1/ls-empty.json"
        )));
    }

    pub(crate) fn sbx_config(enabled: bool) -> crate::config::SandboxConfig {
        crate::config::SandboxConfig {
            enabled,
            ..Default::default()
        }
    }

    pub(crate) fn enabled_sbx() -> crate::config::SandboxConfig {
        sbx_config(true)
    }

    pub(crate) fn local_policy() -> crate::daemon::policy::GhostPolicy {
        crate::daemon::policy::GhostPolicy::from_config(&crate::ipc::GhostConfig::default())
    }

    pub(crate) fn resolved_policy() -> crate::daemon::policy::GhostPolicy {
        crate::daemon::policy::GhostPolicy {
            ssh_target: Some("matt@db01.lan".to_string()),
            ..crate::daemon::policy::GhostPolicy::from_config(&crate::ipc::GhostConfig::default())
        }
    }

    /// Forget every name one test put in the process-wide created set, so a
    /// later test starts from an empty set — the set is process-wide and
    /// tests run in parallel.
    pub(crate) struct CreatedSet {
        names: Vec<String>,
    }

    impl CreatedSet {
        pub(crate) fn from_name(name: &str) -> Self {
            Self {
                names: vec![name.to_string()],
            }
        }

        pub(crate) fn forget(&self) {
            let mut set = created().lock().unwrap_or_log();
            for name in &self.names {
                set.remove(name);
            }
        }
    }

    impl Drop for CreatedSet {
        fn drop(&mut self) {
            self.forget();
        }
    }

    /// A real in-process PTY host serving the configured socket for `id`: a
    /// bash session standing in for the sandbox's bash. The detached
    /// `spawn_sbx_host` cannot run under a test binary (07b F4).
    pub(crate) async fn spawn_in_process_host(id: crate::shell::ShellId) -> anyhow::Result<()> {
        let dir = tempfile::tempdir().expect("tempdir for cast");
        let cast = dir.path().join(format!("{}.cast", id.as_str()));
        let backend = crate::shell::PtyBackend::spawn("bash", &[], ROWS, COLS, 100, &cast, 0)
            .expect("spawning bash");
        let lock =
            crate::daemon::instance::InstanceLock::acquire(&crate::shell::lock_path(id.as_str()))
                .expect("holding the per-id instance lock");
        let socket = crate::shell::socket_path(id.as_str());
        let listener = crate::shell::bind(&socket).await.expect("binding");
        tokio::spawn(crate::shell::serve(listener, Arc::clone(&backend)));
        std::mem::forget(lock);
        std::mem::forget(dir);
        Ok(())
    }

    /// The PTY geometry every shell host is spawned with, matching the
    /// detached production spawns (24×80).
    pub(crate) const ROWS: u16 = 24;
    /// The PTY geometry every shell host is spawned with.
    pub(crate) const COLS: u16 = 80;
}

#[cfg(test)]
mod tests {
    use super::test_support::{
        CreatedSet, enabled_sbx, fake, local_policy, ok_run, push_ready, resolved_policy, run,
        sbx_config, spawn_in_process_host,
    };
    use super::*;
    use crate::daemon::executor::sbx::{self, CreateShape, NetworkPlan};
    use crate::daemon::executor::sbx_lifecycle::{Teardown, profile_for};
    use crate::shell::shell_for_owner_in_sandbox;

    /// The `daemoneye` mixin reference `create_sandbox` passes: the seeded
    /// kit under the test's temporary HOME (take `test_home` first).
    fn daemoneye_mixin() -> Vec<String> {
        vec![crate::daemon::executor::sbx_lifecycle::resolve_kit_ref(
            "daemoneye",
            &crate::config::kits_dir(),
        )]
    }

    #[test]
    fn ghost_sandbox_pty_only_for_a_local_sbx_ghost() {
        assert!(
            ghost_sandbox_pty(true, &enabled_sbx(), Some(&local_policy()), false),
            "a local ghost with sbx enabled takes the branch"
        );
        assert!(
            !ghost_sandbox_pty(false, &enabled_sbx(), Some(&local_policy()), false),
            "chat never routes through this module"
        );
        assert!(
            !ghost_sandbox_pty(true, &sbx_config(false), Some(&local_policy()), false),
            "the sandbox off keeps the plain local PTY"
        );
        assert!(
            ghost_sandbox_pty(true, &enabled_sbx(), Some(&local_policy()), false),
            "an enabled sandbox routes the ghost through sbx"
        );
        assert!(
            !ghost_sandbox_pty(true, &enabled_sbx(), Some(&resolved_policy()), false),
            "an ssh_target ghost runs where its runbook names, not in a sandbox"
        );
        assert!(
            !ghost_sandbox_pty(true, &enabled_sbx(), None, false),
            "no policy, no sandbox route"
        );
    }

    #[test]
    fn ghost_unsandboxed_reads_the_host_profile() {
        assert!(
            !ghost_unsandboxed(None),
            "no ghost config is never the host profile"
        );
        let plain = crate::ipc::GhostConfig::default();
        assert!(
            !ghost_unsandboxed(Some(&plain)),
            "a ghost with no profile runs sandboxed"
        );
        let web = crate::ipc::GhostConfig {
            sandbox_profile: Some("web".into()),
            ..Default::default()
        };
        assert!(
            !ghost_unsandboxed(Some(&web)),
            "a fitted profile is not the host profile"
        );
        let host = crate::ipc::GhostConfig {
            sandbox_profile: Some(HOST_PROFILE.into()),
            ..Default::default()
        };
        assert!(
            ghost_unsandboxed(Some(&host)),
            "the host profile runs unsandboxed"
        );
    }

    #[tokio::test]
    async fn ensure_ghost_sandbox_creates_once() {
        let (_home, _dir) = crate::test_home();
        let session = "t-ensure-1";
        let name = sbx::sandbox_name(SandboxKind::Ghost, session);
        let _guard = CreatedSet::from_name(&name);

        let (runner, calls, canned) = fake();
        push_ready(&canned);
        let cfg = enabled_sbx();

        let got = ensure_ghost_sandbox(test_sandboxes(), &runner, &cfg, session, None)
            .await
            .expect("the canned preflight runs accept preflight");

        assert_eq!(got, name);
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                sbx::version_args(),
                sbx::daemon_status_args(),
                sbx::ls_args(),
                sbx::create_args(
                    &name,
                    &NetworkPlan::None,
                    &CreateShape::Local {
                        memory: "1g".to_string(),
                        cpus: 2.0
                    },
                    "shell",
                    &daemoneye_mixin(),
                    &Default::default(),
                ),
            ],
            "preflight's three probes, then the create"
        );

        calls.lock().unwrap().clear();
        let again = ensure_ghost_sandbox(test_sandboxes(), &runner, &cfg, session, None)
            .await
            .expect("a second call must return the same sandbox at once");
        assert_eq!(again, name);
        assert!(
            calls.lock().unwrap().is_empty(),
            "the created set answers a second call with no sbx call"
        );
        test_sandboxes().memory.lock().unwrap().remove(&name);
    }

    #[tokio::test]
    async fn ensure_ghost_sandbox_fails_closed_on_preflight() {
        let session = "t-ensure-2";
        let name = sbx::sandbox_name(SandboxKind::Ghost, session);
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        canned
            .lock()
            .unwrap()
            .push(run(None, "", "spawning sbx: No such file"));
        let cfg = enabled_sbx();

        let got = ensure_ghost_sandbox(test_sandboxes(), &runner, &cfg, session, None).await;

        let msg = got.expect_err("a failed preflight must fail closed");
        assert!(
            msg.starts_with("sandbox unavailable:"),
            "the reason is operator-facing: {msg}"
        );
        assert!(
            msg.contains("spawning sbx: No such file"),
            "the reason carries the detail: {msg}"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![sbx::version_args(), sbx::daemon_status_args()],
            "only the two preflight probes ran; no create followed a failed preflight"
        );
    }

    #[tokio::test]
    async fn ensure_ghost_sandbox_adopts_an_existing_sandbox() {
        let session = "t-ensure-3";
        let name = sbx::sandbox_name(SandboxKind::Ghost, session);
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(run(
            Some(1),
            "",
            "error: sandbox 'de-ghost-t-ensure-3' already exists; connect to the existing sandbox",
        ));
        let cfg = enabled_sbx();

        let got = ensure_ghost_sandbox(test_sandboxes(), &runner, &cfg, session, None).await;

        assert_eq!(
            got,
            Ok(name.clone()),
            "a sandbox a previous daemon created is adopted, not an error"
        );
        assert!(
            created().lock().unwrap_or_log().contains(&name),
            "the adopted sandbox is remembered for later calls"
        );
        assert_eq!(
            calls.lock().unwrap().len(),
            4,
            "version, daemon, list, create"
        );
        test_sandboxes().memory.lock().unwrap().remove(&name);
    }

    #[tokio::test]
    async fn ensure_ghost_sandbox_reports_a_failed_create() {
        let session = "t-ensure-4";
        let name = sbx::sandbox_name(SandboxKind::Ghost, session);
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(run(Some(1), "", "boom"));
        let cfg = enabled_sbx();

        let first = ensure_ghost_sandbox(test_sandboxes(), &runner, &cfg, session, None).await;

        let msg = first.expect_err("a failed create must fail closed");
        assert!(
            msg.starts_with("sandbox unavailable:"),
            "the reason is operator-facing: {msg}"
        );
        assert!(msg.contains("boom"), "the detail is carried: {msg}");

        push_ready(&canned);
        canned.lock().unwrap().push(ok_run("")); // the retried create succeeds

        let second = ensure_ghost_sandbox(test_sandboxes(), &runner, &cfg, session, None)
            .await
            .expect("a later call tries again: failures are not cached");

        assert_eq!(second, name);
        assert_eq!(
            calls.lock().unwrap().len(),
            8,
            "4 for the failed attempt, 4 for the retry: preflight runs the version, \
             daemon and list probes, so a retry is 4 calls, not 5"
        );
        test_sandboxes().memory.lock().unwrap().remove(&name);
    }

    #[tokio::test]
    async fn ensure_ghost_sandbox_uses_the_agent_profile() {
        let (_home, _dir) = crate::test_home();
        let session = "t-ensure-5";
        let name = sbx::sandbox_name(SandboxKind::Ghost, session);
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        let mut cfg = enabled_sbx();
        cfg.profile.insert(
            "researcher".to_string(),
            crate::config::SandboxProfile {
                network: crate::config::SandboxNetwork::Proxy(crate::config::ProxyRules {
                    allow: vec!["a.example".to_string()],
                    ..Default::default()
                }),
                ..Default::default()
            },
        );

        let got = ensure_ghost_sandbox(
            test_sandboxes(),
            &runner,
            &cfg,
            session,
            Some(&ghost_naming("researcher")),
        )
        .await
        .expect("the researcher profile is a valid proxy profile");

        assert_eq!(got, name);
        let calls = calls.lock().unwrap();
        assert!(
            calls
                .iter()
                .any(|argv| *argv == sbx::policy_allow_args(&name, "a.example")),
            "the profile's allow must be applied to the ghost's sandbox: {calls:?}"
        );
        assert_eq!(
            *calls,
            vec![
                sbx::version_args(),
                sbx::daemon_status_args(),
                sbx::ls_args(),
                sbx::create_args(
                    &name,
                    &NetworkPlan::Proxy {
                        allow: vec!["a.example".to_string()],
                        deny: Vec::new(),
                    },
                    &CreateShape::Local {
                        memory: "1g".to_string(),
                        cpus: 2.0,
                    },
                    "shell",
                    &daemoneye_mixin(),
                    &Default::default(),
                ),
                sbx::policy_allow_args(&name, "a.example"),
            ],
            "preflight's three probes, then create with the profile's plan, then each allow in order"
        );
        drop(calls);
        test_sandboxes().memory.lock().unwrap().remove(&name);
    }

    /// A ghost run whose agent names `profile` with `sandbox = "…"`.
    fn ghost_naming(profile: &str) -> crate::ipc::GhostConfig {
        crate::ipc::GhostConfig {
            agent: Some("some-agent".to_string()),
            sandbox_profile: Some(profile.to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn agent_sandbox_reference_lookup_ignores_the_agent_name() {
        let mut cfg = enabled_sbx();
        cfg.profile
            .insert("researcher".to_string(), Default::default());
        cfg.profile.insert("web".to_string(), Default::default());
        let named_like = crate::ipc::GhostConfig {
            agent: Some("researcher".to_string()),
            ..Default::default()
        };
        assert_eq!(
            ghost_profile(Some(&named_like), &cfg),
            Ok(None),
            "a profile named like the agent is not the agent's profile"
        );
        let explicit = crate::ipc::GhostConfig {
            agent: Some("researcher".to_string()),
            sandbox_profile: Some("web".to_string()),
            ..Default::default()
        };
        assert_eq!(
            ghost_profile(Some(&explicit), &cfg),
            Ok(Some("web".to_string()))
        );
        assert_eq!(ghost_profile(None, &cfg), Ok(None));
    }

    #[tokio::test]
    async fn agent_sandbox_reference_named_like_the_agent_is_not_used() {
        let (_home, _dir) = crate::test_home();
        let session = "t-sbxref-1";
        let name = sbx::sandbox_name(SandboxKind::Ghost, session);
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        let mut cfg = enabled_sbx();
        cfg.profile.insert(
            "researcher".to_string(),
            crate::config::SandboxProfile {
                network: crate::config::SandboxNetwork::Proxy(crate::config::ProxyRules {
                    allow: vec!["a.example".to_string()],
                    ..Default::default()
                }),
                ..Default::default()
            },
        );

        // The ghost's agent is named `researcher`, but `sandbox_profile` is
        // `None`: the explicit reference wins, so the default profile
        // (deny-network) applies.
        let ghost = crate::ipc::GhostConfig {
            agent: Some("researcher".to_string()),
            sandbox_profile: None,
            ..Default::default()
        };
        let got = ensure_ghost_sandbox(test_sandboxes(), &runner, &cfg, session, Some(&ghost))
            .await
            .expect("the default profile always resolves");

        assert_eq!(got, name);
        let calls = calls.lock().unwrap();
        assert_eq!(
            *calls,
            vec![
                sbx::version_args(),
                sbx::daemon_status_args(),
                sbx::ls_args(),
                sbx::create_args(
                    &name,
                    &NetworkPlan::None,
                    &CreateShape::Local {
                        memory: "1g".to_string(),
                        cpus: 2.0
                    },
                    "shell",
                    &daemoneye_mixin(),
                    &Default::default(),
                ),
            ],
            "no sandbox_profile means the default profile, not the agent name's"
        );
        drop(calls);
        test_sandboxes().memory.lock().unwrap().remove(&name);
    }

    #[tokio::test]
    async fn agent_sandbox_reference_dangling_script_profile_falls_back() {
        let (_home, _dir) = crate::test_home();
        let session = "t-sbxref-4";
        let name = sbx::sandbox_name(SandboxKind::Ghost, session);
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        let cfg = enabled_sbx();

        // A scheduled job's `[sandbox] script_profile` names no profile: the
        // job keeps running on the default profile, as the config warning
        // says. Only an agent's reference refuses.
        let got = ensure_sandbox(
            test_sandboxes(),
            &runner,
            &cfg,
            SandboxKind::Ghost,
            session,
            Some("missing"),
            None,
        )
        .await
        .expect("a dangling script_profile falls back to the default profile");

        assert_eq!(got, name);
        let calls = calls.lock().unwrap();
        assert_eq!(
            calls.last(),
            Some(&sbx::create_args(
                &name,
                &NetworkPlan::None,
                &CreateShape::Local {
                    memory: "1g".to_string(),
                    cpus: 2.0
                },
                "shell",
                &daemoneye_mixin(),
                &Default::default(),
            )),
            "the default profile's deny-network plan is on the create argv"
        );
    }

    #[tokio::test]
    async fn agent_sandbox_reference_missing_profile_refuses() {
        let session = "t-sbxref-2";
        let name = sbx::sandbox_name(SandboxKind::Ghost, session);
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        let cfg = enabled_sbx();

        let ghost = crate::ipc::GhostConfig {
            agent: Some("researcher".to_string()),
            sandbox_profile: Some("nope".to_string()),
            ..Default::default()
        };
        let got =
            ensure_ghost_sandbox(test_sandboxes(), &runner, &cfg, session, Some(&ghost)).await;

        let msg = got.expect_err("a dangling profile reference must refuse");
        assert_eq!(
            msg,
            "sandbox unavailable: sandbox profile nope is not configured (named by the runbook's profile: or agent researcher's sandbox)",
            "the refusal names the agent and the profile"
        );
        assert!(
            calls.lock().unwrap().is_empty(),
            "no sbx call runs before the profile check"
        );
    }

    #[tokio::test]
    async fn agent_sandbox_reference_selects_the_named_profile() {
        let (_home, _dir) = crate::test_home();
        let session = "t-sbxref-3";
        let name = sbx::sandbox_name(SandboxKind::Ghost, session);
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        let mut cfg = enabled_sbx();
        cfg.profile.insert(
            "web".to_string(),
            crate::config::SandboxProfile {
                network: crate::config::SandboxNetwork::Proxy(crate::config::ProxyRules {
                    allow: vec!["w.example".to_string()],
                    ..Default::default()
                }),
                ..Default::default()
            },
        );

        let got = ensure_ghost_sandbox(
            test_sandboxes(),
            &runner,
            &cfg,
            session,
            Some(&ghost_naming("web")),
        )
        .await
        .expect("the web profile is configured");

        assert_eq!(got, name);
        let calls = calls.lock().unwrap();
        assert_eq!(
            *calls,
            vec![
                sbx::version_args(),
                sbx::daemon_status_args(),
                sbx::ls_args(),
                sbx::create_args(
                    &name,
                    &NetworkPlan::Proxy {
                        allow: vec!["w.example".to_string()],
                        deny: Vec::new(),
                    },
                    &CreateShape::Local {
                        memory: "1g".to_string(),
                        cpus: 2.0,
                    },
                    "shell",
                    &daemoneye_mixin(),
                    &Default::default(),
                ),
                sbx::policy_allow_args(&name, "w.example"),
            ],
            "the named profile's plan lands on the create argv"
        );
        drop(calls);
        test_sandboxes().memory.lock().unwrap().remove(&name);
    }

    #[test]
    fn profile_for_is_available_to_the_routing_test() {
        let cfg = enabled_sbx();
        assert_eq!(
            profile_for(&cfg, None).network,
            crate::config::SandboxNetwork::None
        );
    }

    #[tokio::test]
    async fn teardown_ghost_sandbox_forgets_the_sandbox() {
        let (_home, _dir) = crate::test_home();
        let session = "t-teardown-1";
        let name = sbx::sandbox_name(SandboxKind::Ghost, session);
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        let cfg = enabled_sbx();

        ensure_ghost_sandbox(test_sandboxes(), &runner, &cfg, session, None)
            .await
            .expect("the sandbox is created");
        assert!(
            created().lock().unwrap_or_log().contains(&name),
            "the created set holds the sandbox before teardown"
        );

        calls.lock().unwrap().clear();
        let got = teardown_ghost_sandbox(test_sandboxes(), &runner, session).await;
        assert_eq!(
            got,
            Some(Teardown::Removed),
            "the canned rm succeeds, so the sandbox is removed"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![sbx::rm_args(std::slice::from_ref(&name))],
            "teardown runs rm of the ghost's sandbox"
        );
        assert!(
            !created().lock().unwrap_or_log().contains(&name),
            "teardown forgets the sandbox"
        );

        push_ready(&canned);
        calls.lock().unwrap().clear();
        let again = ensure_ghost_sandbox(test_sandboxes(), &runner, &cfg, session, None)
            .await
            .expect("after a teardown the ghost's sandbox is created again");
        assert_eq!(again, name);
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                sbx::version_args(),
                sbx::daemon_status_args(),
                sbx::ls_args(),
                sbx::create_args(
                    &name,
                    &NetworkPlan::None,
                    &CreateShape::Local {
                        memory: "1g".to_string(),
                        cpus: 2.0
                    },
                    "shell",
                    &daemoneye_mixin(),
                    &Default::default(),
                ),
            ],
            "the next command must re-run preflight and create, not reuse a torn-down sandbox"
        );
    }

    #[tokio::test]
    async fn teardown_ghost_sandbox_of_a_ghost_that_never_created_one_is_removed() {
        let session = "t-teardown-2";
        let name = sbx::sandbox_name(SandboxKind::Ghost, session);
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(run(
            Some(1),
            "",
            "error: sandbox 'de-ghost-t-teardown-2' not found",
        ));

        let got = teardown_ghost_sandbox(test_sandboxes(), &runner, session).await;

        assert_eq!(
            got,
            Some(Teardown::Removed),
            "a ghost that never ran a sandboxed command still exits cleanly"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![sbx::rm_args(std::slice::from_ref(&name))]
        );
    }

    #[tokio::test]
    async fn run_ghost_in_sandbox_runs_in_the_sandbox_shell() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let owner = Owner::Ghost("t-shell-1".into());
        let sandbox = "de-ghost-x";

        let outcome = run_ghost_in_sandbox(
            &reg,
            owner.clone(),
            sandbox,
            "sh -c 'exit 4'",
            "c1",
            spawn_in_process_host,
        )
        .await;
        let (output, exit_code) = (outcome.text, outcome.exit_code);

        assert_eq!(
            exit_code, 4,
            "the command ran in the sandbox shell: {output:?}"
        );
        let (count, sandboxed) = crate::shell::with_shells(&reg, |store| {
            (
                store
                    .values()
                    .filter(|r| r.owner.key() == owner.key())
                    .count(),
                store
                    .values()
                    .find(|r| r.owner.key() == owner.key())
                    .and_then(|r| r.sandbox.clone()),
            )
        });
        assert_eq!(count, 1, "exactly one shell for the ghost: {count}");
        assert_eq!(
            sandboxed,
            Some(sandbox.to_string()),
            "the shell's record names the sandbox it runs in"
        );
    }

    #[tokio::test]
    async fn run_ghost_in_sandbox_reuses_its_shell() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let owner = Owner::Ghost("t-shell-2".into());
        let sandbox = "de-ghost-y";

        let outcome = run_ghost_in_sandbox(
            &reg,
            owner.clone(),
            sandbox,
            "export DE_SBX=kept",
            "c1",
            spawn_in_process_host,
        )
        .await;
        let (_, first_exit) = (outcome.text, outcome.exit_code);
        assert_eq!(first_exit, 0, "the export ran cleanly");

        let outcome = run_ghost_in_sandbox(
            &reg,
            owner.clone(),
            sandbox,
            "echo \"v=$DE_SBX\"",
            "c2",
            spawn_in_process_host,
        )
        .await;
        let (output, second_exit) = (outcome.text, outcome.exit_code);
        assert_eq!(second_exit, 0, "the echo ran cleanly: {output:?}");
        assert!(
            output.contains("v=kept"),
            "the same shell served the second command, so the export held: {output:?}"
        );
        let count = crate::shell::with_shells(&reg, |store| {
            store
                .values()
                .filter(|r| r.owner.key() == owner.key())
                .count()
        });
        assert_eq!(count, 1, "the second command reused, not spawned: {count}");
    }

    #[tokio::test]
    async fn shell_for_owner_in_sandbox_is_reachable_for_the_module_tests() {
        let (_home, _dir) = crate::test_home();
        let reg = ShellRegistry::default();
        let owner = Owner::Ghost("t-shell-3".into());
        let (id, _) = shell_for_owner_in_sandbox(
            &reg,
            owner.clone(),
            "de-ghost-z",
            5,
            std::time::Duration::from_secs(15),
            spawn_in_process_host,
        )
        .await
        .expect("the sandbox shell's host comes up");
        let sandbox = crate::shell::with_shells(&reg, |store| {
            store.get(id.as_str()).and_then(|r| r.sandbox.clone())
        });
        assert_eq!(sandbox, Some("de-ghost-z".to_string()));
    }

    #[tokio::test]
    async fn stage_script_copies_without_a_root_exec() {
        let (runner, calls, _canned) = fake();
        stage_script(&runner, "de-ghost-t", "s.sh", "/h/s.sh")
            .await
            .expect("the copy exited 0");
        let calls = calls.lock().unwrap();
        assert_eq!(
            calls.len(),
            1,
            "exactly one call: the copy; the mixin made the directory: {calls:?}"
        );
        assert_eq!(
            calls[0],
            stage_cp_args("/h/s.sh", "de-ghost-t", "/de/scripts/s.sh"),
            "the single call must be a cp: {calls:?}"
        );
        assert!(
            calls[0].first().map(String::as_str) == Some("cp"),
            "no root exec may remain: {calls:?}"
        );
    }

    #[tokio::test]
    async fn stage_script_refuses_an_unsafe_name_without_sbx() {
        let (runner, calls, _canned) = fake();
        let err = stage_script(&runner, "de-ghost-t", "../evil", "/h/evil")
            .await
            .expect_err("an unsafe name is refused");
        assert!(
            err.starts_with("sandbox staging failed for `../evil`: "),
            "got: {err}"
        );
        let calls = calls.lock().unwrap();
        assert!(
            calls.is_empty(),
            "no sbx call before the name check: {calls:?}"
        );
    }

    #[tokio::test]
    async fn stage_script_fails_closed_on_a_failed_copy() {
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(run(
            Some(1),
            "",
            "error: resolve source path: lstat /h/s.sh: no such file or directory",
        ));
        let err = stage_script(&runner, "de-ghost-t", "s.sh", "/h/s.sh")
            .await
            .expect_err("the copy failed");
        assert!(
            err.starts_with("sandbox staging failed for `s.sh`: "),
            "got: {err}"
        );
        assert!(err.contains("no such file"), "got: {err}");
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1, "the single failed cp: {calls:?}");
    }

    #[test]
    fn two_sandbox_states_do_not_share_created() {
        let a = SandboxState::default();
        let b = SandboxState::default();
        let name = sbx::sandbox_name(SandboxKind::Ghost, "t-two-states");

        a.created.lock().unwrap_or_log().insert(name.clone());

        assert!(
            is_created(&a, &name),
            "the state that inserted the name holds it"
        );
        assert!(
            !is_created(&b, &name),
            "a second SandboxState must not see the first's created set"
        );
    }

    #[tokio::test]
    async fn the_startup_gate_is_open_by_default() {
        let state = SandboxState::default();
        assert!(
            state
                .wait_for_startup_sweep(std::time::Duration::from_millis(1))
                .await
                .is_ok(),
            "a fresh state has no sweep pending: the gate starts open"
        );
    }

    #[tokio::test]
    async fn a_create_waits_for_the_startup_sweep() {
        let (_home, _dir) = crate::test_home();
        let session = "t-gate";
        let state = Arc::new(SandboxState::default());
        state.close_startup_gate();
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run("")); // the create
        let cfg = enabled_sbx();

        let task_runner = std::sync::Arc::clone(&runner);
        let task_state = Arc::clone(&state);
        let task = tokio::spawn(async move {
            ensure_sandbox(
                &task_state,
                &task_runner,
                &cfg,
                SandboxKind::Ghost,
                session,
                None,
                None,
            )
            .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(
            !task.is_finished(),
            "the create waits for the startup sweep instead of making state"
        );
        assert!(
            calls.lock().unwrap().is_empty(),
            "no sbx call while the gate is closed: {:?}",
            calls.lock().unwrap()
        );
        state.open_startup_gate();

        let got = task
            .await
            .expect("ensure task")
            .expect("the create succeeds once the gate opens");
        assert_eq!(got, sbx::sandbox_name(SandboxKind::Ghost, session));
        assert!(
            calls
                .lock()
                .unwrap()
                .iter()
                .any(|argv| argv.first().map(String::as_str) == Some("create")),
            "the create ran after the gate opened: {:?}",
            calls.lock().unwrap()
        );
    }

    #[tokio::test]
    async fn a_create_refuses_when_the_sweep_never_finishes() {
        let state = SandboxState::default();
        state.close_startup_gate();
        let (_runner, calls, _canned) = fake();

        let err = state
            .wait_for_startup_sweep(std::time::Duration::from_millis(30))
            .await
            .expect_err("a closed gate past the limit refuses");

        assert!(
            err.contains("sandbox unavailable"),
            "the refusal is operator-facing: {err}"
        );
        assert!(
            err.contains("startup sandbox sweep"),
            "the refusal names the sweep: {err}"
        );
        assert!(
            calls.lock().unwrap().is_empty(),
            "no sbx call on a refused create: {:?}",
            calls.lock().unwrap()
        );
    }

    #[tokio::test]
    async fn a_known_sandbox_needs_no_wait() {
        let (_home, _dir) = crate::test_home();
        let session = "t-gate-known";
        let state = SandboxState::default();
        state.close_startup_gate();
        let name = sbx::sandbox_name(SandboxKind::Ghost, session);
        state.created.lock().unwrap_or_log().insert(name.clone());
        let (runner, calls, _canned) = fake();
        let cfg = enabled_sbx();

        let got = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            ensure_sandbox(
                &state,
                &runner,
                &cfg,
                SandboxKind::Ghost,
                session,
                None,
                None,
            ),
        )
        .await
        .expect("the fast path answers at once")
        .expect("a sandbox the daemon already made needs no wait");

        assert_eq!(got, name);
        assert!(
            calls.lock().unwrap().is_empty(),
            "no sbx call on the fast path: {:?}",
            calls.lock().unwrap()
        );
    }

    #[test]
    fn startup_adopts_live_shell_sandboxes_as_created() {
        let state = SandboxState::default();
        assert!(
            !is_created(&state, "de-shell-cccccccccccc"),
            "nothing has adopted the shell sandbox yet"
        );
        adopt_created(&state, "de-shell-cccccccccccc");
        assert!(
            is_created(&state, "de-shell-cccccccccccc"),
            "an adopted shell sandbox is created, so the reaper records its egress"
        );
        assert!(
            !is_created(&state, "de-chat-y"),
            "a name nobody adopted is not created"
        );
    }

    #[test]
    fn is_created_tracks_the_created_set() {
        let name = sbx::sandbox_name(SandboxKind::Ghost, "t-isc");
        assert!(
            !is_created(test_sandboxes(), &name),
            "nothing has created it yet"
        );

        created().lock().unwrap_or_log().insert(name.clone());
        assert!(
            is_created(test_sandboxes(), &name),
            "the created set holds it"
        );

        created().lock().unwrap_or_log().remove(&name);
        assert!(!is_created(test_sandboxes(), &name), "forgetting drops it");
    }

    /// A fresh state plus a created ghost sandbox of `bytes`: what the
    /// budget tests seed the running set with. The state is the test's own,
    /// never `test_sandboxes()` — a budget test must not move the shared
    /// maps other tests read.
    fn seeded_state(name: &str, bytes: u64) -> SandboxState {
        let state = SandboxState::default();
        state.created.lock().unwrap().insert(name.to_string());
        state.memory.lock().unwrap().insert(name.to_string(), bytes);
        state
    }

    #[test]
    fn running_memory_names_every_created_local_sandbox() {
        let state = seeded_state("de-ghost-a", 1024 * 1024 * 1024);
        state
            .created
            .lock()
            .unwrap()
            .insert("de-chat-b".to_string());
        state
            .memory
            .lock()
            .unwrap()
            .insert("de-chat-b".to_string(), 2 * 1024 * 1024 * 1024);
        state
            .created
            .lock()
            .unwrap()
            .insert("de-cloud-x".to_string());

        let limits = crate::config::ByteSize::from_bytes(1024 * 1024 * 1024);
        assert_eq!(
            crate::daemon::executor::sbx_budget::running_memory(&state),
            vec![
                ("de-chat-b".to_string(), 2 * 1024 * 1024 * 1024),
                ("de-ghost-a".to_string(), 1024 * 1024 * 1024),
            ],
            "the cloud name takes none; the list is sorted"
        );
        let _ = limits;
    }

    #[test]
    fn a_create_reads_the_callers_sandbox_state() {
        // The daemon's state, not some process-wide default: a sandbox
        // recorded in one state must not count in another (bug-09f4-1).
        let cfg = enabled_sbx();
        let gib = 1024 * 1024 * 1024u64;
        let held = seeded_state("de-ghost-a", gib);
        let empty = SandboxState::default();
        let running = crate::daemon::executor::sbx_budget::running_memory(&held);
        let refusal = crate::daemon::executor::sbx_budget::create_refusal(
            &cfg,
            "de-ghost-new",
            &profile_for(&cfg, None),
            Some("MemTotal: 1 kB\n"),
            &running,
        );
        assert!(
            refusal.is_some(),
            "a state holding a 1 GiB sandbox against the auto budget's small fallback refuses"
        );
        assert!(
            crate::daemon::executor::sbx_budget::running_memory(&empty).is_empty()
                && running.len() == 1,
            "the same create against an empty state reads an empty running set"
        );
    }

    #[tokio::test]
    async fn a_stopped_sandbox_frees_its_memory() {
        // The stop_sandbox path drops the record without leaving the name
        // in `created` (bug-09f4-1): the next create reads the freed
        // headroom.
        let (_home, _dir) = crate::test_home();
        let first = sbx::sandbox_name(SandboxKind::Ghost, "t-stop-1");
        let second = sbx::sandbox_name(SandboxKind::Ghost, "t-stop-2");
        let _guard = CreatedSet::from_name(&first);
        let _guard2 = CreatedSet::from_name(&second);
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(ok_run("")); // the stop
        let mut cfg = enabled_sbx();
        cfg.max_memory = crate::config::MaxMemory::Sized(2 * 1024 * 1024 * 1024);
        let sandboxes = seeded_state(&first, 2 * 1024 * 1024 * 1024);

        let before = crate::daemon::executor::sbx_budget::create_refusal(
            &cfg,
            &second,
            &profile_for(&cfg, None),
            Some("MemTotal: 1 kB\n"),
            &crate::daemon::executor::sbx_budget::running_memory(&sandboxes),
        );
        assert!(
            before.is_some(),
            "a 2 GiB sandbox holds the whole 2 GiB budget: {before:?}"
        );

        // The stop_sandbox tool's record drop, before its `sbx stop`.
        crate::daemon::executor::sbx_budget::forget_record(&sandboxes, &first);
        let stopped = runner(crate::daemon::executor::sbx::stop_args(
            std::slice::from_ref(&first),
        ))
        .await;
        assert_eq!(stopped.code, Some(0), "the stop succeeded");

        let after = crate::daemon::executor::sbx_budget::create_refusal(
            &cfg,
            &second,
            &profile_for(&cfg, None),
            Some("MemTotal: 1 kB\n"),
            &crate::daemon::executor::sbx_budget::running_memory(&sandboxes),
        );
        assert!(
            after.is_none(),
            "the stopped sandbox freed its memory: {after:?}"
        );
        assert_eq!(
            calls.lock().unwrap().first().map(|argv| argv[0].as_str()),
            Some("stop"),
            "the stop ran once, before the create question was asked again"
        );
    }

    #[tokio::test]
    async fn ensure_sandbox_refuses_over_budget_before_create() {
        let (_home, _dir) = crate::test_home();
        let session = "t-budget";
        let first = sbx::sandbox_name(SandboxKind::Ghost, session);
        let second = sbx::sandbox_name(SandboxKind::Ghost, "t-budget-2");
        let third = sbx::sandbox_name(SandboxKind::Ghost, "t-budget-3");
        let _guard = CreatedSet::from_name(&first);
        let _guard2 = CreatedSet::from_name(&second);
        let _guard3 = CreatedSet::from_name(&third);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run("")); // the first create
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run("")); // the second create
        let mut cfg = enabled_sbx();
        cfg.max_memory = crate::config::MaxMemory::Sized(2 * 1024 * 1024 * 1024);
        cfg.limits.memory = crate::config::ByteSize::from_bytes(1024 * 1024 * 1024);
        // A fresh state: a budget test never moves `test_sandboxes()`'s
        // shared maps (bug-09f4-1). Two 1 GiB sandboxes against a 2 GiB
        // budget: the third create must be refused before any sbx call.
        let sandboxes = SandboxState::default();
        sandboxes.created.lock().unwrap().insert(first.clone());
        sandboxes
            .memory
            .lock()
            .unwrap()
            .insert(first.clone(), 1024 * 1024 * 1024);
        sandboxes.created.lock().unwrap().insert(second.clone());
        sandboxes
            .memory
            .lock()
            .unwrap()
            .insert(second.clone(), 1024 * 1024 * 1024);

        let again = ensure_sandbox(
            &sandboxes,
            &runner,
            &cfg,
            SandboxKind::Ghost,
            "t-budget-3",
            None,
            None,
        )
        .await;
        let msg = again.expect_err("2 GiB running passes a 2 GiB budget for another 1 GiB");

        assert!(
            msg.starts_with("sandbox unavailable:"),
            "the refusal is operator-facing: {msg}"
        );
        assert!(
            !calls
                .lock()
                .unwrap()
                .iter()
                .any(|argv| argv.contains(&third)),
            "no create reached the runner after the refusal: {:?}",
            calls.lock().unwrap()
        );

        // Reusing the recorded sandbox is not a new create: never refused.
        sandboxes.created.lock().unwrap().remove(&second);
        sandboxes.memory.lock().unwrap().remove(&second);
        let reused = ensure_sandbox(
            &sandboxes,
            &runner,
            &cfg,
            SandboxKind::Ghost,
            session,
            None,
            None,
        )
        .await;
        assert_eq!(
            reused,
            Ok(first.clone()),
            "the created set holds it, so no budget question arises"
        );
    }

    /// The concurrency test's runner: every create sleeps once, so two
    /// creates started together both reach the budget check before either
    /// records. Without the gate, both pass on headroom for one. The queue
    /// holds each task's full preflight-then-create run.
    fn slow_create_runner() -> (
        SbxRunner,
        std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>>,
    ) {
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut canned: Vec<crate::shell::VmRun> = Vec::new();
        for _ in 0..2 {
            canned.push(ok_run(include_str!(
                "../../../tests/fixtures/sbx/v0.54.1/version.txt"
            )));
            canned.push(ok_run(include_str!(
                "../../../tests/fixtures/sbx/v0.54.1/daemon-status-running.json"
            )));
            canned.push(ok_run(include_str!(
                "../../../tests/fixtures/sbx/v0.54.1/ls-empty.json"
            )));
            canned.push(ok_run(""));
        }
        let canned: test_support::CannedRuns = std::sync::Arc::new(std::sync::Mutex::new(canned));
        let runner = test_support::fake_runner_with(
            Arc::clone(&canned),
            Arc::clone(&calls),
            std::time::Duration::from_millis(100),
        );
        (runner, calls)
    }

    #[tokio::test]
    async fn two_creates_cannot_pass_on_the_same_headroom() {
        let (_home, _dir) = crate::test_home();
        let first = sbx::sandbox_name(SandboxKind::Ghost, "t-race-1");
        let second = sbx::sandbox_name(SandboxKind::Ghost, "t-race-2");
        let _guard = CreatedSet::from_name(&first);
        let _guard2 = CreatedSet::from_name(&second);
        let (runner, _calls) = slow_create_runner();
        let mut cfg = enabled_sbx();
        cfg.max_memory = crate::config::MaxMemory::Sized(1024 * 1024 * 1024);
        cfg.limits.memory = crate::config::ByteSize::from_bytes(1024 * 1024 * 1024);
        let sandboxes = Arc::new(SandboxState::default());

        // Headroom for exactly one 1 GiB sandbox: two concurrent creates
        // must not both record it. Without the gate, both reads happen
        // before either record (the fake's create sleeps).
        let a = {
            let sandboxes = Arc::clone(&sandboxes);
            let runner = Arc::clone(&runner);
            let cfg = cfg.clone();
            tokio::spawn(async move {
                ensure_sandbox(
                    &sandboxes,
                    &runner,
                    &cfg,
                    SandboxKind::Ghost,
                    "t-race-1",
                    None,
                    None,
                )
                .await
            })
        };
        let b = {
            let sandboxes = Arc::clone(&sandboxes);
            let runner = Arc::clone(&runner);
            let cfg = cfg.clone();
            tokio::spawn(async move {
                ensure_sandbox(
                    &sandboxes,
                    &runner,
                    &cfg,
                    SandboxKind::Ghost,
                    "t-race-2",
                    None,
                    None,
                )
                .await
            })
        };
        let (a, b) = tokio::join!(a, b);
        let a = a.expect("task a");
        let b = b.expect("task b");
        let refusals = [a.as_ref().err(), b.as_ref().err()]
            .into_iter()
            .flatten()
            .count();
        assert_eq!(
            refusals, 1,
            "exactly one create passes on the headroom: {a:?} / {b:?}"
        );
        assert_eq!(
            crate::daemon::executor::sbx_budget::running_memory(&sandboxes).len(),
            1,
            "the passing create's record is the only one"
        );
    }

    #[tokio::test]
    async fn a_removed_sandbox_frees_its_memory() {
        let (_home, _dir) = crate::test_home();
        let first = sbx::sandbox_name(SandboxKind::Ghost, "t-free-1");
        let second = sbx::sandbox_name(SandboxKind::Ghost, "t-free-2");
        let third = sbx::sandbox_name(SandboxKind::Ghost, "t-free-3");
        let _guard = CreatedSet::from_name(&first);
        let _guard2 = CreatedSet::from_name(&second);
        let _guard3 = CreatedSet::from_name(&third);
        let (runner, _calls, canned) = fake();
        canned.lock().unwrap().push(ok_run("")); // the stop
        let mut cfg = enabled_sbx();
        cfg.max_memory = crate::config::MaxMemory::Sized(2 * 1024 * 1024 * 1024);
        let sandboxes = seeded_state(&first, 1024 * 1024 * 1024);
        sandboxes.created.lock().unwrap().insert(second.clone());
        sandboxes
            .memory
            .lock()
            .unwrap()
            .insert(second.clone(), 1024 * 1024 * 1024);

        let refusal = crate::daemon::executor::sbx_budget::create_refusal(
            &cfg,
            &third,
            &profile_for(&cfg, None),
            Some("MemTotal: 1 kB\n"),
            &crate::daemon::executor::sbx_budget::running_memory(&sandboxes),
        );
        assert!(
            refusal.is_some(),
            "2 GiB running passes a 2 GiB budget for another 1 GiB"
        );

        forget_and_teardown(&sandboxes, &runner, &first).await;
        let freed = crate::daemon::executor::sbx_budget::create_refusal(
            &cfg,
            &third,
            &profile_for(&cfg, None),
            Some("MemTotal: 1 kB\n"),
            &crate::daemon::executor::sbx_budget::running_memory(&sandboxes),
        );
        assert!(
            freed.is_none(),
            "the teardown dropped the record, so the create passes: {freed:?}"
        );
    }

    #[tokio::test]
    async fn ensure_sandbox_creates_on_the_captured_outputs() {
        let (_home, _dir) = crate::test_home();
        let session = "t-ensure-captured";
        let name = sbx::sandbox_name(SandboxKind::Ghost, session);
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run("")); // the create succeeds
        let cfg = enabled_sbx();

        let got = ensure_sandbox(
            test_sandboxes(),
            &runner,
            &cfg,
            SandboxKind::Ghost,
            session,
            None,
            None,
        )
        .await;

        assert_eq!(got, Ok(name.clone()));
        let argv = sbx::create_args(
            &name,
            &NetworkPlan::None,
            &CreateShape::Local {
                memory: "1g".to_string(),
                cpus: 2.0,
            },
            "shell",
            &daemoneye_mixin(),
            &Default::default(),
        );
        assert!(
            argv.contains(&"--no-progress".to_string()),
            "the create carries --no-progress: {argv:?}"
        );
        assert!(!argv.contains(&"-q".to_string()), "-q is gone: {argv:?}");
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                sbx::version_args(),
                sbx::daemon_status_args(),
                sbx::ls_args(),
                argv,
            ],
            "the three captured probes, then the create"
        );
        test_sandboxes().memory.lock().unwrap().remove(&name);
    }

    #[tokio::test]
    async fn ensure_sandbox_refuses_a_trial_sandbox_kind() {
        let (_home, _dir) = crate::test_home();
        let (runner, calls, _canned) = fake();
        let cfg = enabled_sbx();

        let err = ensure_sandbox(
            test_sandboxes(),
            &runner,
            &cfg,
            SandboxKind::Fit,
            "t-fit-kind",
            None,
            None,
        )
        .await
        .expect_err("a trial sandbox is never made here");

        assert!(err.starts_with("sandbox unavailable:"), "{err}");
        assert!(calls.lock().unwrap().is_empty(), "no sbx call is made");
        assert!(!is_created(
            test_sandboxes(),
            &sbx::sandbox_name(SandboxKind::Fit, "t-fit-kind")
        ));
    }

    #[tokio::test]
    async fn ensure_sandbox_names_the_chat_sandbox_by_kind() {
        let (_home, _dir) = crate::test_home();
        let name = sbx::sandbox_name(SandboxKind::Chat, "t-chat-kind");
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        let cfg = enabled_sbx();

        let got = ensure_sandbox(
            test_sandboxes(),
            &runner,
            &cfg,
            SandboxKind::Chat,
            "t-chat-kind",
            None,
            None,
        )
        .await
        .expect("the canned version and daemon runs accept preflight");

        assert_eq!(
            got,
            sbx::sandbox_name(SandboxKind::Chat, "t-chat-kind"),
            "the kind decides the prefix, not the caller"
        );
        assert!(
            got.starts_with("de-chat-"),
            "a chat sandbox is a chat-prefixed sandbox: {got}"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                sbx::version_args(),
                sbx::daemon_status_args(),
                sbx::ls_args(),
                sbx::create_args(
                    &name,
                    &NetworkPlan::None,
                    &CreateShape::Local {
                        memory: "1g".to_string(),
                        cpus: 2.0
                    },
                    "shell",
                    &daemoneye_mixin(),
                    &Default::default(),
                ),
            ],
            "the chat kind runs the same preflight-then-create sequence"
        );
        test_sandboxes().memory.lock().unwrap().remove(&name);
    }

    #[tokio::test]
    async fn forget_and_teardown_forgets_then_removes() {
        let name = "de-chat-t-forget".to_string();
        let _guard = CreatedSet::from_name(&name);
        adopt_created(test_sandboxes(), &name);
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(ok_run(""));

        let got = forget_and_teardown(test_sandboxes(), &runner, &name).await;

        assert_eq!(
            got,
            Teardown::Removed,
            "the canned rm succeeds, so the sandbox is removed"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![sbx::rm_args(std::slice::from_ref(&name))],
            "exactly one rm, of the name handed in"
        );
        assert!(
            !created().lock().unwrap_or_log().contains(&name),
            "the name is forgotten before the rm runs, so a concurrent ensure              can never answer from the created set"
        );
    }

    /// A kept sandbox is forgotten but never removed: it is stopped, so its
    /// files survive for the next shell of its profile (M50 11b).
    #[tokio::test]
    async fn a_kept_sandbox_is_stopped_never_removed() {
        let name = "de-shell-keep-web".to_string();
        let _guard = CreatedSet::from_name(&name);
        adopt_created(test_sandboxes(), &name);
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(ok_run(""));

        let got = forget_and_teardown(test_sandboxes(), &runner, &name).await;

        assert_eq!(got, Teardown::Kept, "the stop succeeds, so it is kept");
        assert_eq!(
            *calls.lock().unwrap(),
            vec![sbx::stop_args(std::slice::from_ref(&name))],
            "exactly one stop, no rm"
        );
        assert!(
            !is_created(test_sandboxes(), &name),
            "the name is forgotten, so the daemon no longer tracks it"
        );
    }

    /// A stop that exits non-zero is a failure carrying the stderr, so a
    /// broken sbx is visible in the report (M50 11b).
    #[tokio::test]
    async fn a_kept_sandbox_that_will_not_stop_is_a_failure() {
        let name = "de-shell-keep-web".to_string();
        let _guard = CreatedSet::from_name(&name);
        adopt_created(test_sandboxes(), &name);
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(run(Some(1), "", "boom\n"));

        let got = forget_and_teardown(test_sandboxes(), &runner, &name).await;

        assert_eq!(
            got,
            Teardown::Failed {
                error: "boom".to_string()
            },
            "the failure carries the trimmed stderr"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![sbx::stop_args(std::slice::from_ref(&name))],
            "exactly one stop, no rm"
        );
        assert!(
            !is_created(test_sandboxes(), &name),
            "the name is forgotten even on a failed stop"
        );
    }
}

#[cfg(test)]
mod secret_tests {
    //! The secret wiring in `ensure_sandbox`: apply before create, clean up
    //! on a failed create, and no secret call at all for a secretless profile.

    use super::test_support::{CreatedSet, enabled_sbx, fake, ok_run, push_ready, run};
    use super::*;
    use crate::config::SecretSource;
    use crate::daemon::executor::sbx;
    use futures_util::FutureExt;
    use std::sync::Mutex;

    /// Every `(argv, value)` pair a fake stdin runner saw.
    type StdinValues = Arc<Mutex<Vec<(Vec<String>, String)>>>;

    /// A fake stdin runner recording `(argv, value)` pairs and answering
    /// success. The value is recorded beside the argv, never inside it. Each
    /// argv is also appended to `calls`, the argv runner's log, so one log
    /// holds both runners' calls in order.
    fn fake_stdin(
        calls: &Arc<Mutex<Vec<Vec<String>>>>,
    ) -> (crate::shell::SbxStdinRunner, StdinValues) {
        let values = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&values);
        let log = Arc::clone(calls);
        let runner: crate::shell::SbxStdinRunner =
            Arc::new(move |argv: Vec<String>, value: String| {
                log.lock().unwrap().push(argv.clone());
                sink.lock().unwrap().push((argv.clone(), value.clone()));
                async { ok_run("") }.boxed()
            });
        (runner, values)
    }

    /// A profile with one service and one custom secret, both `from_env`.
    fn secret_profile() -> crate::config::SandboxProfile {
        crate::config::SandboxProfile {
            secrets: vec![
                crate::config::SandboxSecret {
                    service: Some("github".into()),
                    source: SecretSource::FromEnv("DE_03A_TEST_GH_TOKEN".into()),
                    ..Default::default()
                },
                crate::config::SandboxSecret {
                    host: vec!["api.example.com".into()],
                    env: Some("DE_TEST_KEY".into()),
                    source: SecretSource::FromEnv("DE_03A_TEST_CUSTOM".into()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn ensure_sandbox_sets_secrets_before_create() {
        let (_home, _dir) = crate::test_home();
        let session = "t-ensure-secrets";
        let name = sbx::sandbox_name(SandboxKind::Ghost, session);
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run("")); // the create succeeds
        let (stdin_runner, stdin_values) = fake_stdin(&calls);
        let mut cfg = enabled_sbx();
        cfg.profile
            .insert("researcher".to_string(), secret_profile());
        *test_sandboxes().secret_runner.lock().unwrap() = Some(stdin_runner);
        // Production's env lookup reads the daemon's environment. Two
        // test-only variables, set under the HOME guard and removed right
        // after the call, stand in for it.
        unsafe { std::env::set_var("DE_03A_TEST_GH_TOKEN", "dummy-secret-value") };
        unsafe { std::env::set_var("DE_03A_TEST_CUSTOM", "dummy-custom-value") };
        let result = ensure_sandbox(
            test_sandboxes(),
            &runner,
            &cfg,
            SandboxKind::Ghost,
            session,
            Some("researcher"),
            None,
        )
        .await;
        unsafe { std::env::remove_var("DE_03A_TEST_GH_TOKEN") };
        unsafe { std::env::remove_var("DE_03A_TEST_CUSTOM") };
        let got = result.expect("both secrets are well-formed and the create succeeds");

        assert_eq!(got, name);
        let calls = calls.lock().unwrap();
        let create_at = calls
            .iter()
            .position(|argv| argv.first().is_some_and(|a| a == "create"))
            .expect("the create runs");
        assert_eq!(
            create_at, 5,
            "the three preflight probes, then both secret sets, then create"
        );
        assert_eq!(
            calls[3..create_at],
            [
                sbx::secret_set_args(&name, &cfg.profile["researcher"].secrets[0]).0,
                sbx::secret_set_args(&name, &cfg.profile["researcher"].secrets[1]).0,
            ],
            "both secret sets sit between preflight and create"
        );
        let values = stdin_values.lock().unwrap();
        assert_eq!(values.len(), 2, "one stdin run per secret");
        assert_eq!(values[0].1, "dummy-secret-value");
        for (argv, value) in values.iter() {
            assert!(
                !argv.iter().any(|a| a == value),
                "the value must never appear in an argv: {argv:?}"
            );
        }
    }

    #[tokio::test]
    async fn ensure_sandbox_removes_secrets_when_create_fails() {
        let (_home, _dir) = crate::test_home();
        let session = "t-ensure-fail";
        let name = sbx::sandbox_name(SandboxKind::Ghost, session);
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run("")); // set github --command
        canned.lock().unwrap().push(ok_run("")); // set-custom --command
        canned
            .lock()
            .unwrap()
            .push(run(Some(1), "", "error: no kit builder configured")); // the create fails
        canned.lock().unwrap().push(ok_run(
            r#"{"secrets":[{"scope":"de-ghost-t-ensure-fail","type":"service","name":"github","secret":"(stored)"}],"custom_secrets":[],"shadowed_services":[],"env_only_count":0}"#,
        )); // secret ls for the cleanup
        canned.lock().unwrap().push(ok_run("")); // secret rm
        let (stdin_runner, _values) = fake_stdin(&calls);
        let mut cfg = enabled_sbx();
        let mut profile = secret_profile();
        for secret in &mut profile.secrets {
            secret.source = SecretSource::Command("/usr/bin/true".into());
        }
        cfg.profile.insert("researcher".to_string(), profile);
        *test_sandboxes().secret_runner.lock().unwrap() = Some(stdin_runner);

        let err = ensure_sandbox(
            test_sandboxes(),
            &runner,
            &cfg,
            SandboxKind::Ghost,
            session,
            Some("researcher"),
            None,
        )
        .await
        .expect_err("a failed create must refuse");

        assert!(
            err.starts_with("sandbox unavailable:"),
            "the refusal is operator-facing: {err}"
        );
        let calls = calls.lock().unwrap();
        let ls_at = calls
            .iter()
            .position(|argv| {
                argv.contains(&"secret".to_string()) && argv.contains(&"ls".to_string())
            })
            .expect("the cleanup lists the scope");
        assert_eq!(calls.len(), ls_at + 2, "the listing, then one rm");
        assert!(
            calls[ls_at + 1].contains(&"rm".to_string()),
            "the listed secret is removed: {:?}",
            calls[ls_at + 1]
        );
        assert!(
            !created().lock().unwrap_or_log().contains(&name),
            "a refused sandbox is not in the created set"
        );
    }

    #[tokio::test]
    async fn ensure_sandbox_refuses_a_refused_mount_before_any_sbx_call() {
        let (_home, _dir) = crate::test_home();
        let session = "t-ensure-mount";
        let mut cfg = enabled_sbx();
        let profile = crate::config::SandboxProfile {
            mounts: vec![crate::config::sandbox_mount::SandboxMount {
                writable: false,
                host: "/".to_string(),
                path: "/mnt/root".to_string(),
            }],
            ..Default::default()
        };
        cfg.profile.insert("researcher".to_string(), profile);
        let (runner, calls, _canned) = fake();

        let err = ensure_sandbox(
            test_sandboxes(),
            &runner,
            &cfg,
            SandboxKind::Ghost,
            session,
            Some("researcher"),
            None,
        )
        .await
        .expect_err("a `/` mount must refuse");

        assert!(
            err.starts_with("sandbox unavailable:"),
            "the refusal is operator-facing: {err}"
        );
        assert!(
            calls.lock().unwrap().is_empty(),
            "no sbx call runs at all, not even a preflight: {:?}",
            calls.lock().unwrap()
        );
    }

    #[tokio::test]
    async fn ensure_sandbox_without_secrets_makes_no_secret_call() {
        let (_home, _dir) = crate::test_home();
        let session = "t-ensure-nosecrets";
        let name = sbx::sandbox_name(SandboxKind::Ghost, session);
        let _guard = CreatedSet::from_name(&name);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run("")); // the create succeeds
        let (stdin_runner, stdin_values) = fake_stdin(&calls);
        let cfg = enabled_sbx();
        *test_sandboxes().secret_runner.lock().unwrap() = Some(stdin_runner);

        ensure_sandbox(
            test_sandboxes(),
            &runner,
            &cfg,
            SandboxKind::Ghost,
            session,
            None,
            None,
        )
        .await
        .expect("a profile with no secrets changes nothing");

        let calls = calls.lock().unwrap();
        assert_eq!(
            calls.len(),
            4,
            "the three preflight probes and the create, nothing else: {calls:?}"
        );
        assert!(
            !calls
                .iter()
                .any(|argv| argv.contains(&"secret".to_string())),
            "no secret call at all: {calls:?}"
        );
        assert!(
            stdin_values.lock().unwrap().is_empty(),
            "the stdin runner never runs"
        );
    }
}

#[cfg(test)]
#[path = "ghost_sandbox_cloud_tests.rs"]
mod cloud_tests;
