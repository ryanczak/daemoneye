// Included by `step_git.rs` behind `#[cfg(test)]`, so this file is test code
// even though it has no `#[cfg(test)]` of its own.
use super::*;
use crate::factory::step_dir::StepDir;

fn git(repo: &std::path::Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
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

fn porcelain(repo: &std::path::Path) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["status", "--porcelain"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("git runs");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A repository with its own identity and a clean run branch, plus the step
/// directory and the worktree the tests work in.
fn repo() -> (tempfile::TempDir, std::path::PathBuf, StepDir, String) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let repo = tmp.path().join("repo");
    let worktree = tmp.path().join("run");
    std::fs::create_dir(&repo).expect("mkdir");
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Test Person"]);
    git(&repo, &["config", "user.email", "person@example.invalid"]);
    std::fs::write(repo.join("base.txt"), "base").expect("write");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "base"]);
    // A commit before `start`, so a test can reset the branch past it.
    std::fs::write(repo.join("before.txt"), "before").expect("write");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "before"]);
    let start = rev_parse(&repo, "HEAD");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "factory/m54",
            worktree.to_str().expect("utf-8"),
            &start,
        ],
    );
    let dir = StepDir::open(tmp.path(), "p01-draft-1").expect("step dir");
    (tmp, worktree, dir, start)
}

fn hook(worktree: &std::path::Path, name: &str, body: &str) {
    let hooks = worktree.join(".githooks");
    std::fs::create_dir_all(&hooks).expect("hooks dir");
    let path = hooks.join(name);
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\necho ran >> \"{}/hook-ran.txt\"\n{body}\n",
            worktree.display()
        ),
    )
    .expect("write hook");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
}

fn hook_ran(worktree: &std::path::Path) -> bool {
    worktree.join("hook-ran.txt").exists()
}

#[test]
fn a_step_starts_only_on_a_clean_run_branch() {
    let (tmp, worktree, dir, start) = repo();

    let commit = begin_step(&worktree, "factory/m54", &dir).expect("begin");
    assert_eq!(commit, start, "a clean tree gives HEAD");
    assert_eq!(
        dir.read_start().expect("read start").as_deref(),
        Some(start.as_str()),
        "the commit is in start.json"
    );

    // A changed file is refused, the tree as it was and no start.json.
    // The TempDir is named, not `_`: `_` would drop and delete it at once.
    let (_keep2, worktree2, dir2, _) = repo();
    std::fs::write(worktree2.join("base.txt"), "changed").expect("write");
    let err = begin_step(&worktree2, "factory/m54", &dir2).expect_err("changed file refused");
    assert!(err.contains("base.txt"), "the error names the file: {err}");
    assert_eq!(
        String::from_utf8_lossy(&std::fs::read(worktree2.join("base.txt")).expect("read")),
        "changed",
        "the tree is as it was"
    );
    assert!(
        dir2.read_start().expect("read start").is_none(),
        "no start.json"
    );

    // An untracked file is refused too.
    let (_keep3, worktree3, dir3, _) = repo();
    std::fs::write(worktree3.join("untracked.txt"), "x").expect("write");
    let err = begin_step(&worktree3, "factory/m54", &dir3).expect_err("untracked file refused");
    assert!(err.contains("untracked.txt"), "names the file: {err}");
    assert!(
        dir3.read_start().expect("read start").is_none(),
        "no start.json"
    );

    // HEAD on another branch is refused, with the branch in the error.
    let (_keep4, worktree4, dir4, _) = repo();
    git(&worktree4, &["checkout", "-q", "-b", "someone-elses"]);
    let err = begin_step(&worktree4, "factory/m54", &dir4).expect_err("other branch refused");
    assert!(
        err.contains("someone-elses") && err.contains("factory/m54"),
        "names both branches: {err}"
    );
    assert!(
        dir4.read_start().expect("read start").is_none(),
        "no start.json"
    );

    // A detached HEAD is refused too.
    let (_keep5, worktree5, dir5, _) = repo();
    git(&worktree5, &["checkout", "-q", "--detach"]);
    let err = begin_step(&worktree5, "factory/m54", &dir5).expect_err("detached refused");
    assert!(
        err.contains("detached") && err.contains("factory/m54"),
        "names the detachment: {err}"
    );
    assert!(
        dir5.read_start().expect("read start").is_none(),
        "no start.json"
    );

    // An ignored file is no obstacle.
    let (_keep6, worktree6, dir6, _) = repo();
    std::fs::write(worktree6.join(".gitignore"), "cache/\n").expect("write");
    git(&worktree6, &["add", ".gitignore"]);
    git(&worktree6, &["commit", "-q", "-m", "ignore"]);
    std::fs::create_dir_all(worktree6.join("cache")).expect("cache dir");
    std::fs::write(worktree6.join("cache/build.o"), "x").expect("write");
    let ignored = begin_step(&worktree6, "factory/m54", &dir6).expect("ignored is fine");
    assert!(porcelain(&worktree6).is_empty(), "the tree is still clean");
    assert!(dir6.read_start().expect("read start").is_some());
    drop(ignored);
    drop(tmp);
}

#[test]
fn a_rerun_step_starts_where_the_first_did() {
    let (_tmp, worktree, dir, start) = repo();
    let first = begin_step(&worktree, "factory/m54", &dir).expect("begin");
    assert_eq!(first, start);

    // The step leaves a commit, a tracked change and an untracked file.
    std::fs::write(worktree.join("made.txt"), "made").expect("write");
    git(&worktree, &["add", "made.txt"]);
    git(&worktree, &["commit", "-q", "-m", "made"]);
    std::fs::write(worktree.join("base.txt"), "changed").expect("write");
    std::fs::write(worktree.join("extra.txt"), "extra").expect("write");

    let second = begin_step(&worktree, "factory/m54", &dir).expect("second begin");
    assert_eq!(second, first, "the rerun starts from the first commit");
    let diff = std::process::Command::new("git")
        .arg("-C")
        .arg(&worktree)
        .args(["diff", "HEAD", "--name-only"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("diff runs");
    assert!(
        String::from_utf8_lossy(&diff.stdout).trim().is_empty(),
        "the tree equals the start commit"
    );
    assert!(porcelain(&worktree).is_empty(), "nothing untracked left");
}

#[test]
fn a_restored_tree_keeps_what_it_dropped() {
    let (tmp, worktree, dir, _start) = repo();
    let first = begin_step(&worktree, "factory/m54", &dir).expect("begin");

    // A commit, a change, a deletion, an untracked text file and an
    // untracked binary file. The deletion is of a file `start` has, so the
    // patch must carry it.
    std::fs::write(worktree.join("added.txt"), "added").expect("write");
    git(&worktree, &["add", "added.txt"]);
    git(&worktree, &["commit", "-q", "-m", "added"]);
    std::fs::write(worktree.join("base.txt"), "changed").expect("write");
    std::fs::remove_file(worktree.join("before.txt")).expect("rm");
    git(&worktree, &["rm", "-q", "--cached", "before.txt"]);
    let binary: Vec<u8> = (0..=255u8).cycle().take(1024).collect();
    std::fs::write(worktree.join("untracked.bin"), &binary).expect("write");
    std::fs::write(worktree.join("untracked.txt"), "untracked").expect("write");
    // Put the deletion in the index so the patch carries it.
    git(&worktree, &["add", "-A"]);

    restore_step(&worktree, "factory/m54", &first, &dir).expect("restore");
    assert_eq!(rev_parse(&worktree, "HEAD"), first, "HEAD is back at start");
    assert!(porcelain(&worktree).is_empty(), "no tracked change");
    for gone in ["added.txt", "untracked.bin", "untracked.txt"] {
        assert!(
            !worktree.join(gone).exists(),
            "{gone} is gone after the restore"
        );
    }
    assert_eq!(
        String::from_utf8_lossy(&std::fs::read(worktree.join("base.txt")).expect("read")),
        "base",
        "the change is gone"
    );

    // `git apply` of the patch in a fresh checkout of `start` gives all five
    // back byte for byte.
    let patch = dir.drop_patch_path(1);
    assert!(patch.exists(), "the patch is written: {}", patch.display());
    let patch_bytes = std::fs::read(&patch).expect("read patch");
    let patch_text = String::from_utf8_lossy(&patch_bytes);
    assert!(
        patch_text.contains("diff --git a/before.txt b/before.txt"),
        "the patch carries the deletion"
    );
    let checkout = tmp.path().join("checkout");
    git(
        &tmp.path().join("repo"),
        &["worktree", "add", checkout.to_str().expect("utf-8"), &first],
    );
    let applied = std::process::Command::new("git")
        .arg("-C")
        .arg(&checkout)
        .args([
            "apply",
            "--whitespace=nowarn",
            patch.to_str().expect("utf-8"),
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("apply runs");
    assert!(
        applied.status.success(),
        "the patch applies: {}",
        String::from_utf8_lossy(&applied.stderr)
    );
    assert_eq!(
        std::fs::read(checkout.join("added.txt")).expect("read"),
        b"added",
        "the committed file comes back"
    );
    assert_eq!(
        std::fs::read(checkout.join("base.txt")).expect("read"),
        b"changed",
        "the change comes back"
    );
    assert_eq!(
        std::fs::read(checkout.join("untracked.bin")).expect("read"),
        binary,
        "the binary file comes back byte for byte"
    );
    assert_eq!(
        std::fs::read(checkout.join("untracked.txt")).expect("read"),
        b"untracked",
        "the text file comes back"
    );
    assert!(
        !checkout.join("before.txt").exists(),
        "the deletion comes back: the checkout matches what the step left"
    );

    // A second restore with new changes writes dropped-2.patch.
    std::fs::write(worktree.join("more.txt"), "more").expect("write");
    restore_step(&worktree, "factory/m54", &first, &dir).expect("second restore");
    assert!(dir.drop_patch_path(2).exists(), "dropped-2.patch is there");

    // One with no change writes nothing.
    restore_step(&worktree, "factory/m54", &first, &dir).expect("third restore");
    assert!(!dir.drop_patch_path(3).exists(), "no change, no patch");

    // It also works when HEAD was detached.
    git(&worktree, &["checkout", "-q", "--detach"]);
    std::fs::write(worktree.join("detached.txt"), "d").expect("write");
    restore_step(&worktree, "factory/m54", &first, &dir).expect("detached restore");
    assert_eq!(rev_parse(&worktree, "HEAD"), first);
    assert!(porcelain(&worktree).is_empty());
}

#[test]
fn a_step_commit_runs_no_hook() {
    let (_tmp, worktree, dir, start) = repo();
    begin_step(&worktree, "factory/m54", &dir).expect("begin");

    hook(&worktree, "pre-commit", "exit 1");
    hook(&worktree, "commit-msg", "exit 1");
    hook(&worktree, "post-commit", "exit 0");
    git(&worktree, &["config", "commit.gpgsign", "true"]);
    git(&worktree, &["config", "core.hooksPath", ".githooks"]);

    std::fs::write(worktree.join("base.txt"), "changed").expect("write");
    std::fs::write(worktree.join("new.txt"), "new").expect("write");
    std::fs::write(worktree.join("skipme.o"), "ignored").expect("write");
    std::fs::write(worktree.join(".gitignore"), "skipme.o\n").expect("write");

    let commit = commit_step(&worktree, "factory/m54", &start, "the step's work").expect("commit");
    assert!(!hook_ran(&worktree), "no hook ran");
    let author = git_text(&worktree, &["log", "-1", "--format=%an <%ae>"]).expect("log");
    assert!(
        author.contains("Test Person") && author.contains("person@example.invalid"),
        "the author is the repository's own identity: {author}"
    );
    let files = git_text(&worktree, &["show", "--name-only", "--format=", &commit]).expect("show");
    assert!(
        files.contains("new.txt") && files.contains("base.txt"),
        "the changed and untracked files are committed: {files}"
    );
    assert!(
        !files.contains("skipme.o"),
        "an ignored file is not in the commit: {files}"
    );
    assert_ne!(commit, start, "a commit was made");

    let again = commit_step(&worktree, "factory/m54", &start, "nothing").expect("second commit");
    assert_eq!(again, commit, "a second call returns the same commit");
}

#[test]
fn a_step_commit_refuses_a_moved_branch() {
    let (_tmp, worktree, dir, start) = repo();
    begin_step(&worktree, "factory/m54", &dir).expect("begin");
    std::fs::write(worktree.join("new.txt"), "new").expect("write");

    // HEAD on another branch.
    git(&worktree, &["checkout", "-q", "-b", "moved"]);
    let err = commit_step(&worktree, "factory/m54", &start, "x").expect_err("moved branch refused");
    assert!(
        err.contains("factory/m54"),
        "the error names the branch: {err}"
    );
    // The branch reset to before `start`: start is not an ancestor.
    git(&worktree, &["checkout", "-q", "factory/m54"]);
    git(&worktree, &["reset", "-q", "--hard", "HEAD~1"]);
    let reset_to = rev_parse(&worktree, "refs/heads/factory/m54");
    let err = commit_step(&worktree, "factory/m54", &start, "x")
        .expect_err("start not an ancestor refused");
    assert!(
        err.contains("ancestor"),
        "the error says start is not an ancestor: {err}"
    );
    assert_eq!(
        rev_parse(&worktree, "refs/heads/factory/m54"),
        reset_to,
        "the branch did not move further"
    );
    assert!(
        !worktree.join("a_committed.txt").exists(),
        "no commit was made"
    );
}

#[test]
fn changed_files_ignores_untracked_ones() {
    let (_tmp, worktree, dir, start) = repo();
    begin_step(&worktree, "factory/m54", &dir).expect("begin");

    // A committed change.
    std::fs::write(worktree.join("base.txt"), "committed").expect("write");
    git(&worktree, &["add", "base.txt"]);
    git(&worktree, &["commit", "-q", "-m", "committed"]);
    // A rename, committed, counts as both names.
    git(&worktree, &["mv", "base.txt", "renamed.txt"]);
    git(&worktree, &["commit", "-q", "-m", "renamed"]);
    // An uncommitted change.
    std::fs::write(worktree.join("renamed.txt"), "uncommitted").expect("write");
    // An untracked file.
    std::fs::write(worktree.join("untracked.txt"), "untracked").expect("write");

    let files = changed_files(&worktree, &start).expect("changed files");
    assert!(
        files.contains(&"base.txt".to_string()),
        "the rename's old name is listed: {files:?}"
    );
    assert!(
        files.contains(&"renamed.txt".to_string()),
        "the rename's new name is listed: {files:?}"
    );
    assert!(
        !files.contains(&"untracked.txt".to_string()),
        "an untracked file is not listed: {files:?}"
    );
}
