//! The live sbx contract, run against the **installed** `sbx` — never
//! against a fixture. Opt-in: `DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live
//! -- --ignored --nocapture`. Plain `cargo test` reports it ignored and
//! touches nothing.
//!
//! It drives DaemonEye's own sbx calls — the argv builders and parsers in
//! `crate::shell::sbx`, the lifecycle functions in
//! `crate::daemon::executor::sbx_lifecycle`, and `stage_script` — through the
//! real CLI, in one sequential test so runs never create sandboxes in
//! parallel.

#![cfg(test)]

use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use daemoneye::config::{SandboxConfig, SandboxProfile};
use daemoneye::daemon::executor::ghost_sandbox::stage_script;
use daemoneye::daemon::executor::sbx::SandboxKind;
use daemoneye::daemon::executor::sbx_lifecycle::{
    Teardown, create_sandbox, preflight, read_egress, teardown_sandbox, validate_kit,
};
use daemoneye::shell::sbx::{self, staged_script_command};
use daemoneye::shell::{PtyBackend, SbxRunner, ShellBackend, VmRun, which_sbx};
use futures_util::FutureExt;

// ── Attach scrollback (M50 06b)

#[tokio::test]
#[ignore]
async fn a_resize_reaches_the_vm() {
    if std::env::var("DAEMONEYE_SBX_LIVE").as_deref() != Ok("1") {
        println!("skipped: set DAEMONEYE_SBX_LIVE=1 to run the live sbx contract");
        return;
    }

    let sbx = which_sbx().unwrap_or_else(|e| panic!("sbx must be installed: {e}"));
    let restore = DaemonRestore::capture(&sbx);
    let run = live_runner(&sbx);

    let mut cfg = SandboxConfig::default();
    cfg.limits.memory = "1GiB".parse().expect("a valid size");
    cfg.limits.cpus = 1.0;
    cfg.profile.insert(
        "live".to_string(),
        SandboxProfile {
            network: daemoneye::config::SandboxNetwork::Proxy(daemoneye::config::ProxyRules {
                deny: vec!["example.org".to_string()],
                ..Default::default()
            }),
            ..SandboxProfile::default()
        },
    );
    let kits_dir = live_kits_dir();
    let id = format!("live-rs-{}", std::process::id());
    let name = create_sandbox(
        &run,
        &cfg,
        Some("live"),
        SandboxKind::Ghost,
        &id,
        kits_dir.path(),
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("create_sandbox failed: {e}"));
    let mut guard = SandboxGuard::new(&sbx, &name);

    let cast_dir = tempfile::Builder::new()
        .prefix("de-rs-cast-")
        .tempdir()
        .expect("cast dir");
    let cast = cast_dir.path().join("rs.cast");
    let backend = PtyBackend::spawn(
        &sbx,
        &[
            "exec".to_string(),
            "-it".to_string(),
            name.clone(),
            "bash".to_string(),
        ],
        24,
        80,
        100,
        &cast,
        0,
    )
    .unwrap_or_else(|e| panic!("spawning sbx exec -it {name} bash failed: {e}"));

    async fn wait_for_screen(backend: &std::sync::Arc<PtyBackend>, want: &str) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let screen = backend.screen_contents();
            if screen.contains(want) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "`{want}` never appeared on the screen:\n{}",
                backend.screen_contents()
            );
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    backend
        .input(b"stty size\n")
        .await
        .expect("typing stty size");
    wait_for_screen(&backend, "24 80").await;

    // sbx forwards the window change asynchronously, so retype `stty size`
    // until the new size shows or the deadline passes.
    backend.resize(40, 120).await.expect("resizing the pty");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        backend
            .input(b"stty size\n")
            .await
            .expect("typing stty size again");
        tokio::time::sleep(Duration::from_secs(2)).await;
        if backend.screen_contents().contains("40 120") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the resize never reached the VM; `stty size` still says:\n{}",
            backend.screen_contents()
        );
    }

    let teardown = teardown_sandbox(&run, &name).await;
    assert_eq!(
        teardown,
        Teardown::Removed,
        "teardown must remove the sandbox, not just stop it"
    );
    guard.disarm();
    restore.restore();
}

/// A temp kits dir holding only the compiled-in `daemoneye` mixin, written
/// from `DAEMONEYE_KIT_YAML`. Its path is the `kits_dir` the live
/// `create_sandbox` resolves the profile's kits against.
fn live_kits_dir() -> tempfile::TempDir {
    let dir = tempfile::Builder::new()
        .prefix("de-kits-")
        .tempdir()
        .expect("kits dir");
    std::fs::create_dir_all(dir.path().join("daemoneye")).expect("kits dir");
    std::fs::write(
        dir.path().join("daemoneye/kit.yaml"),
        daemoneye::config::DAEMONEYE_KIT_YAML,
    )
    .expect("write the daemoneye kit.yaml");
    dir
}

/// `sbx` calls are slow (a create is seconds; a cold pull, minutes), while
/// the production runner bounds every call at 10 s. The live test wraps the
/// same production spawn logic with the 300 s bound the phase doc requires.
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

/// Removes `sbx rm -f <name>` on `Drop`, so a failed assertion leaves no
/// sandbox behind. Built only for `de-ghost-live-*` names — it is never
/// constructed for anything else, and panics if the name drifts.
struct SandboxGuard {
    sbx: String,
    name: String,
    armed: bool,
}

impl SandboxGuard {
    fn new(sbx: &str, name: &str) -> Self {
        assert!(
            name.starts_with("de-ghost-live-"),
            "the live guard only guards `de-ghost-live-*` names: {name}"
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

impl Drop for SandboxGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let _ = Command::new(&self.sbx)
            .args(["rm", "-f", &self.name])
            .output();
    }
}

/// The daemon was `stopped` when the test started; restore it at the end.
/// (`sbx ls` also starts a stopped daemon, so the test must not leave one up.)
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

#[tokio::test]
#[ignore]
async fn sbx_contract_holds_on_the_installed_sbx() {
    if std::env::var("DAEMONEYE_SBX_LIVE").as_deref() != Ok("1") {
        println!("skipped: set DAEMONEYE_SBX_LIVE=1 to run the live sbx contract");
        return;
    }

    let sbx = which_sbx().unwrap_or_else(|e| panic!("sbx must be installed: {e}"));
    let restore = DaemonRestore::capture(&sbx);
    let run = live_runner(&sbx);

    // 2.1 preflight is Ok and names the installed version.
    let version = preflight(&run)
        .await
        .unwrap_or_else(|e| panic!("preflight against the installed sbx failed: {e:?}"));
    println!("sbx version: {version}");
    assert_eq!(
        version, "v0.57.0",
        "the installed sbx is not the version this phase pinned"
    );

    // 2.1b kit validation, online, against the installed sbx: the temp
    //     `daemoneye` kit validates; argkit with `scripts_dir = "bad path"`
    //     is invalid with the pattern refusal.
    let live_kits = live_kits_dir();
    let valid = validate_kit(
        &run,
        live_kits
            .path()
            .join("daemoneye")
            .to_string_lossy()
            .as_ref(),
        &Default::default(),
    )
    .await;
    assert_eq!(
        valid,
        daemoneye::daemon::executor::sbx::KitValidation::Valid {
            warnings: Vec::new()
        },
        "the temp daemoneye kit must validate: {valid:?}"
    );
    let argkit_dir = tempfile::Builder::new()
        .prefix("de-argkit-")
        .tempdir()
        .expect("argkit temp dir");
    std::fs::create_dir_all(argkit_dir.path()).expect("argkit dir");
    std::fs::copy(
        "tests/fixtures/sbx/v0.55.0/kits/argkit/kit.yaml",
        argkit_dir.path().join("kit.yaml"),
    )
    .expect("copy the argkit fixture");
    let mut bad_args = std::collections::BTreeMap::new();
    bad_args.insert("scripts_dir".to_string(), "bad path".to_string());
    let invalid = validate_kit(
        &run,
        argkit_dir.path().to_string_lossy().as_ref(),
        &bad_args,
    )
    .await;
    match &invalid {
        daemoneye::daemon::executor::sbx::KitValidation::Invalid { error } => {
            assert!(
                error.contains("does not match pattern"),
                "the invalid-arg error must name the pattern: {error}"
            );
        }
        other => panic!("argkit with scripts_dir = \"bad path\" must be Invalid: {other:?}"),
    }

    // 2.2 create_sandbox succeeds: Ghost, id live-<pid>, `live` profile,
    //     1g memory, 1 CPU.
    let id = format!("live-{}", std::process::id());
    let mut cfg = SandboxConfig::default();
    cfg.limits.memory = "1GiB".parse().expect("a valid size");
    cfg.limits.cpus = 1.0;
    cfg.profile.insert(
        "live".to_string(),
        SandboxProfile {
            network: daemoneye::config::SandboxNetwork::Proxy(daemoneye::config::ProxyRules {
                deny: vec!["example.org".to_string()],
                ..Default::default()
            }),
            ..SandboxProfile::default()
        },
    );
    let kits_dir = live_kits_dir();
    let name = create_sandbox(
        &run,
        &cfg,
        Some("live"),
        SandboxKind::Ghost,
        &id,
        kits_dir.path(),
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("create_sandbox failed: {e}"));
    let mut guard = SandboxGuard::new(&sbx, &name);

    // 2.3 `ls --json` lists the sandbox, running.
    let listed = run(sbx::ls_args()).await;
    let entries = sbx::parse_ls_json(&listed.stdout)
        .unwrap_or_else(|| panic!("sbx ls --json output not parseable: {}", listed.stdout));
    let row = entries
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("created sandbox {name} is not listed: {entries:?}"));
    assert_eq!(
        row.status, "running",
        "the freshly created sandbox must be running: {row:?}"
    );

    // 2.3b the daemoneye mixin's install hook made /de/scripts, owned by agent.
    let stat = run(sbx::exec_args(&name, &["stat", "-c", "%U", "/de/scripts"])).await;
    assert_eq!(
        stat.code,
        Some(0),
        "stat on /de/scripts must succeed: {} / {}",
        stat.stdout,
        stat.stderr
    );
    assert_eq!(
        stat.stdout.trim(),
        "agent",
        "/de/scripts must be owned by agent: {:?}",
        stat.stdout
    );

    // 2.4 stage_script stages a temp script that prints `staged-ok`.
    let script = "#!/bin/sh\nprintf 'staged-ok\\n'\n";
    let dir = std::env::temp_dir().join(format!("de-sbx-live-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp script dir");
    let host_path = dir.join("live_ok.sh");
    std::fs::write(&host_path, script).expect("write temp script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&host_path, std::fs::Permissions::from_mode(0o700))
            .expect("chmod 0700");
    }
    stage_script(&run, &name, "live_ok.sh", &host_path.to_string_lossy())
        .await
        .unwrap_or_else(|e| panic!("stage_script failed: {e}"));
    let ran = run(sbx::exec_args(
        &name,
        &[&staged_script_command("live_ok.sh", "")],
    ))
    .await;
    assert_eq!(
        ran.code,
        Some(0),
        "the staged script must exit 0: {} / {}",
        ran.stdout,
        ran.stderr
    );
    assert!(
        ran.stdout.contains("staged-ok"),
        "the staged script's stdout must contain `staged-ok`: {:?}",
        ran.stdout
    );

    // 2.4b stage_skill stages a temp skill whose script prints
    //     `skill-staged-ok`, and the staged-skills dir is owned by agent.
    let skill_name = "live_probe";
    let skill_dir = dir.join(skill_name);
    std::fs::create_dir_all(skill_dir.join("scripts")).expect("temp skill dirs");
    std::fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: live_probe\ndescription: live contract\n---\n\nBody.\n",
    )
    .expect("write SKILL.md");
    let hello = skill_dir.join("scripts/hello.sh");
    std::fs::write(&hello, "#!/bin/sh\nprintf 'skill-staged-ok\\n'\n").expect("write hello.sh");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hello, std::fs::Permissions::from_mode(0o700))
            .expect("chmod 0700 hello.sh");
    }
    daemoneye::daemon::executor::ghost_skill_staging::stage_skill(
        &run, &name, skill_name, &skill_dir,
    )
    .await
    .unwrap_or_else(|e| panic!("stage_skill failed: {e}"));
    let skill_owner = run(sbx::exec_args(&name, &["stat", "-c", "%U", "/de/skills"])).await;
    assert_eq!(
        skill_owner.code,
        Some(0),
        "stat on /de/skills must succeed: {} / {}",
        skill_owner.stdout,
        skill_owner.stderr
    );
    assert_eq!(
        skill_owner.stdout.trim(),
        "agent",
        "/de/skills must be owned by agent: {:?}",
        skill_owner.stdout
    );
    let skill_ran = run(sbx::exec_args(
        &name,
        &["/de/skills/live_probe/scripts/hello.sh"],
    ))
    .await;
    assert_eq!(
        skill_ran.code,
        Some(0),
        "the staged skill's script must exit 0: {} / {}",
        skill_ran.stdout,
        skill_ran.stderr
    );
    assert!(
        skill_ran.stdout.contains("skill-staged-ok"),
        "the staged skill's script must print `skill-staged-ok`: {:?}",
        skill_ran.stdout
    );

    // 2.5 exec passes the command's exit code through.
    let code7 = run(sbx::exec_args(&name, &["sh", "-c", "exit 7"])).await;
    assert_eq!(
        code7.code,
        Some(7),
        "`sbx exec` must pass the command's exit code through: {} / {}",
        code7.stdout,
        code7.stderr
    );

    // 2.6 the denied host answers HTTP 403 from the proxy.
    let denied = run(sbx::exec_args(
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
            "https://example.org",
        ],
    ))
    .await;
    assert_eq!(
        denied.code,
        Some(0),
        "curl must exit 0 on the denied request: {} / {}",
        denied.stdout,
        denied.stderr
    );
    assert!(
        denied.stdout.contains("403"),
        "the denied host must answer HTTP 403: {:?} / {}",
        denied.stdout,
        denied.stderr
    );

    // 2.7 the policy log records the denied host (it lags; retry up to 10 s).
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let audit = read_egress(&run, &name)
            .await
            .unwrap_or_else(|| panic!("read_egress returned None for {name}"));
        let hit = audit
            .blocked
            .iter()
            .any(|e| e.host.starts_with("example.org"));
        if hit || Instant::now() >= deadline {
            assert!(
                hit,
                "the policy log must list example.org as blocked within 10 s: {audit:?}"
            );
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    // 3b the secret contract (M45 03b): a custom secret set before create
    //     reaches the sandbox only as its placeholder, and `sbx rm` takes
    //     it away. Uses its own sandbox and its own guard.
    {
        let secrets = vec![daemoneye::config::SandboxSecret {
            host: vec!["api.example.com".to_string()],
            env: Some("DE_LIVE_KEY".to_string()),
            source: daemoneye::config::SecretSource::FromEnv("DE_LIVE_VALUE_SRC".to_string()),
            ..Default::default()
        }];
        let env_lookup = |name: &str| {
            if name == "DE_LIVE_VALUE_SRC" {
                Some("dummy-live-secret-value".to_string())
            } else {
                None
            }
        };
        let stdin_runner = daemoneye::shell::real_stdin_runner(sbx.clone());
        // Its own id, so the scope is exactly the name `create_sandbox`
        // will give the sandbox (the main sandbox above already owns `id`).
        let secret_id = format!("live-secret-{}", std::process::id());
        let secret_name = sbx::sandbox_name(SandboxKind::Ghost, &secret_id);
        daemoneye::daemon::executor::sbx_secrets::apply_secrets(
            &run,
            &stdin_runner,
            &secret_name,
            &secrets,
            &env_lookup,
        )
        .await
        .unwrap_or_else(|e| panic!("apply_secrets failed: {e}"));
        let mut secret_sandbox_guard = SandboxGuard::new(&sbx, &secret_name);

        let secret_sandbox = create_sandbox(
            &run,
            &cfg,
            Some("live"),
            SandboxKind::Ghost,
            &secret_id,
            kits_dir.path(),
            None,
        )
        .await
        .unwrap_or_else(|e| panic!("the secret sandbox create failed: {e}"));
        assert_eq!(
            secret_sandbox, secret_name,
            "the secrets must be scoped to the sandbox create made"
        );

        let printed = run(sbx::exec_args(
            &secret_sandbox,
            &["sh", "-c", "printenv DE_LIVE_KEY"],
        ))
        .await;
        assert_eq!(
            printed.code,
            Some(0),
            "printenv DE_LIVE_KEY must succeed: {} / {}",
            printed.stdout,
            printed.stderr
        );
        let seen = printed.stdout.trim();
        assert!(
            seen.starts_with("sbx-cs-"),
            "the sandbox must see only the placeholder: {seen:?}"
        );
        assert_ne!(
            seen, "dummy-live-secret-value",
            "the value itself must never reach the sandbox"
        );
        let env_dump = run(sbx::exec_args(&secret_sandbox, &["env"])).await;
        assert!(
            !env_dump.stdout.contains("dummy-live-secret-value"),
            "`env` must not carry the value: {:?}",
            env_dump.stdout
        );

        // `sbx rm -f` removes the scoped secrets with the sandbox.
        let removed = run(sbx::rm_args(std::slice::from_ref(&secret_sandbox))).await;
        assert_eq!(removed.code, Some(0), "rm: {}", removed.stderr);
        secret_sandbox_guard.disarm();
        let after = run(daemoneye::shell::sbx::secret_ls_args(&secret_sandbox)).await;
        let remaining = sbx::parse_secret_ls(&after.stdout)
            .unwrap_or_else(|| panic!("post-rm secret ls unparseable: {}", after.stdout));
        assert!(
            remaining.is_empty(),
            "the removed sandbox's secrets must be gone: {remaining:?}"
        );

        // The failed-create path: secrets set on a name that is never
        // created, then cleaned up by `remove_scoped_secrets`.
        let failed_name = format!("de-ghost-live-secret-fail-{}", std::process::id());
        daemoneye::daemon::executor::sbx_secrets::apply_secrets(
            &run,
            &stdin_runner,
            &failed_name,
            &secrets,
            &env_lookup,
        )
        .await
        .unwrap_or_else(|e| panic!("apply_secrets for the failed path failed: {e}"));
        let cleaned =
            daemoneye::daemon::executor::sbx_secrets::remove_scoped_secrets(&run, &failed_name)
                .await
                .unwrap_or_else(|e| panic!("remove_scoped_secrets failed: {e}"));
        assert!(
            cleaned > 0,
            "the failed path's secrets must actually be removed"
        );
        let after_clean = run(daemoneye::shell::sbx::secret_ls_args(&failed_name)).await;
        let remaining = sbx::parse_secret_ls(&after_clean.stdout)
            .unwrap_or_else(|| panic!("post-clean secret ls unparseable: {}", after_clean.stdout));
        assert!(
            remaining.is_empty(),
            "the failed-create scope must list empty: {remaining:?}"
        );
    }

    // 2.8 teardown removes the sandbox; a fresh ls no longer lists it.
    let teardown = teardown_sandbox(&run, &name).await;
    assert_eq!(
        teardown,
        Teardown::Removed,
        "teardown must remove the sandbox, not just stop it"
    );
    let after = run(sbx::ls_args()).await;
    let after_list = sbx::parse_ls_json(&after.stdout).unwrap_or_else(|| {
        panic!(
            "post-teardown sbx ls output not parseable: {}",
            after.stdout
        )
    });
    assert!(
        !after_list.iter().any(|s| s.name == name),
        "the removed sandbox must not be listed: {after_list:?}"
    );

    guard.disarm();
    restore.restore();
}
