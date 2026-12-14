//! The functions that **run** `sbx` to manage a sandbox's life: preflight
//! checks that `sbx` is usable, create one sandbox from a profile's network
//! plan and limits, tear it down (falling back to `stop` when the locked
//! keychain breaks `rm`), and sweep daemon-owned sandboxes no live record
//! holds. Every `sbx` invocation goes through the injectable
//! [`SbxRunner`](crate::shell::SbxRunner), so tests drive a fake runner.

use crate::config::SandboxConfig;
use crate::daemon::executor::sbx::{self, NetworkPlan, SandboxKind, SbxUnavailable};
use crate::shell::{SbxRunner, VmRun};

/// Resolve a kit reference for one sbx create: a bare name (no `/`, no `:`)
/// whose directory `<kits_dir>/<name>` exists becomes that directory's
/// absolute path; anything else — `shell`, `./x`, `org/kit:tag`, git URLs —
/// passes through verbatim, for sbx to interpret.
pub fn resolve_kit_ref(name: &str, kits_dir: &std::path::Path) -> String {
    let is_bare = !name.is_empty() && !name.contains('/') && !name.contains(':');
    if is_bare {
        let dir = kits_dir.join(name);
        if let Ok(absolute) = dir.canonicalize()
            && absolute.is_dir()
        {
            return absolute.to_string_lossy().into_owned();
        }
    }
    name.to_string()
}

/// The rows the status section lists: the daemon's own sandboxes from an
/// `sbx ls --json` listing, in listed order. Pure.
pub fn sandbox_rows(listed: &[sbx::SandboxInfo]) -> Vec<crate::ipc::ContainerInfo> {
    listed
        .iter()
        .filter(|s| sbx::is_daemon_sandbox(&s.name))
        .map(|s| {
            let session = s
                .name
                .strip_prefix("de-ghost-")
                .or_else(|| s.name.strip_prefix("de-chat-"))
                .or_else(|| s.name.strip_prefix("de-cloud-"))
                .map(str::to_string);
            crate::ipc::ContainerInfo {
                id: s.name.clone(),
                state: s.status.clone(),
                image: "shell".to_string(),
                session,
                is_ghost: s.name.starts_with("de-ghost-") || sbx::is_cloud_sandbox(&s.name),
            }
        })
        .collect()
}

/// The daemon's secrets for `sandbox status`: every scope from one
/// `sbx secret ls --json` listing, kept when the scope is `global` or a
/// daemon sandbox name, in listed order. Any other scope is not the
/// daemon's to show. A failed or unreadable listing gives an empty list and
/// one log line that never echoes stdout (its `secret` field leaks a value
/// prefix).
async fn collect_secret_infos(
    run: &SbxRunner,
    argv: Vec<String>,
    keep: &(dyn Fn(&str) -> bool + Sync),
) -> Vec<crate::ipc::SecretInfo> {
    let listed = run(argv).await;
    if listed.code != Some(0) {
        log::warn!(
            "sbx secret ls --json failed (exit {:?}): {}",
            listed.code,
            listed.stderr.trim()
        );
        return Vec::new();
    }
    let Some(stored) = sbx::parse_secret_ls(&listed.stdout) else {
        log::warn!("unreadable sbx secret ls --json output; showing no secrets");
        return Vec::new();
    };
    stored
        .iter()
        .filter(|s| keep(&s.scope))
        .map(|s| match &s.kind {
            sbx::StoredKind::Service { name } => crate::ipc::SecretInfo {
                scope: s.scope.clone(),
                kind: "service".to_string(),
                name: name.clone(),
                targets: Vec::new(),
            },
            sbx::StoredKind::Custom { env, targets, .. } => crate::ipc::SecretInfo {
                scope: s.scope.clone(),
                kind: "custom".to_string(),
                name: env.clone(),
                targets: targets.clone(),
            },
        })
        .collect()
}

/// Status on sbx. Never fails: an unusable sbx is reported, not raised.
pub async fn collect_sbx_status(
    run: &SbxRunner,
    cfg: &crate::config::SandboxConfig,
) -> crate::ipc::ContainerStatusReport {
    let enabled = cfg.enabled;
    let unavailable = |detail: String| crate::ipc::ContainerStatusReport {
        enabled,
        runtime_ok: false,
        runtime_detail: detail,
        image_detail: "not used by sbx".to_string(),
        containers: Vec::new(),
        secrets: Vec::new(),
        cloud_detail: None,
    };
    let mut report = match preflight(run).await {
        Err(reason) => unavailable(sbx::describe_unavailable(&reason)),
        Ok(version) => {
            let listed = run(sbx::ls_args()).await;
            let containers = if listed.code == Some(0)
                && let Some(list) = sbx::parse_ls_json(&listed.stdout)
            {
                sandbox_rows(&list)
            } else {
                log::warn!(
                    "sbx ls --json failed (exit {:?}): {}",
                    listed.code,
                    listed.stderr.trim()
                );
                Vec::new()
            };
            crate::ipc::ContainerStatusReport {
                enabled,
                runtime_ok: true,
                runtime_detail: format!("sbx {version}"),
                image_detail: "not used by sbx".to_string(),
                containers,
                secrets: collect_secret_infos(run, sbx::secret_ls_all_args(), &|scope| {
                    scope == "global"
                        || (sbx::is_daemon_sandbox(scope) && !sbx::is_cloud_sandbox(scope))
                })
                .await,
                cloud_detail: None,
            }
        }
    };
    add_cloud_status(run, cfg, &mut report).await;
    report
}

/// The cloud part of `sandbox status`, whatever the local preflight said:
/// only when the ledger names a sandbox or a profile is a cloud one (no
/// cloud call otherwise). Appends the ledger's cloud rows and their
/// secrets, and sets `cloud_detail`.
async fn add_cloud_status(
    run: &SbxRunner,
    cfg: &SandboxConfig,
    report: &mut crate::ipc::ContainerStatusReport,
) {
    let ledger = crate::daemon::executor::sbx_cloud_ledger::names();
    if ledger.is_empty() && !cfg.profile.values().any(|p| p.cloud.is_some()) {
        return;
    }
    if let Err(reason) = cloud_preflight(run).await {
        report.cloud_detail = Some(sbx::describe_unavailable(&reason));
        return;
    }
    let listed = run(sbx::cloud_ls_args()).await;
    match sbx::parse_ls_json(&listed.stdout).filter(|_| listed.code == Some(0)) {
        Some(list) => {
            let ours: Vec<_> = list
                .into_iter()
                .filter(|s| ledger.contains(&s.name))
                .collect();
            report.containers.extend(sandbox_rows(&ours));
        }
        None => log::warn!(
            "sbx --cloud ls --json failed (exit {:?}): {}",
            listed.code,
            listed.stderr.trim()
        ),
    }
    let keep = |scope: &str| ledger.iter().any(|n| n == scope);
    report
        .secrets
        .extend(collect_secret_infos(run, sbx::cloud_secret_ls_all_args(), &keep).await);
    report.cloud_detail = Some("sbx cloud ok".to_string());
}

/// The profile for `name`, or the default (network "none") when `name` is
/// `None` or is not configured. A job that cannot be matched to a profile
/// must not acquire egress.
pub fn profile_for(
    cfg: &crate::config::SandboxConfig,
    name: Option<&str>,
) -> crate::config::SandboxProfile {
    name.and_then(|n| cfg.profile.get(n))
        .cloned()
        .unwrap_or_default()
}

/// Is `sbx` usable here? Runs the probes in order — the version probe, then
/// the daemon probe, then, only when both classified `Ok`, the list probe
/// (the one that needs a sign-in; it would also start a stopped daemon, so
/// it must not run before the daemon probe has classified) — and answers
/// with the version string, or the reason it is unusable.
pub async fn preflight(run: &SbxRunner) -> Result<String, SbxUnavailable> {
    let version = run(sbx::version_args()).await;
    let daemon = run(sbx::daemon_status_args()).await;
    for run in [&version, &daemon] {
        if run.code.is_none() {
            return Err(SbxUnavailable::SpawnFailed {
                detail: run.stderr.trim().to_string(),
            });
        }
    }
    let version = sbx::classify_preflight(&probe(&version), &probe(&daemon))?;
    let list = run(sbx::ls_args()).await;
    if list.code.is_none() {
        return Err(SbxUnavailable::SpawnFailed {
            detail: list.stderr.trim().to_string(),
        });
    }
    sbx::classify_list(&probe(&list))?;
    Ok(version)
}

/// Is `sbx` usable for a **cloud** sandbox? The version probe, then the
/// cloud listing (`sbx --cloud ls --json`, which needs a sign-in) in place
/// of the daemon and local list probes: every `--cloud` command works with
/// the local sbx daemon stopped, so its status says nothing here. Answers
/// the version string, as [`preflight`] does.
pub async fn cloud_preflight(run: &SbxRunner) -> Result<String, SbxUnavailable> {
    let version = run(sbx::version_args()).await;
    if version.code.is_none() {
        return Err(SbxUnavailable::SpawnFailed {
            detail: version.stderr.trim().to_string(),
        });
    }
    let version_probe = probe(&version);
    if version_probe.stderr.contains("the OS keychain is locked") {
        return Err(SbxUnavailable::KeychainLocked);
    }
    let version = sbx::classify_version(&version_probe)
        .map_err(|output| SbxUnavailable::UnrecognisedVersion { output })?;
    let list = run(sbx::cloud_ls_args()).await;
    if list.code.is_none() {
        return Err(SbxUnavailable::SpawnFailed {
            detail: list.stderr.trim().to_string(),
        });
    }
    sbx::classify_list(&probe(&list))?;
    Ok(version)
}

/// The shape [`sbx::classify_preflight`] reads, from one run.
fn probe(run: &VmRun) -> sbx::Probe {
    sbx::Probe {
        spawn_error: None,
        exit_ok: run.code == Some(0),
        stdout: run.stdout.clone(),
        stderr: run.stderr.clone(),
    }
}

/// Run `sbx kit validate --json` against `reference` with `args`, through the
/// injected runner, and return the parsed answer.
pub async fn validate_kit(
    run: &SbxRunner,
    reference: &str,
    args: &std::collections::BTreeMap<String, String>,
) -> sbx::KitValidation {
    let result = run(sbx::kit_validate_args(reference, args)).await;
    sbx::parse_kit_validate(result.code, &result.stdout, &result.stderr)
}

/// One kit doctor's `kits` check validates: its display label, the resolved
/// absolute reference, and that kit's unqualified arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KitCheck {
    pub label: String,
    pub reference: String,
    pub args: std::collections::BTreeMap<String, String>,
}

/// The kits doctor checks, for a sandbox config and the kits dir it names
/// local kits against: `daemoneye` with no arguments; then, for each profile
/// in name order, its workload, `daemoneye` and its mixins (each reference as
/// the profile wrote it) that resolve to a directory under `kits_dir`, with
/// `profile.kit_args[<basename>]`. Anything else (`shell`, `org/kit:tag`, a
/// path, a bare name with no directory, even an unseeded `daemoneye`) is
/// skipped: sbx would fetch it, pulling an image or cloning a repository.
/// Entries whose `(reference, args)` pair repeats an earlier one are dropped;
/// the first label wins.
pub fn kits_to_validate(cfg: &SandboxConfig, kits_dir: &std::path::Path) -> Vec<KitCheck> {
    type Args = std::collections::BTreeMap<String, String>;
    let mut out: Vec<KitCheck> = Vec::new();
    let mut push = |label: String, name: &str, args: Args| {
        let reference = resolve_kit_ref(name, kits_dir);
        if reference == name {
            return;
        }
        if !out
            .iter()
            .any(|k| k.reference == reference && k.args == args)
        {
            out.push(KitCheck {
                label,
                reference,
                args,
            });
        }
    };
    push("daemoneye".to_string(), "daemoneye", Args::new());
    let mut names: Vec<&String> = cfg.profile.keys().collect();
    names.sort();
    let daemoneye = "daemoneye".to_string();
    for name in names {
        let profile = &cfg.profile[name];
        for reference in std::iter::once(&profile.kit)
            .chain(std::iter::once(&daemoneye))
            .chain(profile.mixins.iter())
        {
            let basename = crate::config::kit_basename(reference);
            let args = profile.kit_args.get(&basename).cloned().unwrap_or_default();
            push(format!("{basename} (profile {name})"), reference, args);
        }
    }
    out
}

/// The `$HOME` a mount resolves against: [`crate::config::config_dir()`]'s
/// parent (config_dir is `$HOME/.daemoneye`), falling back to `/` when it
/// has no parent. `create_sandbox` and the `ensure_sandbox` pre-check both
/// pass this, so one profile gets one verdict and one argv.
pub fn mount_home() -> std::path::PathBuf {
    crate::config::config_dir()
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| std::path::PathBuf::from("/"))
}

/// The host directory holding every sandbox's scratch primary workspace:
/// `~/.daemoneye/var/run/sbx-workspaces`.
pub fn workspace_root() -> std::path::PathBuf {
    crate::config::var_run_dir().join("sbx-workspaces")
}

/// The scratch primary workspace directory of sandbox `name`, created only
/// when the profile has at least one mount.
pub fn workspace_dir(name: &str) -> std::path::PathBuf {
    workspace_root().join(name)
}

/// The workspace specs for one profile's create, in the profile's order:
/// `"<canonical host>:<path>:ro"` when the mount is read-only, or
/// `"<canonical host>:<path>"` when `writable`. These follow the workload
/// as positional sbx workspaces — the first, the scratch primary, is added
/// by [`create_sandbox`]. A cloud profile with any mount is refused (cloud
/// has no host mounts); each mount is checked with
/// [`crate::config::sandbox_mount::check_mount`], then its expanded host is
/// canonicalized (a missing path is refused, and symlinks are resolved so
/// the refusal check sees the real path) and refused with
/// [`crate::config::sandbox_mount::refused_mount`] against the canonical
/// `home` (falling back to `home` as given when it does not canonicalize).
pub fn resolve_mounts(
    profile: &crate::config::SandboxProfile,
    home: &std::path::Path,
) -> Result<Vec<String>, String> {
    if profile.cloud.is_some() && !profile.mounts.is_empty() {
        return Err("a cloud sandbox has no host mounts".to_string());
    }
    let canonical_home = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    let mut out = Vec::new();
    for mount in &profile.mounts {
        let host = crate::config::sandbox_mount::check_mount(mount, &canonical_home)?;
        let canonical = std::fs::canonicalize(&host).map_err(|_| {
            format!(
                "host {}: does not exist — create it, or fix the mount's `host`",
                mount.host
            )
        })?;
        if let Some(reason) =
            crate::config::sandbox_mount::refused_mount(&canonical, &canonical_home)
        {
            return Err(format!("host {}: {reason}", mount.host));
        }
        let ro = if mount.writable { "" } else { ":ro" };
        out.push(format!("{}:{}{}", canonical.display(), mount.path, ro));
    }
    Ok(out)
}

/// A sandbox that create finished making: its name and the create's stderr,
/// which a trial reads for credential and hook notes.
pub struct Created {
    pub name: String,
    pub stderr: String,
}

/// Create one sandbox for `id` of `kind`, with the named profile's network
/// plan, kit composition and the configured limits. The returned name is the
/// only handle the caller needs.
///
/// The workload, the daemon's `daemoneye` mixin and the profile's mixins are
/// resolved against `kits_dir`: a bare name that names a directory under it
/// becomes that directory's absolute path, anything else passes through
/// verbatim.
///
/// A half-configured sandbox is never handed back: if a per-host allow fails
/// after create, the sandbox is torn down before the error returns.
pub async fn create_sandbox(
    run: &SbxRunner,
    cfg: &crate::config::SandboxConfig,
    profile: Option<&str>,
    kind: SandboxKind,
    id: &str,
    kits_dir: &std::path::Path,
) -> anyhow::Result<String> {
    let profile = profile_for(cfg, profile);
    let name = sbx::sandbox_name(kind, id);
    let workload = resolve_kit_ref(&profile.kit, kits_dir);
    let mut mixins = vec![resolve_kit_ref("daemoneye", kits_dir)];
    mixins.extend(profile.mixins.iter().map(|m| resolve_kit_ref(m, kits_dir)));
    let created = create_with(run, cfg, &profile, &name, &workload, &mixins).await?;
    Ok(created.name)
}

/// Create one sandbox already named `name`, from `profile`, with `workload`
/// and `mixins` resolved. Holds everything from the network plan onward: the
/// shape, the mounts, the scratch workspace, the create and the allows. A
/// half-configured sandbox is never handed back: if a per-host allow fails
/// after create, the sandbox is torn down before the error returns.
pub async fn create_with(
    run: &SbxRunner,
    cfg: &crate::config::SandboxConfig,
    profile: &crate::config::SandboxProfile,
    name: &str,
    workload: &str,
    mixins: &[String],
) -> anyhow::Result<Created> {
    let plan = sbx::network_plan(profile).map_err(anyhow::Error::msg)?;
    let shape = sbx::CreateShape::from_profile(&cfg.limits.memory, cfg.limits.cpus, profile)
        .map_err(anyhow::Error::msg)?;
    let mounts = resolve_mounts(profile, &mount_home()).map_err(anyhow::Error::msg)?;
    let mut argv = sbx::create_args(name, &plan, &shape, workload, mixins, &profile.kit_args);
    if !mounts.is_empty() {
        // The scratch primary workspace: the first workspace must be
        // read-write, and is the sandbox's working directory.
        let primary = workspace_dir(name);
        std::fs::create_dir_all(&primary).map_err(|e| {
            anyhow::anyhow!("creating scratch workspace {}: {e}", primary.display())
        })?;
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = std::fs::set_permissions(&primary, std::fs::Permissions::from_mode(0o700)) {
            let _ = std::fs::remove_dir_all(&primary);
            return Err(anyhow::anyhow!(
                "setting the scratch workspace mode of {}: {e}",
                primary.display()
            ));
        }
        // The workload is the argv's last element, and workspaces follow
        // it: the primary first, then the profile's mounts.
        argv.push(primary.display().to_string());
        argv.extend(mounts.clone());
    }
    let created = run(argv).await;
    if created.code != Some(0) {
        if !profile.mounts.is_empty() {
            let _ = std::fs::remove_dir_all(workspace_dir(name));
        }
        return Err(anyhow::anyhow!(
            "creating sandbox {name}: {}",
            created.stderr.trim()
        ));
    }
    // A cloud create carried its allow hosts itself (`--allow-network`):
    // cloud has no post-create policy command.
    if let (NetworkPlan::Proxy { allow, .. }, false) = (&plan, sbx::is_cloud_sandbox(name)) {
        for host in allow {
            let allowed = run(sbx::policy_allow_args(name, host)).await;
            if allowed.code != Some(0) {
                let _ = teardown_sandbox(run, name).await;
                return Err(anyhow::anyhow!(
                    "allowing {host} egress in sandbox {name}: {}",
                    allowed.stderr.trim()
                ));
            }
        }
    }
    Ok(Created {
        name: name.to_string(),
        stderr: created.stderr,
    })
}

/// The sandbox's egress log, or `None` (with a `log::warn!`) when sbx fails
/// or prints something unrecognised. Never fails the caller.
pub async fn read_egress(run: &SbxRunner, sandbox: &str) -> Option<sbx::EgressAudit> {
    // A cloud policy log names its sandbox by the `sbx_…` id, never by name
    // (measured), so a cloud read first looks the id up in the listing.
    let key = if sbx::is_cloud_sandbox(sandbox) {
        cloud_sandbox_id(run, sandbox).await?
    } else {
        sandbox.to_string()
    };
    let out = run(sbx::policy_log_args(sandbox)).await;
    if out.code != Some(0) {
        log::warn!(
            "sbx policy log {sandbox} failed (exit {:?}): {}",
            out.code,
            out.stderr.trim()
        );
        return None;
    }
    match sbx::parse_policy_log(&out.stdout, &key) {
        Some(audit) => Some(audit),
        None => {
            log::warn!(
                "sbx policy log {sandbox} printed unrecognised output: {}",
                out.stdout.trim()
            );
            None
        }
    }
}

/// The `sbx_…` id of the cloud sandbox `name`, from `sbx --cloud ls
/// --json`; `None` (with a `log::warn!`) when the listing fails, is
/// unreadable, or has no row with that name and an id.
async fn cloud_sandbox_id(run: &SbxRunner, name: &str) -> Option<String> {
    let out = run(sbx::cloud_ls_args()).await;
    if out.code != Some(0) {
        log::warn!(
            "sbx --cloud ls failed (exit {:?}) looking up {name}: {}",
            out.code,
            out.stderr.trim()
        );
        return None;
    }
    let id = sbx::parse_ls_json(&out.stdout)
        .and_then(|rows| rows.into_iter().find(|r| r.name == name))
        .and_then(|row| row.id);
    if id.is_none() {
        log::warn!("sbx --cloud ls lists no id for {name}; its egress is not read");
    }
    id
}

/// The outcome of removing one sandbox. `Removed` covers the measured
/// already-gone case (`rm` reporting `not found`); `StoppedOnly` is the
/// locked-keychain case — the VM is stopped and removal is left to the next
/// sweep; `Failed` carries both commands' details.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Teardown {
    Removed,
    StoppedOnly { rm_error: String },
    Failed { error: String },
}

/// Remove one sandbox, falling back to `stop` when `rm -f` fails. The
/// measured locked-keychain case: `rm` fails while `stop` succeeds, so the
/// VM is stopped now and removal is left to the next sweep.
pub async fn teardown_sandbox(run: &SbxRunner, name: &str) -> Teardown {
    let removed = run(sbx::rm_args(&[name.to_string()])).await;
    let rm_error = removed.stderr.trim().to_string();
    if removed.code == Some(0) || rm_error.contains("not found") {
        remove_cloud_secrets(run, name).await;
        // The sandbox is gone; its scratch primary workspace would be an
        // orphan. `StoppedOnly` and `Failed` keep it, because the sandbox
        // still exists and the next sweep's teardown removes it.
        if let Err(e) = std::fs::remove_dir_all(workspace_dir(name))
            && e.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!("removing the scratch workspace of {name}: {e}");
        }
        return Teardown::Removed;
    }
    let stopped = run(sbx::stop_args(&[name.to_string()])).await;
    match stopped.code {
        Some(0) => Teardown::StoppedOnly { rm_error },
        _ => Teardown::Failed {
            error: format!("rm: {rm_error} ; stop: {}", stopped.stderr.trim()),
        },
    }
}

/// `sbx --cloud rm` leaves a sandbox's scoped secrets behind (measured;
/// local `rm` removes them), so a cloud teardown removes them itself. A
/// failure is logged and never changes the teardown's outcome. A local name
/// makes no call.
async fn remove_cloud_secrets(run: &SbxRunner, name: &str) {
    if !sbx::is_cloud_sandbox(name) {
        return;
    }
    if let Err(e) = crate::daemon::executor::sbx_secrets::remove_scoped_secrets(run, name).await {
        log::warn!("removing the secrets scoped to cloud sandbox {name}: {e}");
    }
}

/// What one sweep did. `failed` carries `(name, detail)` pairs; `list_error`
/// set means nothing was attempted because the listing itself failed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SweepReport {
    pub removed: Vec<String>,
    pub stopped: Vec<String>,
    pub failed: Vec<(String, String)>,
    pub list_error: Option<String>,
    /// Orphaned `de-*` secret scopes removed after the teardowns: scopes
    /// whose sandbox no longer exists — what a daemon that died between the
    /// set and the create leaves behind. Never `global`, never a
    /// non-`de-*` scope.
    pub secret_scopes_removed: Vec<String>,
}

/// Tear down every daemon sandbox no name in `live` owns. The targets come
/// from [`sbx::stale_daemon_sandboxes`], so a foreign sandbox — anything the
/// daemon did not name — is never touched, whatever its status.
pub async fn sweep_daemon_sandboxes(run: &SbxRunner, live: &[String]) -> SweepReport {
    let listed = run(sbx::ls_args()).await;
    if listed.code != Some(0) {
        return SweepReport {
            list_error: Some(listed.stderr.trim().to_string()),
            ..Default::default()
        };
    }
    let Some(sandboxes) = sbx::parse_ls_json(&listed.stdout) else {
        return SweepReport {
            list_error: Some("unrecognised sbx ls output".to_string()),
            ..Default::default()
        };
    };
    let mut report = SweepReport::default();
    // Cloud names are never the local sweep's: the cloud sweep owns them.
    let stale = sbx::stale_daemon_sandboxes(&sandboxes, live);
    for name in stale.into_iter().filter(|n| !sbx::is_cloud_sandbox(n)) {
        match teardown_sandbox(run, &name).await {
            Teardown::Removed => report.removed.push(name),
            Teardown::StoppedOnly { .. } => report.stopped.push(name),
            Teardown::Failed { error } => report.failed.push((name, error)),
        }
    }
    sweep_orphaned_secret_scopes(run, &sandboxes, live, &mut report).await;
    report
}

/// Remove the secret scopes a crash between the set and the create leaves
/// behind: a `de-*` scope whose name is neither a sandbox in the listing
/// (a stopped-only sandbox still exists, and so do its secrets) nor a name
/// in `live`. A failed or unreadable listing leaves the sandbox sweep's
/// result untouched and is logged once. Never `global`, never a
/// non-`de-*` scope.
async fn sweep_orphaned_secret_scopes(
    run: &SbxRunner,
    sandboxes: &[sbx::SandboxInfo],
    live: &[String],
    report: &mut SweepReport,
) {
    let listed = run(sbx::secret_ls_all_args()).await;
    if listed.code != Some(0) {
        log::warn!(
            "sbx secret ls --json failed during the startup sweep (exit {:?}): {}",
            listed.code,
            listed.stderr.trim()
        );
        return;
    }
    let Some(stored) = sbx::parse_secret_ls(&listed.stdout) else {
        log::warn!("unreadable sbx secret ls --json output during the startup sweep");
        return;
    };
    let mut seen: Vec<&str> = sandboxes.iter().map(|s| s.name.as_str()).collect();
    seen.extend(live.iter().map(String::as_str));
    let mut scopes: Vec<String> = Vec::new();
    for secret in &stored {
        let scope = secret.scope.as_str();
        if scope == "global"
            || !sbx::is_daemon_sandbox(scope)
            || sbx::is_cloud_sandbox(scope)
            || seen.contains(&scope)
            || scopes.iter().any(|s| s == scope)
        {
            continue;
        }
        scopes.push(scope.to_string());
    }
    for scope in scopes {
        let got = crate::daemon::executor::sbx_secrets::remove_scoped_secrets(run, &scope).await;
        match got {
            Ok(_) => report.secret_scopes_removed.push(scope),
            Err(e) => log::warn!("removing orphaned secret scope {scope} failed: {e}"),
        }
    }
}

/// Sweep this daemon's own cloud sandboxes: the ledger names not in
/// `live`. Cloud names are account-wide, so a `de-cloud-*` name the ledger
/// does not hold — another machine's daemon minted it — is never touched.
/// With no targets there is no sbx call. A listed target is torn down
/// (which removes its secrets); an unlisted one (ttl-deleted, or never
/// created) has its scoped secrets removed. Each success forgets the name;
/// a failed or unreadable listing touches nothing and keeps the ledger.
pub async fn sweep_cloud_sandboxes(run: &SbxRunner, live: &[String]) -> SweepReport {
    use crate::daemon::executor::sbx_cloud_ledger as ledger;
    let targets: Vec<String> = ledger::names()
        .into_iter()
        .filter(|n| !live.contains(n))
        .collect();
    let mut report = SweepReport::default();
    if targets.is_empty() {
        return report;
    }
    let listed = run(sbx::cloud_ls_args()).await;
    let Some(sandboxes) = sbx::parse_ls_json(&listed.stdout).filter(|_| listed.code == Some(0))
    else {
        report.list_error = Some(if listed.code == Some(0) {
            "unrecognised sbx --cloud ls output".to_string()
        } else {
            listed.stderr.trim().to_string()
        });
        return report;
    };
    for name in targets {
        if sandboxes.iter().any(|s| s.name == name) {
            match teardown_sandbox(run, &name).await {
                Teardown::Removed => {
                    ledger::forget(&name);
                    report.removed.push(name);
                }
                Teardown::StoppedOnly { .. } => report.stopped.push(name),
                Teardown::Failed { error } => report.failed.push((name, error)),
            }
            continue;
        }
        match crate::daemon::executor::sbx_secrets::remove_scoped_secrets(run, &name).await {
            Ok(_) => {
                ledger::forget(&name);
                report.secret_scopes_removed.push(name);
            }
            Err(e) => report.failed.push((name, e)),
        }
    }
    report
}

/// The startup cloud sweep: `None` when the ledger is empty (no sbx call),
/// `Err(reason)` when the cloud preflight fails (nothing swept), else the
/// [`sweep_cloud_sandboxes`] report. Independent of the local preflight:
/// cloud needs no local sbx daemon.
pub async fn startup_cloud_sweep(
    run: &SbxRunner,
    live: &[String],
) -> Option<Result<SweepReport, String>> {
    if crate::daemon::executor::sbx_cloud_ledger::names().is_empty() {
        return None;
    }
    Some(match cloud_preflight(run).await {
        Err(reason) => Err(sbx::describe_unavailable(&reason)),
        Ok(_) => Ok(sweep_cloud_sandboxes(run, live).await),
    })
}

/// Remove the scratch primary workspaces of sandboxes that no longer exist:
/// every real directory directly under `root` whose name starts with `de-`
/// and is not in `keep`. A symlink is never removed, and a missing `root`
/// removes nothing. Returns the removed names, sorted.
pub fn sweep_orphaned_workspaces(root: &std::path::Path, keep: &[String]) -> Vec<String> {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };
    let mut removed = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let meta = match entry.path().symlink_metadata() {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        if !meta.is_dir() || !name.starts_with("de-") || keep.iter().any(|k| k == &name) {
            continue;
        }
        if std::fs::remove_dir_all(entry.path()).is_ok() {
            removed.push(name);
        }
    }
    removed.sort();
    removed
}

/// The operator-facing warning when the sandbox is unusable at daemon
/// startup, or `None` when preflight succeeds. The startup task logs it and
/// still sweeps: an sbx problem must not stop the daemon from starting.
pub async fn startup_preflight_warning(run: &SbxRunner) -> Option<String> {
    match preflight(run).await {
        Ok(_) => None,
        Err(reason) => Some(sbx::describe_unavailable(&reason)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::executor::ghost_sandbox::test_support::push_ready;
    use crate::shell::sbx::CreateShape;
    use futures_util::FutureExt;
    use std::sync::Arc;
    use std::sync::Mutex;

    type CannedRuns = Arc<Mutex<Vec<VmRun>>>;

    fn fake_runner(canned: CannedRuns, calls: Arc<Mutex<Vec<Vec<String>>>>) -> SbxRunner {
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
            async move { run }.boxed()
        })
    }

    /// A runner plus the handles a test reads: every argv in order, and the
    /// FIFO queue of runs the fake hands back (a drained queue answers
    /// `Some(0)` with empty output, so late teardowns succeed by default).
    fn fake() -> (SbxRunner, Arc<Mutex<Vec<Vec<String>>>>, CannedRuns) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let canned: CannedRuns = Arc::new(Mutex::new(Vec::new()));
        let runner = fake_runner(Arc::clone(&canned), Arc::clone(&calls));
        (runner, calls, canned)
    }

    fn run(code: Option<i32>, stdout: &str, stderr: &str) -> VmRun {
        VmRun {
            code,
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
        }
    }

    fn ok_run(stdout: &str) -> VmRun {
        run(Some(0), stdout, "")
    }

    fn ok_daemon_running() -> VmRun {
        ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.54.1/daemon-status-running.json"
        ))
    }

    fn ok_daemon_stopped() -> VmRun {
        ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.54.1/daemon-status-stopped.json"
        ))
    }

    fn default_config() -> crate::config::SandboxConfig {
        crate::config::SandboxConfig::default()
    }

    /// A fake whose first call (the create) fails with the given stderr;
    /// later calls (teardowns) succeed by default.
    fn fake_failing_create() -> (SbxRunner, Arc<Mutex<Vec<Vec<String>>>>, CannedRuns) {
        let (runner, calls, canned) = fake();
        canned
            .lock()
            .unwrap()
            .push(run(Some(1), "", "create failed: no such image"));
        (runner, calls, canned)
    }

    fn proxy_profile(allow: &[&str]) -> crate::config::SandboxProfile {
        crate::config::SandboxProfile {
            network: crate::config::SandboxNetwork::Proxy(crate::config::ProxyRules {
                allow: allow.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn profiled_config(
        profile: &str,
        p: crate::config::SandboxProfile,
    ) -> crate::config::SandboxConfig {
        let mut cfg = default_config();
        cfg.profile.insert(profile.to_string(), p);
        cfg
    }

    #[tokio::test]
    async fn read_egress_parses_a_successful_log() {
        let sandbox = "de-ghost-r1";
        let log = format!(
            r#"{{"blocked_hosts": [], "allowed_hosts": [
            {{"host": "github.com:443", "vm_name": "{sandbox}", "count_since": 1}}
        ]}}"#
        );
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(ok_run(&log));

        let got = read_egress(&runner, sandbox).await;

        assert_eq!(
            got,
            Some(sbx::EgressAudit {
                allowed: vec![sbx::EgressEntry {
                    host: "github.com:443".to_string(),
                    vm_name: sandbox.to_string(),
                    count_since: 1,
                }],
                blocked: Vec::new(),
            }),
            "the one-entry log parses to that entry"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![sbx::policy_log_args(sandbox)],
            "exactly one `policy log <name> --json` call"
        );
    }

    #[tokio::test]
    async fn read_egress_is_none_on_failure() {
        let (runner, calls, canned) = fake();
        canned
            .lock()
            .unwrap()
            .push(run(Some(1), "", "error: daemon gone"));
        let got = read_egress(&runner, "de-ghost-r1").await;
        assert_eq!(
            got, None,
            "a failed sbx run is None, never an error for the caller"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![sbx::policy_log_args("de-ghost-r1")]
        );

        let (runner, _calls, canned) = fake();
        canned.lock().unwrap().push(ok_run("garbage"));
        let got = read_egress(&runner, "de-ghost-r1").await;
        assert_eq!(
            got, None,
            "unrecognised output is None, never an error for the caller"
        );
    }

    #[test]
    fn profile_for_defaults_to_no_egress() {
        let cfg = default_config();
        assert_eq!(
            profile_for(&cfg, None).network,
            crate::config::SandboxNetwork::None
        );
        assert_eq!(
            profile_for(&cfg, Some("researcher")).network,
            crate::config::SandboxNetwork::None,
            "an unconfigured name must not acquire egress"
        );

        let cfg = profiled_config("researcher", proxy_profile(&["a.example"]));
        let p = profile_for(&cfg, Some("researcher"));
        assert_eq!(
            p.network,
            crate::config::SandboxNetwork::Proxy(crate::config::ProxyRules {
                allow: vec!["a.example".to_string()],
                deny: Vec::new(),
            })
        );
    }

    #[tokio::test]
    async fn preflight_accepts_the_measured_outputs() {
        let (runner, calls, canned) = fake();
        push_ready(&canned);

        let got = preflight(&runner).await;

        assert_eq!(got, Ok("v0.54.1".to_string()));
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                sbx::version_args(),
                sbx::daemon_status_args(),
                sbx::ls_args()
            ],
            "preflight must run the version probe, the daemon probe, then the list probe"
        );
    }

    #[tokio::test]
    async fn startup_preflight_warning_is_silent_when_sbx_is_ready() {
        let (runner, _calls, canned) = fake();
        push_ready(&canned);

        let got = startup_preflight_warning(&runner).await;

        assert_eq!(got, None);
    }

    #[tokio::test]
    async fn startup_preflight_warning_names_a_stopped_daemon() {
        let (runner, _calls, canned) = fake();
        canned.lock().unwrap().push(ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.54.1/version.txt"
        )));
        canned.lock().unwrap().push(ok_daemon_stopped());

        let got = startup_preflight_warning(&runner).await;

        let text = got.expect("the stopped daemon is a warning");
        assert!(
            text.contains("not running"),
            "the warning names the daemon: {text}"
        );
    }

    #[tokio::test]
    async fn preflight_reports_a_spawn_failure() {
        let (runner, _calls, canned) = fake();
        canned.lock().unwrap().push(ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.54.1/version.txt"
        )));
        canned
            .lock()
            .unwrap()
            .push(run(None, "", "spawning sbx: No such file"));

        let got = preflight(&runner).await;

        assert_eq!(
            got,
            Err(SbxUnavailable::SpawnFailed {
                detail: "spawning sbx: No such file".to_string()
            })
        );
    }

    #[tokio::test]
    async fn preflight_reports_a_daemon_spawn_failure() {
        let (runner, _calls, canned) = fake();
        canned.lock().unwrap().push(ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.54.1/version.txt"
        )));
        canned.lock().unwrap().push(run(None, "", "timed out"));

        let got = preflight(&runner).await;

        assert_eq!(
            got,
            Err(SbxUnavailable::SpawnFailed {
                detail: "timed out".to_string()
            }),
            "the daemon probe's spawn failure must surface too"
        );
    }

    #[tokio::test]
    async fn preflight_reports_a_locked_keychain() {
        let (runner, _calls, canned) = fake();
        canned.lock().unwrap().push(ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.54.1/version.txt"
        )));
        canned.lock().unwrap().push(run(
            Some(0),
            include_str!("../../../tests/fixtures/sbx/v0.54.1/daemon-status-running.json"),
            "WARN: failed to list stored credentials … the OS keychain is locked\n",
        ));

        let got = preflight(&runner).await;

        assert_eq!(got, Err(SbxUnavailable::KeychainLocked));
    }

    #[tokio::test]
    async fn preflight_does_not_list_when_the_daemon_is_stopped() {
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.54.1/version.txt"
        )));
        canned.lock().unwrap().push(ok_daemon_stopped());

        let got = preflight(&runner).await;

        assert_eq!(
            got,
            Err(SbxUnavailable::DaemonNotRunning {
                detail: "stopped".to_string()
            })
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![sbx::version_args(), sbx::daemon_status_args()],
            "the list probe must not run: it would start the stopped daemon"
        );
    }

    #[tokio::test]
    async fn preflight_lists_after_a_ready_daemon() {
        let (runner, calls, canned) = fake();
        push_ready(&canned);

        let got = preflight(&runner).await;

        assert_eq!(got, Ok("v0.54.1".to_string()));
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                sbx::version_args(),
                sbx::daemon_status_args(),
                sbx::ls_args(),
            ],
            "the list probe runs third, after version and daemon classified Ok"
        );
    }

    #[tokio::test]
    async fn preflight_reports_a_signed_out_sbx() {
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.54.1/version.txt"
        )));
        canned.lock().unwrap().push(ok_daemon_running());
        canned.lock().unwrap().push(run(
            Some(1),
            "",
            include_str!("../../../tests/fixtures/sbx/v0.54.1/not-signed-in-stderr.txt"),
        ));

        let got = preflight(&runner).await;

        assert_eq!(got, Err(SbxUnavailable::NotAuthenticated));
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                sbx::version_args(),
                sbx::daemon_status_args(),
                sbx::ls_args(),
            ],
            "the signed-out error only shows on the list probe"
        );
        assert!(
            sbx::describe_unavailable(&SbxUnavailable::NotAuthenticated).contains("sbx login"),
            "the message names the fix"
        );
    }

    #[tokio::test]
    async fn create_sandbox_runs_create_with_limits_and_no_egress() {
        let (runner, calls, _canned) = fake();
        let cfg = default_config();
        let kits = std::path::Path::new("/nonexistent-kits");

        let got = create_sandbox(&runner, &cfg, None, SandboxKind::Ghost, "r1", kits)
            .await
            .expect("the default profile is network none");

        assert_eq!(got, "de-ghost-r1");
        assert_eq!(
            *calls.lock().unwrap(),
            vec![sbx::create_args(
                "de-ghost-r1",
                &NetworkPlan::None,
                &CreateShape::Local {
                    memory: "1g".to_string(),
                    cpus: 2.0,
                },
                "shell",
                &["daemoneye".to_string()],
                &Default::default(),
            )],
            "a network-none profile needs no follow-up policy calls"
        );
    }

    #[tokio::test]
    async fn create_sandbox_passes_each_mount_as_a_workspace_after_the_workload() {
        let (_home, _dir) = crate::test_home();
        let host_ro = tempfile::tempdir().expect("a temp host directory outside any HOME");
        let host_rw = tempfile::tempdir().expect("a second temp host directory");
        let profile = crate::config::SandboxProfile {
            mounts: vec![
                crate::config::sandbox_mount::SandboxMount {
                    writable: false,
                    host: host_ro.path().display().to_string(),
                    path: "/mnt/ro".to_string(),
                },
                crate::config::sandbox_mount::SandboxMount {
                    writable: true,
                    host: host_rw.path().display().to_string(),
                    path: "/mnt/rw".to_string(),
                },
            ],
            ..Default::default()
        };
        let cfg = profiled_config("researcher", profile);
        let kits = std::path::Path::new("/nonexistent-kits");
        let (runner, calls, _canned) = fake();

        let got = create_sandbox(
            &runner,
            &cfg,
            Some("researcher"),
            SandboxKind::Ghost,
            "r1",
            kits,
        )
        .await
        .expect("a mount of a real tempdir succeeds");

        assert_eq!(got, "de-ghost-r1");
        let argv = &calls.lock().unwrap()[0];
        assert!(
            !argv.iter().any(|a| a == "--mount"),
            "a mount is a positional workspace, never a `--mount` flag: {argv:?}"
        );
        let mut expected = sbx::create_args(
            "de-ghost-r1",
            &NetworkPlan::None,
            &CreateShape::Local {
                memory: "1g".to_string(),
                cpus: 2.0,
            },
            "shell",
            &["daemoneye".to_string()],
            &Default::default(),
        );
        // The workload is the argv's last element, and workspaces follow
        // it: the scratch primary first, then the profile's mounts.
        let primary = workspace_dir("de-ghost-r1");
        expected.push(primary.display().to_string());
        expected.push(format!("{}:/mnt/ro:ro", host_ro.path().display()));
        expected.push(format!("{}:/mnt/rw", host_rw.path().display()));
        assert_eq!(
            argv, &expected,
            "the workspaces follow the workload: {argv:?}"
        );
        let meta = std::fs::metadata(&primary).expect("the scratch primary exists");
        assert!(meta.is_dir(), "the scratch primary is a directory");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            meta.permissions().mode() & 0o777,
            0o700,
            "the scratch primary is 0700: {:o}",
            meta.permissions().mode()
        );
    }

    #[tokio::test]
    async fn create_sandbox_without_mounts_makes_no_workspace() {
        let (_home, _dir) = crate::test_home();
        let cfg = default_config();
        let kits = std::path::Path::new("/nonexistent-kits");
        let (runner, calls, _canned) = fake();

        create_sandbox(&runner, &cfg, None, SandboxKind::Ghost, "r1", kits)
            .await
            .expect("a profile without mounts creates as before");

        assert_eq!(
            *calls.lock().unwrap(),
            vec![sbx::create_args(
                "de-ghost-r1",
                &NetworkPlan::None,
                &CreateShape::Local {
                    memory: "1g".to_string(),
                    cpus: 2.0,
                },
                "shell",
                &["daemoneye".to_string()],
                &Default::default(),
            )],
            "no mount: today's argv exactly, no workspace argument"
        );
        assert!(
            !workspace_root().exists(),
            "no mounts: no workspace directory and no root"
        );
    }

    #[tokio::test]
    async fn create_sandbox_removes_the_workspace_when_the_create_fails() {
        let (_home, _dir) = crate::test_home();
        let host = tempfile::tempdir().expect("a temp host directory outside any HOME");
        let profile = crate::config::SandboxProfile {
            mounts: vec![crate::config::sandbox_mount::SandboxMount {
                writable: false,
                host: host.path().display().to_string(),
                path: "/mnt/data".to_string(),
            }],
            ..Default::default()
        };
        let cfg = profiled_config("researcher", profile);
        let kits = std::path::Path::new("/nonexistent-kits");
        let (runner, calls, _canned) = fake_failing_create();

        let err = create_sandbox(
            &runner,
            &cfg,
            Some("researcher"),
            SandboxKind::Ghost,
            "r1",
            kits,
        )
        .await
        .expect_err("a failing create is an Err");

        assert!(
            err.to_string().contains("creating sandbox"),
            "the create failure is reported: {err}"
        );
        assert!(
            !workspace_dir("de-ghost-r1").exists(),
            "the scratch primary is removed after a failed create"
        );
        assert_eq!(calls.lock().unwrap().len(), 1, "only the create ran");
    }

    #[tokio::test]
    async fn create_sandbox_expands_a_tilde_mount_against_home() {
        let (_guard, home) = crate::test_home();
        std::fs::create_dir_all(home.path().join("etc")).expect("create $HOME/etc");
        std::fs::create_dir_all(home.path().join(".daemoneye/etc"))
            .expect("create $HOME/.daemoneye/etc");
        let profile = crate::config::SandboxProfile {
            mounts: vec![crate::config::sandbox_mount::SandboxMount {
                writable: false,
                host: "~/etc".to_string(),
                path: "/mnt/etc".to_string(),
            }],
            ..Default::default()
        };
        let cfg = profiled_config("researcher", profile);
        let kits = std::path::Path::new("/nonexistent-kits");
        let (runner, calls, _canned) = fake();

        create_sandbox(
            &runner,
            &cfg,
            Some("researcher"),
            SandboxKind::Ghost,
            "r1",
            kits,
        )
        .await
        .expect("a `~/etc` mount of a real directory succeeds");

        let argv = &calls.lock().unwrap()[0];
        let canonical_home = home.path().canonicalize().expect("a canonical temp HOME");
        let expected = format!("{}:/mnt/etc:ro", canonical_home.join("etc").display());
        assert!(
            argv.contains(&expected),
            "the workspace spec binds `$HOME/etc`, canonicalized: {argv:?}"
        );
        assert!(
            !argv.iter().any(|a| a.contains(".daemoneye/etc")),
            "no argument binds anything under `.daemoneye/etc`: {argv:?}"
        );
    }

    #[tokio::test]
    async fn create_sandbox_refuses_sbx_state_under_home() {
        let (_guard, home) = crate::test_home();
        let sbx_dir = home.path().join(".sbx");
        std::fs::create_dir_all(&sbx_dir).expect("create $HOME/.sbx");
        let profile = crate::config::SandboxProfile {
            mounts: vec![crate::config::sandbox_mount::SandboxMount {
                writable: false,
                host: sbx_dir.display().to_string(),
                path: "/mnt/sbx".to_string(),
            }],
            ..Default::default()
        };
        let cfg = profiled_config("researcher", profile);
        let kits = std::path::Path::new("/nonexistent-kits");
        let (runner, calls, _canned) = fake();

        let err = create_sandbox(
            &runner,
            &cfg,
            Some("researcher"),
            SandboxKind::Ghost,
            "r1",
            kits,
        )
        .await
        .expect_err("a mount of sbx's own state is refused");

        assert!(
            err.to_string().contains(".sbx"),
            "the refusal names `.sbx`: {err}"
        );
        assert!(
            calls.lock().unwrap().is_empty(),
            "a refused mount makes no sbx call at all"
        );
    }

    #[tokio::test]
    async fn create_sandbox_refuses_a_refused_mount_before_any_sbx_call() {
        // A temp HOME: were the refusal to regress, the create would make
        // its scratch workspace under `HOME`.
        let (_home, _dir) = crate::test_home();
        let profile = crate::config::SandboxProfile {
            mounts: vec![crate::config::sandbox_mount::SandboxMount {
                writable: false,
                host: "/".to_string(),
                path: "/mnt/root".to_string(),
            }],
            ..Default::default()
        };
        let cfg = profiled_config("researcher", profile);
        let (runner, calls, _canned) = fake();
        let kits = std::path::Path::new("/nonexistent-kits");

        let got = create_sandbox(
            &runner,
            &cfg,
            Some("researcher"),
            SandboxKind::Ghost,
            "r1",
            kits,
        )
        .await
        .expect_err("a `/` mount must refuse");

        assert!(
            got.to_string().contains('/'),
            "the refusal names the refused path: {got}"
        );
        assert!(
            calls.lock().unwrap().is_empty(),
            "no sbx call runs before the refusal: {:?}",
            calls.lock().unwrap()
        );
    }

    #[tokio::test]
    async fn teardown_sandbox_removes_the_workspace() {
        let (_home, _dir) = crate::test_home();
        let (runner, calls, canned) = fake();
        let name = "de-ghost-r1";
        let dir = workspace_dir(name);
        std::fs::create_dir_all(&dir).expect("create the scratch primary");
        std::fs::write(dir.join("marker"), "x").expect("a file inside the primary");

        let got = teardown_sandbox(&runner, name).await;
        assert_eq!(
            got,
            Teardown::Removed,
            "a successful rm removes the sandbox"
        );
        assert!(
            !dir.exists(),
            "the scratch primary is gone after a successful teardown"
        );

        let second = "de-ghost-r2";
        let second_dir = workspace_dir(second);
        std::fs::create_dir_all(&second_dir).expect("create the second primary");
        canned
            .lock()
            .unwrap()
            .push(run(Some(1), "", "rm failed: sandbox is running"));
        canned.lock().unwrap().push(run(Some(0), "", ""));

        let got = teardown_sandbox(&runner, second).await;
        assert!(
            matches!(got, Teardown::StoppedOnly { .. }),
            "a failed rm with a successful stop leaves the sandbox stopped: {got:?}"
        );
        assert!(
            second_dir.exists(),
            "a stopped-only sandbox keeps its scratch primary for the next sweep"
        );
        assert_eq!(calls.lock().unwrap().len(), 3, "rm, rm, stop");
    }

    #[test]
    fn sweep_orphaned_workspaces_keeps_live_and_removes_the_rest() {
        let root = tempfile::tempdir().expect("a temp workspace root");
        let root = root.path();
        for name in ["de-ghost-a", "de-ghost-b", "notours"] {
            std::fs::create_dir_all(root.join(name)).expect("create the workspace directory");
        }
        std::fs::write(root.join("de-file"), "x").expect("a regular file");

        let got = sweep_orphaned_workspaces(root, &["de-ghost-a".to_string()]);
        assert_eq!(got, vec!["de-ghost-b".to_string()]);
        assert!(root.join("de-ghost-a").exists(), "the live workspace stays");
        assert!(!root.join("de-ghost-b").exists(), "the orphan goes");
        assert!(root.join("notours").exists(), "a non-`de-` name stays");
        assert!(
            root.join("de-file").is_file(),
            "a regular file is never removed"
        );
        assert_eq!(
            sweep_orphaned_workspaces(&root.join("missing"), &[]),
            Vec::<String>::new(),
            "a missing root removes nothing"
        );
    }

    #[test]
    fn resolve_mounts_refuses_a_missing_host_and_a_cloud_profile() {
        let missing = crate::config::SandboxProfile {
            mounts: vec![crate::config::sandbox_mount::SandboxMount {
                writable: false,
                host: "/nonexistent-mount-host-xyz".to_string(),
                path: "/mnt/x".to_string(),
            }],
            ..Default::default()
        };
        let home = std::path::Path::new("/home/u");
        let got = resolve_mounts(&missing, home).expect_err("a missing host refuses");
        assert!(
            got.contains("/nonexistent-mount-host-xyz") && got.contains("does not exist"),
            "the refusal names the missing path: {got}"
        );

        let cloud = crate::config::SandboxProfile {
            mounts: vec![crate::config::sandbox_mount::SandboxMount {
                writable: false,
                host: "/srv/x".to_string(),
                path: "/mnt/x".to_string(),
            }],
            cloud: Some(crate::config::CloudProfile::default()),
            ..Default::default()
        };
        let got = resolve_mounts(&cloud, home).expect_err("a cloud profile with a mount refuses");
        assert!(
            got.contains("a cloud sandbox has no host mounts"),
            "the refusal names the cloud rule: {got}"
        );
    }

    #[tokio::test]
    async fn create_sandbox_applies_each_allow_after_create() {
        let (runner, calls, _canned) = fake();
        let cfg = profiled_config("researcher", proxy_profile(&["a.example", "b.example"]));
        let kits = std::path::Path::new("/nonexistent-kits");

        let got = create_sandbox(
            &runner,
            &cfg,
            Some("researcher"),
            SandboxKind::Ghost,
            "r1",
            kits,
        )
        .await
        .expect("both allows succeed");

        assert_eq!(got, "de-ghost-r1");
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                sbx::create_args(
                    "de-ghost-r1",
                    &NetworkPlan::Proxy {
                        allow: vec!["a.example".to_string(), "b.example".to_string()],
                        deny: Vec::new(),
                    },
                    &CreateShape::Local {
                        memory: "1g".to_string(),
                        cpus: 2.0,
                    },
                    "shell",
                    &["daemoneye".to_string()],
                    &Default::default(),
                ),
                sbx::policy_allow_args("de-ghost-r1", "a.example"),
                sbx::policy_allow_args("de-ghost-r1", "b.example"),
            ],
            "create first, then each allow in the profile's order"
        );
    }

    #[tokio::test]
    async fn create_sandbox_tears_down_when_an_allow_fails() {
        let kits = std::path::Path::new("/nonexistent-kits");
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(ok_run("")); // create succeeds
        canned.lock().unwrap().push(run(Some(1), "", "boom")); // the first allow fails
        let cfg = profiled_config("researcher", proxy_profile(&["a.example", "b.example"]));

        let got = create_sandbox(
            &runner,
            &cfg,
            Some("researcher"),
            SandboxKind::Ghost,
            "r1",
            kits,
        )
        .await;

        let err = got.expect_err("a failed allow must not hand back the sandbox");
        let msg = err.to_string();
        assert!(
            msg.contains("a.example"),
            "the error must name the host that failed: {msg}"
        );
        assert!(
            msg.contains("boom"),
            "the error must carry sbx's detail: {msg}"
        );
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 3, "create, the failed allow, then the rm");
        assert_eq!(
            calls[2],
            sbx::rm_args(&["de-ghost-r1".to_string()]),
            "a half-configured sandbox must be torn down, never handed back"
        );
    }

    #[tokio::test]
    async fn create_sandbox_rejects_an_invalid_profile_without_running_sbx() {
        let kits = std::path::Path::new("/nonexistent-kits");
        let (runner, calls, _canned) = fake();
        let cfg = profiled_config(
            "researcher",
            crate::config::SandboxProfile {
                cloud: Some(crate::config::CloudProfile {
                    ttl: crate::config::ConfigDuration::from_secs(0),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );

        let got = create_sandbox(
            &runner,
            &cfg,
            Some("researcher"),
            SandboxKind::Ghost,
            "r1",
            kits,
        )
        .await;

        assert!(got.is_err(), "a zero cloud ttl must be an Err");
        assert!(
            calls.lock().unwrap().is_empty(),
            "a rejected profile must never reach sbx"
        );
    }

    #[tokio::test]
    async fn create_sandbox_reports_a_failed_create() {
        let kits = std::path::Path::new("/nonexistent-kits");
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(run(Some(1), "", "boom"));

        let got = create_sandbox(
            &runner,
            &default_config(),
            None,
            SandboxKind::Ghost,
            "r1",
            kits,
        )
        .await;

        let err = got.expect_err("a failed create must be an Err");
        assert!(
            err.to_string().contains("boom"),
            "the error must carry sbx's stderr: {err}"
        );
        assert_eq!(
            calls.lock().unwrap().len(),
            1,
            "a failed create must not run any follow-up call"
        );
    }

    #[tokio::test]
    async fn teardown_removes_or_treats_not_found_as_removed() {
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(ok_run(""));

        assert_eq!(
            teardown_sandbox(&runner, "de-ghost-r1").await,
            Teardown::Removed
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![sbx::rm_args(&["de-ghost-r1".to_string()])],
            "a clean rm needs no stop"
        );

        calls.lock().unwrap().clear();
        canned
            .lock()
            .unwrap()
            .push(run(Some(1), "", "error: sandbox 'de-ghost-r1' not found"));
        assert_eq!(
            teardown_sandbox(&runner, "de-ghost-r1").await,
            Teardown::Removed,
            "already gone is removed"
        );
        assert_eq!(
            calls.lock().unwrap().len(),
            1,
            "a not-found rm must not fall back to stop"
        );
    }

    #[tokio::test]
    async fn teardown_falls_back_to_stop_when_rm_fails() {
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(run(
            Some(1),
            "",
            "error: rm de-ghost-r1: snapshot associated scoped secrets: … the OS keychain is locked …",
        ));
        canned.lock().unwrap().push(ok_run(""));

        let got = teardown_sandbox(&runner, "de-ghost-r1").await;

        assert_eq!(
            got,
            Teardown::StoppedOnly {
                rm_error: "error: rm de-ghost-r1: snapshot associated scoped secrets: … the OS keychain is locked …".to_string()
            },
            "the locked keychain stops the VM; removal is the next sweep's job"
        );
        assert!(
            matches!(&got, Teardown::StoppedOnly { rm_error } if rm_error.contains("keychain")),
            "the rm detail is carried for the operator: {got:?}"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                sbx::rm_args(&["de-ghost-r1".to_string()]),
                sbx::stop_args(&["de-ghost-r1".to_string()]),
            ],
            "the stop fallback must actually run"
        );
    }

    #[tokio::test]
    async fn teardown_reports_when_rm_and_stop_both_fail() {
        let (runner, _calls, canned) = fake();
        canned.lock().unwrap().push(run(Some(1), "", "rm-boom"));
        canned.lock().unwrap().push(run(Some(1), "", "stop-boom"));

        let got = teardown_sandbox(&runner, "de-ghost-r1").await;

        assert_eq!(
            got,
            Teardown::Failed {
                error: "rm: rm-boom ; stop: stop-boom".to_string()
            }
        );
    }

    #[tokio::test]
    async fn sweep_removes_only_stale_daemon_sandboxes() {
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(ok_run(
            r#"{"sandboxes":[{"name":"de-ghost-a","status":"running"},{"name":"de-ghost-b","status":"running"},{"name":"de-probe-a","status":"running"},{"name":"claude-x","status":"stopped"}]}"#,
        ));

        let report = sweep_daemon_sandboxes(&runner, &["de-ghost-b".to_string()]).await;

        assert_eq!(report.removed, vec!["de-ghost-a".to_string()]);
        assert!(report.stopped.is_empty());
        assert!(report.failed.is_empty());
        assert_eq!(report.list_error, None);
        for argv in calls.lock().unwrap().iter() {
            for name in ["de-probe-a", "claude-x", "de-ghost-b"] {
                assert!(
                    !argv.iter().any(|a| a.contains(name)),
                    "the sweep must never touch {name}: argv {argv:?}"
                );
            }
        }
    }

    #[tokio::test]
    async fn sweep_reports_an_unreadable_listing() {
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(run(Some(1), "", "ls-boom"));

        let report = sweep_daemon_sandboxes(&runner, &[]).await;

        assert_eq!(report.list_error, Some("ls-boom".to_string()));
        assert!(report.removed.is_empty() && report.stopped.is_empty() && report.failed.is_empty());
        assert_eq!(
            calls.lock().unwrap().len(),
            1,
            "a failed listing must not be followed by any teardown call"
        );
    }

    #[tokio::test]
    async fn sweep_reports_an_unparsable_listing() {
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(ok_run("No sandboxes found."));

        let report = sweep_daemon_sandboxes(&runner, &[]).await;

        assert_eq!(
            report.list_error,
            Some("unrecognised sbx ls output".to_string())
        );
        assert!(report.removed.is_empty() && report.stopped.is_empty() && report.failed.is_empty());
        assert_eq!(calls.lock().unwrap().len(), 1, "no teardown call follows");
    }

    #[tokio::test]
    async fn sweep_reports_a_stopped_only_teardown_and_a_failure() {
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(ok_run(
            r#"{"sandboxes":[{"name":"de-ghost-a","status":"running"},{"name":"de-ghost-b","status":"running"}]}"#,
        ));
        canned
            .lock()
            .unwrap()
            .push(run(Some(1), "", "rm: keychain locked"));
        canned.lock().unwrap().push(ok_run("")); // stop of a
        canned.lock().unwrap().push(run(Some(1), "", "nope")); // rm of b
        canned.lock().unwrap().push(run(Some(1), "", "nope")); // stop of b

        let report = sweep_daemon_sandboxes(&runner, &[]).await;

        assert_eq!(report.removed, Vec::<String>::new());
        assert_eq!(report.stopped, vec!["de-ghost-a".to_string()]);
        assert_eq!(
            report.failed,
            vec![(
                "de-ghost-b".to_string(),
                "rm: nope ; stop: nope".to_string()
            )]
        );
        let stopped_only = calls.lock().unwrap();
        assert_eq!(stopped_only[0], sbx::ls_args(), "the sweep must list first");
        assert_eq!(
            stopped_only[2],
            sbx::stop_args(&["de-ghost-a".to_string()]),
            "the locked-keychain sandbox gets the stop fallback"
        );
    }

    fn daemon_sandbox(name: &str, status: &str) -> sbx::SandboxInfo {
        sbx::SandboxInfo {
            name: name.to_string(),
            status: status.to_string(),
            id: None,
        }
    }

    /// The every-scope secret listing the tests name: the `global` capture
    /// plus the sandbox capture re-scoped to `scope`, merged into the single
    /// object the no-scope-flag `sbx secret ls --json` prints. Built from
    /// the fixture JSON, never by hand.
    fn mixed_secret_listing(scope: &str) -> String {
        fn json(file: &str) -> serde_json::Value {
            serde_json::from_str(file).expect("fixture secret ls json")
        }
        let mut merged = json(include_str!(
            "../../../tests/fixtures/sbx/v0.55.0/secret-ls-global.json"
        ));
        let sandbox = json(include_str!(
            "../../../tests/fixtures/sbx/v0.55.0/secret-ls-sandbox.json"
        ));
        for key in ["secrets", "custom_secrets"] {
            if let (Some(dst), Some(src)) = (
                merged.get_mut(key).and_then(|v| v.as_array_mut()),
                sandbox.get(key).and_then(|v| v.as_array().cloned()),
            ) {
                let mut src = src;
                for entry in &mut src {
                    if let Some(s) = entry.get_mut("scope") {
                        *s = serde_json::Value::String(scope.to_string());
                    }
                }
                dst.extend(src);
            }
        }
        // A foreign scope (`my-sandbox`) the daemon must never touch or
        // show, appended last so the filter is what keeps it out.
        if let Some(customs) = merged
            .get_mut("custom_secrets")
            .and_then(|v| v.as_array_mut())
        {
            let mut foreign = customs[0].clone();
            if let Some(s) = foreign.get_mut("scope") {
                *s = serde_json::Value::String("my-sandbox".to_string());
            }
            if let Some(e) = foreign.get_mut("env") {
                *e = serde_json::Value::String("DE_FOREIGN".to_string());
            }
            customs.push(foreign);
        }
        serde_json::to_string(&merged).expect("merged listing")
    }

    #[tokio::test]
    async fn collect_sbx_status_lists_daemon_and_global_secrets() {
        let (_home, _dir) = crate::test_home();
        let (runner, _calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run(
            r#"[{"name":"de-ghost-r1","id":"d8831e0c-c782-4df2-a998-d3bbcf146c13","agent":"shell","status":"running","last_used_at":"t1","cpus":2,"memory":"1g","memory_mib":1024,"created_at":"t2"}]"#,
        ));
        canned
            .lock()
            .unwrap()
            .push(ok_run(&mixed_secret_listing("de-ghost-r1")));

        let report = collect_sbx_status(&runner, &default_config()).await;

        assert_eq!(
            report.secrets,
            vec![
                crate::ipc::SecretInfo {
                    scope: "de-ghost-r1".to_string(),
                    kind: "service".to_string(),
                    name: "github".to_string(),
                    targets: Vec::new(),
                },
                crate::ipc::SecretInfo {
                    scope: "global".to_string(),
                    kind: "custom".to_string(),
                    name: "DE_PROBE_GLOBAL".to_string(),
                    targets: vec!["api.example.invalid".to_string()],
                },
                crate::ipc::SecretInfo {
                    scope: "de-ghost-r1".to_string(),
                    kind: "custom".to_string(),
                    name: "DE_TEST_KEY".to_string(),
                    targets: vec!["api.example.com".to_string()],
                },
            ],
            "the daemon scope and the global scope are kept, in the parse order (services, then custom)"
        );

        // The same listing with a foreign scope (`my-sandbox`): nothing but
        // the `global` entry survives the filter.
        let (runner, _calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run("[]"));
        canned
            .lock()
            .unwrap()
            .push(ok_run(&mixed_secret_listing("my-sandbox")));

        let report = collect_sbx_status(&runner, &default_config()).await;

        assert_eq!(
            report.secrets,
            vec![crate::ipc::SecretInfo {
                scope: "global".to_string(),
                kind: "custom".to_string(),
                name: "DE_PROBE_GLOBAL".to_string(),
                targets: vec!["api.example.invalid".to_string()],
            }],
            "a foreign scope is not the daemon's to show"
        );
    }

    #[tokio::test]
    async fn collect_sbx_status_survives_an_unreadable_secret_listing() {
        let (_home, _dir) = crate::test_home();
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run("[]"));
        canned
            .lock()
            .unwrap()
            .push(run(Some(1), "", "secret-ls-boom"));

        let report = collect_sbx_status(&runner, &default_config()).await;

        assert!(
            report.runtime_ok,
            "a failed secret listing must not fail the status"
        );
        assert!(report.secrets.is_empty());
        assert_eq!(
            calls.lock().unwrap().last(),
            Some(&sbx::secret_ls_all_args()),
            "the secret listing is the last call, failed or not"
        );
        assert_eq!(
            calls.lock().unwrap().len(),
            5,
            "nothing follows the failure"
        );
    }

    #[tokio::test]
    async fn sweep_removes_orphaned_secret_scopes() {
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(ok_run(
            r#"[{"name":"de-ghost-a","id":"d8831e0c-c782-4df2-a998-d3bbcf146c13","agent":"shell","status":"running","last_used_at":"t1","cpus":2,"memory":"1g","memory_mib":1024,"created_at":"t2"}]"#,
        ));
        // Secret scopes: `de-ghost-a` (a sandbox that still exists), the
        // orphaned `de-ghost-gone` (the fixture's sandbox capture
        // re-scoped), `global` and `my-sandbox`.
        canned
            .lock()
            .unwrap()
            .push(ok_run(&mixed_secret_listing("de-ghost-gone")));
        // `remove_scoped_secrets` lists the orphaned scope itself; its two
        // rms drain the queue to the default `Some(0)` answers.
        canned
            .lock()
            .unwrap()
            .push(ok_run(&mixed_secret_listing("de-ghost-gone")));

        // `de-ghost-a` is in `live`, so the sandbox sweep leaves it — and
        // so does the secret sweep.
        let report = sweep_daemon_sandboxes(&runner, &["de-ghost-a".to_string()]).await;

        assert!(report.removed.is_empty());
        assert_eq!(
            report.secret_scopes_removed,
            vec!["de-ghost-gone".to_string()],
            "only the orphaned daemon scope goes: global is never touched, a foreign scope is not the daemon's, and a live sandbox keeps its secrets"
        );
        let calls = calls.lock().unwrap();
        assert_eq!(
            calls[1],
            sbx::secret_ls_all_args(),
            "the sweep lists every scope after the teardowns"
        );
        assert!(
            calls.len() >= 4,
            "the orphaned scope's own listing plus its rms follow: {calls:?}"
        );
        assert!(
            !calls.iter().any(|argv| argv.contains(&"-g".to_string())),
            "the sweep must list every scope, not only global: {calls:?}"
        );
        assert!(
            !calls
                .iter()
                .any(|argv| argv.contains(&"my-sandbox".to_string())),
            "a foreign scope must never be touched, whatever the sweep's filter does: {calls:?}"
        );
        assert!(
            !calls
                .iter()
                .any(|argv| argv.contains(&"sbx-cs-jXQh2ftaTzqL0Eaz".to_string())),
            "the global entry's placeholder must never be removed: {calls:?}"
        );
    }

    #[tokio::test]
    async fn sweep_keeps_its_result_when_the_secret_listing_fails() {
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(ok_run(
            r#"[{"name":"de-ghost-a","id":"d8831e0c-c782-4df2-a998-d3bbcf146c13","agent":"shell","status":"running","last_used_at":"t1","cpus":2,"memory":"1g","memory_mib":1024,"created_at":"t2"}]"#,
        ));
        canned.lock().unwrap().push(ok_run("")); // rm of de-ghost-a
        canned
            .lock()
            .unwrap()
            .push(run(Some(1), "", "secret-ls-boom"));

        let report = sweep_daemon_sandboxes(&runner, &[]).await;

        assert_eq!(
            report.removed,
            vec!["de-ghost-a".to_string()],
            "the sandbox sweep's result survives the failed secret listing"
        );
        assert!(report.secret_scopes_removed.is_empty());
        assert_eq!(calls.lock().unwrap().len(), 3);
    }

    #[test]
    fn sandbox_rows_lists_only_daemon_sandboxes() {
        let listed = vec![
            daemon_sandbox("de-ghost-r1", "running"),
            daemon_sandbox("de-probe-x", "running"),
            daemon_sandbox("de-chat-s7", "stopped"),
        ];

        let rows = sandbox_rows(&listed);

        assert_eq!(
            rows,
            vec![
                crate::ipc::ContainerInfo {
                    id: "de-ghost-r1".to_string(),
                    state: "running".to_string(),
                    image: "shell".to_string(),
                    session: Some("r1".to_string()),
                    is_ghost: true,
                },
                crate::ipc::ContainerInfo {
                    id: "de-chat-s7".to_string(),
                    state: "stopped".to_string(),
                    image: "shell".to_string(),
                    session: Some("s7".to_string()),
                    is_ghost: false,
                },
            ],
            "the foreign de-probe-x must be dropped"
        );
    }

    #[tokio::test]
    async fn collect_sbx_status_reports_the_daemon_sandboxes() {
        let (_home, _dir) = crate::test_home();
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(ok_run(
            r#"[{"name":"de-ghost-r1","id":"d8831e0c-c782-4df2-a998-d3bbcf146c13","agent":"shell","status":"running","last_used_at":"t1","cpus":2,"memory":"1g","memory_mib":1024,"created_at":"t2"}]"#,
        ));

        let report = collect_sbx_status(&runner, &default_config()).await;

        assert!(report.runtime_ok);
        assert_eq!(report.runtime_detail, "sbx v0.54.1");
        assert_eq!(report.image_detail, "not used by sbx");
        assert_eq!(
            report
                .containers
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            vec!["de-ghost-r1"]
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                sbx::version_args(),
                sbx::daemon_status_args(),
                sbx::ls_args(),
                sbx::ls_args(),
                sbx::secret_ls_all_args(),
            ],
            "the preflight probes (version, daemon, list) run before the listing, then the secret listing"
        );
    }

    #[tokio::test]
    async fn collect_sbx_status_reports_an_unusable_sbx_without_listing() {
        let (_home, _dir) = crate::test_home();
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(ok_run(include_str!(
            "../../../tests/fixtures/sbx/v0.54.1/version.txt"
        )));
        canned.lock().unwrap().push(run(
            Some(0),
            include_str!("../../../tests/fixtures/sbx/v0.54.1/daemon-status-running.json"),
            "WARN: failed to list stored credentials … the OS keychain is locked\n",
        ));

        let report = collect_sbx_status(&runner, &default_config()).await;

        assert!(!report.runtime_ok);
        assert!(
            report.runtime_detail.starts_with("sandbox unavailable:"),
            "`{}` must name the fix",
            report.runtime_detail
        );
        assert!(report.containers.is_empty());
        assert_eq!(
            *calls.lock().unwrap(),
            vec![sbx::version_args(), sbx::daemon_status_args(),],
            "an unusable sbx must not be listed"
        );
    }

    #[tokio::test]
    async fn collect_sbx_status_survives_a_failed_listing() {
        let (_home, _dir) = crate::test_home();
        let (runner, _calls, canned) = fake();
        push_ready(&canned);
        canned
            .lock()
            .unwrap()
            .push(run(Some(1), "", "error: daemon gone"));
        let report = collect_sbx_status(&runner, &default_config()).await;

        assert!(
            report.runtime_ok,
            "a failed listing must not fail the runtime"
        );
        assert!(report.containers.is_empty());
    }
}

#[cfg(test)]
mod kit_tests {
    use super::*;
    use futures_util::FutureExt;
    use std::sync::Arc;
    use std::sync::Mutex;

    type CannedRuns = Arc<Mutex<Vec<VmRun>>>;

    fn fake_runner(canned: CannedRuns, calls: Arc<Mutex<Vec<Vec<String>>>>) -> SbxRunner {
        Arc::new(move |argv: Vec<String>| {
            calls.lock().unwrap().push(argv.clone());
            let run = canned.lock().unwrap().remove(0);
            async move { run }.boxed()
        })
    }

    #[test]
    fn resolve_kit_ref_prefers_a_directory_under_the_kits_dir() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("argkit")).expect("kit dir");
        let got = resolve_kit_ref("argkit", dir.path());
        assert_eq!(
            got,
            dir.path()
                .join("argkit")
                .canonicalize()
                .unwrap()
                .to_string_lossy(),
            "a bare name whose directory exists resolves to the absolute path"
        );
    }

    #[test]
    fn resolve_kit_ref_passes_other_references_through() {
        let dir = tempfile::tempdir().expect("tempdir");
        for name in [
            "shell",
            "./x",
            "../x",
            "org/kit:tag",
            "https://example.com/kit.git",
            "argkit.zip",
        ] {
            assert_eq!(
                resolve_kit_ref(name, dir.path()),
                name,
                "{name} is never rewritten"
            );
        }
        assert_eq!(
            resolve_kit_ref("missing", dir.path()),
            "missing",
            "a bare name with no directory under kits_dir passes through"
        );
    }

    fn profiled_config(
        name: &str,
        profile: crate::config::SandboxProfile,
    ) -> crate::config::SandboxConfig {
        let mut cfg = crate::config::SandboxConfig::default();
        cfg.profile.insert(name.to_string(), profile);
        cfg
    }

    #[tokio::test]
    async fn create_sandbox_passes_the_profile_kits() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("argkit")).expect("kit dir");
        let daemoneye = dir.path().join("daemoneye");
        std::fs::create_dir_all(&daemoneye).expect("mixin dir");
        let mut kit_args = std::collections::BTreeMap::new();
        let mut args = std::collections::BTreeMap::new();
        args.insert("verbose".to_string(), "true".to_string());
        kit_args.insert("argkit".to_string(), args);
        let cfg = profiled_config(
            "researcher",
            crate::config::SandboxProfile {
                kit: "argkit".to_string(),
                mixins: vec!["./extra".to_string(), "daemoneye".to_string()],
                kit_args,
                ..Default::default()
            },
        );
        let calls = Arc::new(Mutex::new(Vec::new()));
        let canned: CannedRuns = Arc::new(Mutex::new(vec![VmRun {
            code: Some(0),
            stdout: String::new(),
            stderr: String::new(),
        }]));
        let runner = fake_runner(canned, Arc::clone(&calls));

        let got = create_sandbox(
            &runner,
            &cfg,
            Some("researcher"),
            SandboxKind::Ghost,
            "r1",
            dir.path(),
        )
        .await
        .expect("the create succeeds");

        assert_eq!(got, "de-ghost-r1");
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1, "only the create ran: {calls:?}");
        let argv = &calls[0];
        let kit_refs: Vec<&String> = argv
            .iter()
            .skip_while(|a| a.as_str() != "--kit")
            .take_while(|a| a.as_str() != "--kit-arg")
            .filter(|a| a.as_str() != "--kit")
            .collect();
        assert_eq!(
            kit_refs,
            vec![
                &daemoneye
                    .canonicalize()
                    .unwrap()
                    .to_string_lossy()
                    .to_string(),
                &"./extra".to_string(),
            ],
            "the resolved daemoneye mixin is first, then the profile mixins, \
             and the duplicate daemoneye is skipped: {argv:?}"
        );
        assert!(
            argv.contains(&"--kit-arg".to_string())
                && argv.contains(&"argkit.verbose=true".to_string()),
            "the profile's kit args are passed qualified: {argv:?}"
        );
        assert_eq!(
            argv.last().unwrap(),
            &dir.path()
                .join("argkit")
                .canonicalize()
                .unwrap()
                .to_string_lossy()
                .to_string(),
            "the workload is the resolved kit: {argv:?}"
        );
    }

    #[tokio::test]
    async fn create_sandbox_reports_an_undeclared_kit_arg() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut kit_args = std::collections::BTreeMap::new();
        let mut args = std::collections::BTreeMap::new();
        args.insert("nosuch".to_string(), "x".to_string());
        kit_args.insert("nosuchkit".to_string(), args);
        let cfg = profiled_config(
            "researcher",
            crate::config::SandboxProfile {
                kit_args,
                ..Default::default()
            },
        );
        let calls = Arc::new(Mutex::new(Vec::new()));
        let canned: CannedRuns = Arc::new(Mutex::new(vec![VmRun {
            code: Some(1),
            stdout: String::new(),
            stderr: include_str!(
                "../../../tests/fixtures/sbx/v0.55.0/create-undeclared-kit-arg-stderr.txt"
            )
            .to_string(),
        }]));
        let runner = fake_runner(canned, Arc::clone(&calls));

        let got = create_sandbox(
            &runner,
            &cfg,
            Some("researcher"),
            SandboxKind::Ghost,
            "r1",
            dir.path(),
        )
        .await;

        let err = got.expect_err("sbx refused the undeclared kit arg");
        assert!(
            err.to_string().contains("no kit declares this argument"),
            "the error carries sbx's refusal: {err}"
        );
        assert_eq!(
            calls.lock().unwrap().len(),
            1,
            "only the create ran, and it failed: {calls:?}"
        );
    }

    fn kit_dir(name: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join(name)).expect("kit dir");
        dir
    }

    #[test]
    fn kits_to_validate_takes_local_kits_with_their_args() {
        let dir = kit_dir("argkit");
        std::fs::create_dir_all(dir.path().join("daemoneye")).expect("mixin dir");
        let mut argkit_args = std::collections::BTreeMap::new();
        argkit_args.insert("scripts_dir".to_string(), "/de/scripts".to_string());
        let cfg = profiled_config(
            "researcher",
            crate::config::SandboxProfile {
                kit: "argkit".to_string(),
                mixins: vec!["daemoneye".to_string()],
                kit_args: std::iter::once(("argkit".to_string(), argkit_args)).collect(),
                ..Default::default()
            },
        );

        let got = kits_to_validate(&cfg, dir.path());

        let daemoneye = dir
            .path()
            .join("daemoneye")
            .canonicalize()
            .expect("canonical mixin dir")
            .to_string_lossy()
            .into_owned();
        let argkit = dir
            .path()
            .join("argkit")
            .canonicalize()
            .expect("canonical kit dir")
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            got,
            vec![
                KitCheck {
                    label: "daemoneye".to_string(),
                    reference: daemoneye,
                    args: Default::default(),
                },
                KitCheck {
                    label: "argkit (profile researcher)".to_string(),
                    reference: argkit,
                    args: std::iter::once(("scripts_dir".to_string(), "/de/scripts".to_string()))
                        .collect(),
                },
            ],
            "daemoneye first with no args, then the profile's local kits with theirs; \
             the duplicate daemoneye mixin is dropped: {got:?}"
        );
    }

    #[test]
    fn kits_to_validate_skips_references_outside_the_kits_dir() {
        let dir = kit_dir("argkit");
        let cfg = profiled_config(
            "researcher",
            crate::config::SandboxProfile {
                kit: "argkit".to_string(),
                mixins: vec![
                    "shell".to_string(),
                    "org/kit:tag".to_string(),
                    "./outside".to_string(),
                    "./argkit".to_string(),
                    "missing".to_string(),
                ],
                ..Default::default()
            },
        );

        let got = kits_to_validate(&cfg, dir.path());

        let argkit = dir
            .path()
            .join("argkit")
            .canonicalize()
            .expect("canonical kit dir")
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            got,
            vec![KitCheck {
                label: "argkit (profile researcher)".to_string(),
                reference: argkit,
                args: Default::default(),
            },],
            "`shell`, `org/kit:tag`, paths, a missing name and an unseeded `daemoneye` \
             are never validated, since sbx would fetch them: {got:?}"
        );
        assert!(
            !got.iter().any(|k| k.label.contains("shell")),
            "the `shell` workload is not a kit and is never listed: {got:?}"
        );
    }

    #[tokio::test]
    async fn validate_kit_runs_the_validate_argv() {
        let dir = kit_dir("argkit");
        let reference = dir
            .path()
            .join("argkit")
            .canonicalize()
            .expect("canonical kit dir")
            .to_string_lossy()
            .into_owned();
        let mut args = std::collections::BTreeMap::new();
        args.insert("scripts_dir".to_string(), "bad path".to_string());
        let calls = Arc::new(Mutex::new(Vec::new()));
        let canned: CannedRuns = Arc::new(Mutex::new(vec![VmRun {
            code: Some(1),
            stdout: include_str!(
                "../../../tests/fixtures/sbx/v0.55.0/kit-validate-invalid-arg.json"
            )
            .to_string(),
            stderr: include_str!(
                "../../../tests/fixtures/sbx/v0.55.0/kit-validate-invalid-arg-stderr.txt"
            )
            .to_string(),
        }]));
        let runner = fake_runner(canned, Arc::clone(&calls));

        let got = validate_kit(&runner, &reference, &args).await;

        assert_eq!(
            got,
            sbx::KitValidation::Invalid {
                error: "kit arg \"scripts_dir\": value \"bad path\" does not match pattern \
                        \"^/[A-Za-z0-9_/.-]+$\""
                    .to_string()
            },
            "the parsed answer comes back: {got:?}"
        );
        assert_eq!(
            *calls.lock().unwrap(),
            vec![sbx::kit_validate_args(&reference, &args)],
            "the argv is exactly kit_validate_args's, through the runner: {calls:?}"
        );
    }
}

#[cfg(test)]
#[path = "sbx_lifecycle_cloud_tests.rs"]
mod cloud_tests;
