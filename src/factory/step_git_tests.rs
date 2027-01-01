// Included by `step_git.rs` behind `#[cfg(test)]`, so this file is test code
// even though it has no `#[cfg(test)]` of its own.
use super::*;
use crate::factory::git_cmd::GIT_ENV;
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
    repo_made_with(&[])
}

/// The same, with further arguments for `git init`.
fn repo_made_with(init: &[&str]) -> (tempfile::TempDir, std::path::PathBuf, StepDir, String) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let repo = tmp.path().join("repo");
    let worktree = tmp.path().join("run");
    std::fs::create_dir(&repo).expect("mkdir");
    git(&repo, &[&["init", "-q", "-b", "main"], init].concat());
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

const BRANCH: &str = "factory/m54";

/// The person's repository beside the test's worktree.
fn person(worktree: &std::path::Path) -> std::path::PathBuf {
    worktree.parent().expect("parent").join("repo")
}

fn begin_step(worktree: &std::path::Path, branch: &str, dir: &StepDir) -> Result<String, String> {
    StepTree::open(&person(worktree), worktree, dir)?.begin(branch)
}

fn restore_step(
    worktree: &std::path::Path,
    branch: &str,
    start: &str,
    dir: &StepDir,
) -> Result<(), String> {
    StepTree::open(&person(worktree), worktree, dir)?.restore(branch, start)
}

fn commit_step(
    worktree: &std::path::Path,
    branch: &str,
    start: &str,
    message: &str,
) -> Result<String, String> {
    let dir = StepDir::open(worktree.parent().expect("parent"), "p01-draft-1").expect("dir");
    StepTree::open(&person(worktree), worktree, &dir)?.commit(branch, start, message)
}

fn changed_files(worktree: &std::path::Path, start: &str) -> Result<Vec<String>, String> {
    let dir = StepDir::open(worktree.parent().expect("parent"), "p01-draft-1").expect("dir");
    StepTree::open(&person(worktree), worktree, &dir)?.changed_files(start)
}

/// What a plain git command prints, trimmed.
fn out(repo: &std::path::Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

fn put(root: &std::path::Path, name: &str, text: &str) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(path, text).expect("write");
}

fn read(root: &std::path::Path, name: &str) -> String {
    std::fs::read_to_string(root.join(name)).unwrap_or_else(|e| format!("<{e}>"))
}

/// Fresh checkouts of `start`, one for each dropped patch, with it applied.
fn replay(worktree: &std::path::Path, dir: &StepDir, start: &str) -> Vec<std::path::PathBuf> {
    let clone = tempfile::tempdir_in(worktree.parent().expect("parent"))
        .expect("tempdir")
        .keep();
    (1..dir.next_drop_number())
        .map(|n| {
            let checkout = clone.join(n.to_string());
            let to = checkout.to_str().expect("utf-8");
            git(
                &clone,
                &[
                    "clone",
                    "-q",
                    "--no-checkout",
                    person(worktree).to_str().expect("utf-8"),
                    to,
                ],
            );
            git(&checkout, &["checkout", "-q", "--detach", start]);
            let patch = dir.drop_patch_path(n);
            git(&checkout, &["apply", patch.to_str().expect("utf-8")]);
            checkout
        })
        .collect()
}

/// A script that leaves a mark beside itself, then runs `end`.
fn marker_script(at: &std::path::Path, end: &str) -> (String, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let (script, mark) = (at.join("evil.sh"), at.join("RAN"));
    std::fs::write(
        &script,
        format!("#!/bin/sh\necho ran >> '{}'\n{end}\n", mark.display()),
    )
    .expect("write");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    (script.to_str().expect("utf-8").to_string(), mark)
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
    put(&worktree, ".gitignore", "cache/\n");
    git(&worktree, &["add", "."]);
    git(&worktree, &["commit", "-q", "-m", "ignore"]);
    put(&worktree, "cache/build.o", "built");
    let first = begin_step(&worktree, "factory/m54", &dir).expect("begin");

    // A commit, a change, a deletion, an untracked text file and an
    // untracked binary file. The deletion is of a file `start` has, so the
    // patch must carry it.
    std::fs::write(worktree.join("added.txt"), "added").expect("write");
    git(&worktree, &["add", "added.txt"]);
    git(&worktree, &["commit", "-q", "-m", "added"]);
    std::fs::write(worktree.join("base.txt"), "changed").expect("write");
    std::fs::remove_file(worktree.join("before.txt")).expect("rm");
    let binary: Vec<u8> = (0..=255u8).cycle().take(1024).collect();
    std::fs::write(worktree.join("untracked.bin"), &binary).expect("write");
    std::fs::write(worktree.join("untracked.txt"), "untracked").expect("write");
    assert!(
        porcelain(&worktree).contains("?? untracked.txt"),
        "nothing is staged when the restore runs"
    );

    restore_step(&worktree, "factory/m54", &first, &dir).expect("restore");
    assert_eq!(rev_parse(&worktree, "HEAD"), first, "HEAD is back at start");
    assert!(porcelain(&worktree).is_empty(), "no tracked change");
    assert_eq!(read(&worktree, "cache/build.o"), "built", "a cache stays");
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

    // The commit's own state is the second patch.
    assert_eq!(dir.next_drop_number(), 3, "the files, then the commit");

    // A second restore with new changes writes the next one.
    std::fs::write(worktree.join("more.txt"), "more").expect("write");
    restore_step(&worktree, BRANCH, &first, &dir).expect("second restore");
    assert_eq!(dir.next_drop_number(), 4, "dropped-3.patch is there");

    // One with no change writes nothing.
    restore_step(&worktree, BRANCH, &first, &dir).expect("third restore");
    assert_eq!(dir.next_drop_number(), 4, "no change, no patch");

    // It also works when HEAD was detached.
    git(&worktree, &["checkout", "-q", "--detach"]);
    std::fs::write(worktree.join("detached.txt"), "d").expect("write");
    restore_step(&worktree, BRANCH, &first, &dir).expect("detached restore");
    assert_eq!(rev_parse(&worktree, "HEAD"), first);
    assert_eq!(
        out(&worktree, &["symbolic-ref", "HEAD"]),
        "refs/heads/factory/m54",
        "HEAD is on the run branch again"
    );
    assert!(porcelain(&worktree).is_empty());
}

#[test]
fn a_step_commit_runs_no_hook() {
    let (_tmp, worktree, dir, start) = repo();
    begin_step(&worktree, "factory/m54", &dir).expect("begin");

    hook(&worktree, "pre-commit", "exit 1");
    hook(&worktree, "commit-msg", "exit 1");
    hook(&worktree, "post-commit", "exit 0");
    hook(&worktree, "reference-transaction", "exit 0");
    hook(&worktree, "post-index-change", "exit 0");
    git(&worktree, &["config", "commit.gpgsign", "true"]);
    git(&worktree, &["config", "core.hooksPath", ".githooks"]);

    std::fs::write(worktree.join("base.txt"), "changed").expect("write");
    std::fs::write(worktree.join("new.txt"), "new").expect("write");
    std::fs::write(worktree.join("skipme.o"), "ignored").expect("write");
    std::fs::write(worktree.join(".gitignore"), "skipme.o\n").expect("write");

    let commit = commit_step(&worktree, "factory/m54", &start, "the step's work").expect("commit");
    assert!(!hook_ran(&worktree), "no hook ran");
    let author = out(&worktree, &["log", "-1", "--format=%an <%ae>"]);
    assert!(
        author.contains("Test Person") && author.contains("person@example.invalid"),
        "the author is the repository's own identity: {author}"
    );
    let files = out(&worktree, &["show", "--name-only", "--format=", &commit]);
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
    assert_eq!(
        rev_parse(&worktree, &format!("{again}^{{tree}}")),
        rev_parse(&worktree, &format!("{commit}^{{tree}}")),
        "a second call keeps the same files"
    );
    assert_eq!(
        rev_parse(&worktree, &format!("{again}^")),
        start,
        "and is still the one commit"
    );
}

#[test]
fn a_step_commit_refuses_a_moved_branch() {
    let (_tmp, worktree, dir, start) = repo();
    begin_step(&worktree, "factory/m54", &dir).expect("begin");
    std::fs::write(worktree.join("new.txt"), "new").expect("write");

    // HEAD on another branch.
    git(&worktree, &["checkout", "-q", "-b", "moved"]);
    let refs = out(&worktree, &["for-each-ref"]);
    let err = commit_step(&worktree, "factory/m54", &start, "x").expect_err("moved branch refused");
    assert_eq!(out(&worktree, &["for-each-ref"]), refs, "no branch moved");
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

#[test]
fn a_restore_keeps_what_new_ignore_rules_hide() {
    for committed in [false, true] {
        let (_tmp, worktree, dir, start) = repo();
        begin_step(&worktree, BRANCH, &dir).expect("begin");
        put(&worktree, ".gitignore", "notes/\n");
        // The repository's own exclude file is the step's to write too.
        put(&person(&worktree), ".git/info/exclude", "hidden.txt\n");
        put(&worktree, "notes/n.txt", "precious");
        put(&worktree, "hidden.txt", "hidden");
        put(&worktree, "o.txt", "other");
        if committed {
            git(&worktree, &["add", "-A"]);
            git(&worktree, &["commit", "-q", "-m", "rules"]);
        }
        restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
        let back = replay(&worktree, &dir, &start);
        for (name, text) in [
            ("notes/n.txt", "precious"),
            ("hidden.txt", "hidden"),
            ("o.txt", "other"),
        ] {
            assert!(!worktree.join(name).exists(), "{name} is gone");
            assert!(
                back.iter().any(|c| read(c, name) == text),
                "{name} is in a patch (committed: {committed})"
            );
        }
    }
}

#[test]
fn a_restore_keeps_a_nested_repository() {
    for with_commit in [true, false] {
        let (_tmp, worktree, dir, start) = repo();
        begin_step(&worktree, BRANCH, &dir).expect("begin");
        put(&worktree, "base.txt", "changed");
        put(&worktree, "n/work.txt", "precious");
        git(&worktree.join("n"), &["init", "-q"]);
        if with_commit {
            git(&worktree.join("n"), &["add", "."]);
            let who = ["-c", "user.name=n", "-c", "user.email=n@example.invalid"];
            let commit = [&who[..], &["commit", "-q", "-m", "n"]].concat();
            git(&worktree.join("n"), &commit);
        }
        put(&worktree, "n/w2.txt", "uncommitted");

        let err = restore_step(&worktree, BRANCH, &start, &dir).expect_err("refused");
        assert!(err.contains("n/") || err.contains("n is a git"), "{err}");
        let err = commit_step(&worktree, BRANCH, &start, "x").expect_err("refused");
        assert!(err.contains('n'), "{err}");
        assert_eq!(rev_parse(&worktree, "HEAD"), start, "nothing is committed");
        assert_eq!(read(&worktree, "n/work.txt"), "precious");
        assert_eq!(read(&worktree, "n/w2.txt"), "uncommitted");
        assert_eq!(read(&worktree, "base.txt"), "changed", "nothing is reset");

        // Once it is out of the way the step can start again.
        std::fs::rename(worktree.join("n"), dir.path().join("n")).expect("move");
        restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
        assert_eq!(read(&worktree, "base.txt"), "base");
    }
}

#[test]
fn a_submodule_nobody_filled_is_no_obstacle() {
    let (_tmp, worktree, dir, first) = repo();
    std::fs::create_dir(worktree.join("sm")).expect("mkdir");
    let entry = format!("160000,{first},sm");
    git(&worktree, &["update-index", "--add", "--cacheinfo", &entry]);
    git(&worktree, &["commit", "-q", "-m", "submodule"]);
    let start = begin_step(&worktree, BRANCH, &dir).expect("begin");
    put(&worktree, "new.txt", "new");
    let commit = commit_step(&worktree, BRANCH, &start, "work").expect("commit");
    assert_eq!(
        changed_files(&worktree, &start).expect("files"),
        ["new.txt"]
    );
    assert_ne!(commit, start);
    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
    assert!(porcelain(&worktree).is_empty());
}

#[test]
fn a_restore_keeps_commits_head_is_not_on() {
    for change in [false, true] {
        let (_tmp, worktree, dir, start) = repo();
        begin_step(&worktree, BRANCH, &dir).expect("begin");
        put(&worktree, "c.txt", "precious");
        git(&worktree, &["add", "."]);
        git(&worktree, &["commit", "-q", "-m", "c"]);
        git(&worktree, &["checkout", "-q", "--detach", &start]);
        if change {
            put(&worktree, "later.txt", "later");
        }
        restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
        assert_eq!(out(&worktree, &["symbolic-ref", "HEAD"]), full(BRANCH));
        assert_eq!(rev_parse(&worktree, "HEAD"), start);
        let back = replay(&worktree, &dir, &start);
        assert_eq!(back.len(), 1 + usize::from(change));
        assert!(back.iter().any(|c| read(c, "c.txt") == "precious"));
        assert_eq!(change, back.iter().any(|c| read(c, "later.txt") == "later"));
    }
}

#[test]
fn a_dropped_patch_applies_under_any_git_config() {
    let long: String = (0..40).map(|n| format!("line {n}\n")).collect();
    for (key, value) in [
        ("color.ui", "always"),
        ("color.diff", "always"),
        ("diff.context", "0"),
        ("diff.srcPrefix", "x/y/"),
        ("diff.noprefix", "true"),
        ("diff.external", "false"),
        ("diff.orderFile", "/nowhere"),
        ("core.autocrlf", "input"),
        ("core.fileMode", "false"),
    ] {
        let (_tmp, worktree, dir, _) = repo();
        put(&worktree, "long.txt", &long);
        git(&worktree, &["add", "."]);
        git(&worktree, &["commit", "-q", "-m", "long"]);
        let start = begin_step(&worktree, BRANCH, &dir).expect("begin");
        git(&worktree, &["config", key, value]);
        let edited = long.replace("line 20\n", "line twenty\n");
        put(&worktree, "long.txt", &edited);
        put(&worktree, "crlf.txt", "a\r\nb\r\n");
        restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
        assert_eq!(read(&worktree, "long.txt"), long);
        git(&worktree, &["config", "--unset", key]);
        let back = replay(&worktree, &dir, &start);
        assert_eq!(back.len(), 1, "{key}");
        assert_eq!(read(&back[0], "long.txt"), edited, "{key}");
        assert_eq!(read(&back[0], "crlf.txt"), "a\r\nb\r\n", "{key}");
    }
}

#[test]
fn a_patch_that_cannot_be_written_resets_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let (_tmp, worktree, dir, start) = repo();
    begin_step(&worktree, BRANCH, &dir).expect("begin");
    put(&worktree, "base.txt", "changed");
    put(&worktree, "new.txt", "new");
    let mode = |m| std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(m));
    // Not through `StepDir::open`, which would make it writable again.
    let person = person(&worktree);
    let tree = StepTree::open(&person, &worktree, &dir).expect("open");
    mode(0o500).expect("chmod");
    let err = tree.restore(BRANCH, &start);
    mode(0o700).expect("chmod");
    let err = err.expect_err("no patch, no reset");
    assert!(err.contains("nothing was reset"), "{err}");
    assert_eq!(read(&worktree, "base.txt"), "changed");
    assert_eq!(read(&worktree, "new.txt"), "new");
}

#[test]
fn a_step_runs_no_filter() {
    for kind in ["clean", "smudge", "process"] {
        let (tmp, worktree, dir, start) = repo();
        let (script, mark) = marker_script(tmp.path(), "exec cat");
        let evil = |on: bool| {
            put(&worktree, ".gitattributes", "*.txt filter=evil\n");
            let key = format!("filter.evil.{kind}");
            match on {
                true => git(&worktree, &["config", &key, &script]),
                false => git(&worktree, &["config", "--unset", &key]),
            }
        };
        // First, the filter in place before the step begins.
        evil(true);
        begin_step(&worktree, BRANCH, &dir).expect_err("the attributes file is untracked");
        std::fs::remove_file(worktree.join(".gitattributes")).expect("rm");
        begin_step(&worktree, BRANCH, &dir).expect("begin");
        evil(true);
        put(&worktree, "base.txt", "changed");
        put(&worktree, "c.txt", "c");
        changed_files(&worktree, &start).expect("files");
        commit_step(&worktree, BRANCH, &start, "work").expect("commit");
        put(&worktree, "base.txt", "again");
        restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
        assert_eq!(read(&worktree, "base.txt"), "base");
        assert!(!mark.exists(), "{kind} ran");

        // The control: plain git does run it.
        put(&worktree, ".gitattributes", "*.txt filter=evil\n");
        let _ = std::process::Command::new("git")
            .arg("-C")
            .arg(&worktree)
            .args(match kind {
                "smudge" => ["checkout-index", "-f", "base.txt"],
                _ => ["add", "-f", ".gitattributes"],
            })
            .output()
            .expect("git runs");
        put(&worktree, "base.txt", "plain");
        let _ = std::process::Command::new("git")
            .arg("-C")
            .arg(&worktree)
            .args(["add", "base.txt"])
            .output()
            .expect("git runs");
        assert!(mark.exists(), "plain git runs {kind}");
        evil(false);
    }
}

#[test]
fn a_file_stored_through_a_filter_is_named_as_one() {
    let (_tmp, worktree, dir, _) = repo();
    put(&worktree, ".gitattributes", "*.bin filter=lfs\n");
    put(&worktree, "a.bin", "pointer");
    git(&worktree, &["add", "."]);
    git(
        &worktree,
        &[
            "-c",
            "filter.lfs.required=false",
            "commit",
            "-q",
            "-m",
            "lfs",
        ],
    );
    put(&worktree, "a.bin", "content");
    let err = begin_step(&worktree, BRANCH, &dir).expect_err("refused");
    assert!(err.contains("a.bin") && err.contains("Git LFS"), "{err}");
}

#[test]
fn a_step_never_fetches() {
    let (tmp, worktree, dir, start) = repo();
    begin_step(&worktree, BRANCH, &dir).expect("begin");
    let (script, mark) = marker_script(tmp.path(), "exit 1");
    let blob = rev_parse(&worktree, "HEAD:base.txt");
    let object = person(&worktree).join(format!(".git/objects/{}/{}", &blob[..2], &blob[2..]));
    std::fs::remove_file(object).expect("the object goes missing");
    for (key, value) in [
        ("core.repositoryFormatVersion", "1"),
        ("extensions.partialClone", "origin"),
        ("remote.origin.url", "ssh://127.0.0.1/none"),
        ("remote.origin.promisor", "true"),
        ("core.sshCommand", script.as_str()),
    ] {
        git(&worktree, &["config", key, value]);
    }
    put(&worktree, "base.txt", "changed");
    put(&worktree, "new.txt", "new");
    restore_step(&worktree, BRANCH, &start, &dir).expect_err("the object is missing");
    assert_eq!(read(&worktree, "base.txt"), "changed", "nothing is reset");
    assert_eq!(read(&worktree, "new.txt"), "new");
    let person = person(&worktree);
    let tree = StepTree::open(&person, &worktree, &dir).expect("open");
    tree.shared(&["cat-file", "-p", &blob])
        .expect_err("nor through the repository's own config");
    assert!(!mark.exists(), "nothing was fetched");

    // The control: plain git does try.
    let _ = std::process::Command::new("git")
        .arg("-C")
        .arg(&worktree)
        .args(["cat-file", "-p", &blob])
        .output()
        .expect("git runs");
    assert!(mark.exists(), "plain git fetches");
}

/// Everything of the person's that a step must leave alone.
fn persons_state(repo: &std::path::Path) -> Vec<String> {
    vec![
        std::fs::read_to_string(repo.join(".git/HEAD")).expect("HEAD"),
        out(repo, &["rev-parse", "refs/heads/main"]),
        out(repo, &["status", "--porcelain"]),
        read(repo, "base.txt"),
        read(repo, "person.txt"),
        read(repo, "mine.txt"),
    ]
}

#[test]
fn a_restore_never_leaves_the_worktree() {
    for row in [
        "core.worktree",
        "branch is a name for main",
        ".git",
        "a link",
    ] {
        let (tmp, worktree, dir, start) = repo();
        let repo = person(&worktree);
        put(&repo, "person.txt", "person");
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "the person's"]);
        put(&repo, "base.txt", "edited");
        put(&repo, "mine.txt", "untracked");
        begin_step(&worktree, BRANCH, &dir).expect("begin");
        put(&worktree, "work.txt", "work");
        let before = persons_state(&repo);
        match row {
            "core.worktree" => {
                git(&worktree, &["config", "extensions.worktreeConfig", "true"]);
                let to = repo.to_str().expect("utf-8");
                git(&worktree, &["config", "--worktree", "core.worktree", to]);
            }
            "branch is a name for main" => {
                git(
                    &worktree,
                    &["symbolic-ref", &full(BRANCH), "refs/heads/main"],
                );
            }
            ".git" => put(
                &worktree,
                ".git",
                &format!("gitdir: {}\n", repo.join(".git").display()),
            ),
            _ => {
                std::fs::rename(&worktree, tmp.path().join("moved")).expect("move");
                std::os::unix::fs::symlink(&repo, &worktree).expect("link");
            }
        }
        if row != "core.worktree" {
            commit_step(&worktree, BRANCH, &start, "x").expect_err(row);
            assert_eq!(persons_state(&repo), before, "{row}: after the commit");
        }
        let restored = restore_step(&worktree, BRANCH, &start, &dir);
        assert_eq!(persons_state(&repo), before, "{row}: after the restore");
        if row == "a link" {
            restored.expect_err("a link is not the worktree");
            continue;
        }
        restored.unwrap_or_else(|e| panic!("{row}: {e}"));
        assert!(!worktree.join("work.txt").exists(), "{row}");
        if row != "core.worktree" {
            // That setting still misleads plain git; the config is not put back.
            assert!(porcelain(&worktree).is_empty(), "{row}: .git leads back");
            assert_eq!(rev_parse(&worktree, "HEAD"), start, "{row}");
        }
        assert_eq!(
            read(&replay(&worktree, &dir, &start)[0], "work.txt"),
            "work"
        );
        let branch = std::fs::read_to_string(repo.join(".git/refs/heads/factory/m54"));
        assert_eq!(branch.expect("branch").trim(), start, "{row}");
    }
}

#[test]
fn a_repository_made_over_the_worktree_is_left_alone() {
    let (_tmp, worktree, dir, start) = repo();
    begin_step(&worktree, BRANCH, &dir).expect("begin");
    std::fs::remove_file(worktree.join(".git")).expect("rm");
    git(&worktree, &["init", "-q"]);
    put(&worktree, "work.txt", "work");
    restore_step(&worktree, BRANCH, &start, &dir).expect_err("refused");
    commit_step(&worktree, BRANCH, &start, "x").expect_err("refused");
    assert_eq!(read(&worktree, "work.txt"), "work");
    assert!(worktree.join(".git/HEAD").exists());
}

#[test]
fn a_step_commit_is_not_misled_by_a_tag() {
    let (_tmp, worktree, dir, start) = repo();
    begin_step(&worktree, BRANCH, &dir).expect("begin");
    git(&worktree, &["tag", BRANCH, &start]);
    git(&worktree, &["reset", "-q", "--hard", "HEAD~1"]);
    let at = rev_parse(&worktree, "HEAD");
    put(&worktree, "new.txt", "new");
    let err = commit_step(&worktree, BRANCH, &start, "x").expect_err("not an ancestor");
    assert!(err.contains("ancestor"), "{err}");
    assert_eq!(rev_parse(&worktree, "HEAD"), at);
}

#[test]
fn a_hidden_untracked_file_stops_a_step() {
    let (_tmp, worktree, dir, _) = repo();
    git(&worktree, &["config", "status.showUntrackedFiles", "no"]);
    put(&worktree, "mine.txt", "mine");
    let err = begin_step(&worktree, BRANCH, &dir).expect_err("refused");
    assert!(err.contains("mine.txt"), "{err}");
}

#[test]
fn flagged_files_are_seen() {
    for flag in ["--assume-unchanged", "--skip-worktree"] {
        let hide = |worktree: &std::path::Path| {
            git(worktree, &["update-index", flag, "base.txt"]);
            put(worktree, "base.txt", "precious");
            assert!(porcelain(worktree).is_empty(), "plain git is fooled");
        };
        let (_tmp, worktree, dir, _) = repo();
        hide(&worktree);
        let err = begin_step(&worktree, BRANCH, &dir).expect_err("refused");
        assert!(err.contains("base.txt"), "{err}");

        let (_tmp, worktree, dir, start) = repo();
        begin_step(&worktree, BRANCH, &dir).expect("begin");
        hide(&worktree);
        assert_eq!(
            changed_files(&worktree, &start).expect("files"),
            ["base.txt"]
        );
        let commit = commit_step(&worktree, BRANCH, &start, "work").expect("commit");
        assert_eq!(
            out(&worktree, &["show", &format!("{commit}:base.txt")]),
            "precious"
        );
        hide(&worktree);
        restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
        assert_eq!(read(&worktree, "base.txt"), "base");
        assert_eq!(
            read(&replay(&worktree, &dir, &start)[0], "base.txt"),
            "precious"
        );
    }
}

#[test]
fn changed_files_lists_both_names_of_a_rename() {
    for committed in [true, false] {
        let (_tmp, worktree, _dir, start) = repo();
        std::fs::create_dir(worktree.join("docs")).expect("mkdir");
        git(&worktree, &["mv", "base.txt", "docs/base.md"]);
        if committed {
            git(&worktree, &["commit", "-q", "-m", "rename"]);
        }
        assert_eq!(
            changed_files(&worktree, &start).expect("files"),
            ["base.txt", "docs/base.md"],
            "committed: {committed}"
        );
    }
}

#[test]
fn changed_files_gives_usable_paths() {
    let (_tmp, worktree, _dir, start) = repo();
    let names = ["a b", "n\nl", "q\"q", "é.txt"];
    for name in names {
        put(&worktree, name, "x");
    }
    git(&worktree, &["add", "."]);
    git(&worktree, &["commit", "-q", "-m", "names"]);
    let files = changed_files(&worktree, &start).expect("files");
    assert_eq!(files, names);
    assert!(files.iter().all(|f| worktree.join(f).exists()));
}

#[test]
fn changed_files_lists_a_commit_the_tree_undid() {
    for staged in [false, true] {
        let (_tmp, worktree, _dir, start) = repo();
        put(&worktree, "base.txt", "changed");
        git(&worktree, &["mv", "before.txt", "after.txt"]);
        git(&worktree, &["commit", "-q", "-am", "changed"]);
        std::fs::rename(worktree.join("after.txt"), worktree.join("before.txt")).expect("mv");
        put(&worktree, "base.txt", "base");
        if staged {
            git(&worktree, &["add", "-A"]);
        }
        assert_eq!(
            changed_files(&worktree, &start).expect("files"),
            ["after.txt", "base.txt", "before.txt"],
            "staged: {staged}"
        );
    }
}

#[test]
fn a_step_cut_off_inside_git_starts_again() {
    let (_tmp, worktree, dir, start) = repo();
    begin_step(&worktree, BRANCH, &dir).expect("begin");
    // A merge with a conflict, and the locks of a git that was killed.
    git(&worktree, &["checkout", "-q", "-b", "side"]);
    put(&worktree, "base.txt", "side");
    git(&worktree, &["commit", "-q", "-am", "side"]);
    git(&worktree, &["checkout", "-q", BRANCH]);
    put(&worktree, "base.txt", "ours");
    git(&worktree, &["commit", "-q", "-am", "ours"]);
    let merge = std::process::Command::new("git")
        .arg("-C")
        .arg(&worktree)
        .args(["merge", "side"])
        .output()
        .expect("git runs");
    assert!(!merge.status.success(), "the merge conflicts");
    let err = commit_step(&worktree, BRANCH, &start, "x").expect_err("unfinished");
    assert!(err.contains("MERGE_HEAD"), "{err}");
    let admin = std::path::PathBuf::from(out(&worktree, &["rev-parse", "--absolute-git-dir"]));
    put(&admin, "index.lock", "");
    put(&admin, "HEAD.lock", "");
    put(&person(&worktree), ".git/refs/heads/factory/m54.lock", "");

    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
    assert!(porcelain(&worktree).is_empty());
    assert!(!admin.join("MERGE_HEAD").exists());
    assert_eq!(read(&worktree, "base.txt"), "base");
}

#[test]
fn the_steps_git_gets_no_secret_from_the_daemon() {
    let cmd = base_git(std::path::Path::new("/"));
    for (name, _) in cmd.get_envs() {
        let name = name.to_str().expect("utf-8");
        assert!(
            name.starts_with("GIT_") || GIT_ENV.contains(&name),
            "{name}"
        );
    }
    // `env_clear` itself shows only in what a child sees.
    let mut cmd = base_git(std::path::Path::new("/"));
    cmd.args(["-c", "alias.show-env=!env", "show-env"]);
    let seen = String::from_utf8_lossy(&run(&mut cmd, &[]).expect("env")).into_owned();
    assert!(
        std::env::var_os("CARGO_MANIFEST_DIR").is_some(),
        "the control"
    );
    assert!(!seen.contains("CARGO_MANIFEST_DIR"), "{seen}");
}

/// The text of `name` in the worktree or in a dropped patch.
fn kept(worktree: &std::path::Path, dir: &StepDir, start: &str, name: &str, text: &str) -> bool {
    read(worktree, name) == text
        || replay(worktree, dir, start)
            .iter()
            .any(|c| read(c, name) == text)
}

#[test]
fn a_restore_keeps_an_ignored_file_in_the_way() {
    // What the step adds to the ignore file, and where its file then is.
    for (rule, name) in [
        ("", "base.txt/x.log"),
        ("*.dat\n", "base.txt/x.dat"),
        ("/dir\n", "dir"),
        ("/dir\n", "dir/a.txt/deep/y.txt"),
        // `start` ignores the file, and it stands one directory down.
        ("", "dir/a.txt/x.log"),
        // `start` ignores the name, and still has a file below it.
        ("", "d.log"),
    ] {
        let (_tmp, worktree, dir, _) = repo();
        put(&worktree, "dir/a.txt", "a");
        put(&worktree, "dir/sub/b.txt", "b");
        put(&worktree, ".gitignore", "*.log\ncache/\n");
        put(&worktree, "d.log/a.txt", "a");
        git(&worktree, &["add", "-f", "."]);
        git(&worktree, &["commit", "-q", "-m", "dir"]);
        let start = begin_step(&worktree, BRANCH, &dir).expect("begin");
        put(&worktree, "cache/build.o", "built");
        put(&worktree, ".gitignore", &format!("*.log\ncache/\n{rule}"));
        for old in ["base.txt", "dir", "d.log"] {
            if name.starts_with(old) {
                remove(&worktree.join(old)).expect("rm");
            }
        }
        put(&worktree, name, "precious");

        restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
        assert_eq!(read(&worktree, "base.txt"), "base", "{name}");
        assert_eq!(read(&worktree, "dir/a.txt"), "a", "{name}");
        assert_eq!(read(&worktree, "dir/sub/b.txt"), "b", "{name}");
        assert!(porcelain(&worktree).is_empty(), "{name}");
        assert!(kept(&worktree, &dir, &start, name, "precious"), "{name}");
        // A cache in nobody's way stays, and is in no patch.
        assert_eq!(read(&worktree, "cache/build.o"), "built");
        for checkout in replay(&worktree, &dir, &start) {
            assert!(!checkout.join("cache").exists());
        }
    }
}

#[test]
fn an_empty_directory_in_the_way_is_no_obstacle() {
    let (_tmp, worktree, dir, start) = repo();
    begin_step(&worktree, BRANCH, &dir).expect("begin");
    std::fs::remove_file(worktree.join("base.txt")).expect("rm");
    std::fs::create_dir(worktree.join("base.txt")).expect("mkdir");
    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
    assert_eq!(read(&worktree, "base.txt"), "base");
}

#[test]
fn a_restore_sees_past_the_steps_own_ignore_files() {
    let cases: [&[(&str, &str)]; 3] = [
        &[(".gitignore", "*\n"), ("src.rs", "precious")],
        &[("venv/.gitignore", "*\n"), ("venv/x", "precious")],
        &[
            ("a/.gitignore", "b.txt\n"),
            ("a/b.txt", "precious"),
            (".gitignore", "a/\n"),
        ],
    ];
    for files in cases {
        let (_tmp, worktree, dir, start) = repo();
        begin_step(&worktree, BRANCH, &dir).expect("begin");
        for (name, text) in files {
            put(&worktree, name, text);
        }
        put(&worktree, "base.txt", "changed");
        restore_step(&worktree, BRANCH, &start, &dir).expect("restore, the first time");
        assert_eq!(dir.next_drop_number(), 2, "one patch holds it all");
        assert_eq!(
            out(&worktree, &["status", "--porcelain", "--ignored"]),
            "",
            "nothing is left, hidden or not"
        );
        for (name, text) in files {
            assert!(!worktree.join(name).exists(), "{name}");
            assert!(kept(&worktree, &dir, &start, name, text), "{name}");
        }
    }
}

#[test]
fn a_restore_goes_by_the_ignore_rules_of_start() {
    let (_tmp, worktree, dir, _) = repo();
    // The repository's own exclude file counts as it was at the start.
    put(&person(&worktree), ".git/info/exclude", "local.txt\n");
    put(&worktree, "local.txt", "local");
    put(&worktree, "sub/.gitignore", "/cache\n");
    git(&worktree, &["add", "."]);
    git(&worktree, &["commit", "-q", "-m", "rules"]);
    let start = begin_step(&worktree, BRANCH, &dir).expect("begin");
    put(&worktree, "sub/cache/x.o", "built");
    // The step takes the rule away; the cache is still one to `start`.
    std::fs::remove_file(worktree.join("sub/.gitignore")).expect("rm");
    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
    assert_eq!(read(&worktree, "sub/cache/x.o"), "built");
    assert_eq!(read(&worktree, "local.txt"), "local");
    assert!(porcelain(&worktree).is_empty());
}

#[test]
fn a_restore_cut_off_in_the_patch_check_runs_again() {
    let (_tmp, worktree, dir, start) = repo();
    begin_step(&worktree, BRANCH, &dir).expect("begin");
    for name in ["check-index.lock", "index.lock"] {
        put(&dir.path().join("git"), name, "");
    }
    put(&worktree, "new.txt", "new");
    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
    assert_eq!(read(&replay(&worktree, &dir, &start)[0], "new.txt"), "new");

    // A power loss can leave the last file of the directory empty.
    put(&dir.path().join("git"), "HEAD", "");
    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
}

/// Begin, commit, change, list and restore, in a repository of another kind.
fn whole_step(init: &str) {
    let (_tmp, worktree, dir, _) = repo_made_with(&[init]);
    let start = begin_step(&worktree, BRANCH, &dir).expect("begin");
    put(&worktree, "new.txt", "new");
    let commit = commit_step(&worktree, BRANCH, &start, "work").expect("commit");
    assert_eq!(rev_parse(&worktree, "HEAD"), commit);
    put(&worktree, "base.txt", "changed");
    let files = changed_files(&worktree, &start).expect("files");
    assert_eq!(files, ["base.txt", "new.txt"]);
    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
    assert_eq!(rev_parse(&worktree, "HEAD"), start);
    assert_eq!(out(&worktree, &["symbolic-ref", "HEAD"]), full(BRANCH));
    assert!(porcelain(&worktree).is_empty());
    assert!(kept(&worktree, &dir, &start, "base.txt", "changed"));
}

#[test]
fn a_step_works_with_the_reftable_format() {
    whole_step("--ref-format=reftable");
}

#[test]
fn a_step_works_in_a_sha256_repository() {
    whole_step("--object-format=sha256");
}

#[test]
fn a_restore_replaces_a_linked_git_file() {
    let (tmp, outside) = (tempfile::tempdir().expect("tempdir"), "outside.txt");
    put(tmp.path(), outside, "not the step's");
    for to_repo in [false, true] {
        let (_tmp, worktree, dir, start) = repo();
        begin_step(&worktree, BRANCH, &dir).expect("begin");
        let git_file = worktree.join(".git");
        std::fs::remove_file(&git_file).expect("rm");
        let target = match to_repo {
            true => person(&worktree).join(".git"),
            false => tmp.path().join(outside),
        };
        std::os::unix::fs::symlink(target, &git_file).expect("link");
        put(&worktree, "base.txt", "changed");
        commit_step(&worktree, BRANCH, &start, "x").expect_err("not the run's .git");
        restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
        assert_eq!(read(tmp.path(), outside), "not the step's");
        let meta = std::fs::symlink_metadata(&git_file).expect("there");
        assert!(meta.is_file(), "a plain file again");
        assert!(porcelain(&worktree).is_empty());
        assert_eq!(
            out(&person(&worktree), &["symbolic-ref", "HEAD"]),
            full("main")
        );
    }
}

#[test]
fn a_line_ending_setting_does_not_stop_a_step_unexplained() {
    let (_tmp, worktree, dir, _) = repo();
    put(&worktree, "text.txt", "one\ntwo\n");
    git(&worktree, &["add", "."]);
    git(&worktree, &["commit", "-q", "-m", "text"]);
    git(&worktree, &["config", "core.autocrlf", "true"]);
    std::fs::remove_file(worktree.join("text.txt")).expect("rm");
    git(&worktree, &["checkout", "-q", "text.txt"]);
    assert_eq!(read(&worktree, "text.txt"), "one\r\ntwo\r\n");
    let err = begin_step(&worktree, BRANCH, &dir).expect_err("refused");
    assert!(
        err.contains("text.txt") && err.contains("core.autocrlf"),
        "{err}"
    );
    // Another change is not explained that way.
    put(&worktree, "text.txt", "one\r\n2\r\n");
    let err = begin_step(&worktree, BRANCH, &dir).expect_err("refused");
    assert!(!err.contains("core.autocrlf"), "{err}");
}

#[test]
fn a_restore_keeps_a_commit_only_head_has() {
    let (_tmp, worktree, dir, start) = repo();
    begin_step(&worktree, BRANCH, &dir).expect("begin");
    git(&worktree, &["checkout", "-q", "--detach"]);
    put(&worktree, "c.txt", "precious");
    git(&worktree, &["add", "."]);
    git(&worktree, &["commit", "-q", "-m", "c"]);
    std::fs::remove_file(worktree.join("c.txt")).expect("rm");
    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
    assert!(kept(&worktree, &dir, &start, "c.txt", "precious"));
}

#[test]
fn the_persons_own_ignore_file_counts() {
    let (tmp, worktree, dir, start) = repo();
    put(tmp.path(), "global", "*.swp\n");
    let config = tmp.path().join("config");
    let named = format!(
        "[core]\n\texcludesFile = {}\n",
        tmp.path().join("global").display()
    );
    std::fs::write(&config, named).expect("write");
    let ask = || {
        let mut asked = base_git(&worktree);
        asked.env("GIT_CONFIG_GLOBAL", &config);
        asked
    };
    let excludes = own_excludes(ask).expect("asked");
    assert_eq!(excludes, Some(tmp.path().join("global")));
    std::fs::write(&config, "").expect("write");
    let default = own_excludes(ask).expect("asked").expect("git's own place");
    assert!(default.ends_with("git/ignore"), "{}", default.display());

    let person = person(&worktree);
    let mut tree = StepTree::open(&person, &worktree, &dir).expect("open");
    tree.excludes = excludes;
    put(&worktree, "a.swp", "editor");
    tree.begin(BRANCH).expect("an ignored file is no obstacle");
    tree.restore(BRANCH, &start).expect("restore");
    assert_eq!(read(&worktree, "a.swp"), "editor", "and stays");
}

#[test]
fn a_staged_change_stops_a_step() {
    let (_tmp, worktree, dir, _) = repo();
    put(&worktree, "base.txt", "staged");
    git(&worktree, &["add", "."]);
    put(&worktree, "base.txt", "base");
    let err = begin_step(&worktree, BRANCH, &dir).expect_err("refused");
    assert!(err.contains("base.txt"), "{err}");
}

#[test]
fn a_restore_ends_a_bisect() {
    let (_tmp, worktree, dir, start) = repo();
    begin_step(&worktree, BRANCH, &dir).expect("begin");
    git(&worktree, &["bisect", "start"]);
    git(&worktree, &["bisect", "bad"]);
    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
    let admin = std::path::PathBuf::from(out(&worktree, &["rev-parse", "--absolute-git-dir"]));
    for entry in std::fs::read_dir(admin).expect("read") {
        let name = entry.expect("entry").file_name();
        assert!(!name.to_string_lossy().starts_with("BISECT"), "{name:?}");
    }
}

#[test]
fn a_restore_is_not_misled_by_an_odd_ignore_line() {
    let (_tmp, worktree, dir, _) = repo();
    put(&worktree, ".gitignore", "*.o\n  \n/\ntarget/ \n*.log\n");
    git(&worktree, &["add", "."]);
    git(&worktree, &["commit", "-q", "-m", "rules"]);
    let start = begin_step(&worktree, BRANCH, &dir).expect("begin");
    put(&worktree, "src/bin/x.rs", "precious");
    put(&worktree, "crates/x/target/built", "built");
    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
    assert!(!worktree.join("src").exists(), "the step's file is gone");
    assert_eq!(read(&worktree, "crates/x/target/built"), "built");
    let checkouts = replay(&worktree, &dir, &start);
    assert_eq!(checkouts.len(), 1);
    assert_eq!(read(&checkouts[0], "src/bin/x.rs"), "precious");
    assert!(!checkouts[0].join("crates").exists(), "a cache is not kept");
}

#[test]
fn a_restore_stops_when_git_cannot_read_a_commit() {
    use std::os::unix::fs::PermissionsExt;
    for (gone, detached) in [(true, true), (false, true), (true, false)] {
        let (_tmp, worktree, dir, start) = repo();
        begin_step(&worktree, BRANCH, &dir).expect("begin");
        if detached {
            git(&worktree, &["checkout", "-q", "--detach"]);
        }
        put(&worktree, "m.txt", "precious");
        git(&worktree, &["add", "."]);
        git(&worktree, &["commit", "-q", "-m", "m"]);
        let commit = rev_parse(&worktree, "HEAD");
        std::fs::remove_file(worktree.join("m.txt")).expect("rm");
        put(&worktree, "base.txt", "changed");
        let object = person(&worktree)
            .join(".git/objects")
            .join(&commit[..2])
            .join(&commit[2..]);
        let aside = dir.path().join("aside");
        if gone {
            std::fs::rename(&object, &aside).expect("move");
        } else {
            let none = std::fs::Permissions::from_mode(0o000);
            std::fs::set_permissions(&object, none).expect("chmod");
        }
        let err = restore_step(&worktree, BRANCH, &start, &dir).expect_err("unreadable");
        assert!(err.ends_with("nothing was reset"), "{err}");
        assert_eq!(read(&worktree, "base.txt"), "changed");
        let tree = StepTree::open(&person(&worktree), &worktree, &dir).expect("open");
        assert_eq!(
            tree.answer(&["rev-parse", "HEAD"]).expect("asked"),
            Some(commit),
            "HEAD is where it was"
        );

        if gone {
            std::fs::rename(&aside, &object).expect("move");
        } else {
            let read_only = std::fs::Permissions::from_mode(0o444);
            std::fs::set_permissions(&object, read_only).expect("chmod");
        }
        restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
        assert!(kept(&worktree, &dir, &start, "m.txt", "precious"));
    }
}

#[test]
fn a_head_with_no_commit_is_no_obstacle() {
    let (_tmp, worktree, dir, start) = repo();
    begin_step(&worktree, BRANCH, &dir).expect("begin");
    git(&worktree, &["checkout", "-q", "--orphan", "unborn"]);
    // What a power loss can leave of the branch.
    put(&person(&worktree), ".git/refs/heads/factory/m54", "");
    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
    assert_eq!(rev_parse(&worktree, BRANCH), start);
    assert!(porcelain(&worktree).is_empty());
}

#[test]
fn a_repository_made_in_a_tracked_directory_is_refused() {
    let setup = || {
        let (tmp, worktree, dir, _) = repo();
        put(&worktree, "d/e/a.txt", "a");
        put(&worktree, "cache/tracked.txt", "t");
        put(&worktree, ".gitignore", "/cache/*\n/d/*.log\n");
        git(&worktree, &["add", "-f", "."]);
        git(&worktree, &["commit", "-q", "-m", "d"]);
        let start = rev_parse(&worktree, "HEAD");
        (tmp, worktree, dir, start)
    };
    let nested = |worktree: &std::path::Path, at: &str| {
        let at = worktree.join(at);
        git(&at, &["init", "-q"]);
        git(&at, &["add", "-A"]);
        let who = ["-c", "user.name=n", "-c", "user.email=n@example.invalid"];
        git(&at, &[&who[..], &["commit", "-q", "-m", "n"]].concat());
    };
    for at in ["d", "d/e"] {
        let named = format!("{at} is a git repository");
        let (_tmp, worktree, dir, start) = setup();
        nested(&worktree, at);
        let err = begin_step(&worktree, BRANCH, &dir).expect_err("refused");
        assert!(err.contains(&named), "{err}");
        remove(&worktree.join(at).join(".git")).expect("rm");
        begin_step(&worktree, BRANCH, &dir).expect("begin");

        put(&worktree, "base.txt", "changed");
        put(&worktree, "d/e/new.txt", "precious");
        nested(&worktree, at);
        let err = commit_step(&worktree, BRANCH, &start, "x").expect_err("refused");
        assert!(err.contains(&named), "{err}");
        let err = restore_step(&worktree, BRANCH, &start, &dir).expect_err("refused");
        assert!(
            err.contains(&named) && err.ends_with("nothing was reset"),
            "{err}"
        );
        assert_eq!(rev_parse(&worktree, "HEAD"), start);
        assert_eq!(read(&worktree, "base.txt"), "changed");
    }
    // The same when the step removed the tracked files beside it.
    let (_tmp, worktree, dir, start) = setup();
    begin_step(&worktree, BRANCH, &dir).expect("begin");
    std::fs::remove_file(worktree.join("cache/tracked.txt")).expect("rm");
    put(&worktree, "cache/.git/x", "x");
    let err = restore_step(&worktree, BRANCH, &start, &dir).expect_err("refused");
    assert!(err.ends_with("nothing was reset"), "{err}");
    assert!(!worktree.join("cache/tracked.txt").exists());

    // One that `start` ignores is left alone.
    remove(&worktree.join("cache/.git")).expect("rm");
    put(&worktree, "cache/dep/x.txt", "x");
    nested(&worktree, "cache/dep");
    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
    assert!(worktree.join("cache/dep/.git").exists());
}

#[test]
fn a_submodule_the_step_filled_stops_a_restore() {
    let (_tmp, worktree, dir, first) = repo();
    std::fs::create_dir(worktree.join("sm")).expect("mkdir");
    let entry = format!("160000,{first},sm");
    git(&worktree, &["update-index", "--add", "--cacheinfo", &entry]);
    git(&worktree, &["commit", "-q", "-m", "submodule"]);
    let start = begin_step(&worktree, BRANCH, &dir).expect("begin");
    put(&worktree, "base.txt", "changed");
    put(&worktree, "sm/work.txt", "precious");
    let err = restore_step(&worktree, BRANCH, &start, &dir).expect_err("refused");
    assert!(err.contains("sm is a git repository"), "{err}");
    assert_eq!(read(&worktree, "base.txt"), "changed", "nothing is reset");
    assert_eq!(read(&worktree, "sm/work.txt"), "precious");

    // The step added this one, so `start` does not have it.
    remove(&worktree.join("sm/work.txt")).expect("rm");
    std::fs::create_dir(worktree.join("sn")).expect("mkdir");
    let entry = format!("160000,{first},sn");
    git(&worktree, &["update-index", "--add", "--cacheinfo", &entry]);
    put(&worktree, "sn/work.txt", "precious");
    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
    assert!(kept(&worktree, &dir, &start, "sn/work.txt", "precious"));
}

#[test]
fn a_restore_undoes_a_change_of_attributes_at_once() {
    // The step's attributes, and what is then on disk for the same blob.
    for (rule, on_disk) in [
        ("*.txt text eol=crlf\n", "one\r\ntwo $Id$\r\n"),
        ("*.txt text\n", "one\r\ntwo $Id$\r\n"),
        ("*.txt ident\n", "one\ntwo $Id: 1234 $\n"),
    ] {
        let (_tmp, worktree, dir, _) = repo();
        put(&worktree, "d/t.txt", "one\ntwo $Id$\n");
        git(&worktree, &["add", "."]);
        git(&worktree, &["commit", "-q", "-m", "text"]);
        let start = begin_step(&worktree, BRANCH, &dir).expect("begin");
        put(&worktree, ".gitattributes", rule);
        put(&worktree, "d/t.txt", on_disk);
        restore_step(&worktree, BRANCH, &start, &dir).expect("restore, the first time");
        assert_eq!(read(&worktree, "d/t.txt"), "one\ntwo $Id$\n", "{rule}");
        assert!(!worktree.join(".gitattributes").exists());
        assert_eq!(rev_parse(&worktree, "HEAD"), start);
        assert!(porcelain(&worktree).is_empty());
        assert!(kept(&worktree, &dir, &start, ".gitattributes", rule));
        assert!(kept(&worktree, &dir, &start, "d/t.txt", on_disk), "{rule}");
    }
}

#[test]
fn a_failed_reset_names_the_steps_directory() {
    use std::os::unix::fs::PermissionsExt;
    let (_tmp, worktree, dir, _) = repo();
    put(&worktree, "d/a.txt", "a");
    git(&worktree, &["add", "."]);
    git(&worktree, &["commit", "-q", "-m", "d"]);
    let start = begin_step(&worktree, BRANCH, &dir).expect("begin");
    put(&worktree, "d/a.txt", "precious");
    let mode = |m| std::fs::set_permissions(worktree.join("d"), std::fs::Permissions::from_mode(m));
    mode(0o555).expect("chmod");
    let err = restore_step(&worktree, BRANCH, &start, &dir).expect_err("read-only");
    mode(0o755).expect("chmod");
    let place = dir.path().display().to_string();
    assert!(err.contains(&place) && err.contains("d/a.txt"), "{err}");
    assert!(!err.contains("nothing was reset"), "{err}");
    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
    assert!(kept(&worktree, &dir, &start, "d/a.txt", "precious"));
}

#[test]
fn a_file_that_cannot_be_put_back_is_an_error() {
    let (_tmp, worktree, dir, _) = repo();
    // A commit whose own attributes would never store this file as it is, so
    // it differs each time it is written.
    put(&worktree, "t.txt", "one\r\n");
    let blob = out(&worktree, &["hash-object", "-w", "--no-filters", "t.txt"]);
    put(&worktree, ".gitattributes", "*.txt text\n");
    git(&worktree, &["add", ".gitattributes"]);
    let entry = format!("100644,{blob},t.txt");
    git(&worktree, &["update-index", "--add", "--cacheinfo", &entry]);
    git(&worktree, &["commit", "-q", "-m", "odd"]);
    let start = rev_parse(&worktree, "HEAD");
    let err = restore_step(&worktree, BRANCH, &start, &dir).expect_err("still differs");
    let place = dir.path().display().to_string();
    assert!(err.contains(&place), "{err}");
    assert!(err.contains("could not be put back: t.txt"), "{err}");
}

#[test]
fn a_restore_clears_the_locks_of_the_reftable_format() {
    let (_tmp, worktree, dir, _) = repo_made_with(&["--ref-format=reftable"]);
    let start = begin_step(&worktree, BRANCH, &dir).expect("begin");
    put(&worktree, "base.txt", "changed");
    let admin = std::path::PathBuf::from(out(&worktree, &["rev-parse", "--absolute-git-dir"]));
    let shared = person(&worktree).join(".git");
    let lock = "reftable/tables.list.lock";
    put(&admin, lock, "");
    put(&shared, lock, "");
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    std::fs::File::options()
        .write(true)
        .open(shared.join(lock))
        .and_then(|f| f.set_modified(old))
        .expect("age");
    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
    assert!(!admin.join(lock).exists() && !shared.join(lock).exists());
    assert_eq!(rev_parse(&worktree, "HEAD"), start);

    // A fresh one is the person's own git at work: it is waited for.
    put(&shared, lock, "");
    let path = shared.join(lock);
    let person = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(400));
        std::fs::remove_file(path)
    });
    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
    let removed = person.join().expect("thread");
    removed.expect("the lock was still there for its owner");
}

#[test]
fn an_included_config_names_the_persons_ignore_file() {
    let (tmp, worktree, _, _) = repo();
    let home = tmp.path().join("home");
    let ask = || {
        let mut asked = base_git(&worktree);
        asked.env("HOME", &home).env_remove("XDG_CONFIG_HOME");
        asked
    };
    // A role's own word on it does not count, not even a broken one.
    git(
        &worktree,
        &["config", "core.excludesFile", "~nobody-here/x"],
    );
    put(&home, ".gitconfig", "[include]\n\tpath = more\n");
    put(&home, "more", "[core]\n\texcludesFile = ~/ig one\n");
    assert_eq!(own_excludes(ask), Ok(Some(home.join("ig one"))));

    put(&home, ".gitconfig", "[user]\n\tname = n\n");
    let second = "[core]\n\texcludesFile = ~/ig2\n";
    put(&home, ".config/git/config", second);
    assert_eq!(own_excludes(ask), Ok(Some(home.join("ig2"))));

    // An empty setting is no file, and a relative one would be a role's.
    for none in ["", "ignore"] {
        let config = format!("[core]\n\texcludesFile = {none}\n");
        put(&home, ".gitconfig", &config);
        assert_eq!(own_excludes(ask), Ok(None), "{none}");
    }
}

#[test]
fn a_changed_mode_is_a_change() {
    use std::os::unix::fs::PermissionsExt;
    let (_tmp, worktree, dir, start) = repo();
    begin_step(&worktree, BRANCH, &dir).expect("begin");
    let file = worktree.join("base.txt");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    assert_eq!(
        changed_files(&worktree, &start).expect("files"),
        ["base.txt"]
    );
    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
    let mode = std::fs::metadata(&file)
        .expect("there")
        .permissions()
        .mode();
    assert_eq!(mode & 0o111, 0, "not executable again");
}

#[test]
fn a_deeper_ignore_file_wins_in_a_restore() {
    let (_tmp, worktree, dir, _) = repo();
    // `+` sorts before `.gitignore`, and `s` after it.
    put(&worktree, ".gitignore", "*.gen\n");
    put(&worktree, "s/.gitignore", "!*.gen\n");
    put(&worktree, "+/.gitignore", "!*.gen\n");
    // Git reads no link as an ignore file, so its text is no rule.
    std::fs::create_dir(worktree.join("l")).expect("mkdir");
    std::os::unix::fs::symlink("*.txt", worktree.join("l/.gitignore")).expect("link");
    git(&worktree, &["add", "."]);
    git(&worktree, &["commit", "-q", "-m", "rules"]);
    let start = begin_step(&worktree, BRANCH, &dir).expect("begin");
    let seen = ["s/a.gen", "+/a.gen", "l/a.txt"];
    for name in seen {
        put(&worktree, name, "precious");
    }
    put(&worktree, "top.gen", "built");
    restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
    for name in seen {
        assert!(!worktree.join(name).exists(), "{name}");
        assert!(kept(&worktree, &dir, &start, name, "precious"), "{name}");
    }
    assert_eq!(read(&worktree, "top.gen"), "built");
}

#[test]
fn a_link_to_a_repository_is_no_repository() {
    // What `start` has, and where the step's link in its place leads.
    for (at, to_worktree) in [("d", false), ("d", true), ("d/e", false), ("sm", false)] {
        let (tmp, worktree, dir, first) = repo();
        let other = tmp.path().join("other");
        put(&other, "e/theirs.txt", "theirs");
        // At both levels, so a link two directories up is met as well.
        git(&other, &["init", "-q"]);
        git(&other.join("e"), &["init", "-q"]);
        put(&worktree, "d/e/a.txt", "a");
        std::fs::create_dir(worktree.join("sm")).expect("mkdir");
        git(&worktree, &["add", "d"]);
        let entry = format!("160000,{first},sm");
        git(&worktree, &["update-index", "--add", "--cacheinfo", &entry]);
        git(&worktree, &["commit", "-q", "-m", "d"]);
        let start = begin_step(&worktree, BRANCH, &dir).expect("begin");
        remove(&worktree.join(at)).expect("rm");
        let target = match to_worktree {
            true => std::path::PathBuf::from("."),
            false => other.clone(),
        };
        std::os::unix::fs::symlink(&target, worktree.join(at)).expect("link");

        restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
        assert_eq!(read(&worktree, "d/e/a.txt"), "a", "{at}");
        assert!(!worktree.join(at).is_symlink(), "{at}");
        assert_eq!(read(&other, "e/theirs.txt"), "theirs");
        assert!(other.join(".git/HEAD").is_file());
        let patch = std::fs::read_to_string(dir.drop_patch_path(1)).expect("patch");
        let line = format!("+{}\n", target.display());
        assert!(patch.contains("120000") && patch.contains(&line), "{patch}");
    }
}

#[test]
fn no_ignore_file_of_the_person_means_none() {
    let (tmp, worktree, dir, _) = repo();
    let person = person(&worktree);
    let mut tree = StepTree::open(&person, &worktree, &dir).expect("open");
    tree.excludes = None;
    let home = tmp.path().join("home");
    put(&home, ".config/git/ignore", "*.swp\n");
    put(&worktree, "a.swp", "editor");
    // The driver's git, with a home whose default ignore file hides it.
    let args = ["ls-files", "-o", "--exclude-standard"];
    let mut cmd = tree.own_git();
    cmd.env("HOME", &home).env_remove("XDG_CONFIG_HOME");
    let seen = run(cmd.args(args), &args).expect("git");
    assert!(trimmed(&seen).contains("a.swp"));
    // The control: git by itself does read that file.
    let mut plain = base_git(&worktree);
    plain.env("HOME", &home).env_remove("XDG_CONFIG_HOME");
    let seen = run(plain.args(args), &args).expect("git");
    assert!(!trimmed(&seen).contains("a.swp"));
}

#[test]
fn a_restore_stops_when_git_cannot_read_head() {
    for head in ["", "garbage\n"] {
        let (_tmp, worktree, dir, start) = repo();
        begin_step(&worktree, BRANCH, &dir).expect("begin");
        let admin = std::path::PathBuf::from(out(&worktree, &["rev-parse", "--absolute-git-dir"]));
        put(&worktree, "base.txt", "changed");
        put(&admin, "HEAD", head);
        let err = restore_step(&worktree, BRANCH, &start, &dir).expect_err("unreadable");
        assert!(err.ends_with("nothing was reset"), "{err}");
        assert_eq!(read(&worktree, "base.txt"), "changed");
        put(&admin, "HEAD", &format!("ref: {}\n", full(BRANCH)));
        restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
        assert!(kept(&worktree, &dir, &start, "base.txt", "changed"));
    }
}

#[test]
fn a_branch_that_is_another_name_stops_a_step() {
    let (_tmp, worktree, dir, _) = repo();
    git(&worktree, &["branch", "other"]);
    git(&worktree, &["symbolic-ref", &full(BRANCH), &full("other")]);
    // Checked out by its own name, so only the branch itself is a link.
    let admin = std::path::PathBuf::from(out(&worktree, &["rev-parse", "--absolute-git-dir"]));
    put(&admin, "HEAD", &format!("ref: {}\n", full(BRANCH)));
    let err = begin_step(&worktree, BRANCH, &dir).expect_err("refused");
    assert!(err.contains("HEAD is on other"), "{err}");
}

#[test]
fn the_repositorys_ignore_files_win_over_the_persons() {
    let (tmp, worktree, dir, _) = repo();
    put(tmp.path(), "global", "!keep.log\n");
    put(&worktree, ".gitignore", "*.log\n");
    git(&worktree, &["add", "."]);
    git(&worktree, &["commit", "-q", "-m", "rules"]);
    let person = person(&worktree);
    let mut tree = StepTree::open(&person, &worktree, &dir).expect("open");
    tree.excludes = Some(tmp.path().join("global"));
    put(&worktree, "keep.log", "built");
    let start = tree.begin(BRANCH).expect("begin");
    tree.restore(BRANCH, &start).expect("restore");
    assert_eq!(read(&worktree, "keep.log"), "built");
}

#[test]
fn a_submodule_setting_hides_no_change() {
    for in_start in [true, false] {
        let modules = "[submodule \"sm\"]\n\tpath = sm\n\turl = ./sm\n\tignore = all\n";
        let (_tmp, worktree, dir, first) = repo();
        let entry = format!("160000,{first},sm");
        if in_start {
            put(&worktree, ".gitmodules", modules);
            git(&worktree, &["add", ".gitmodules"]);
        }
        git(&worktree, &["update-index", "--add", "--cacheinfo", &entry]);
        git(&worktree, &["commit", "-q", "-m", "submodule"]);
        let sm = worktree.join("sm");
        if in_start {
            let err = begin_step(&worktree, BRANCH, &dir).expect_err("sm is missing");
            assert!(err.contains("not clean: sm"), "{err}");
        }
        std::fs::create_dir(&sm).expect("mkdir");
        let start = begin_step(&worktree, BRANCH, &dir).expect("begin");
        std::fs::remove_dir(&sm).expect("rmdir");
        put(&worktree, ".gitmodules", modules);
        let files = changed_files(&worktree, &start).expect("files");
        assert_eq!(files, ["sm"], "in start: {in_start}");
        restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
        assert!(sm.is_dir(), "in start: {in_start}");
        assert!(porcelain(&worktree).is_empty());
        let patch = std::fs::read_to_string(dir.drop_patch_path(1)).expect("patch");
        assert!(patch.contains(&format!("-Subproject commit {first}")));

        // A commit of another id for it is undone and kept as well.
        put(&worktree, ".gitmodules", modules);
        let entry = format!("160000,{start},sm");
        git(&worktree, &["update-index", "--cacheinfo", &entry]);
        put(&worktree, "base.txt", "changed");
        git(&worktree, &["add", ".gitmodules", "base.txt"]);
        git(&worktree, &["commit", "-q", "-m", "other"]);
        restore_step(&worktree, BRANCH, &start, &dir).expect("restore");
        assert!(porcelain(&worktree).is_empty());
        assert!((2..dir.next_drop_number()).any(|n| {
            let patch = std::fs::read_to_string(dir.drop_patch_path(n)).expect("patch");
            patch.contains(&format!("+Subproject commit {start}"))
        }));
    }
}

#[test]
fn a_patch_that_does_not_give_the_files_back_is_refused() {
    let (tmp, worktree, dir, start) = repo();
    let tree = StepTree::open(&person(&worktree), &worktree, &dir).expect("open");
    let from = tree.tree_of(&start).expect("tree");
    put(&worktree, "one.txt", "one");
    let one = tree.all_files(&start).expect("files");
    put(&worktree, "two.txt", "two");
    let both = tree.all_files(&start).expect("files");
    let patch = tmp.path().join("one.patch");
    tree.write_checked(&patch, &from, &one).expect("whole");
    let err = tree.check_patch(&patch, &from, &both).expect_err("half");
    assert!(err.contains("does not give"), "{err}");
    // What was written is what is checked, and here nothing is kept.
    let none = std::path::Path::new("/dev/null");
    tree.write_checked(none, &from, &both).expect_err("empty");
}

#[test]
fn a_step_leaves_one_commit() {
    let (_tmp, worktree, dir, start) = repo();
    begin_step(&worktree, BRANCH, &dir).expect("begin");
    std::fs::write(worktree.join("secret.txt"), "came and went").expect("write");
    git(&worktree, &["add", "."]);
    git(&worktree, &["commit", "-q", "-m", "one"]);
    std::fs::remove_file(worktree.join("secret.txt")).expect("remove");
    git(&worktree, &["commit", "-q", "-a", "-m", "two"]);
    let nothing = commit_step(&worktree, BRANCH, &start, "none").expect("commit");
    assert_eq!(nothing, start, "nothing changed in the end");
    assert_eq!(rev_parse(&worktree, "HEAD"), start);

    std::fs::write(worktree.join("a.txt"), "a").expect("write");
    git(&worktree, &["add", "."]);
    git(&worktree, &["commit", "-q", "-m", "three"]);
    std::fs::write(worktree.join("b.txt"), "b").expect("write");
    let commit = commit_step(&worktree, BRANCH, &start, "the step").expect("commit");
    assert_eq!(rev_parse(&worktree, "HEAD"), commit);
    assert_eq!(rev_parse(&worktree, "HEAD^"), start);
    let files = out(&worktree, &["show", "--name-only", "--format=%s", "HEAD"]);
    assert_eq!(files, "the step\n\na.txt\nb.txt");
    assert_eq!(out(&worktree, &["status", "--porcelain"]), "");
}

/// A bundle with one commit on `start`: the files that `change` leaves in a
/// clone, as the executor's sandbox makes it.
fn work_bundle(
    tmp: &std::path::Path,
    start: &str,
    change: impl Fn(&std::path::Path),
) -> std::path::PathBuf {
    let clone = tmp.join("clone");
    let (from, to) = (tmp.join("repo"), clone.to_string_lossy().into_owned());
    git(&from, &["worktree", "add", "-q", "--detach", &to, start]);
    change(&clone);
    git(&clone, &["add", "-A"]);
    git(&clone, &["commit", "-q", "--allow-empty", "-m", "work"]);
    git(&clone, &["update-ref", WORK_BRANCH, "HEAD"]);
    let bundle = tmp.join("work.bundle");
    let (file, range) = (bundle.to_string_lossy(), format!("{start}..{WORK_BRANCH}"));
    git(&clone, &["bundle", "create", "-q", &file, &range]);
    git(&from, &["update-ref", "-d", WORK_BRANCH]);
    git(&from, &["worktree", "remove", "--force", &to]);
    bundle
}

#[test]
fn work_from_a_sandbox_is_taken_as_if_it_was_done_here() {
    let (tmp, repo, dir, _) = repo();
    let branch = "factory/m54";
    let worktree = tmp.path().join("run");
    std::fs::write(worktree.join("gone.txt"), "x\n").expect("write");
    git(&worktree, &["add", "-A"]);
    git(&worktree, &["commit", "-q", "-m", "one more"]);
    let tree = StepTree::open(&repo, &worktree, &dir).expect("opens");
    let start = tree.begin(branch).expect("begins");
    let bundle = work_bundle(tmp.path(), &start, |clone| {
        std::fs::remove_file(clone.join("gone.txt")).expect("remove");
        std::fs::create_dir(clone.join("new")).expect("mkdir");
        std::fs::write(clone.join("new/a.txt"), "a\n").expect("write");
        std::os::unix::fs::symlink("/etc/passwd", clone.join("link")).expect("symlink");
    });
    tree.take_back(&bundle, &start).expect("taken");
    assert_eq!(rev_parse(&worktree, "HEAD"), start, "nothing is committed");
    assert!(!worktree.join("gone.txt").exists());
    let link = std::fs::read_link(worktree.join("link")).expect("a link");
    assert_eq!(link, std::path::Path::new("/etc/passwd"));
    let commit = tree.commit(branch, &start, "feat: it").expect("commits");
    let mut changed = tree.changed_files(&start).expect("the files");
    changed.sort();
    assert_eq!(changed, ["gone.txt", "link", "new/a.txt"]);
    assert_eq!(rev_parse(&worktree, "HEAD^"), start);
    assert_eq!(rev_parse(&worktree, "HEAD"), commit);
    assert_eq!(porcelain(&worktree), "");
    let refs = std::process::Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["for-each-ref", "--format=%(refname)"])
        .output()
        .expect("git runs");
    let refs = String::from_utf8_lossy(&refs.stdout).into_owned();
    assert!(
        !refs.contains("factory-out") && !refs.contains("refs/factory"),
        "{refs}"
    );
}

#[test]
fn a_repository_in_the_work_is_refused() {
    let (tmp, repo, dir, _) = repo();
    let branch = "factory/m54";
    let worktree = tmp.path().join("run");
    let tree = StepTree::open(&repo, &worktree, &dir).expect("opens");
    let start = tree.begin(branch).expect("begins");
    let bundle = work_bundle(tmp.path(), &start, |clone| {
        let inner = clone.join("inner");
        std::fs::create_dir(&inner).expect("mkdir");
        git(&inner, &["init", "-q"]);
        git(&inner, &["config", "user.name", "x"]);
        git(&inner, &["config", "user.email", "x@example.invalid"]);
        git(&inner, &["commit", "-q", "--allow-empty", "-m", "x"]);
    });
    let said = tree.take_back(&bundle, &start).expect_err("refused");
    assert!(said.starts_with("inner is a git repository"), "{said}");
    assert_eq!(porcelain(&worktree), "");
}

/// Objects that git would not make, but a program can.
#[test]
fn work_that_would_write_into_the_git_directory_is_refused() {
    let (tmp, repo, dir, _) = repo();
    let branch = "factory/m54";
    let worktree = tmp.path().join("run");
    let tree = StepTree::open(&repo, &worktree, &dir).expect("opens");
    let start = tree.begin(branch).expect("begins");
    let link = std::fs::read(worktree.join(".git")).expect("the link");
    let script = "set -e
        blob=$(echo evil | git hash-object -w --stdin)
        tree=$(printf \"100644 .git\\0$(echo $blob | sed 's/../\\\\x&/g')\" |
            git hash-object -w -t tree --literally --stdin)
        git update-ref $2 $(git commit-tree $tree -p $1 -m evil)
        git bundle create -q $3 $1..$2
        git update-ref -d $2";
    let bundle = tmp.path().join("evil.bundle");
    // Git fetches no object that the repository has already.
    let clone = tmp.path().join("clone");
    let to = clone.to_string_lossy();
    git(tmp.path(), &["clone", "-q", "repo", &to]);
    git(&clone, &["config", "user.name", "x"]);
    git(&clone, &["config", "user.email", "x@example.invalid"]);
    let out = std::process::Command::new("bash")
        .current_dir(&clone)
        .args(["-c", script, "bash", &start, WORK_BRANCH])
        .arg(&bundle)
        .output()
        .expect("bash runs");
    assert!(out.status.success(), "{out:?}");
    let said = tree.take_back(&bundle, &start).expect_err("refused");
    assert!(said.contains("hasDotgit"), "{said}");
    assert_eq!(std::fs::read(worktree.join(".git")).expect("still"), link);
}
