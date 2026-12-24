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
    cfg.profile_or_default(name)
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
/// verbatim. `workload` overrides the profile's `kit` as the create's
/// positional workload; the mixins, network, mounts and limits always come
/// from the profile. A half-configured sandbox is never handed back: if a
/// per-host allow fails after create, the sandbox is torn down first.
pub async fn create_sandbox(
    run: &SbxRunner,
    cfg: &crate::config::SandboxConfig,
    profile: Option<&str>,
    kind: SandboxKind,
    id: &str,
    kits_dir: &std::path::Path,
    workload: Option<&str>,
) -> anyhow::Result<String> {
    let profile = profile_for(cfg, profile);
    let name = sbx::sandbox_name(kind, id);
    let workload = match workload {
        Some(agent) => agent.to_string(),
        None => resolve_kit_ref(&profile.kit, kits_dir),
    };
    let mut mixins = vec![resolve_kit_ref("daemoneye", kits_dir)];
    mixins.extend(profile.mixins.iter().map(|m| resolve_kit_ref(m, kits_dir)));
    let created = create_with(run, cfg, &profile, &name, &workload, &mixins).await?;
    Ok(created.name)
}

/// Create one sandbox already named `name`, from `profile`, with `workload`
/// and `mixins` resolved: the shape, mounts, scratch workspace, create and
/// allows. A failed allow tears the sandbox down before the error returns.
pub async fn create_with(
    run: &SbxRunner,
    cfg: &crate::config::SandboxConfig,
    profile: &crate::config::SandboxProfile,
    name: &str,
    workload: &str,
    mixins: &[String],
) -> anyhow::Result<Created> {
    super::sbx_budget::refuse_over_budget(cfg, name, profile)?;
    let plan = sbx::network_plan(profile).map_err(anyhow::Error::msg)?;
    let shape = sbx::CreateShape::from_profile(&cfg.limits.memory, cfg.limits.cpus, profile)
        .map_err(anyhow::Error::msg)?;
    let mounts = resolve_mounts(profile, &mount_home()).map_err(anyhow::Error::msg)?;
    let clone =
        super::sbx_clone::clone_for(name, profile, &mount_home()).map_err(anyhow::Error::msg)?;
    let mut argv = sbx::create_args(name, &plan, &shape, workload, mixins, &profile.kit_args);
    sbx::apply_template_args(
        &mut argv,
        profile.template.as_deref(),
        profile.pull.as_deref(),
    );
    let env_files = crate::config::sandbox_env::expand_env_files(profile, &mount_home())
        .map_err(anyhow::Error::msg)?;
    sbx::insert_env_args(&mut argv, &profile.env, &env_files);
    sbx::insert_publish_args(&mut argv, &profile.publish);
    if let Some(repo) = clone {
        // The clone is the primary workspace: no scratch workspace is
        // made, and the repository is the first workspace after the
        // workload.
        sbx::insert_clone_args(&mut argv, &repo, &mounts);
    } else if !mounts.is_empty() {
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
/// sweep; `Failed` carries both commands' details; `Kept` is a kept
/// sandbox's stop — the sandbox survives, stopped, for the next shell of
/// its profile (M50 11b).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Teardown {
    Removed,
    StoppedOnly { rm_error: String },
    Failed { error: String },
    Kept,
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
            Teardown::StoppedOnly { .. } | Teardown::Kept => report.stopped.push(name),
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
                Teardown::StoppedOnly { .. } | Teardown::Kept => report.stopped.push(name),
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
#[path = "sbx_lifecycle_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "sbx_lifecycle_kit_tests.rs"]
mod kit_tests;

#[cfg(test)]
#[path = "sbx_lifecycle_cloud_tests.rs"]
mod cloud_tests;
