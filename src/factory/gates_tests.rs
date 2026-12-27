use std::time::Duration;

use crate::config::resolve_factory_repo;
use crate::factory::gates::{GateOptions, GateOutcome, run_gates};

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
