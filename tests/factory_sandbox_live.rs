//! The factory's sandbox against the **installed** `sbx`, never a fixture.
//! Opt-in: `DAEMONEYE_SBX_LIVE=1 cargo test --test factory_sandbox_live --
//! --ignored --nocapture`. It needs a running local sbx daemon and makes one
//! sandbox, which it removes. DaemonEye gets a temporary `HOME`; `sbx` keeps
//! the real one, where its sign-in is.

#![cfg(test)]

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use daemoneye::config::{SandboxConfig, SandboxProfile, resolve_factory_repo};
use daemoneye::daemon::executor::ghost_sandbox::SandboxState;
use daemoneye::daemon::factory::sandbox::{FactorySandbox, run_sandbox_gates};
use daemoneye::factory::gates::GateOutcome;
use daemoneye::shell::{real_runner, which_sbx};

fn output(program: &str, args: &[&str]) -> String {
    let out = Command::new(program).args(args).output().expect("runs");
    assert!(out.status.success(), "{program} {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Removes the sandbox when an assertion failed.
struct Guard(String);

impl Drop for Guard {
    fn drop(&mut self) {
        let name = format!("de-factory-{}", self.0);
        let _ = Command::new("sbx").args(["rm", "-f", &name]).output();
    }
}

fn repo_in(repo: &Path) -> String {
    let at = repo.to_string_lossy().into_owned();
    let git = |args: &[&str]| output("git", &[&["-C", &at][..], args].concat());
    output("git", &["init", "-q", "-b", "factory/live", &at]);
    std::fs::write(repo.join("kept"), "in git").expect("write");
    git(&["add", "kept"]);
    let who = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
    git(&[&who[..], &["commit", "-q", "-m", "one"]].concat());
    std::fs::write(repo.join(".env"), "a secret").expect("write");
    git(&["rev-parse", "HEAD"])
}

#[tokio::test]
#[ignore]
async fn the_factory_sandbox_holds_on_the_installed_sbx() {
    if std::env::var("DAEMONEYE_SBX_LIVE").as_deref() != Ok("1") {
        println!("skipped: set DAEMONEYE_SBX_LIVE=1 to run it");
        return;
    }
    let tmp = tempfile::tempdir().expect("tempdir");
    let sbx = which_sbx().expect("sbx is installed");
    let real_home = std::env::var("HOME").expect("HOME");
    let wrapper = tmp.path().join("bin/sbx");
    std::fs::create_dir(tmp.path().join("bin")).expect("mkdir");
    let text = format!("#!/bin/sh\nHOME='{real_home}' exec '{sbx}' \"$@\"\n");
    std::fs::write(&wrapper, text).expect("write");
    output("chmod", &["700", &wrapper.to_string_lossy()]);
    let path = std::env::var("PATH").expect("PATH");
    let path = format!("{}:{path}", tmp.path().join("bin").display());
    // SAFETY: the only test of this binary, before any thread reads them.
    unsafe {
        std::env::set_var("HOME", tmp.path());
        std::env::set_var("PATH", path);
    }
    daemoneye::config::Config::ensure_dirs().expect("the directories");

    let repo = tmp.path().join("repo");
    std::fs::create_dir(&repo).expect("mkdir");
    let commit = repo_in(&repo);
    let mut config = SandboxConfig {
        enabled: true,
        ..Default::default()
    };
    let profile = SandboxProfile::default();
    config.profile.insert("factory".to_string(), profile);
    let state = Arc::new(SandboxState::default());
    let id = format!("live-{}", std::process::id());
    let _guard = Guard(id.clone());
    let opened = FactorySandbox::open(
        &state,
        &real_runner("sbx".to_string()),
        &config,
        &id,
        "factory",
    )
    .await;
    let sandbox = opened.expect("opens");

    let work = tmp.path().join("work");
    std::fs::create_dir(&work).expect("mkdir");
    let put = sandbox.put_commit(&repo, "factory/live", &commit, "it", &work);
    put.await.expect("the commit goes in");

    let minute = Duration::from_secs(60);
    let ran = sandbox.exec(
        "it",
        "ls -A; git rev-parse HEAD; echo e >&2; exit 7",
        minute,
    );
    let ran = ran.await.expect("runs");
    println!("{ran:?}");
    assert_eq!(ran.code, Some(7));
    assert_eq!(ran.output, format!(".git\nkept\n{commit}\ne\n"));

    // Nothing of the command is left after its time.
    let start = Instant::now();
    let late = sandbox.exec("it", "sleep 987 & sleep 987", Duration::from_secs(2));
    assert_eq!(late.await.expect("runs").code, None);
    assert!(start.elapsed() < Duration::from_secs(20));
    let left = sandbox.exec("it", "pgrep -a sleep", minute).await;
    let left = left.expect("runs").output;
    println!("sleeps: {left}");
    assert!(!left.contains("987"), "a sleep is left: {left}");

    // Nor is what a command that ended has started, and its output is whole.
    let quick = sandbox.exec("it", "sleep 986 & echo x > stray; echo done", minute);
    let quick = quick.await.expect("runs");
    assert_eq!((quick.code, quick.output.as_str()), (Some(0), "done\n"));
    let left = sandbox.exec("it", "pgrep -a sleep", minute).await;
    let left = left.expect("runs").output;
    assert!(!left.contains("986"), "a sleep is left: {left}");
    let much = sandbox.exec("it", "yes", minute).await.expect("runs");
    assert_eq!(much.output.len(), 64 << 20);

    sandbox.put_back("it", &commit).await.expect("put back");
    let clean = sandbox.exec("it", "ls", minute).await.expect("runs");
    assert_eq!(clean.output, "kept\n");

    let gates = "preset = \"custom\"\n[gates]\nsetup = ['echo x > made']\nformat = 'true'\n\
                 build = 'cat made'\nlint = 'exit 4'\ntest = 'true'\n";
    let gates = resolve_factory_repo(gates).expect("resolves");
    let report = run_sandbox_gates(&sandbox, "it", &gates, &work, minute).await;
    let report = report.expect("a report");
    println!("{}", report.summary());
    assert_eq!(report.gates.len(), 4);
    assert_eq!(report.gates[2].tail.trim(), "x");
    assert_eq!(report.gates[3].outcome, GateOutcome::Failed(4));

    let name = sandbox.name().to_string();
    sandbox.close().await;
    assert!(
        !output("sbx", &["ls", "--json"]).contains(&name),
        "not removed"
    );
}
