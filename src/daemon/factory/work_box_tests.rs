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
    fixture_of(fake, runner, comes_back, |_| {}).await
}

/// `prepare` changes the repository before its worktree is made.
async fn fixture_of(
    fake: FakeSbx,
    runner: SbxRunner,
    comes_back: bool,
    prepare: impl Fn(&Path),
) -> Fixture {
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
    prepare(&repo);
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

    /// [`run`](Self::run) of a command that succeeds and says nothing.
    async fn runs_well(&self, command: &str) {
        let ran = self.run(command).await;
        let there = self.checkout_now();
        assert_eq!(ran, (Some(0), String::new()), "{command}: {there}");
    }

    /// What is in the sandbox's checkout, for a failed assertion.
    fn checkout_now(&self) -> String {
        let look = "ls -laR --time-style=full-iso; cat .gitignore; df . | tail -n 1; \
                    tr '\\0' '\\n' <.git/factory-shared";
        let out = std::process::Command::new("sh")
            .args(["-c", look])
            .current_dir(&self.checkout)
            .output()
            .expect("the look");
        String::from_utf8_lossy(&out.stdout).into_owned()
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
    // Git adds nothing beside a repository that has no commit.
    fx.run("git init -q sub; echo x > sub/x; echo ONE > one")
        .await;
    let (_, said) = fx.run("ls; cat one").await;
    assert_eq!(said, "junk\nnew\none\ntwo\none\n");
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
    assert!(said.contains("did not all come back"), "{said}");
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
async fn a_tracked_file_that_git_ignores_is_kept() {
    let (_guard, _home) = crate::test_home();
    let tracked = |repo: &Path| {
        std::fs::write(repo.join("junk"), "old\n").expect("write");
        git(repo, &["add", "-f", "junk"]);
        git(repo, &["commit", "-q", "-m", "junk"]);
    };
    for by_hand in [false, true] {
        let fake = FakeSbx::new();
        let runner = fake.runner();
        let fx = fixture_of(fake, runner, true, tracked).await;
        if by_hand {
            fx.run("true").await;
            std::fs::remove_file(fx.tree.join("junk")).expect("remove");
        } else {
            fx.run("rm junk").await;
        }
        assert_eq!(fx.read("junk"), None);
        assert_eq!(fx.run("ls").await.1, "one\ntwo\n");
        fx.run("echo new > junk").await;
        assert_eq!(fx.read("junk").as_deref(), Some("new\n"));
        assert_eq!(fx.run("cat junk").await.1, "new\n");
        assert_eq!(git(&fx.tree, &["status", "--porcelain"]), "M junk");
    }
}

#[tokio::test]
async fn the_persons_own_ignore_rules_hold_there() {
    let (_guard, home) = crate::test_home();
    let ignore = home.path().join("their ignores");
    std::fs::write(&ignore, "mine\n!both\n").expect("write");
    let config = format!("[core]\n\texcludesFile = \"{}\"\n", ignore.display());
    std::fs::write(home.path().join(".gitconfig"), config).expect("write");
    let excluded = |repo: &Path| {
        std::fs::write(repo.join(".git/info/exclude"), "local\nboth").expect("write");
    };
    for comes_back in [false, true] {
        let fake = FakeSbx::new();
        let runner = fake.runner();
        let fx = fixture_of(fake, runner, comes_back, excluded).await;
        fx.run("touch mine local both").await;
        assert_eq!(std::fs::read_dir(&fx.tree).expect("dir").count(), 4);
        let (_, said) = fx.run("ls; git status --porcelain").await;
        assert_eq!(said, "both\nlocal\nmine\none\ntwo\n");
    }
    // A command cannot hide a file from the way back with rules of its own.
    let fx = fixture(true).await;
    fx.run("echo new >> .git/info/exclude; touch new").await;
    assert!(fx.tree.join("new").exists());
    let theirs = "echo newer > ~/x; git config --global core.excludesFile ~/x; touch newer";
    fx.run(theirs).await;
    assert!(fx.tree.join("newer").exists());
    let odd = [
        (
            "file",
            "rm .git/info/exclude; mkdir .git/info/exclude; touch file",
        ),
        ("other", "rm -r .git/info; touch .git/info; touch other"),
    ];
    for (name, command) in odd {
        assert_eq!(fx.run(command).await.1, "");
        assert!(fx.tree.join(name).exists(), "{name}");
    }
}

#[tokio::test]
async fn what_nothing_can_read_or_remove_stops_no_command() {
    let (_guard, _home) = crate::test_home();
    let closed = [
        "chmod 000 one",
        "mkdir d; echo x > d/x; chmod 555 d",
        "mkdir d; echo x > d/x; chmod 000 d",
        "echo x > d; chmod 000 d; echo ONE > one; chmod 555 .",
    ];
    for command in closed {
        for comes_back in [false, true] {
            let fx = fixture(comes_back).await;
            let (code, said) = fx.run(command).await;
            assert_eq!((code, said.as_str()), (Some(0), ""), "{command}");
            fx.write("new", "new\n");
            let (code, said) = fx.run("cat one new; test ! -e d").await;
            let changed = comes_back && command.contains("ONE");
            let one = if changed { "ONE" } else { "one" };
            let gone = Some(i32::from(comes_back && command.contains(" d")));
            assert_eq!((code, said), (gone, format!("{one}\nnew\n")), "{command}");
        }
    }
}

#[tokio::test]
async fn a_file_that_git_passes_over_is_not_a_removed_one() {
    let (_guard, _home) = crate::test_home();
    for hide in ["echo lib/ >> .gitignore", "chmod 000 lib"] {
        let fx = fixture(true).await;
        std::fs::create_dir(fx.tree.join("lib")).expect("mkdir");
        fx.write("lib/code", "code\n");
        assert_eq!(fx.run(hide).await, (Some(0), String::new()));
        assert_eq!(fx.read("lib/code").as_deref(), Some("code\n"), "{hide}");
        // Nor is it one at the next command, or once git sees it again.
        fx.write("new", "new\n");
        assert_eq!(fx.run("cat lib/code new").await.1, "code\nnew\n");
        fx.write(".gitignore", "junk\n");
        assert_eq!(fx.run("cat lib/code; echo > x").await.1, "code\n");
        assert_eq!(fx.read("lib/code").as_deref(), Some("code\n"), "{hide}");
        // One that is removed is.
        fx.run("rm -r lib").await;
        assert_eq!(fx.read("lib/code"), None, "{hide}");
    }
}

#[tokio::test]
async fn an_old_copy_does_not_come_back_over_a_newer_one() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(true).await;
    std::fs::create_dir(fx.tree.join("lib")).expect("mkdir");
    fx.write("lib/code", "v1\n");
    fx.write("lib/other", "other\n");
    let ignore = "echo lib/ >> .gitignore; echo built > lib/built";
    // A change that did not come back is told here.
    assert_eq!(fx.run(ignore).await, (Some(0), String::new()));
    fx.write("lib/code", "v2\n");
    std::fs::remove_file(fx.tree.join("lib/other")).expect("remove");
    // What a build made stays there, and only there.
    let (code, said) = fx.run("cat lib/*").await;
    let there = fx.checkout_now();
    assert_eq!((code, said.as_str()), (Some(0), "built\nv2\n"), "{there}");
    assert_eq!(fx.read("lib/built"), None);
    fx.runs_well("sed -i /lib/d .gitignore").await;
    assert_eq!(fx.read("lib/code").as_deref(), Some("v2\n"));
    assert_eq!(fx.read("lib/other"), None);
    // The same for one that a command made, removed and made again.
    fx.runs_well("echo a > made").await;
    fx.runs_well("echo made >> .gitignore; rm made").await;
    fx.runs_well("echo b > made").await;
    assert_eq!(fx.read("made").as_deref(), Some("b\n"));
    fx.write("made", "c\n");
    fx.runs_well("sed -i /made/d .gitignore").await;
    assert_eq!(fx.read("made").as_deref(), Some("c\n"));
}

/// Whoever made it first, and however both sides came to have it.
#[tokio::test]
async fn a_file_that_both_sides_had_goes_both_ways_once_it_is_ignored() {
    let (_guard, _home) = crate::test_home();
    for by_hand in [false, true] {
        let make = async |fx: &Fixture| match by_hand {
            true => {
                fx.write("f", "a\n");
                fx.run("true").await;
            }
            false => drop(fx.run("echo a > f").await),
        };
        let fx = fixture(true).await;
        make(&fx).await;
        fx.write(".gitignore", "f\n");
        fx.write("f", "b\n");
        assert_eq!(fx.run("cat f").await.1, "b\n", "{by_hand}");

        let fx = fixture(true).await;
        make(&fx).await;
        fx.run("echo f >> .gitignore; rm f").await;
        assert_eq!(fx.read("f"), None);
        fx.run("echo c > f").await;
        assert_eq!(fx.read("f").as_deref(), Some("c\n"), "{by_hand}");
    }
    // Git looks into no directory that is ignored, so only the look for the
    // shared files meets the closed one.
    let fx = fixture(true).await;
    fx.run("mkdir lib; echo a > lib/f").await;
    fx.run("echo lib/ >> .gitignore; rm -r lib").await;
    fx.run("mkdir lib; echo b > lib/f; chmod 000 lib").await;
    assert_eq!(fx.read("lib/f").as_deref(), Some("b\n"));
}

#[tokio::test]
async fn an_ignored_file_that_the_sandbox_never_had_is_not_replaced() {
    let (_guard, _home) = crate::test_home();
    for command in ["echo theirs > junk", "mkdir junk; echo theirs > junk/x"] {
        let fx = fixture(true).await;
        fx.write("junk", "mine\n");
        let (code, said) = fx.run(&format!("{command}; echo > .gitignore")).await;
        assert_eq!(code, Some(0));
        assert!(
            said.contains("junk is in the worktree, where git ignores it"),
            "{said}"
        );
        assert_eq!(fx.read("junk").as_deref(), Some("mine\n"));
        assert_eq!(fx.read(".gitignore").as_deref(), Some("junk\n"));
        assert_eq!(fx.run("cat .gitignore").await.1, "junk\n");
        fx.assert_tidy();
    }
}

type Names = std::collections::BTreeSet<String>;

/// Every file below `tree`, and those that git would keep of a step that began
/// at `start`.
fn files_of(tree: &Path, start: &str) -> (Names, Names) {
    let index = tree.parent().expect("a parent").join("look-index");
    let _ = std::fs::remove_file(&index);
    let look = |args: &[&str]| -> Names {
        let mut git = std::process::Command::new("git");
        git.arg("-C").arg(tree).env("GIT_INDEX_FILE", &index);
        let out = git.args(args).output().expect("git runs");
        assert!(out.status.success(), "git {args:?}: {out:?}");
        let out = String::from_utf8_lossy(&out.stdout).into_owned();
        out.split_terminator('\0').map(String::from).collect()
    };
    look(&["read-tree", start]);
    look(&["add", "-A"]);
    let kept = look(&["ls-files", "-z"]);
    let mut all = look(&["ls-files", "-o", "-z"]);
    all.extend(kept.iter().cloned());
    (all, kept)
}

/// What is at `path`: a link's target, or a file's text and whether it runs.
fn what_is(path: &Path) -> String {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_symlink() => format!("{:?}", std::fs::read_link(path)),
        Ok(meta) if meta.is_file() => {
            let runs = meta.permissions().mode() & 0o100 != 0;
            format!("{runs} {:?}", std::fs::read_to_string(path))
        }
        _ => "no file".to_string(),
    }
}

/// A step's edits and commands leave the same as with the sandbox off, where
/// both work in one directory.
///
/// One thing differs by design: a file that git ignored before a command ran
/// with it goes neither way. So nothing of its name, below it or above it is compared
/// from then on. Every other file is, also one that git ignores by now.
#[tokio::test]
async fn a_takeover_leaves_what_it_leaves_without_a_sandbox() {
    let (_guard, _home) = crate::test_home();
    let tracked = |repo: &Path| {
        std::fs::write(repo.join("junk"), "old\n").expect("write");
        git(repo, &["add", "-f", "junk"]);
        git(repo, &["commit", "-q", "-m", "junk"]);
    };
    let names = ["one", "junk", "new", "a b", "d", "d/x", "d/y/z"];
    let rules = ["new", "d", "one", "a b", "x"];
    let number = |name: &str| std::env::var(name).ok().and_then(|n| n.parse().ok());
    let first = number("DE_WALK_FROM").unwrap_or(1_u64);
    for seed in first..first + number("DE_WALKS").unwrap_or(4) {
        let fake = FakeSbx::new();
        let runner = fake.runner();
        let fx = fixture_of(fake, runner, true, tracked).await;
        let plain = tempfile::tempdir().expect("tempdir");
        let plain = plain.path().join("tree");
        let to = plain.to_string_lossy();
        git(&fx.tree, &["clone", "-q", ".", &to]);
        let mut state = seed;
        let mut next = |most: usize| {
            // Knuth's MMIX generator; its high bits are the good ones.
            state = state.wrapping_mul(6_364_136_223_846_793_005);
            state = state.wrapping_add(1_442_695_040_888_963_407);
            usize::try_from(state >> 33).expect("fits") % most
        };
        let mut done = Vec::new();
        let (_, mut before) = files_of(&plain, &fx.start);
        let mut shared = before.clone();
        let mut apart = Names::new();
        for n in 0..20 {
            let name = names[next(names.len())];
            let rule = rules[next(rules.len())];
            let by_hand = next(3) == 0;
            // A file takes the place of a directory, and the other way round.
            let place = "mkdir -p \"$(dirname \"$p\")\" && rm -rf \"$p\"";
            let mut here = true;
            let what = match next(10) {
                0 | 1 => "rm -rf \"$p\"".to_string(),
                2 | 3 => format!("echo '{rule}' >> .gitignore"),
                4 | 5 => format!("sed -i '/^{rule}$/d' .gitignore"),
                // Not through a link, which may be one that is not compared.
                6 => "[ -L \"$p\" ] || [ ! -f \"$p\" ] || chmod +x \"$p\"".to_string(),
                7 if !by_hand => {
                    // Git has no word for it, so only the sandbox is closed.
                    here = false;
                    "[ ! -d d ] || chmod 000 d".to_string()
                }
                8 => format!("{place} && ln -s one \"$p\""),
                _ => format!("{place} && echo {n} > \"$p\""),
            };
            let what = format!("p='{name}'; {what}");
            let who = if by_hand { "edit" } else { "command" };
            done.push(format!("{who}: {what}"));
            let bash = |dir: &Path| {
                let mut bash = std::process::Command::new("bash");
                bash.args(["-c", &what]).current_dir(dir);
                bash.output().expect("runs")
            };
            if here {
                bash(&plain);
            }
            if by_hand {
                bash(&fx.tree);
            } else {
                let (_, said) = fx.run(&what).await;
                if said.contains("where git ignores it") {
                    assert!(!apart.is_empty(), "seed {seed}: {done:#?}: {said}");
                    break;
                }
                assert!(!said.contains("[factory"), "seed {seed}: {done:#?}: {said}");
            }
            let (all, kept) = files_of(&plain, &fx.start);
            // Only a command brings the two sides together.
            if !by_hand {
                let both = before.union(&kept).filter(|name| !apart.contains(*name));
                shared.extend(both.cloned().collect::<Names>());
            }
            let ignored = all.difference(&kept).cloned();
            apart.extend(ignored.filter(|name| !shared.contains(name)));
            before = kept;
            for name in &shared {
                let touches = |other: &String| {
                    let below = |a: &str, b: &str| a.starts_with(&format!("{b}/"));
                    other == name || below(name, other) || below(other, name)
                };
                if !apart.iter().any(touches) {
                    let (ours, theirs) = (what_is(&fx.tree.join(name)), what_is(&plain.join(name)));
                    assert_eq!(ours, theirs, "seed {seed}: {name}: {done:#?}");
                }
            }
        }
    }
}

#[tokio::test]
async fn a_command_that_did_not_end_says_that_its_changes_stay_there() {
    let (_guard, _home) = crate::test_home();
    for comes_back in [false, true] {
        let fx = fixture(comes_back).await;
        // It takes the shell that would say how it ended along.
        let kills = "echo ONE > one; kill -KILL -- $(ps -o ppid= -p $PPID)";
        let ran = fx.place.run(kills, Duration::from_secs(5)).await;
        let error = ran.expect_err("no end");
        assert_eq!(error.contains("did not come back"), comes_back, "{error}");
        assert_eq!(fx.read("one").as_deref(), Some("one\n"));
        assert_eq!(fx.run("cat one").await.1, "one\n");
    }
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

/// It would go on beside the next script, which makes `.git/info` anew.
#[tokio::test]
async fn git_starts_no_upkeep_in_a_checkout() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(true).await;
    let fetch = "GIT_TRACE=1 git fetch -q . HEAD 2>&1 | grep -E 'trace|maintenance'";
    let said = fx.run(fetch).await.1;
    assert!(said.contains("git fetch"), "{said}");
    assert!(!said.contains("maintenance"), "{said}");
}

/// What did not come back is not one of the files that both sides had, so an
/// ignore rule is enough to have the next changes come back.
#[tokio::test]
async fn what_did_not_come_back_can_be_ignored_from_then_on() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(true).await;
    let build = format!(
        "mkdir -p dist; head -c {} /dev/urandom > dist/large",
        2 * FILE_BYTES
    );
    let (_, said) = fx.run(&build).await;
    assert!(said.contains("too large to bring back"), "{said}");
    fx.write(".gitignore", "junk\ndist/\n");
    assert_eq!(fx.run(&format!("{build}; echo a > a")).await.1, "");
    assert_eq!(fx.read("a").as_deref(), Some("a\n"));

    let fx = fixture(true).await;
    fx.write("junk", "mine\n");
    let (_, said) = fx.run("echo theirs > junk; echo > .gitignore").await;
    assert!(said.contains("junk is in the worktree"), "{said}");
    assert_eq!(fx.run("echo theirs > junk; echo a > a").await.1, "");
    assert_eq!(fx.read("a").as_deref(), Some("a\n"));
    assert_eq!(fx.read("junk").as_deref(), Some("mine\n"));
}

/// A command made it, and an edit removed it before the next command.
#[tokio::test]
async fn a_file_that_came_back_once_is_known_from_then_on() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(true).await;
    fx.run("echo a > f").await;
    std::fs::remove_file(fx.tree.join("f")).expect("remove");
    fx.write(".gitignore", "f\n");
    fx.run("echo b > f").await;
    assert_eq!(fx.read("f").as_deref(), Some("b\n"));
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
