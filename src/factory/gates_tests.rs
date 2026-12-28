use std::time::Duration;

use crate::config::resolve_factory_repo;
use crate::factory::gates::{GateOptions, GateOutcome, make_step_home, run_gates};

const KEY: &str = "sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn config(
    setup: &[&str],
    format: &str,
    build: &str,
    lint: &str,
    test: &str,
) -> crate::config::RepoConfig {
    let setup_lines = setup
        .iter()
        .map(|s| format!("    '{s}',"))
        .collect::<Vec<_>>()
        .join("\n");
    let q = |s: &str| format!("'{s}'");
    resolve_factory_repo(&format!(
        "preset = \"custom\"\n\
         [gates]\n\
         setup = [\n{setup_lines}\n]\n\
         format = {}\n\
         build = {}\n\
         lint = {}\n\
         test = {}\n",
        q(format),
        q(build),
        q(lint),
        q(test)
    ))
    .expect("custom resolves")
}

fn repo_with_commits() -> (tempfile::TempDir, String, String) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let repo = tmp.path().join("repo");
    std::fs::create_dir(&repo).expect("mkdir");
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("base.txt"), "base").expect("write");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "base"]);
    let base = rev_parse(&repo, "HEAD");
    std::fs::write(repo.join("later.txt"), "later").expect("write");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "later"]);
    let tip = rev_parse(&repo, "HEAD");
    (tmp, base, tip)
}

fn git(repo: &std::path::Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

fn rev_parse(repo: &std::path::Path, what: &str) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", what])
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("git runs");
    assert!(out.status.success(), "rev-parse {what} fails");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn gates_run_in_order_and_stop_at_the_first_failure() {
    let (tmp, base, _tip) = repo_with_commits();
    let repo = tmp.path().join("repo");
    let config = config(&["echo s > s.txt"], "true", "false", "true", "true");
    let work = tempfile::tempdir().expect("work tempdir");
    let report =
        run_gates(&repo, &base, &config, work.path(), &GateOptions::default()).expect("gates run");
    assert!(!report.passed);
    let names: Vec<&str> = report.gates.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["setup-1", "format", "build"],
        "gates run: {names:?}"
    );
    assert_eq!(report.gates[2].outcome, GateOutcome::Failed(1));
    for name in ["00-setup-1.log", "01-format.log", "02-build.log"] {
        assert!(
            work.path().join("logs").join(name).is_file(),
            "missing log {name}"
        );
    }
    assert!(!work.path().join("checkout").exists(), "checkout gone");
    assert!(!work.path().join("home").exists(), "throwaway HOME gone");
}

#[test]
fn a_gate_sees_a_throwaway_home_and_no_secrets() {
    let (tmp, base, _tip) = repo_with_commits();
    let repo = tmp.path().join("repo");
    let real_home = tempfile::tempdir().expect("real home tempdir");
    // The literal path, not a variable: the allow-list clears any variable a
    // test could pass the path in.
    let not_real_home = format!("test \"$HOME\" != \"{}\"", real_home.path().display());
    let config = config(
        &[],
        "test -z \"$OPENAI_API_KEY\"",
        &not_real_home,
        "test -d \"$HOME\"",
        "true",
    );
    let work = tempfile::tempdir().expect("work tempdir");
    let opts = GateOptions {
        base_env: vec![
            ("PATH".to_string(), std::env::var("PATH").expect("PATH")),
            (
                "HOME".to_string(),
                real_home.path().to_string_lossy().into_owned(),
            ),
            ("OPENAI_API_KEY".to_string(), "sk-test".to_string()),
        ],
        timeout: Duration::from_secs(30),
        extra_env: Vec::new(),
    };
    let report = run_gates(&repo, &base, &config, work.path(), &opts).expect("gates run");
    assert!(report.passed, "summary: {}", report.summary());
}

#[test]
fn a_hung_gate_times_out() {
    let (tmp, base, _tip) = repo_with_commits();
    let repo = tmp.path().join("repo");
    let config = config(&[], "true", "sleep 5", "true", "true");
    let work = tempfile::tempdir().expect("work tempdir");
    let opts = GateOptions {
        base_env: vec![("PATH".to_string(), std::env::var("PATH").expect("PATH"))],
        timeout: Duration::from_secs(1),
        extra_env: Vec::new(),
    };
    let start = std::time::Instant::now();
    let report = run_gates(&repo, &base, &config, work.path(), &opts).expect("gates run");
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "took {:?}",
        start.elapsed()
    );
    assert_eq!(report.gates[1].outcome, GateOutcome::TimedOut);
    let log =
        std::fs::read_to_string(&report.gates[1].log).expect("a timed-out gate still has a log");
    assert!(log.contains("timed out"), "log: {log}");
}

#[test]
fn a_signal_killed_gate_reads_as_a_failure() {
    let (tmp, base, _tip) = repo_with_commits();
    let repo = tmp.path().join("repo");
    let config = config(&[], "true", "echo before; kill -9 $$", "true", "true");
    let work = tempfile::tempdir().expect("work tempdir");
    let opts = GateOptions {
        base_env: vec![("PATH".to_string(), std::env::var("PATH").expect("PATH"))],
        timeout: Duration::from_secs(30),
        extra_env: Vec::new(),
    };
    let report = run_gates(&repo, &base, &config, work.path(), &opts).expect("gates run");
    assert!(!report.passed);
    assert_eq!(
        report.gates[1].outcome,
        GateOutcome::Failed(137),
        "128 + SIGKILL"
    );
    assert!(
        report.gates[1].tail.contains("before"),
        "the tail is the log's: {}",
        report.gates[1].tail
    );
}

#[test]
fn a_failing_gate_tail_is_masked() {
    let (tmp, base, _tip) = repo_with_commits();
    let repo = tmp.path().join("repo");
    let config = config(&[], "true", &format!("echo {KEY}; false"), "true", "true");
    let work = tempfile::tempdir().expect("work tempdir");
    let report =
        run_gates(&repo, &base, &config, work.path(), &GateOptions::default()).expect("gates run");
    assert!(!report.passed);
    let build = &report.gates[1];
    assert!(!build.tail.contains(KEY), "tail masked: {}", build.tail);
    assert!(!report.summary().contains(KEY), "summary masked");
    let log = std::fs::read_to_string(&build.log).expect("log read");
    assert!(log.contains(KEY), "the log holds the full output");
}

#[test]
fn the_checkout_is_the_commit_not_the_branch_tip() {
    let (tmp, base, _tip) = repo_with_commits();
    let repo = tmp.path().join("repo");
    let config = config(&[], "true", "test ! -e later.txt", "true", "true");
    let work = tempfile::tempdir().expect("work tempdir");
    let report =
        run_gates(&repo, &base, &config, work.path(), &GateOptions::default()).expect("gates run");
    assert!(report.passed, "summary: {}", report.summary());
}

/// A fake `.cargo` in a temp `HOME`, with the login, the config, both cache
/// directories and a binary: everything a real one can hold that a step must
/// not get, plus the caches it must.
struct FakeCargo {
    _home: tempfile::TempDir,
    home: std::path::PathBuf,
}

impl FakeCargo {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().to_path_buf();
        let cargo = home.join(".cargo");
        std::fs::create_dir_all(cargo.join("registry")).expect("registry");
        std::fs::create_dir(cargo.join("git")).expect("git");
        std::fs::write(cargo.join("registry/marker"), "the marker").expect("marker");
        std::fs::write(cargo.join("credentials.toml"), "token = \"t\"").expect("credentials");
        std::fs::write(cargo.join("config.toml"), "[registry]\n").expect("config");
        std::fs::create_dir(cargo.join("bin")).expect("bin");
        std::fs::write(cargo.join("bin/tool"), "#!/bin/sh\n").expect("tool");
        FakeCargo { _home: dir, home }
    }
}

#[test]
fn a_step_home_shares_the_caches_and_no_login() {
    let fake = FakeCargo::new();
    let (tmp, base, _tip) = repo_with_commits();
    let repo = tmp.path().join("repo");
    let report_dir = tempfile::tempdir().expect("report tempdir");
    let report_path = report_dir.path().join("report.txt");
    let not_real_home = format!("test \"$HOME\" != \"{}\"", fake.home.display());
    let config = config(
        &[],
        &not_real_home,
        // Record the listing and the marker to a file outside the checkout.
        &format!(
            "(ls -A \"$CARGO_HOME\"; cat \"$CARGO_HOME/registry/marker\") > {}; \
             touch \"$CARGO_HOME/registry/new\"",
            report_path.display()
        ),
        "true",
        "true",
    );
    let work = tempfile::tempdir().expect("work tempdir");
    let opts = GateOptions {
        base_env: vec![
            ("PATH".to_string(), std::env::var("PATH").expect("PATH")),
            ("HOME".to_string(), fake.home.to_string_lossy().into_owned()),
        ],
        timeout: Duration::from_secs(30),
        extra_env: Vec::new(),
    };
    let report = run_gates(&repo, &base, &config, work.path(), &opts).expect("gates run");
    assert!(report.passed, "summary: {}", report.summary());

    // `run_gates` removes the throwaway home with the checkout; the shared
    // names live on in the real cargo home the links pointed at.
    let step_cargo = fake.home.join(".cargo");
    let text = std::fs::read_to_string(&report_path).expect("the gate's report");
    let mut listed: Vec<String> = text
        .lines()
        .take_while(|line| *line != "the marker")
        .map(|l| l.to_string())
        .collect();
    listed.sort();
    assert_eq!(
        listed,
        vec![
            ".global-cache",
            ".package-cache",
            ".package-cache-mutate",
            "git",
            "registry",
        ],
        "the step's CARGO_HOME holds exactly the shared names: {listed:?}"
    );
    assert!(
        text.contains("the marker"),
        "the shared registry cache reads: {text}"
    );
    assert!(
        fake.home.join(".cargo/registry/new").exists(),
        "the gate's write landed in the real cargo home, through the link"
    );
    let after: Vec<String> = walk(&step_cargo, "");
    assert!(
        after.contains(&"credentials.toml".to_string())
            && after.contains(&"config.toml".to_string())
            && after.contains(&"bin/tool".to_string())
            && after.contains(&"registry/marker".to_string()),
        "the real cargo home kept everything: {after:?}"
    );
    let _ = std::fs::remove_file(fake.home.join(".cargo/registry/new"));
}

fn walk(dir: &std::path::Path, prefix: &str) -> Vec<String> {
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return out,
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let path = dir.join(&name);
        if path.is_dir() && !path.is_symlink() {
            out.extend(walk(&path, &rel));
        } else {
            out.push(rel);
        }
    }
    out
}

#[test]
fn no_cargo_home_without_a_real_one() {
    let empty_home = tempfile::tempdir().expect("empty home");
    let base: Vec<(String, String)> = vec![
        ("PATH".to_string(), std::env::var("PATH").expect("PATH")),
        (
            "HOME".to_string(),
            empty_home.path().to_string_lossy().into_owned(),
        ),
    ];
    let work = tempfile::tempdir().expect("work");
    let home = work.path().join("home");
    make_step_home(&home, &base).expect("make_step_home");
    assert!(
        !home.join(".cargo").exists(),
        "no real cargo home, no .cargo in the step home"
    );
    let env = super::gate_env(&base, &home, &[]);
    assert!(
        !env.iter().any(|(k, _)| k == "CARGO_HOME"),
        "no real cargo home, no CARGO_HOME: {env:?}"
    );

    // An explicit base CARGO_HOME wins over the one under HOME.
    let other = tempfile::tempdir().expect("other cargo home");
    std::fs::create_dir(other.path().join("registry")).expect("registry dir");
    let with_cargo: Vec<(String, String)> = base
        .clone()
        .into_iter()
        .chain([(
            "CARGO_HOME".to_string(),
            other.path().to_string_lossy().into_owned(),
        )])
        .collect();
    let home2 = work.path().join("home2");
    make_step_home(&home2, &with_cargo).expect("make_step_home with CARGO_HOME");
    let linked = std::fs::read_link(home2.join(".cargo/registry")).ok();
    assert_eq!(
        linked.map(|l| l.to_string_lossy().into_owned()),
        Some(format!("{}/registry", other.path().display())),
        "the base CARGO_HOME is the one linked"
    );
    let env = super::gate_env(&with_cargo, &home2, &[]);
    let cargo_home = env
        .iter()
        .find(|(k, _)| k == "CARGO_HOME")
        .expect("a CARGO_HOME is set")
        .1
        .clone();
    assert_eq!(
        cargo_home,
        home2.join(".cargo").to_string_lossy().into_owned(),
        "CARGO_HOME points at the step's own .cargo"
    );

    // A real cargo home without `git` links no `git`; the three lock files
    // are linked although they do not exist.
    let no_git = tempfile::tempdir().expect("no-git home");
    let no_git_base: Vec<(String, String)> = base
        .clone()
        .into_iter()
        .chain([(
            "CARGO_HOME".to_string(),
            no_git.path().to_string_lossy().into_owned(),
        )])
        .collect();
    let home3 = work.path().join("home3");
    make_step_home(&home3, &no_git_base).expect("make_step_home without git");
    assert!(
        !home3.join(".cargo/git").exists(),
        "no git directory, no git link"
    );
    for name in [".package-cache", ".package-cache-mutate", ".global-cache"] {
        assert!(
            home3.join(".cargo").join(name).symlink_metadata().is_ok(),
            "{name} is linked although it does not exist"
        );
    }

    // A second make_step_home on the same home succeeds.
    make_step_home(&home3, &no_git_base).expect("a second make_step_home");
    for name in [".package-cache", ".package-cache-mutate", ".global-cache"] {
        assert!(
            home3.join(".cargo").join(name).symlink_metadata().is_ok(),
            "{name} still linked after the second call"
        );
    }
}
