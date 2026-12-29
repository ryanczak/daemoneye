use std::process::Command;

use crate::factory::workspace::{
    add_checkout, create_run_worktree, remove_checkout, remove_run_workspace, remove_worktree,
    run_worktree_path,
};

#[test]
fn a_run_worktree_is_made_on_its_branch_and_removed() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let repo = tmp.path().join("repo");
    std::fs::create_dir(&repo).expect("mkdir");
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "one").expect("write");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    let base = rev_parse(&repo, "HEAD");

    let workspace = tempfile::tempdir().expect("workspace tempdir");
    let path = run_worktree_path(workspace.path(), &repo, "r1");
    assert_eq!(path, workspace.path().join("repo").join("r1"));

    create_run_worktree(&repo, &path, "factory/r1", &base).expect("create");
    assert!(path.exists(), "worktree path exists");
    let branch = Command::new("git")
        .arg("-C")
        .arg(&path)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("git runs");
    assert!(branch.status.success(), "git rev-parse fails");
    assert_eq!(String::from_utf8_lossy(&branch.stdout).trim(), "factory/r1");
    assert_eq!(rev_parse(&path, "HEAD"), base, "HEAD is the base");

    let second = create_run_worktree(&repo, &path, "factory/r1b", &base);
    assert!(
        second.is_err(),
        "a second create on the same path is refused"
    );
    assert!(second.unwrap_err().contains("already exists"));

    remove_worktree(&repo, &path).expect("remove");
    assert!(!path.exists(), "the path is gone");
    git(&repo, &["rev-parse", "--verify", "refs/heads/factory/r1"]);

    remove_worktree(&repo, &path).expect("a second remove is not an error");
}

#[test]
fn the_run_workspace_is_removed_by_run() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let repo = tmp.path().join("repo");
    std::fs::create_dir(&repo).expect("mkdir");
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "one").expect("write");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    let base = rev_parse(&repo, "HEAD");

    let workspace = tempfile::tempdir().expect("workspace tempdir");
    let path = run_worktree_path(workspace.path(), &repo, "r1");
    create_run_worktree(&repo, &path, "factory/r1", &base).expect("create");

    remove_run_workspace(&repo, workspace.path(), "r1").expect("remove run workspace");
    assert!(!path.exists(), "the run's worktree is gone");
}

fn git(repo: &std::path::Path, args: &[&str]) {
    let out = Command::new("git")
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
    let out = Command::new("git")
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
fn a_vanished_worktree_is_pruned_so_its_path_can_be_used_again() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let repo = tmp.path().join("repo");
    std::fs::create_dir(&repo).expect("mkdir");
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "one").expect("write");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    let base = rev_parse(&repo, "HEAD");
    let workspace = tempfile::tempdir().expect("workspace tempdir");
    let path = run_worktree_path(workspace.path(), &repo, "r1");
    create_run_worktree(&repo, &path, "factory/r1", &base).expect("create");
    // The directory disappears behind git's back (a crash, a cleanup).
    std::fs::remove_dir_all(&path).expect("rm the worktree dir");
    remove_worktree(&repo, &path).expect("remove a vanished worktree");
    create_run_worktree(&repo, &path, "factory/r1-again", &base)
        .expect("the path is usable again once git has pruned it");
}

#[test]
fn a_checkout_runs_no_hook() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().expect("tempdir");
    let repo = tmp.path().join("repo");
    std::fs::create_dir(&repo).expect("mkdir");
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "one").expect("write");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    let base = rev_parse(&repo, "HEAD");
    let ran = tmp.path().join("ran");
    let hook = repo.join(".git/hooks/post-checkout");
    std::fs::create_dir_all(hook.parent().expect("parent")).expect("mkdir");
    std::fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", ran.display())).expect("hook");
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).expect("chmod");

    let checkout = tmp.path().join("checkout");
    add_checkout(&repo, &checkout, &base).expect("add");
    assert_eq!(rev_parse(&checkout, "HEAD"), base);
    create_run_worktree(&repo, &tmp.path().join("run"), "factory/r1", &base).expect("create");
    assert!(!ran.exists(), "the hook ran");

    std::fs::remove_file(checkout.join(".git")).expect("unlink");
    remove_checkout(&repo, &checkout).expect("remove a broken one");
    assert!(!checkout.exists());
    remove_checkout(&repo, &checkout).expect("a second remove is not an error");
}
