//! The way in and out, over the fake `sbx`.

use super::*;
use crate::config::SandboxProfile;
use crate::daemon::executor::ghost_sandbox::SandboxState;
use crate::daemon::executor::ghost_sandbox::test_support::enabled_sbx;
use crate::daemon::factory::sandbox_fake::FakeSbx;

struct Fixture {
    fake: FakeSbx,
    sandbox: FactorySandbox,
    dir: tempfile::TempDir,
    start: String,
}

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

async fn fixture() -> Fixture {
    let fake = FakeSbx::new();
    let runner = fake.runner();
    fixture_over(fake, runner).await
}

async fn fixture_over(fake: FakeSbx, runner: crate::shell::SbxRunner) -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).expect("mkdir");
    git(&repo, &["init", "-q", "-b", "b"]);
    std::fs::write(repo.join("one"), "one").expect("write");
    std::fs::write(repo.join(".gitignore"), "junk\n").expect("write");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "one"]);
    let start = git(&repo, &["rev-parse", "HEAD"]);
    std::fs::write(dir.path().join("rexymcp"), "the program").expect("write");
    std::fs::write(dir.path().join("rexymcp.toml"), "the key").expect("write");
    let state = std::sync::Arc::new(SandboxState::default());
    let mut config = enabled_sbx();
    config.profile.insert("p".into(), SandboxProfile::default());
    let sandbox = FactorySandbox::open(&state, &runner, &config, "r1", "p").await;
    Fixture {
        fake,
        sandbox: sandbox.expect("opens"),
        dir,
        start,
    }
}

impl Fixture {
    async fn bring(&self) -> Serving {
        let at = |name: &str| self.dir.path().join(name);
        let bring = Bring {
            repo: &at("repo"),
            branch: "b",
            start: &self.start,
            program: &at("rexymcp"),
            config: &at("rexymcp.toml"),
            work: self.dir.path(),
        };
        self.sandbox.bring_executor(&bring).await.expect("goes in")
    }

    async fn pack(&self, tag: &str) -> Result<Packed, String> {
        let out = self
            .sandbox
            .pack_executor(&self.start, tag, self.dir.path());
        out.await.map_err(|e| match e {
            NotPacked::Refused(why) => why,
            NotPacked::Lost(why) => panic!("the sandbox is there: {why}"),
        })
    }
}

#[tokio::test]
async fn what_goes_in_and_what_comes_out() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture().await;
    let serving = fx.bring().await;
    let home = fx.fake.home(fx.sandbox.name());
    assert_eq!(serving.root, home.join("work"));
    assert_eq!(serving.server.roots, std::slice::from_ref(&serving.root));
    let there = |name: &str| std::fs::read_to_string(home.join(name)).expect("there");
    assert_eq!(there("executor/rexymcp"), "the program");
    assert_eq!(there("executor/rexymcp.toml"), "the key");
    assert_eq!(
        git(&serving.root, &["symbolic-ref", "HEAD"]),
        "refs/heads/b"
    );
    assert_eq!(git(&serving.root, &["remote"]), "");
    let McpServerTransport::Stdio(stdio) = &serving.server.transport else {
        panic!("a process");
    };
    assert_eq!(stdio.args[..3], ["exec", "-i", fx.sandbox.name()]);
    assert!(stdio.env.is_empty(), "nothing of ours goes along");

    assert!(fx.sandbox.executor_log().await.is_none(), "no log yet");
    let log = "{\"event\":{\"event_type\":\"metrics\",\"input_tokens\":7,\"output_tokens\":1,\
               \"cache_read_tokens\":0,\"cache_write_tokens\":0}}\n{\"event\":1}\n";
    let sessions = serving.root.join(".rexymcp/sessions");
    std::fs::create_dir_all(&sessions).expect("mkdir");
    std::fs::write(sessions.join("s.jsonl"), log).expect("write");
    let (size, usage) = fx.sandbox.executor_log().await.expect("a log");
    assert_eq!(size, log.len() as u64);
    assert_eq!(usage.expect("the totals").input_tokens, 7);

    // Its own commit, a change that is staged, one that is not, a removed file
    // and one that git ignores.
    std::fs::write(serving.root.join("two"), "two").expect("write");
    git(&serving.root, &["add", "-A"]);
    git(&serving.root, &["commit", "-q", "-m", "its own"]);
    std::fs::write(serving.root.join("three"), "three").expect("write");
    git(&serving.root, &["add", "three"]);
    std::fs::write(serving.root.join("four"), "four").expect("write");
    std::fs::write(serving.root.join("junk"), "junk").expect("write");
    std::fs::remove_file(serving.root.join("one")).expect("remove");
    let packed = fx.pack(&serving.tag).await.expect("comes out");
    let bundle = packed.bundle.to_string_lossy();
    let refs = format!("{WORK_BRANCH}:refs/heads/out");
    let repo = fx.dir.path().join("repo");
    git(&repo, &["fetch", "-q", &bundle, &refs]);
    let names = git(&repo, &["ls-tree", "-r", "--name-only", "out"]);
    assert_eq!(names, ".gitignore\nfour\nthree\ntwo", "and no log");
    assert_eq!(git(&repo, &["rev-parse", "out^"]), fx.start);
    assert_eq!(std::fs::read_to_string(&packed.log).expect("the log"), log);
    assert!(!home.join("executor").exists(), "the key is gone");
}

#[tokio::test]
async fn what_the_executor_left_running_is_ended() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture().await;
    let serving = fx.bring().await;
    let mut left = std::process::Command::new("sleep")
        .arg("60")
        .env("FACTORY_STEP", &serving.tag)
        .spawn()
        .expect("sleeps");
    let mut other = std::process::Command::new("sleep")
        .arg("60")
        .env("FACTORY_STEP", format!("{}x", serving.tag))
        .spawn()
        .expect("sleeps");
    let packed = fx.pack(&serving.tag).await;
    let ended = left.try_wait().expect("a state");
    let goes_on = other.try_wait().expect("a state").is_none();
    for child in [&mut left, &mut other] {
        let _ = child.kill();
        let _ = child.wait();
    }
    packed.map(|_| ()).expect("comes out");
    assert!(ended.is_some(), "it is still there");
    assert!(goes_on, "another's process was ended");
}

#[tokio::test]
async fn only_a_plain_file_comes_out() {
    let (_guard, _home) = crate::test_home();
    for ending in ["bundle", "log"] {
        // Something in there puts a link in the file's place before it is
        // copied.
        let fake = FakeSbx::new();
        let sbx = fake.runner();
        let tmp = fake.tmp("de-factory-r1");
        let runner: crate::shell::SbxRunner = std::sync::Arc::new(move |argv: Vec<String>| {
            let from = argv.get(1).and_then(|from| from.split_once(":/tmp/"));
            if let ("cp", Some((_, name))) = (argv[0].as_str(), from)
                && name.ends_with(ending)
            {
                let file = tmp.join(name);
                std::fs::remove_file(&file).expect("removed");
                std::os::unix::fs::symlink("/etc/hostname", &file).expect("symlink");
            }
            sbx(argv)
        });
        let fx = fixture_over(fake, runner).await;
        let serving = fx.bring().await;
        let said = fx.pack(&serving.tag).await.err().unwrap_or_default();
        assert!(said.contains("not a plain file"), "{ending}: {said}");
        let left = fx.dir.path().join(format!("executor.{ending}"));
        assert!(left.symlink_metadata().is_err(), "the link stays");
    }
}
