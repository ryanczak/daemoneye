//! The live cloud contract, run against the **installed** `sbx` and the real
//! Docker cloud — never against a fixture. Opt-in:
//! `DAEMONEYE_SBX_CLOUD_LIVE=1 cargo test --test sbx_cloud_live -- --ignored
//! --nocapture`. Plain `cargo test` reports it ignored and touches nothing.
//! It bills: the cloud creates below cost money, so the test leaves nothing
//! behind — every name it mints is held by an armed guard that removes the
//! sandbox and its scoped secrets even on a panic.
//!
//! It drives DaemonEye's own cloud calls — `cloud_preflight`,
//! `ensure_sandbox` with a cloud profile, `stage_script`, `read_egress`,
//! `forget_and_teardown` and `sweep_cloud_sandboxes` — through the real CLI,
//! in one sequential test so runs never create cloud sandboxes in parallel.
//! The local sbx daemon must be stopped: every `--cloud` command works
//! without it, and the test never starts one.

#![cfg(test)]

use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use daemoneye::config::{SandboxConfig, SandboxProfile, SandboxSecret};
use daemoneye::daemon::executor::ghost_sandbox::{
    SandboxState, ensure_sandbox, forget_and_teardown, stage_script,
};
use daemoneye::daemon::executor::sbx::SandboxKind;
use daemoneye::daemon::executor::sbx_cloud_ledger;
use daemoneye::daemon::executor::sbx_lifecycle::{
    Teardown, cloud_preflight, read_egress, sweep_cloud_sandboxes,
};
use daemoneye::shell::sbx::{self, staged_script_command};
use daemoneye::shell::{SbxRunner, VmRun, which_sbx};
use futures_util::FutureExt;

/// `sbx` calls are slow (a cloud create is tens of seconds), while the
/// production runner bounds every call at 10 s (a create at 600 s). The live
/// test wraps the same production spawn logic with the 300 s bound the phase
/// doc requires.
fn live_runner(program: &str) -> SbxRunner {
    let program = program.to_string();
    Arc::new(move |args: Vec<String>| {
        let program = program.clone();
        async move {
            let output = tokio::time::timeout(
                Duration::from_secs(300),
                tokio::process::Command::new(&program)
                    .args(&args)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped())
                    .kill_on_drop(true)
                    .output(),
            )
            .await;
            match output {
                Ok(Ok(output)) => VmRun {
                    code: output.status.code(),
                    stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                    stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
                },
                Ok(Err(e)) => VmRun {
                    code: None,
                    stdout: String::new(),
                    stderr: format!("running {program}: {e}"),
                },
                Err(_) => VmRun {
                    code: None,
                    stdout: String::new(),
                    stderr: format!("{program} did not answer within 300 s"),
                },
            }
        }
        .boxed()
    })
}

/// Removes the cloud sandbox on `Drop` — `sbx --cloud rm -f <name>`, then the
/// sandbox's scoped secrets by name — so a failed assertion or a panic leaves
/// nothing billing. Built only for `de-cloud-live-*` names, and only
/// **before** the call that creates the sandbox it names: an armed guard must
/// exist before the sandbox does. It touches nothing else.
struct CloudGuard {
    sbx: String,
    name: String,
    armed: bool,
}

impl CloudGuard {
    fn new(sbx: &str, name: &str) -> Self {
        assert!(
            name.starts_with("de-cloud-live-"),
            "the live cloud guard only guards `de-cloud-live-*` names: {name}"
        );
        Self {
            sbx: sbx.to_string(),
            name: name.to_string(),
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for CloudGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let _ = Command::new(&self.sbx)
            .args(["--cloud", "rm", "-f", &self.name])
            .output();
        // `sbx --cloud rm` leaves the sandbox's scoped secrets behind
        // (measured), so the guard removes them itself, by name.
        if let Ok(out) = Command::new(&self.sbx)
            .args(sbx::cloud_secret_ls_all_args())
            .output()
            && let Some(stored) = sbx::parse_secret_ls(&String::from_utf8_lossy(&out.stdout))
        {
            for secret in stored.iter().filter(|s| s.scope == self.name) {
                if let Some(argv) = sbx::secret_rm_args(&self.name, secret) {
                    let _ = Command::new(&self.sbx).args(&argv).output();
                }
            }
        }
    }
}

/// The daemon was `stopped` when the test started; restore it at the end.
/// The test never starts it — every `--cloud` command works with the daemon
/// stopped — so a stopped daemon must still be stopped afterwards.
struct DaemonRestore {
    sbx: String,
    was_stopped: bool,
}

impl DaemonRestore {
    fn probe(sbx: &str) -> Option<bool> {
        let out = Command::new(sbx)
            .args(["daemon", "status", "--json"])
            .output()
            .ok()?;
        let status =
            serde_json::from_str::<serde_json::Value>(&String::from_utf8_lossy(&out.stdout))
                .ok()?
                .get("status")?
                .as_str()?
                .to_string();
        Some(status.eq_ignore_ascii_case("running"))
    }

    fn capture(sbx: &str) -> Self {
        let was_running = Self::probe(sbx);
        let was_stopped = was_running == Some(false);
        Self {
            sbx: sbx.to_string(),
            was_stopped,
        }
    }

    fn restore(&self) {
        if !self.was_stopped {
            return;
        }
        let _ = Command::new(&self.sbx).args(["daemon", "stop"]).output();
    }
}

impl Drop for DaemonRestore {
    fn drop(&mut self) {
        self.restore();
    }
}

/// The config the live test drives: one cloud profile, `micro`, 10-minute
/// ttl, proxy egress to the allowed host, and one from_env custom secret.
fn cloud_config() -> SandboxConfig {
    let mut cfg = SandboxConfig::default();
    cfg.profile.insert(
        "cloud".to_string(),
        SandboxProfile {
            cloud: Some(daemoneye::config::CloudProfile {
                ttl: daemoneye::config::ConfigDuration::from_secs(600),
                size: daemoneye::config::CloudSize::Micro,
                ..Default::default()
            }),
            network: daemoneye::config::SandboxNetwork::Proxy(daemoneye::config::ProxyRules {
                allow: vec!["example.com".to_string()],
                ..Default::default()
            }),
            secrets: vec![SandboxSecret {
                host: vec!["api.example.com".to_string()],
                env: Some("DE_CLOUD_LIVE_KEY".to_string()),
                source: daemoneye::config::SecretSource::FromEnv(
                    "DE_CLOUD_LIVE_VALUE_SRC".to_string(),
                ),
                ..Default::default()
            }],
            ..SandboxProfile::default()
        },
    );
    cfg
}

/// Is `name` in the cloud listing?
async fn cloud_listing_has(run: &SbxRunner, name: &str) -> bool {
    let listed = run(sbx::cloud_ls_args()).await;
    let rows = sbx::parse_ls_json(&listed.stdout)
        .unwrap_or_else(|| panic!("sbx --cloud ls output not parseable: {}", listed.stdout));
    rows.iter().any(|s| s.name == name)
}

/// Do the sandbox's scoped secrets appear in the cloud secret listing? The
/// `secret` field leaks a value prefix, so the listing is parsed — never
/// printed — and only names and scopes are read.
async fn cloud_secret_scopes(run: &SbxRunner) -> Vec<String> {
    let listed = run(sbx::cloud_secret_ls_all_args()).await;
    assert_eq!(
        listed.code,
        Some(0),
        "sbx --cloud secret ls --json failed: {}",
        listed.stderr
    );
    let stored = sbx::parse_secret_ls(&listed.stdout)
        .unwrap_or_else(|| panic!("sbx --cloud secret ls output not parseable"));
    stored.into_iter().map(|s| s.scope).collect()
}

/// Stage a host script into `sandbox` with [`stage_script`] and run it with
/// [`sbx::exec_args`], answering the run's outcome. The script exits 7.
async fn stage_and_run(run: &SbxRunner, sandbox: &str, script_name: &str) -> VmRun {
    let dir = std::env::temp_dir().join(format!("de-cloud-live-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp script dir");
    let host_path = dir.join(script_name);
    std::fs::write(&host_path, "#!/bin/sh\nexit 7\n").expect("write temp script");
    stage_script(run, sandbox, script_name, &host_path.to_string_lossy())
        .await
        .unwrap_or_else(|e| panic!("stage_script failed: {e}"));
    run(sbx::exec_args(
        sandbox,
        &[&staged_script_command(script_name, "")],
    ))
    .await
}

#[tokio::test]
#[ignore]
async fn sbx_cloud_contract_holds() {
    if std::env::var("DAEMONEYE_SBX_CLOUD_LIVE").as_deref() != Ok("1") {
        println!("skipped: set DAEMONEYE_SBX_CLOUD_LIVE=1 to run the live cloud contract");
        return;
    }

    // sbx finds its Docker sign-in under `$HOME` (measured: it ignores the
    // XDG variables), while the temp HOME below is DaemonEye's. A wrapper
    // first on PATH runs the real sbx with the real HOME, so every sbx call
    // — this test's, the guards', and the production stdin runner that
    // `ensure_sandbox` resolves through `which_sbx` — stays signed in.
    let real_sbx = which_sbx().unwrap_or_else(|e| panic!("sbx must be installed: {e}"));
    let real_home = std::env::var("HOME").expect("HOME is set");
    let wrapper_dir = tempfile::Builder::new()
        .prefix("de-cloud-live-bin-")
        .tempdir()
        .expect("wrapper dir");
    let wrapper = wrapper_dir.path().join("sbx");
    std::fs::write(
        &wrapper,
        format!("#!/bin/sh\nHOME='{real_home}' exec '{real_sbx}' \"$@\"\n"),
    )
    .expect("write the sbx wrapper");
    std::fs::set_permissions(
        &wrapper,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .expect("chmod the sbx wrapper");
    let old_path = std::env::var("PATH").unwrap_or_default();
    unsafe {
        std::env::set_var(
            "PATH",
            format!("{}:{old_path}", wrapper_dir.path().display()),
        );
    }
    let sbx = which_sbx().expect("the wrapper is on PATH");
    assert_eq!(
        sbx,
        wrapper.to_string_lossy(),
        "which_sbx finds the wrapper"
    );

    // 2. Setup: a fresh temp HOME holds the ledger, the kits dir and the
    //     config; this is the only test in its binary, so setting the
    //     variable is safe here. The dummy secret value is a test-only
    //     environment variable, never a real token.
    let home = tempfile::Builder::new()
        .prefix("de-cloud-live-home-")
        .tempdir()
        .expect("temp HOME");
    let old_home = std::env::var("HOME").ok();
    unsafe {
        std::env::set_var("HOME", home.path().to_str().expect("temp HOME path"));
    }
    daemoneye::config::Config::ensure_dirs().expect("ensure_dirs in the temp HOME");
    unsafe {
        std::env::set_var("DE_CLOUD_LIVE_VALUE_SRC", "dummy-cloud-live-secret-value");
    }
    let restore = DaemonRestore::capture(&sbx);
    let run = live_runner(&sbx);

    // 4. Preflight: the cloud contract needs no local sbx daemon.
    let version = cloud_preflight(&run)
        .await
        .unwrap_or_else(|e| panic!("the cloud preflight failed: {e:?}"));
    println!("sbx cloud version: {version}");

    // 5. Create: `ensure_sandbox` with a cloud profile names the sandbox
    //     `de-cloud-live-<…>`, records it in the ledger, sets the profile's
    //     from_env secret on stdin, and creates it in the cloud.
    let cfg = cloud_config();
    let state = SandboxState::default();
    let id = format!("live-{}", std::process::id());
    let name = sbx::sandbox_name(SandboxKind::CloudGhost, &id);
    let mut guard = CloudGuard::new(&sbx, &name);
    let created = ensure_sandbox(
        &state,
        &run,
        &cfg,
        SandboxKind::Ghost,
        &id,
        Some("cloud"),
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("ensure_sandbox with a cloud profile failed: {e}"));
    assert_eq!(
        created, name,
        "ensure_sandbox must answer the de-cloud-live- name: {created}"
    );
    assert!(
        sbx_cloud_ledger::names().iter().any(|n| n == &name),
        "the ledger must hold {name}: {:?}",
        sbx_cloud_ledger::names()
    );
    assert!(
        cloud_listing_has(&run, &name).await,
        "the cloud listing must show {name}"
    );
    assert!(
        cloud_secret_scopes(&run).await.iter().any(|s| s == &name),
        "the cloud secret listing must hold a scope for {name}"
    );

    // 6. Run: a staged script that exits 7 keeps its exit code.
    let script_name = "cloud_live_exit7.sh";
    let ran = stage_and_run(&run, &name, script_name).await;
    assert_eq!(
        ran.code,
        Some(7),
        "the staged script must exit 7: {} / {}",
        ran.stdout,
        ran.stderr
    );

    // 7. Egress: the allowed host is fetched from the sandbox, then the
    //     policy log (which names the sandbox by its sbx_… id) answers Some.
    let fetched = run(sbx::exec_args(
        &name,
        &[
            "curl",
            "-sS",
            "-m",
            "10",
            "-o",
            "/dev/null",
            "-w",
            "%{http_code}",
            "https://example.com",
        ],
    ))
    .await;
    assert_eq!(
        fetched.code,
        Some(0),
        "the allowed host must be reachable: {} / {}",
        fetched.stdout,
        fetched.stderr
    );
    // The cloud policy log lags (measured 2026-12-04, v0.55.0): one run saw
    // no entry 30 s after this fetch; the next listed the allowed
    // `example.com:443` beside the blocked host within 60 s, both under the
    // sandbox's `sbx_…` id. The audit must name the blocked host; the
    // allowed one is printed, not asserted.
    let denied = run(sbx::exec_args(
        &name,
        &[
            "curl",
            "-sS",
            "-m",
            "10",
            "-o",
            "/dev/null",
            "https://example.org",
        ],
    ))
    .await;
    println!("denied fetch exit: {:?}", denied.code);
    let deadline = Instant::now() + Duration::from_secs(60);
    let audit = loop {
        let got = read_egress(&run, &name).await;
        let named = got
            .as_ref()
            .is_some_and(|a| a.blocked.iter().any(|e| e.host.starts_with("example.org")));
        if named || Instant::now() >= deadline {
            break got;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    };
    println!("egress audit: {audit:?}");
    let audit = audit.expect("read_egress answers Some for a live cloud sandbox");
    assert!(
        audit
            .blocked
            .iter()
            .any(|e| e.host.starts_with("example.org")),
        "the policy log must list example.org as blocked within 60 s: {audit:?}"
    );

    // 8. Teardown: `forget_and_teardown` removes the sandbox, its scoped
    //     secrets and its ledger line.
    let teardown = forget_and_teardown(&state, &run, &name).await;
    assert_eq!(
        teardown,
        Teardown::Removed,
        "teardown must remove the cloud sandbox, not just stop it"
    );
    assert!(
        !cloud_listing_has(&run, &name).await,
        "the removed sandbox must not be listed"
    );
    assert!(
        !cloud_secret_scopes(&run).await.iter().any(|s| s == &name),
        "the removed sandbox's secret scope must be gone"
    );
    assert!(
        !sbx_cloud_ledger::names().iter().any(|n| n == &name),
        "the ledger must no longer hold {name}"
    );
    guard.disarm();

    // 9. Sweep: a second sandbox is left up, then removed by
    //     `sweep_cloud_sandboxes` as the ledger's only unheld name.
    let sweep_id = format!("live-sweep-{}", std::process::id());
    let sweep_name = sbx::sandbox_name(SandboxKind::CloudGhost, &sweep_id);
    let mut sweep_guard = CloudGuard::new(&sbx, &sweep_name);
    let sweep_created = ensure_sandbox(
        &state,
        &run,
        &cfg,
        SandboxKind::Ghost,
        &sweep_id,
        Some("cloud"),
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("the sweep sandbox's create failed: {e}"));
    assert_eq!(sweep_created, sweep_name);
    assert!(
        sbx_cloud_ledger::names().iter().any(|n| n == &sweep_name),
        "the ledger must hold {sweep_name}"
    );
    let report = sweep_cloud_sandboxes(&run, &[]).await;
    assert!(
        report.removed.iter().any(|n| n == &sweep_name),
        "the sweep must remove {sweep_name}: {report:?}"
    );
    assert!(
        !cloud_listing_has(&run, &sweep_name).await,
        "the swept sandbox must not be listed"
    );
    assert!(
        !cloud_secret_scopes(&run)
            .await
            .iter()
            .any(|s| s == &sweep_name),
        "the swept sandbox's secret scope must be gone"
    );
    assert!(
        !sbx_cloud_ledger::names().iter().any(|n| n == &sweep_name),
        "the ledger must no longer hold {sweep_name}"
    );
    sweep_guard.disarm();

    // 10. End: nothing of either name is left, and a stopped daemon is
    //     still stopped — the test never started it.
    let listed = run(sbx::cloud_ls_args()).await;
    let rows = sbx::parse_ls_json(&listed.stdout)
        .unwrap_or_else(|| panic!("final sbx --cloud ls output not parseable"));
    assert!(
        !rows.iter().any(|s| s.name.starts_with("de-cloud-live-")),
        "no de-cloud-live-* sandbox may remain: {rows:?}"
    );
    assert!(
        !cloud_secret_scopes(&run)
            .await
            .iter()
            .any(|s| s.starts_with("de-cloud-live-")),
        "no de-cloud-live-* secret scope may remain"
    );
    assert!(
        sbx_cloud_ledger::names()
            .iter()
            .all(|n| !n.starts_with("de-cloud-live-")),
        "the ledger must hold no de-cloud-live-* name: {:?}",
        sbx_cloud_ledger::names()
    );

    unsafe { std::env::set_var("PATH", old_path) };
    match old_home {
        Some(v) => unsafe { std::env::set_var("HOME", v) },
        None => unsafe { std::env::remove_var("HOME") },
    }
    restore.restore();
}
