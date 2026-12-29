//! The factory's sandbox over a fake `sbx` that does the work on this host:
//! `cp` copies, and `exec` runs the command with a `HOME` of its own.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;

use super::*;
use crate::config::{SandboxProfile, resolve_factory_repo};
use crate::daemon::executor::ghost_sandbox::is_created;
use crate::daemon::executor::ghost_sandbox::test_support::{enabled_sbx, ok_run, run as vm_run};
use crate::factory::gates::{GateOptions, run_gates};

/// The fake's sandbox: every argv it was given, and the directory that is the
/// inside of the sandbox (`home` and `tmp`).
struct FakeVm {
    inside: tempfile::TempDir,
    calls: Arc<Mutex<Vec<Vec<String>>>>,
}

impl FakeVm {
    fn new() -> FakeVm {
        let inside = tempfile::tempdir().expect("tempdir");
        for name in ["home", "tmp"] {
            std::fs::create_dir(inside.path().join(name)).expect("the inside");
        }
        FakeVm {
            inside,
            calls: Arc::default(),
        }
    }

    fn home(&self) -> PathBuf {
        self.inside.path().join("home")
    }

    /// What production calls `sbx` with. `cp` and `exec` do their work; all
    /// else succeeds and says nothing.
    fn runner(&self) -> SbxRunner {
        let (home, calls) = (self.home(), Arc::clone(&self.calls));
        Arc::new(move |argv: Vec<String>| {
            calls.lock().expect("calls").push(argv.clone());
            let ran = fake_sbx(&argv, &home);
            async move { ran }.boxed()
        })
    }

    /// A sandbox as `open` leaves it, without a create.
    fn sandbox(&self) -> FactorySandbox {
        FactorySandbox {
            name: "de-factory-t".into(),
            state: Arc::default(),
            run: self.runner(),
            exec: ExecOpts::default(),
            vm_tmp: self.inside.path().join("tmp").display().to_string(),
        }
    }
}

fn fake_sbx(argv: &[String], home: &Path) -> VmRun {
    let words: Vec<&str> = argv.iter().map(String::as_str).collect();
    match words[..] {
        ["version", ..] => {
            return ok_run(include_str!(
                "../../../tests/fixtures/sbx/v0.57.0/version.txt"
            ));
        }
        ["daemon", "status", ..] => {
            return ok_run(include_str!(
                "../../../tests/fixtures/sbx/v0.57.0/daemon-status-running.json"
            ));
        }
        ["ls", ..] => {
            return ok_run(include_str!(
                "../../../tests/fixtures/sbx/v0.57.0/ls-empty.json"
            ));
        }
        ["--cloud", "ls", ..] => {
            return ok_run(include_str!(
                "../../../tests/fixtures/sbx/v0.55.0/cloud-ls-empty.json"
            ));
        }
        _ => {}
    }
    let mut cmd = match argv.first().map(String::as_str) {
        Some("cp") => {
            let (_, to) = argv[2].split_once(':').expect("a target");
            let mut cmd = std::process::Command::new("cp");
            cmd.args([&argv[1], to]);
            cmd
        }
        Some("exec") => {
            let mut cmd = std::process::Command::new(&argv[2]);
            cmd.args(&argv[3..]).env("HOME", home);
            cmd
        }
        _ => std::process::Command::new("true"),
    };
    let out = cmd.output().expect("the fake runs");
    VmRun {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

#[tokio::test]
async fn the_run_script_marks_the_end_of_a_command() {
    let vm = FakeVm::new();
    let sandbox = vm.sandbox();
    std::fs::create_dir(vm.home().join("it")).expect("the directory");
    let run = |dir: &str, command: &str, secs| {
        let limit = Duration::from_secs(secs);
        (sandbox.run)(run_args(
            sandbox.name(),
            &sandbox.exec,
            dir,
            command,
            limit,
            "END-1",
        ))
    };
    let ran = run("it", "pwd; echo bad >&2; exit 7", 60).await;
    assert_eq!(
        ran.stdout.trim(),
        vm.home().join("it").display().to_string()
    );
    assert_eq!(ran.stderr, "bad\n\nEND-1 7\n");
    let ran = run("it", "sleep 30", 1).await;
    assert_eq!(ran.stderr, "\nEND-1 124\n");
    // A command that cannot start has no mark.
    let ran = run("nowhere", "true", 60).await;
    assert_eq!(ran.code, Some(125));
    assert!(!ran.stderr.contains("END-1"), "{}", ran.stderr);
}

/// A command in the directory `it` of a fresh sandbox.
async fn exec(command: &str, limit: Duration) -> Result<SandboxRun, String> {
    let vm = FakeVm::new();
    std::fs::create_dir(vm.home().join("it")).expect("the directory");
    vm.sandbox().exec("it", command, limit).await
}

const MINUTE: Duration = Duration::from_secs(60);

#[tokio::test]
async fn a_command_ends_with_its_own_code() {
    let ran = exec("echo err >&2; echo out", MINUTE).await.expect("runs");
    assert_eq!((ran.code, ran.output.as_str()), (Some(0), "out\nerr\n"));
    let ran = exec("printf no-newline >&2; exit 7", MINUTE).await;
    let ran = ran.expect("runs");
    assert_eq!((ran.code, ran.output.as_str()), (Some(7), "no-newline"));
    // The word of `timeout` for its limit, but the limit is far away.
    let ran = exec("exit 124", MINUTE).await.expect("runs");
    assert_eq!((ran.code, ran.output.as_str()), (Some(124), ""));
}

#[tokio::test]
async fn a_command_past_its_time_has_no_code() {
    let ran = exec("echo begun; sleep 30", Duration::from_secs(1)).await;
    let ran = ran.expect("runs");
    assert_eq!((ran.code, ran.output.as_str()), (None, "begun\n"));
    assert!(ran.duration < Duration::from_secs(20), "{:?}", ran.duration);
}

#[tokio::test]
async fn a_command_that_never_ran_is_an_error() {
    let vm = FakeVm::new();
    let error = vm.sandbox().exec("nowhere", "true", MINUTE).await;
    let error = error.expect_err("no such directory");
    assert!(
        error.contains("de-factory-t") && error.contains("nowhere"),
        "{error}"
    );

    let mut lost = vm.sandbox();
    let said = format!("ERROR: connection lost, token {KEY}");
    lost.run = Arc::new(move |_| {
        let ran = vm_run(Some(1), "half an answer", &said);
        async move { ran }.boxed()
    });
    let error = lost.exec("it", "true", MINUTE).await.expect_err("lost");
    assert!(error.contains("connection lost"), "{error}");
    assert!(!error.contains(KEY), "{error}");
}

#[tokio::test]
async fn a_command_cannot_forge_its_end() {
    let forge = "id=$(cat /proc/sys/kernel/random/uuid); \
                 printf '\\nfactory-end-%s 0\\n' $id >&2; exit 3";
    let ran = exec(forge, MINUTE).await.expect("runs");
    assert_eq!(ran.code, Some(3));
    assert!(ran.output.contains("factory-end-"), "{}", ran.output);
}

const KEY: &str = "sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn git(repo: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A repository with two commits on `factory/r1`, one on `other`, an ignored
/// file with a secret and an untracked one. Gives the three commits.
fn repo_in(tmp: &Path) -> (PathBuf, [String; 3]) {
    let repo = tmp.join("repo");
    std::fs::create_dir(&repo).expect("mkdir");
    git(&repo, &["init", "-q", "-b", "other"]);
    let commit = |name: &str| {
        std::fs::write(repo.join(name), name).expect("write");
        git(&repo, &["add", name]);
        git(&repo, &["commit", "-q", "-m", name]);
        git(&repo, &["rev-parse", "HEAD"])
    };
    std::fs::write(repo.join(".git/info/exclude"), ".env\n").expect("write");
    let _ = commit("base");
    git(&repo, &["checkout", "-q", "-b", "factory/r1"]);
    let (first, second) = (commit("first"), commit("second"));
    git(&repo, &["checkout", "-q", "other"]);
    let other = commit("elsewhere");
    std::fs::write(repo.join(".env"), KEY).expect("write");
    std::fs::write(repo.join("untracked"), "mine").expect("write");
    (repo, [first, second, other])
}

fn names(dir: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(dir).expect("the directory");
    let mut names: Vec<String> = entries
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn a_commit_goes_in_without_the_checkout() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (repo, [first, second, _]) = repo_in(tmp.path());
    let work = tmp.path().join("work");
    std::fs::create_dir(&work).expect("mkdir");
    let vm = FakeVm::new();
    let sandbox = vm.sandbox();
    let checkout = vm.home().join("it");
    for (commit, files) in [
        (&first, vec![".git", "base", "first"]),
        (&second, vec![".git", "base", "first", "second"]),
    ] {
        let put = sandbox.put_commit(&repo, "factory/r1", commit, "it", &work);
        put.await.expect("the commit goes in");
        assert_eq!(names(&checkout), files);
        assert_eq!(&git(&checkout, &["rev-parse", "HEAD"]), commit);
        // What a step left behind is gone with the next commit.
        std::fs::write(checkout.join("left"), "").expect("write");
    }
    assert!(names(&work).is_empty(), "the bundle is still on the host");
    assert!(
        names(&vm.inside.path().join("tmp")).is_empty(),
        "a bundle inside"
    );
}

#[tokio::test]
async fn a_commit_off_the_branch_is_refused() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (repo, [first, _, other]) = repo_in(tmp.path());
    let vm = FakeVm::new();
    let sandbox = vm.sandbox();
    for (branch, commit) in [("factory/r1", &other), ("no-such-branch", &first)] {
        let put = sandbox.put_commit(&repo, branch, commit, "it", tmp.path());
        let error = put.await.expect_err("refused");
        assert!(
            error.contains("de-factory-t") && error.contains(commit),
            "{error}"
        );
        assert!(names(&vm.inside.path().join("tmp")).is_empty());
        assert_eq!(names(tmp.path()), ["repo"]);
    }
}

fn gates(lint: &str) -> RepoConfig {
    resolve_factory_repo(&format!(
        "preset = \"custom\"\n[gates]\nsetup = ['echo made > made']\nformat = 'true'\n\
         build = 'seq 1 60; echo {KEY}'\nlint = '{lint}'\ntest = 'cat made'\n"
    ))
    .expect("resolves")
}

#[tokio::test]
async fn sandbox_gates_report_as_the_host_does() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (repo, [first, ..]) = repo_in(tmp.path());
    let vm = FakeVm::new();
    let sandbox = vm.sandbox();
    for (lint, passed, count) in [("true", true, 5), ("echo ugly >&2; exit 3", false, 4)] {
        let config = gates(lint);
        let options = GateOptions {
            timeout: MINUTE,
            ..Default::default()
        };
        let host = run_gates(&repo, &first, &config, &tmp.path().join("host"), &options);
        let host = host.expect("the host's gates");
        let work = tmp.path().join("vm");
        std::fs::create_dir_all(&work).expect("mkdir");
        let put = sandbox.put_commit(&repo, "factory/r1", &first, "it", &work);
        put.await.expect("the commit goes in");
        let report = run_sandbox_gates(&sandbox, "it", &config, &work, MINUTE).await;
        let report = report.expect("the sandbox's gates");

        assert_eq!((report.passed, report.gates.len()), (passed, count));
        assert_eq!(report.passed, host.passed);
        let facts = |report: &GateReport| {
            let of = |g: &GateRun| {
                let log = g.log.file_name().expect("a name").to_os_string();
                let text = std::fs::read_to_string(&g.log).expect("the log");
                let (name, command) = (g.name.clone(), g.command.clone());
                (name, command, g.outcome.clone(), g.tail.clone(), log, text)
            };
            report.gates.iter().map(of).collect::<Vec<_>>()
        };
        assert_eq!(facts(&report), facts(&host));
        assert!(!report.gates[2].tail.contains(KEY));
    }
}

#[tokio::test]
async fn a_sandbox_that_fails_is_no_failed_gate() {
    let tmp = tempfile::tempdir().expect("tempdir");
    // No checkout, so no command can start.
    let sandbox = FakeVm::new().sandbox();
    let report = run_sandbox_gates(&sandbox, "it", &gates("true"), tmp.path(), MINUTE).await;
    let report = report.expect("a report");
    assert!(!report.passed);
    let [only] = &report.gates[..] else {
        panic!("one gate: {:?}", report.gates);
    };
    assert!(
        matches!(only.outcome, GateOutcome::SpawnError(_)),
        "{only:?}"
    );
}

fn with_profile(profile: SandboxProfile) -> SandboxConfig {
    let mut config = enabled_sbx();
    config.profile.insert("rust".to_string(), profile);
    config
}

fn create_argv(vm: &FakeVm) -> Vec<String> {
    let calls = vm.calls.lock().expect("calls");
    let mut creates = calls.iter().filter(|a| a.iter().any(|w| w == "create"));
    let create = creates.next().expect("a create").clone();
    assert!(creates.next().is_none(), "one create");
    create
}

#[tokio::test]
async fn a_sandbox_opens_only_from_a_profile_that_exists() {
    let (_home, _dir) = crate::test_home();
    let vm = FakeVm::new();
    let (state, run) = (Arc::default(), vm.runner());
    let good = with_profile(SandboxProfile {
        user: Some("builder".into()),
        workdir: Some("/srv".into()),
        ..Default::default()
    });
    let mut off = good.clone();
    off.enabled = false;
    for (config, profile) in [(&off, "rust"), (&good, "missing")] {
        let opened = FactorySandbox::open(&state, &run, config, "o1", profile).await;
        let error = opened.err().expect("refused");
        assert!(error.starts_with("sandbox unavailable: "), "{error}");
        assert_eq!(profile == "missing", error.contains("missing"), "{error}");
    }
    assert!(vm.calls.lock().expect("calls").is_empty(), "sbx was called");

    let sandbox = FactorySandbox::open(&state, &run, &good, "o1", "rust").await;
    let sandbox = sandbox.expect("opens");
    assert_eq!(sandbox.name(), "de-factory-o1");
    assert_eq!(sandbox.exec.user.as_deref(), Some("builder"));
    assert_eq!(sandbox.exec.workdir, None);
    assert_eq!(sandbox.vm_tmp, "/tmp");
    let create = create_argv(&vm);
    assert!(create.iter().any(|a| a == "de-factory-o1"), "{create:?}");
    assert!(!create.iter().any(|a| a == "--clone"), "{create:?}");
}

#[tokio::test]
async fn a_cloud_profile_gives_a_cloud_sandbox() {
    let (_home, _dir) = crate::test_home();
    let vm = FakeVm::new();
    let config = with_profile(SandboxProfile {
        cloud: Some(Default::default()),
        ..Default::default()
    });
    let sandbox = FactorySandbox::open(&Arc::default(), &vm.runner(), &config, "c1", "rust").await;
    assert_eq!(sandbox.expect("opens").name(), "de-cloud-factory-c1");
    assert_eq!(create_argv(&vm)[0], "--cloud");
    let calls = vm.calls.lock().expect("calls");
    assert!(calls.iter().all(|a| a[0] != "daemon"), "{calls:?}");
}

#[tokio::test]
async fn a_cloud_factory_sandbox_is_in_the_ledger() {
    use crate::daemon::executor::sbx_cloud_ledger::names as ledger;
    let (_home, _dir) = crate::test_home();
    let vm = FakeVm::new();
    let config = with_profile(SandboxProfile {
        cloud: Some(Default::default()),
        ..Default::default()
    });
    let sandbox = FactorySandbox::open(&Arc::default(), &vm.runner(), &config, "l1", "rust").await;
    let sandbox = sandbox.expect("opens");
    assert_eq!(ledger(), ["de-cloud-factory-l1"]);
    sandbox.close().await;
    assert!(ledger().is_empty());
}

#[tokio::test]
async fn a_closed_sandbox_is_removed_and_forgotten() {
    let (_home, _dir) = crate::test_home();
    let vm = FakeVm::new();
    let state = Arc::default();
    let config = with_profile(SandboxProfile::default());
    let sandbox = FactorySandbox::open(&state, &vm.runner(), &config, "e1", "rust").await;
    let sandbox = sandbox.expect("opens");
    assert!(is_created(&state, "de-factory-e1"));
    sandbox.close().await;
    assert!(!is_created(&state, "de-factory-e1"));
    let calls = vm.calls.lock().expect("calls");
    let at = |word: &str| calls.iter().position(|a| a[0] == word);
    let removed = at("rm").expect("an rm");
    assert!(calls[removed].iter().any(|a| a == "de-factory-e1"));
    assert!(at("policy").expect("the egress log is read") < removed);
}

/// `put_commit`, dropped while `sbx cp` runs and while git writes the bundle.
#[test]
fn a_cancelled_put_leaves_no_bundle() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (repo, [first, ..]) = repo_in(tmp.path());
    let work = tmp.path().join("work");
    std::fs::create_dir(&work).expect("mkdir");
    for in_cp in [true, false] {
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        rt.block_on(async {
            let mut sandbox = FakeVm::new().sandbox();
            let (at_cp, mut copying) = tokio::sync::mpsc::unbounded_channel();
            sandbox.run = Arc::new(move |_| {
                at_cp.send(()).expect("the test waits");
                std::future::pending().boxed()
            });
            let put = sandbox.put_commit(&repo, "factory/r1", &first, "it", &work);
            if in_cp {
                let mut put = std::pin::pin!(put);
                tokio::select! {
                    _ = &mut put => panic!("cp does not return"),
                    _ = copying.recv() => assert_eq!(names(&work).len(), 1),
                }
            } else {
                assert!(put.now_or_never().is_none());
                // Time for the task to start; one that has not makes no file.
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        // Waits for a blocking task that runs.
        drop(rt);
        assert!(
            names(&work).is_empty(),
            "in cp: {in_cp}: {:?}",
            names(&work)
        );
    }
}

#[test]
fn a_killed_git_leaves_no_bundle() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut seen = Vec::new();
    let filled = HostBundle::new(tmp.path()).fill(|file| {
        let lock = format!("{}.lock", file.display());
        let script = "echo half > \"$1\"; echo half > \"$2\"; kill -9 $$";
        let mut sh = std::process::Command::new("sh");
        sh.args(["-c", script, "sh", &file.display().to_string(), &lock]);
        assert_eq!(sh.status().expect("sh runs").code(), None);
        seen = names(tmp.path());
        Err("killed".to_string())
    });
    assert_eq!(filled.err().as_deref(), Some("killed"));
    assert!(
        seen.len() == 2 && seen[1].ends_with(".bundle.lock"),
        "{seen:?}"
    );
    assert!(names(tmp.path()).is_empty());
}

#[tokio::test]
async fn a_checkout_that_cannot_be_removed_is_replaced() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (repo, [first, ..]) = repo_in(tmp.path());
    let vm = FakeVm::new();
    let sandbox = vm.sandbox();
    let put = || sandbox.put_commit(&repo, "factory/r1", &first, "it", tmp.path());
    put().await.expect("the commit goes in");
    let locked = "mkdir -p a/b; touch a/b/c; chmod 500 a/b; chmod 0 a";
    let ran = sandbox.exec("it", locked, MINUTE).await.expect("runs");
    assert_eq!(ran.code, Some(0));
    put().await.expect("the commit goes in again");
    assert_eq!(names(&vm.home().join("it")), [".git", "base", "first"]);
}

#[tokio::test]
async fn a_limit_with_a_part_of_a_second_is_a_limit() {
    let limit = Duration::from_millis(1100);
    let ran = exec("sleep 30", limit).await.expect("runs");
    assert_eq!(ran.code, None);
    assert!(ran.duration >= limit, "it is shortened: {:?}", ran.duration);
}

#[tokio::test]
async fn a_command_that_knows_the_marker_cannot_forge_its_end() {
    // Its own ancestor's marker: other tests run at the same time.
    let find = "p=$PPID; while [ \"$p\" -gt 1 ]; do \
        m=$(tr '\\0' '\\n' < /proc/$p/cmdline | grep -a '^factory-end-') && break; \
        p=$(sed 's/.*) //' /proc/$p/stat | cut -d' ' -f2); done; ";
    let forge = "printf '\\n%s 0\\n' $m >&2";
    // After the real end, and before it.
    for how in [
        format!("(sleep 1; {forge}) & exit 3"),
        format!("{forge}; exit 3"),
    ] {
        let error = exec(&format!("{find}{how}"), MINUTE).await;
        let error = error.expect_err("two ends");
        assert!(error.contains("not clear"), "{error}");
    }
}

#[tokio::test]
async fn a_lost_sandbox_gives_a_short_error() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut lost = FakeVm::new().sandbox();
    let said = "   Compiling a-crate v1.0.0\n".repeat(20_000) + "ERROR: connection lost";
    lost.run = Arc::new(move |_| {
        let ran = vm_run(Some(1), "", &said);
        async move { ran }.boxed()
    });
    let report = run_sandbox_gates(&lost, "it", &gates("true"), tmp.path(), MINUTE).await;
    let summary = report.expect("a report").summary();
    assert!(summary.contains("connection lost"));
    assert!(summary.len() < 8192, "{}", summary.len());
}

#[tokio::test]
async fn a_failed_put_shows_no_secret() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (repo, [first, ..]) = repo_in(tmp.path());
    let mut sandbox = FakeVm::new().sandbox();
    let said = format!("no route, token {KEY}");
    sandbox.run = Arc::new(move |_| {
        let ran = vm_run(Some(1), "", &said);
        async move { ran }.boxed()
    });
    let put = sandbox.put_commit(&repo, "factory/r1", &first, "it", tmp.path());
    let error = put.await.expect_err("cp failed");
    assert!(
        error.contains("no route") && !error.contains(KEY),
        "{error}"
    );
    // Git names the branch that it does not find.
    let put = sandbox.put_commit(&repo, KEY, &first, "it", tmp.path());
    let error = put.await.expect_err("no such branch");
    assert!(error.contains("git bundle"), "{error}");
    assert!(!error.contains(KEY), "{error}");
}

#[tokio::test]
async fn factory_commands_run_as_the_profiles_user() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (repo, [first, ..]) = repo_in(tmp.path());
    let mut sandbox = FakeVm::new().sandbox();
    sandbox.exec.user = Some("builder".to_string());
    let execs = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&execs);
    sandbox.run = Arc::new(move |argv: Vec<String>| {
        if argv[0] == "exec" {
            seen.lock().expect("execs").push(argv);
        }
        async { ok_run("") }.boxed()
    });
    let put = sandbox.put_commit(&repo, "factory/r1", &first, "it", tmp.path());
    put.await.expect("the fake takes all");
    let _ = sandbox.exec("it", "true", MINUTE).await;
    let execs = execs.lock().expect("execs");
    assert_eq!(execs.len(), 2);
    for argv in execs.iter() {
        let at = argv.iter().position(|a| a == "builder");
        let name = argv.iter().position(|a| a == "de-factory-t");
        assert!(at.is_some() && at < name, "{argv:?}");
    }
}
