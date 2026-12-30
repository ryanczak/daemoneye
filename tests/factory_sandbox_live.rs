//! The factory's sandbox against the **installed** `sbx`, never a fixture.
//! Opt-in: `DAEMONEYE_SBX_LIVE=1 cargo test --test factory_sandbox_live --
//! --ignored --nocapture`. It needs a running local sbx daemon and makes
//! three sandboxes, one after the other, which it removes. DaemonEye gets a temporary `HOME`; `sbx` keeps
//! the real one, where its sign-in is.

#![cfg(test)]

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use daemoneye::config::{Config, SandboxConfig, SandboxProfile, resolve_factory_repo};
use daemoneye::daemon::executor::ghost_sandbox::SandboxState;
use daemoneye::daemon::factory::cache::{BuildCache, Part};
use daemoneye::daemon::factory::pool::CHECKOUT;
use daemoneye::daemon::factory::sandbox::{FactorySandbox, run_sandbox_gates};
use daemoneye::daemon::factory::work_box::{FollowsWorktree, Worktree};
use daemoneye::factory::gates::GateOutcome;
use daemoneye::factory::role_tools::CommandPlace;
use daemoneye::factory::workspace::create_run_worktree;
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
    let sandbox = Arc::new(opened.expect("opens"));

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

    commands_follow_a_worktree(&sandbox, &repo, &commit, tmp.path()).await;

    let name = sandbox.name().to_string();
    sandbox.close().await;
    assert!(
        !output("sbx", &["ls", "--json"]).contains(&name),
        "not removed"
    );

    // The built-in profile: Rust, the registry, and a cache that the second
    // sandbox finds.
    let mut config = Config::default();
    config.sandbox.enabled = true;
    config.factory.workspace_root = "~/runs".into();
    let repo = tmp.path().join("crate");
    let commit = crate_in(&repo);
    let cache = BuildCache::of(&config, tmp.path(), &repo, Part::Checks).expect("a cache");
    let gates = resolve_factory_repo("preset = \"rust\"\n").expect("resolves");
    let long = Duration::from_secs(600);
    for round in ["cold", "warm"] {
        let id = format!("live-{round}-{}", std::process::id());
        let _guard = Guard(id.clone());
        let with = cache.into_profile(&config.sandbox, "factory");
        let start = Instant::now();
        let runner = real_runner("sbx".to_string());
        let opened = FactorySandbox::open(&state, &runner, &with, &id, "factory").await;
        let sandbox = opened.expect("opens");
        println!("{round}: open in {:?}", start.elapsed());
        let put = sandbox.put_commit(&repo, "factory/live", &commit, "it", &work);
        put.await.expect("the commit goes in");
        let report = run_sandbox_gates(&sandbox, "it", &gates, &work, long).await;
        let report = report.expect("a report");
        println!("{}", report.summary());
        assert!(report.passed, "{round}");
        let built = sandbox
            .exec(
                "it",
                "cargo build 2>&1; test ! -e target || echo HERE",
                minute,
            )
            .await;
        let built = built.expect("runs").output;
        assert!(!built.contains("Compiling"), "{built}");
        assert!(!built.contains("HERE"), "{built}");
        if round == "warm" {
            let test = std::fs::read_to_string(work.join("logs/02-lint.log"));
            let test = test.expect("the log");
            assert!(
                !test.contains("Checking itoa"),
                "it was in the cache: {test}"
            );
        }
        sandbox.close().await;
    }
}

/// An architect's step: its edits go in, and a takeover's changes come out.
async fn commands_follow_a_worktree(
    sandbox: &Arc<FactorySandbox>,
    repo: &Path,
    commit: &str,
    tmp: &Path,
) {
    let (path, work) = (tmp.join("tree"), tmp.join("way"));
    create_run_worktree(repo, &path, "factory/step", commit).expect("the worktree");
    std::fs::create_dir(&work).expect("mkdir");
    let put = sandbox.put_commit(repo, "factory/step", commit, CHECKOUT, &work);
    put.await.expect("the commit goes in");
    let worktree = Worktree {
        repo: repo.to_path_buf(),
        path: path.clone(),
        start: commit.to_string(),
        run_dir: tmp.join("run"),
        step: "p01-takeover-1".to_string(),
        work,
    };
    let place = FollowsWorktree::new(Arc::clone(sandbox), worktree, true);
    std::fs::write(path.join("mine"), "mine\n").expect("write");
    let start = Instant::now();
    let command = "git status --porcelain; echo theirs >> mine; rm kept; echo x > made";
    let ran = place.run(command, Duration::from_secs(60)).await;
    println!("in, run, out: {:?}", start.elapsed());
    assert_eq!(ran, Ok((Some(0), "?? mine\n".to_string())));
    let read = |name: &str| std::fs::read_to_string(path.join(name)).ok();
    assert_eq!(read("mine").as_deref(), Some("mine\ntheirs\n"));
    assert_eq!((read("made").as_deref(), read("kept")), (Some("x\n"), None));
    let start = Instant::now();
    let ran = place.run("ls", Duration::from_secs(60)).await;
    println!("run, look: {:?}", start.elapsed());
    assert_eq!(ran, Ok((Some(0), "made\nmine\n".to_string())));
}

/// A crate with a dependency.
fn crate_in(repo: &Path) -> String {
    let at = repo.to_string_lossy().into_owned();
    std::fs::create_dir_all(repo.join("src")).expect("mkdir");
    output("git", &["init", "-q", "-b", "factory/live", &at]);
    let manifest = "[package]\nname = \"small\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
                    [dependencies]\nitoa = \"1\"\n";
    std::fs::write(repo.join("Cargo.toml"), manifest).expect("write");
    let code = "pub fn text(n: u8) -> String {\n    itoa::Buffer::new().format(n).to_string()\n}\n\n\
                #[test]\nfn seven() {\n    assert_eq!(text(7), \"7\");\n}\n";
    std::fs::write(repo.join("src/lib.rs"), code).expect("write");
    let git = |args: &[&str]| output("git", &[&["-C", &at][..], args].concat());
    git(&["add", "."]);
    let who = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
    git(&[&who[..], &["commit", "-q", "-m", "one"]].concat());
    git(&["rev-parse", "HEAD"])
}
