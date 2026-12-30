//! The commands of an architect's step, over the fake `sbx`.

use super::*;
use crate::config::SandboxProfile;
use crate::daemon::executor::ghost_sandbox::SandboxState;
use crate::daemon::executor::ghost_sandbox::test_support::{enabled_sbx, run as vm_run};
use crate::daemon::factory::sandbox_fake::FakeSbx;
use crate::factory::workspace::create_run_worktree;
use crate::shell::SbxRunner;

const BRANCH: &str = "factory/r1";

struct Fixture {
    fake: FakeSbx,
    place: FollowsWorktree,
    tree: PathBuf,
    checkout: PathBuf,
    start: String,
    _dir: tempfile::TempDir,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

async fn fixture(comes_back: bool) -> Fixture {
    let fake = FakeSbx::new();
    let runner = fake.runner();
    fixture_over(fake, runner, comes_back).await
}

async fn fixture_over(fake: FakeSbx, runner: SbxRunner, comes_back: bool) -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let at = |name: &str| dir.path().join(name);
    let repo = at("repo");
    std::fs::create_dir(&repo).expect("mkdir");
    git(&repo, &["init", "-q", "-b", "main"]);
    for (name, text) in [("one", "one\n"), ("two", "two\n"), (".gitignore", "junk\n")] {
        std::fs::write(repo.join(name), text).expect("write");
    }
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "one"]);
    let start = git(&repo, &["rev-parse", "HEAD"]);
    let tree = at("runs/tree");
    create_run_worktree(&repo, &tree, BRANCH, &start).expect("the worktree");
    let state = Arc::new(SandboxState::default());
    let mut config = enabled_sbx();
    config.profile.insert("p".into(), SandboxProfile::default());
    let sandbox = FactorySandbox::open(&state, &runner, &config, "r1", "p").await;
    let sandbox = Arc::new(sandbox.expect("opens"));
    let work = at("work");
    std::fs::create_dir(&work).expect("mkdir");
    let put = sandbox.put_commit(&repo, BRANCH, &start, CHECKOUT, &work);
    put.await.expect("the commit goes in");
    let checkout = fake.home(sandbox.name()).join(CHECKOUT);
    let worktree = Worktree {
        repo,
        path: tree.clone(),
        start: start.clone(),
        run_dir: at("run"),
        step: "p01-takeover-1".into(),
        work,
    };
    Fixture {
        fake,
        place: FollowsWorktree::new(sandbox, worktree, comes_back),
        tree,
        checkout,
        start,
        _dir: dir,
    }
}

impl Fixture {
    async fn run(&self, command: &str) -> (Option<i32>, String) {
        let ran = self.place.run(command, Duration::from_secs(30)).await;
        ran.expect("runs")
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.tree.join(name), text).expect("write");
    }

    fn read(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.tree.join(name)).ok()
    }

    /// How often `sbx` was called, and how often to copy.
    fn calls(&self) -> (usize, usize) {
        let calls = self.fake.calls.lock().expect("calls");
        let copies = calls.iter().filter(|argv| argv[0] == "cp").count();
        (calls.len(), copies)
    }

    /// Nothing of the way in and out is left on either side.
    fn assert_tidy(&self) {
        let sandbox = self.place.sandbox.name();
        for dir in [&self.place.worktree.work, &self.fake.tmp(sandbox)] {
            let left = std::fs::read_dir(dir).expect("the directory").count();
            assert_eq!(left, 0, "{}", dir.display());
        }
    }
}

const LOOK: &str = "git rev-parse HEAD; git status --porcelain; cat one new 2>/dev/null";

#[tokio::test]
async fn a_command_sees_the_edits_so_far() {
    let (_guard, _home) = crate::test_home();
    for comes_back in [false, true] {
        let fx = fixture(comes_back).await;
        let first = fx.run("pwd; cat one").await;
        let expected = format!("{}\none\n", fx.checkout.display());
        assert_eq!(first, (Some(0), expected));

        fx.write("one", "ONE\n");
        fx.write("new", "new\n");
        fx.write("junk", "junk\n");
        std::fs::remove_file(fx.tree.join("two")).expect("remove");
        let (_, said) = fx.run(LOOK).await;
        let changed = " M one\n D two\n?? new\nONE\nnew\n";
        assert_eq!(said, format!("{}\n{changed}", fx.start));
        assert!(!fx.checkout.join("junk").exists(), "git ignores it");

        // What is taken back is gone there too.
        fx.write("one", "one\n");
        fx.write("two", "two\n");
        std::fs::remove_file(fx.tree.join("new")).expect("remove");
        let (_, said) = fx.run(LOOK).await;
        assert_eq!(said, format!("{}\none\n", fx.start));
        fx.assert_tidy();
        // The run's branch and the worktree's git know nothing of it.
        assert_eq!(git(&fx.tree, &["rev-parse", BRANCH]), fx.start);
        assert_eq!(git(&fx.tree, &["status", "--porcelain"]), "");
    }
}

#[tokio::test]
async fn a_takeovers_changes_come_back() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(true).await;
    fx.write("new", "new\n");
    let command = "echo ONE > one; rm two; echo more >> new; mkdir d; echo x > d/x; \
                   echo j > junk; echo said; exit 3";
    assert_eq!(fx.run(command).await, (Some(3), "said\n".to_string()));
    assert_eq!(fx.read("one").as_deref(), Some("ONE\n"));
    assert_eq!(fx.read("new").as_deref(), Some("new\nmore\n"));
    assert_eq!(fx.read("d/x").as_deref(), Some("x\n"));
    assert_eq!(fx.read("two"), None);
    assert_eq!(fx.read("junk"), None, "git ignores it");
    let stands = |fx: &Fixture| git(&fx.tree, &["status", "--porcelain"]);
    assert_eq!(stands(&fx), "M one\n D two\n?? d/\n?? new");

    // The next change builds on the last, from either side. A file that was
    // new is removed as well.
    fx.write("one", "ONE\nmine\n");
    fx.run("echo theirs >> one; rm new; rm -r d").await;
    assert_eq!(fx.read("one").as_deref(), Some("ONE\nmine\ntheirs\n"));
    assert_eq!(stands(&fx), "M one\n D two");
    // A command whose time ran out has changed what it has.
    let late = "echo late > late; sleep 30";
    let ran = fx.place.run(late, Duration::from_secs(1)).await;
    assert_eq!(ran.expect("runs").0, None);
    assert_eq!(fx.read("late").as_deref(), Some("late\n"));
    assert!(fx.checkout.join("junk").is_file(), "the build's files stay");
    fx.assert_tidy();
    assert_eq!(git(&fx.tree, &["rev-parse", "HEAD"]), fx.start);
}

#[tokio::test]
async fn what_another_steps_command_changes_is_dropped() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(false).await;
    fx.write("new", "new\n");
    let nested = "git init -q sub; echo x > sub/x; git -C sub add x; \
                  git -C sub -c user.name=t -c user.email=t@t commit -q -m x";
    fx.run(&format!(
        "echo ONE > one; rm two new; echo x > other; echo j > junk; {nested}; git add -A"
    ))
    .await;
    assert_eq!(git(&fx.tree, &["status", "--porcelain"]), "?? new");
    assert_eq!(fx.read("one").as_deref(), Some("one\n"));
    let (_, said) = fx.run("git status --porcelain; ls; cat one").await;
    assert_eq!(said, "?? new\njunk\nnew\none\ntwo\none\n");
}

#[tokio::test]
async fn a_file_that_is_the_same_is_not_written_again() {
    let (_guard, _home) = crate::test_home();
    for comes_back in [false, true] {
        let fx = fixture(comes_back).await;
        fx.write("new", "new\n");
        fx.run("touch -d 2001-01-01 one new").await;
        fx.write("two", "TWO\n");
        let (_, said) = fx.run("stat -c %Y one new; cat two").await;
        let old = said.lines().next().expect("a time").to_string();
        assert_eq!(said, format!("{old}\n{old}\nTWO\n"));
        assert!(old.starts_with("97") || old.starts_with("98"), "{old}");
    }
}

#[tokio::test]
async fn a_takeovers_command_that_changes_nothing_costs_one_look() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(true).await;
    fx.run("true").await;
    let before = fx.calls();
    fx.run("cat one").await;
    let after = fx.calls();
    // The command and the look at what it changed.
    assert_eq!((after.0 - before.0, after.1 - before.1), (2, 0));
}

#[tokio::test]
async fn changes_that_do_not_come_back_are_said_and_dropped() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(true).await;
    let (code, said) = fx
        .run("echo said; echo ONE > one; mv .git/objects .git/o")
        .await;
    assert_eq!(code, Some(0));
    assert!(said.starts_with("said\n\n[factory: what this"), "{said}");
    assert_eq!(fx.read("one").as_deref(), Some("one\n"));
    // Such a checkout takes no more commands, and says so.
    let next = fx.place.run("echo hi", Duration::from_secs(30)).await;
    let next = next.expect_err("does not run");
    assert!(next.starts_with("the command did not run"), "{next}");
    std::fs::rename(fx.checkout.join(".git/o"), fx.checkout.join(".git/objects")).expect("rename");
    assert_eq!(fx.run("cat one").await, (Some(0), "one\n".to_string()));
}

#[tokio::test]
async fn only_plain_files_come_out_and_nothing_goes_through_a_link() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(true).await;
    let outside = tempfile::tempdir().expect("tempdir");
    let at = outside.path().display();
    fx.run(&format!("ln -s {at} way")).await;
    assert!(fx.tree.join("way").is_symlink());
    let (_, said) = fx.run("rm way; mkdir way; echo x > way/x").await;
    assert!(!said.contains("[factory"), "{said}");
    assert_eq!(fx.read("way/x").as_deref(), Some("x\n"));
    assert_eq!(std::fs::read_dir(at.to_string()).expect("dir").count(), 0);
    // A repository of its own has files that a tree cannot hold.
    let nested = "git init -q sub; echo x > sub/x; git -C sub add x; \
                  git -C sub -c user.name=t -c user.email=t@t commit -q -m x";
    let (_, said) = fx.run(nested).await;
    assert!(said.contains("did not come back"), "{said}");
    assert!(!fx.tree.join("sub").exists());
    assert_eq!(fx.run("ls").await.1, "one\ntwo\nway\n");
}

#[tokio::test]
async fn a_bundle_that_is_a_link_is_refused() {
    let (_guard, _home) = crate::test_home();
    let fake = FakeSbx::new();
    let (real, dir) = (fake.runner(), fake.dir());
    // The sandbox's file is swapped just before it is copied out.
    let swapping: SbxRunner = Arc::new(move |argv: Vec<String>| {
        if argv[0] == "cp"
            && let Some((name, path)) = argv[1].split_once(":/tmp/")
        {
            let file = dir.join(name).join("tmp").join(path);
            std::fs::remove_file(&file).expect("remove");
            std::os::unix::fs::symlink("/etc/passwd", &file).expect("link");
        }
        real(argv)
    });
    let fx = fixture_over(fake, swapping, true).await;
    let (_, said) = fx.run("echo ONE > one").await;
    assert!(said.contains("not a plain file"), "{said}");
    assert_eq!(fx.read("one").as_deref(), Some("one\n"));
    fx.assert_tidy();
}

#[tokio::test]
async fn changes_that_are_too_large_do_not_come_back() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(true).await;
    let large = format!("head -c {} /dev/urandom > large", 2 * FILE_BYTES);
    let (_, said) = fx.run(&large).await;
    assert!(said.contains("too large to bring back"), "{said}");
    assert!(!fx.tree.join("large").exists());
    assert_eq!(fx.run("ls").await.1, "one\ntwo\n");
    fx.assert_tidy();
}

#[tokio::test]
async fn a_sandbox_that_is_gone_is_an_error() {
    let (_guard, _home) = crate::test_home();
    let fake = FakeSbx::new();
    let real = fake.runner();
    let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let is_gone = Arc::clone(&gone);
    let runner: SbxRunner = Arc::new(move |argv: Vec<String>| {
        if is_gone.load(std::sync::atomic::Ordering::SeqCst) {
            return Box::pin(async { vm_run(Some(1), "", "no such sandbox") });
        }
        real(argv)
    });
    let fx = fixture_over(fake, runner, true).await;
    gone.store(true, std::sync::atomic::Ordering::SeqCst);
    let ran = fx.place.run("true", Duration::from_secs(5)).await;
    let error = ran.expect_err("cannot run");
    assert!(error.contains("no such sandbox"), "{error}");
}
