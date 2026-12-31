//! The places for the checks' sandboxes, over the fake `sbx`.

use super::*;
use crate::config::{SandboxProfile, SandboxSecret};
use crate::daemon::executor::ghost_sandbox::test_support::enabled_sbx;
use crate::daemon::executor::sbx_budget::{forget_record, record_created};
use crate::daemon::factory::cache::Part;
use crate::daemon::factory::sandbox_fake::FakeSbx;

const GIB: u64 = 1 << 30;

fn cloudy() -> SandboxProfile {
    SandboxProfile {
        cloud: Some(Default::default()),
        ..Default::default()
    }
}

/// A configuration with the profiles `factory` and `sky` (a cloud one).
fn config(local: usize, cloud: usize) -> Config {
    let mut config = Config {
        sandbox: enabled_sbx(),
        ..Default::default()
    };
    let profiles = &mut config.sandbox.profile;
    profiles.insert("factory".into(), SandboxProfile::default());
    profiles.insert("sky".into(), cloudy());
    config.factory.sandboxes.local = local;
    config.factory.sandboxes.cloud = cloud;
    config.factory.sandboxes.cloud_profile = Some("sky".into());
    config
}

impl RunSandboxes {
    /// How many places are taken.
    fn taken(&self) -> usize {
        let slots = self.slots();
        slots.checks.len() + slots.executors.len()
    }
}

struct Fixture {
    fake: FakeSbx,
    checks: Arc<RunSandboxes>,
    config: Arc<ConfigHandle>,
    repo: std::path::PathBuf,
    commits: [String; 2],
    dir: tempfile::TempDir,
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

fn fixture(config: Config) -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).expect("mkdir");
    git(&repo, &["init", "-q", "-b", "b"]);
    let commits = ["one", "two"].map(|name| {
        std::fs::write(repo.join(name), name).expect("write");
        git(&repo, &["add", name]);
        git(&repo, &["commit", "-q", "-m", name]);
        git(&repo, &["rev-parse", "HEAD"])
    });
    let fake = FakeSbx::new();
    let checks = RunSandboxes::default();
    checks.state.set_sbx_runner(fake.runner());
    Fixture {
        fake,
        checks: Arc::new(checks),
        config: Arc::new(ConfigHandle::new(config)),
        repo,
        commits,
        dir,
    }
}

impl Fixture {
    fn wanted<'a>(&'a self, run: &'a str, commit: usize) -> Wanted<'a> {
        Wanted {
            run,
            repo: &self.repo,
            branch: "b",
            commit: &self.commits[commit],
            profile: None,
            work: self.dir.path(),
            cache: None,
        }
    }

    async fn take(&self, run: &str, commit: usize) -> Result<Arc<FactorySandbox>, NoSandbox> {
        let wanted = self.wanted(run, commit);
        self.checks.checkout(&self.config, &wanted).await
    }

    /// Whether `take` still waits after a time in which it could have ended.
    async fn waits(&self, run: &str) -> bool {
        let limit = Duration::from_millis(700);
        tokio::time::timeout(limit, self.take(run, 0))
            .await
            .is_err()
    }
}

#[tokio::test]
async fn a_commit_keeps_its_sandbox_and_another_gets_its_own() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(config(2, 0));
    let first = fx.take("r1", 0).await.expect("a sandbox");
    let dirty = "echo x > one; echo y > left; exit 0";
    let ran = first.exec(CHECKOUT, dirty, Duration::from_secs(60)).await;
    assert_eq!(ran.expect("runs").code, Some(0));

    let again = fx.take("r1", 0).await.expect("the same");
    assert_eq!(again.name(), first.name());
    let checkout = fx.fake.home(first.name()).join(CHECKOUT);
    assert_eq!(
        std::fs::read_to_string(checkout.join("one")).expect("one"),
        "one"
    );
    assert!(!checkout.join("left").exists(), "it is put back");

    let next = fx.take("r1", 1).await.expect("another");
    assert_ne!(next.name(), first.name());
    assert_eq!(fx.fake.sandboxes(), [next.name()], "the first is removed");
    assert!(
        fx.fake
            .home(next.name())
            .join(CHECKOUT)
            .join("two")
            .exists()
    );

    let other = fx.take("r2", 1).await.expect("another run's");
    assert_ne!(other.name(), next.name());
    fx.checks.release("r1").await;
    assert_eq!(fx.fake.sandboxes(), [other.name()]);
}

#[tokio::test]
async fn a_sandbox_that_is_gone_is_replaced() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(config(1, 0));
    let first = fx.take("r1", 0).await.expect("a sandbox");
    let gone = fx.fake.home(first.name());
    std::fs::remove_dir_all(gone.parent().expect("its directory")).expect("removed");
    let next = fx.take("r1", 0).await.expect("a new one");
    assert_eq!(fx.fake.sandboxes(), [next.name()]);
}

#[tokio::test]
async fn local_places_go_first_then_cloud_then_a_step_waits() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(config(1, 1));
    let local = fx.take("r1", 0).await.expect("a local one");
    assert!(local.name().starts_with("de-factory-"), "{}", local.name());
    let cloud = fx.take("r2", 0).await.expect("a cloud one");
    let name = cloud.name();
    assert!(name.starts_with("de-cloud-factory-"), "{name}");
    assert!(fx.waits("r3").await);
    let (freed, ()) = tokio::join!(fx.take("r3", 0), async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        fx.checks.release("r1").await;
    });
    assert!(freed.expect("a place").name().starts_with("de-factory-"));

    let fx = fixture(config(0, 1));
    let only = fx.take("r1", 0).await.expect("a cloud one");
    assert!(only.name().starts_with("de-cloud-factory-"));
}

#[tokio::test]
async fn a_step_waits_for_memory() {
    let (_guard, _home) = crate::test_home();
    let mut config = config(2, 0);
    config.sandbox.max_memory = crate::config::MaxMemory::Sized(10 * GIB);
    config.sandbox.limits.memory = crate::config::ByteSize::from_bytes(4 * GIB);
    let fx = fixture(config);
    record_created(&fx.checks.state, "de-chat-a", 8 * GIB);
    let (still, ()) = tokio::join!(fx.waits("r1"), async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(fx.checks.waits("r1"), Some(MEMORY_IS_SHORT));
    });
    assert!(still);
    // It has no place meanwhile, so it does not try over and over.
    let current = fx.config.current();
    let profiles = Profiles::of(&current, None).expect("profiles");
    let place = || {
        fx.checks
            .take_place(&current, &profiles, &fx.wanted("r1", 0))
    };
    assert_eq!(place(), Ok(None));
    // With every place taken as well, freed memory alone would not help.
    let mut one = (*current).clone();
    one.factory.sandboxes.local = 0;
    assert_eq!(fx.checks.what_is_short(&one, &profiles), "a sandbox");
    // Freed without a word to the factory.
    forget_record(&fx.checks.state, "de-chat-a");
    fx.take("r1", 0).await.expect("there is room");
}

#[tokio::test]
async fn a_stopped_run_waits_no_more() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(config(1, 0));
    fx.take("r1", 0).await.expect("the only place");
    let start = std::time::Instant::now();
    let taken = tokio::time::timeout(LOOK_AGAIN * 2, fx.take("r2", 0));
    assert!(fx.checks.waits("r2").is_none(), "not yet");
    let (end, ()) = tokio::join!(taken, async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(fx.checks.waits("r2") == Some("a sandbox") && fx.checks.waits("r1").is_none());
        fx.checks.stopping("r2", true);
    });
    let Err(NoSandbox::Failed(why)) = end.expect("it still waits") else {
        panic!("it got a sandbox");
    };
    assert!(why.contains("stopped"), "{why}");
    assert!(start.elapsed() < LOOK_AGAIN);
    assert!(fx.checks.waits("r2").is_none(), "nor any more");

    fx.checks.release("r1").await;
    fx.checks.stopping("r2", false);
    fx.take("r2", 0).await.expect("it is driven again");
}

#[tokio::test]
async fn a_sandbox_that_cannot_start_leaves_no_place_taken() {
    let (_guard, _home) = crate::test_home();
    let mut bad = config(1, 0);
    let secret: SandboxSecret = serde_json::from_str(
        "{\"service\": \"github\", \"source\": {\"from_env\": \"M54_NO_SUCH_VARIABLE\"}}",
    )
    .expect("a secret");
    let profile = bad.sandbox.profile.get_mut("factory").expect("the profile");
    profile.secrets.push(secret);
    let fx = fixture(bad);
    let stdin: crate::shell::SbxStdinRunner = Arc::new(|_, _| unreachable!("no value to set"));
    *fx.checks.state.secret_runner.lock().expect("runner") = Some(stdin);
    let Err(NoSandbox::Failed(why)) = fx.take("r1", 0).await else {
        panic!("it got a sandbox");
    };
    assert!(why.contains("M54_NO_SUCH_VARIABLE"), "{why}");
    assert_eq!(fx.checks.taken(), 0);

    // A commit that does not get in.
    let fx = fixture(config(1, 0));
    std::fs::remove_dir_all(fx.repo.join(".git")).expect("removed");
    let end = fx.take("r1", 0).await;
    assert!(matches!(end, Err(NoSandbox::Failed(_))));
    assert!(fx.fake.sandboxes().is_empty());
    assert_eq!(fx.checks.taken(), 0);
}

#[test]
fn the_repositorys_profile_stands_for_its_kind() {
    let mut config = config(1, 1);
    let profiles = &mut config.sandbox.profile;
    profiles.insert("mine".into(), SandboxProfile::default());
    profiles.insert("my-sky".into(), cloudy());
    for (own, local, cloud) in [
        (None, "factory", "sky"),
        (Some("mine"), "mine", "sky"),
        (Some("my-sky"), "factory", "my-sky"),
    ] {
        let profiles = Profiles::of(&config, own).expect("profiles");
        assert_eq!(profiles.local.as_deref(), Some(local));
        assert_eq!(profiles.cloud.as_deref(), Some(cloud));
    }
}

#[test]
fn a_configuration_that_can_give_no_sandbox_is_an_error() {
    let small = |config: &mut Config| {
        config.sandbox.max_memory = crate::config::MaxMemory::Sized(GIB);
        config.sandbox.limits.memory = crate::config::ByteSize::from_bytes(2 * GIB);
    };
    let of = |local, cloud, change: &dyn Fn(&mut Config), own| {
        let mut config = config(local, cloud);
        change(&mut config);
        Profiles::of(&config, own)
    };
    let as_is = |_: &mut Config| {};
    for (refused, why) in [
        (of(0, 0, &as_is, None), "allows no sandbox"),
        (of(1, 0, &as_is, Some("nope")), "[sandbox.profile.nope]"),
        (
            of(
                1,
                0,
                &|c| c.factory.sandboxes.local_profile = "nope".into(),
                None,
            ),
            "[sandbox.profile.nope]",
        ),
        (
            of(
                1,
                0,
                &|c| c.factory.sandboxes.local_profile = "sky".into(),
                None,
            ),
            "is a cloud profile",
        ),
        (
            of(0, 1, &|c| c.factory.sandboxes.cloud_profile = None, None),
            "no cloud_profile",
        ),
        (
            of(
                0,
                1,
                &|c| c.factory.sandboxes.cloud_profile = Some("factory".into()),
                None,
            ),
            "no cloud table",
        ),
        (of(1, 0, &small, None), "can never start"),
    ] {
        let refused = refused.expect_err(why);
        assert!(refused.contains(why), "{refused}");
    }
    // The cloud takes what this machine has no room for.
    of(1, 1, &small, None).expect("profiles");
}

#[tokio::test]
async fn a_create_that_fails_late_leaves_no_sandbox() {
    let (_guard, _home) = crate::test_home();
    for (local, cloud) in [(1, 0), (0, 1)] {
        let fx = fixture(config(local, cloud));
        let sbx = fx.fake.runner();
        fx.checks.state.set_sbx_runner(Arc::new(move |argv| {
            let (create, ran) = (argv.iter().any(|a| a == "create"), sbx(argv));
            Box::pin(async move {
                let mut ran = ran.await;
                if create {
                    // The client was killed; the sandbox is there.
                    ran.code = None;
                }
                ran
            })
        }));
        let end = fx.take("r1", 0).await;
        assert!(matches!(end, Err(NoSandbox::Failed(_))));
        let calls = fx.fake.calls.lock().expect("calls").clone();
        let created = calls.iter().any(|argv| argv.iter().any(|a| a == "create"));
        assert!(created, "{calls:?}");
        assert!(fx.fake.sandboxes().is_empty(), "local {local}");
        assert_eq!(fx.checks.taken(), 0);
        assert!(crate::daemon::executor::sbx_cloud_ledger::names().is_empty());
    }
}

#[tokio::test]
async fn a_create_that_was_not_tried_removes_nothing() {
    let (_guard, _home) = crate::test_home();
    let mut config = config(1, 0);
    config.sandbox.max_memory = crate::config::MaxMemory::Sized(GIB);
    config.sandbox.limits.memory = crate::config::ByteSize::from_bytes(2 * GIB);
    let fx = fixture(config);
    let (current, sbx) = (fx.config.current(), fx.fake.runner());
    for profile in ["factory", "nope"] {
        let state = &fx.checks.state;
        let opened = FactorySandbox::open(state, &sbx, &current.sandbox, "r1", profile).await;
        assert!(opened.is_err(), "{profile}");
    }
    let calls = fx.fake.calls.lock().expect("calls");
    assert!(calls.is_empty(), "{calls:?}");
}

#[tokio::test]
async fn a_place_given_back_wakes_a_waiting_step() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(config(1, 0));
    fx.take("r1", 0).await.expect("the only place");
    let ((taken, waited), ()) = tokio::join!(
        async {
            let start = std::time::Instant::now();
            (fx.take("r2", 0).await, start.elapsed())
        },
        async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            fx.checks.release("r1").await;
        }
    );
    taken.expect("a place");
    assert!(waited < LOOK_AGAIN - Duration::from_secs(1), "{waited:?}");
}

#[tokio::test]
async fn a_place_is_free_only_when_its_sandbox_is_gone() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(config(1, 0));
    let held = Arc::new(Mutex::new(Vec::new()));
    let (sbx, checks, seen) = (
        fx.fake.runner(),
        Arc::downgrade(&fx.checks),
        Arc::clone(&held),
    );
    fx.checks.state.set_sbx_runner(Arc::new(move |argv| {
        if argv.iter().any(|a| a == "rm") {
            let checks = checks.upgrade().expect("the places");
            seen.lock().expect("seen").push(checks.taken());
        }
        sbx(argv)
    }));
    fx.take("r1", 0).await.expect("a sandbox");
    fx.checks.release("r1").await;
    assert_eq!(*held.lock().expect("held"), [1], "held during the removal");
    assert_eq!(fx.checks.taken(), 0);
}

#[tokio::test]
async fn the_built_in_profile_needs_no_configuration() {
    let (_guard, _home) = crate::test_home();
    let mut config = config(1, 0);
    config.sandbox.profile.clear();
    config.factory.workspace_root = "~/runs".into();
    let fx = fixture(config);
    let cache = BuildCache::of(&fx.config.current(), fx.dir.path(), &fx.repo, Part::Checks);
    let mut wanted = fx.wanted("r1", 0);
    wanted.cache = cache;
    let taken = fx.checks.checkout(&fx.config, &wanted).await;
    taken.expect("a sandbox");
    let calls = fx.fake.calls.lock().expect("calls").clone();
    let create = calls.iter().find(|argv| argv[0] == "create");
    let create = create.expect("a create").join(" ");
    let host = fx.dir.path().join("runs/.cache/repo-");
    for part in [
        "--memory 8g",
        "/.daemoneye/kits/daemoneye-factory ",
        "CARGO_HOME=/cache/cargo",
        &format!(" {}", host.display()),
        "/checks:/cache",
    ] {
        assert!(create.contains(part), "{part}: {create}");
    }
}

#[tokio::test]
async fn the_cache_waits_for_the_startup_sweep() {
    let (_guard, _home) = crate::test_home();
    let mut config = config(1, 0);
    config.factory.workspace_root = "~/runs".into();
    config.factory.sandboxes.cache_max = crate::config::ByteSize::from_bytes(1000);
    let fx = fixture(config);
    let cache = BuildCache::of(&fx.config.current(), fx.dir.path(), &fx.repo, Part::Checks);
    // Makes the directory.
    let shown = with_cache(&fx.config.current(), cache.clone(), "factory").await;
    let old = Path::new(&shown.profile["factory"].mounts[0].host).join("old");
    std::fs::write(&old, vec![1; 100_000]).expect("write");

    fx.checks.state.close_startup_gate();
    let mut wanted = fx.wanted("r1", 0);
    wanted.cache = cache;
    let taking = fx.checks.checkout(&fx.config, &wanted);
    tokio::pin!(taking);
    let early = tokio::time::timeout(Duration::from_millis(700), &mut taking).await;
    assert!(early.is_err());
    assert!(old.exists(), "an old sandbox may still work in it");
    fx.checks.state.open_startup_gate();
    taking.await.expect("a sandbox");
    assert!(!old.exists());
}

#[tokio::test]
async fn the_built_in_profile_is_whole_without_a_cache() {
    let (_guard, _home) = crate::test_home();
    let mut config = config(1, 0);
    config.sandbox.profile.clear();
    let fx = fixture(config);
    fx.take("r1", 0).await.expect("a sandbox");
    let calls = fx.fake.calls.lock().expect("calls").clone();
    let create = calls.iter().find(|argv| argv[0] == "create");
    let create = create.expect("a create").join(" ");
    for part in ["--memory 8g", "/.daemoneye/kits/daemoneye-factory "] {
        assert!(create.contains(part), "{part}: {create}");
    }
    assert!(!create.contains(":/cache"), "{create}");
}

#[test]
fn the_built_in_profiles_memory_is_what_a_place_needs() {
    let mut config = config(1, 0);
    config.sandbox.profile.remove("factory");
    config.sandbox.max_memory = crate::config::MaxMemory::Sized(8 * GIB);
    assert!(Profiles::of(&config, None).is_ok());
    config.sandbox.max_memory = crate::config::MaxMemory::Sized(6 * GIB);
    let said = Profiles::of(&config, None).err().unwrap_or_default();
    assert!(said.contains("can never start"), "{said}");
}

impl Fixture {
    async fn executor(&self, run: &str, model: &str) -> Result<Arc<FactorySandbox>, NoSandbox> {
        self.executor_with(run, Some(model)).await
    }

    async fn executor_with(
        &self,
        run: &str,
        model: Option<&str>,
    ) -> Result<Arc<FactorySandbox>, NoSandbox> {
        let wanted = ForExecutor {
            run,
            profile: None,
            cache: None,
            model,
        };
        self.checks.executor(&self.config, &wanted).await
    }
}

/// A configuration whose own profile has the network.
fn executor_config(local: usize) -> Config {
    let mut config = config(local, 0);
    let profile = config
        .sandbox
        .profile
        .get_mut("factory")
        .expect("the profile");
    profile.network = SandboxNetwork::Proxy(Default::default());
    config
}

#[tokio::test]
async fn an_executor_keeps_its_sandbox_from_phase_to_phase() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(executor_config(2));
    let first = fx.executor("r1", "brain:8000").await.expect("a sandbox");
    fx.checks.executor_rests("r1");
    let checks = fx.take("r1", 0).await.expect("the checks have their own");
    assert_ne!(checks.name(), first.name());
    fx.checks.release_checks("r1").await;
    let again = fx.executor("r1", "brain:8000").await.expect("the same");
    assert_eq!(again.name(), first.name());
    let calls = fx.fake.calls.lock().expect("calls").clone();
    let allowed = calls.iter().any(|argv| {
        argv.first().is_some_and(|word| word == "policy")
            && argv.ends_with(&[first.name().to_string(), "brain:8000".to_string()])
    });
    assert!(allowed, "{calls:?}");
    fx.checks.executor_rests("r1");

    // Another model is another network rule.
    let other = fx.executor("r1", "x.example:443").await.expect("a new one");
    assert_ne!(other.name(), first.name());
    assert_eq!(fx.fake.sandboxes(), [other.name()]);
    fx.checks.release("r1").await;
    assert!(fx.fake.sandboxes().is_empty());
    assert_eq!(fx.checks.taken(), 0);
}

/// What a place that never comes free would keep waiting for ever.
async fn soon<T>(place: impl Future<Output = T>) -> T {
    let place = tokio::time::timeout(Duration::from_secs(20), place);
    place.await.expect("it waits for ever")
}

#[tokio::test]
async fn an_executor_that_rests_gives_way() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(executor_config(1));
    fx.executor("r1", "m:1").await.expect("the only place");
    assert!(fx.waits("r1").await, "a step works in it");
    fx.checks.executor_rests("r1");
    // Its own run's checks, which would wait for ever.
    let checks = soon(fx.take("r1", 0)).await.expect("its place");
    assert_eq!(fx.fake.sandboxes(), [checks.name()]);
    fx.checks.release_checks("r1").await;

    // Another run's executor.
    fx.executor("r1", "m:1").await.expect("a new one");
    fx.checks.executor_rests("r1");
    let other = soon(fx.executor("r2", "m:1")).await.expect("its place");
    assert_eq!(fx.fake.sandboxes(), [other.name()]);
    assert_eq!(fx.checks.taken(), 1);
}

#[tokio::test]
async fn memory_makes_an_executor_that_rests_give_way() {
    let (_guard, _home) = crate::test_home();
    let mut config = executor_config(2);
    config.sandbox.max_memory = crate::config::MaxMemory::Sized(13 * GIB);
    config.sandbox.limits.memory = crate::config::ByteSize::from_bytes(8 * GIB);
    let fx = fixture(config);
    fx.executor("r1", "m:1").await.expect("a sandbox");
    fx.checks.executor_rests("r1");
    let checks = soon(fx.take("r1", 0)).await.expect("its memory");
    assert_eq!(fx.fake.sandboxes(), [checks.name()]);
}

#[tokio::test]
async fn an_executor_whose_model_is_called_from_here_goes_where_there_is_room() {
    let (_guard, _home) = crate::test_home();
    let mut both = config(1, 1);
    both.factory.sandboxes.cloud = 1;
    let profile = both.sandbox.profile.get_mut("factory");
    profile.expect("the profile").network = SandboxNetwork::None;
    let fx = fixture(both);
    let here = fx.executor_with("r1", None).await.expect("a local one");
    assert!(!here.name().starts_with("de-cloud-"), "{}", here.name());
    let there = soon(fx.executor_with("r2", None))
        .await
        .expect("a cloud one");
    assert!(there.name().starts_with("de-cloud-"), "{}", there.name());
    // The cloud's only place is taken.
    assert!(fx.waits("r3").await);
    fx.checks.executor_rests("r2");
    let again = fx.executor_with("r2", None).await.expect("the same");
    assert_eq!(again.name(), there.name());
    fx.checks.release("r1").await;
    fx.checks.release("r2").await;
    assert_eq!(fx.fake.sandboxes(), [""; 0]);
    assert_eq!(fx.checks.taken(), 0);
}

#[tokio::test]
async fn an_executor_that_can_have_no_sandbox_is_a_persons() {
    let (_guard, _home) = crate::test_home();
    let mut shut = executor_config(1);
    let profile = shut
        .sandbox
        .profile
        .get_mut("factory")
        .expect("the profile");
    profile.network = SandboxNetwork::None;
    let mut only_cloud = config(0, 1);
    only_cloud.sandbox.max_memory = crate::config::MaxMemory::Sized(64 * GIB);
    let mut small = executor_config(1);
    small.factory.sandboxes.cloud = 1;
    small.sandbox.max_memory = crate::config::MaxMemory::Sized(GIB);
    small.sandbox.limits.memory = crate::config::ByteSize::from_bytes(2 * GIB);
    for (config, why) in [
        (shut, "cannot reach its model"),
        (only_cloud, "needs a local sandbox"),
        (small, "can never start"),
    ] {
        let fx = fixture(config);
        match fx.executor("r1", "m:1").await {
            Err(NoSandbox::Blocked(said)) => assert!(said.contains(why), "{said}"),
            Err(other) => panic!("{why}: {other:?}"),
            Ok(_) => panic!("{why}: it got a sandbox"),
        }
        assert_eq!(fx.checks.taken(), 0, "{why}");
    }
}

impl Fixture {
    /// The first removal of a sandbox takes a while. Gives the most sandboxes
    /// there were at once.
    fn slow_to_remove(&self) -> Arc<Mutex<usize>> {
        let most = Arc::new(Mutex::new(0));
        let first = Arc::new(Mutex::new(true));
        let (sbx, seen, fake) = (self.fake.runner(), Arc::clone(&most), self.fake.dir());
        self.checks.state.set_sbx_runner(Arc::new(move |argv| {
            let is = |word: &str| argv.iter().any(|a| a == word);
            let slow = is("rm") && std::mem::take(&mut *first.lock().expect("first"));
            let made = is("create");
            let (ran, seen, fake) = (sbx(argv), Arc::clone(&seen), fake.clone());
            Box::pin(async move {
                if slow {
                    tokio::time::sleep(Duration::from_millis(1500)).await;
                }
                let ran = ran.await;
                if made {
                    let now = std::fs::read_dir(&fake).expect("the sandboxes").count();
                    let mut most = seen.lock().expect("seen");
                    *most = now.max(*most);
                }
                ran
            })
        }));
        most
    }
}

#[tokio::test]
async fn a_run_that_comes_back_while_its_sandbox_gives_way_loses_nothing() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(executor_config(2));
    let most = fx.slow_to_remove();
    let old = fx.executor("r1", "m:1").await.expect("a sandbox");
    fx.checks.executor_rests("r1");
    fx.take("r2", 0).await.expect("the other place");
    let (r3, r1, ()) = tokio::join!(
        soon(fx.executor("r3", "m:1")),
        async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let new = soon(fx.executor("r1", "m:1")).await;
            assert!(!fx.fake.sandboxes().contains(&old.name().to_string()));
            new
        },
        async {
            tokio::time::sleep(Duration::from_secs(3)).await;
            fx.checks.release("r2").await;
        }
    );
    let mut there = [r3, r1].map(|s| s.expect("a sandbox").name().to_string());
    there.sort();
    assert_eq!(fx.fake.sandboxes(), there);
    assert_eq!(*most.lock().expect("most"), 2, "past the limit");
    fx.checks.release("r1").await;
    fx.checks.release("r3").await;
    assert_eq!(fx.fake.sandboxes(), [""; 0]);
    assert_eq!(fx.checks.taken(), 0);
}

#[tokio::test]
async fn a_release_waits_for_a_sandbox_that_gives_way() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(executor_config(1));
    fx.slow_to_remove();
    let old = fx.executor("r1", "m:1").await.expect("a sandbox");
    fx.checks.executor_rests("r1");
    let (new, ()) = tokio::join!(soon(fx.executor("r2", "m:1")), async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        fx.checks.release("r1").await;
        assert!(!fx.fake.sandboxes().contains(&old.name().to_string()));
    });
    new.expect("its place");
    fx.checks.release("r2").await;
    assert_eq!(fx.fake.sandboxes(), [""; 0]);
    assert_eq!(fx.checks.taken(), 0);
}

#[tokio::test]
async fn its_own_executor_gives_way_before_anothers() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(executor_config(2));
    // Its name is the first in order.
    let other = fx.executor("a1", "m:1").await.expect("a sandbox");
    let own = fx.executor("r1", "m:1").await.expect("a sandbox");
    fx.checks.executor_rests("a1");
    fx.checks.executor_rests("r1");
    fx.take("r1", 0).await.expect("its own place");
    let there = fx.fake.sandboxes();
    assert!(there.contains(&other.name().to_string()), "{there:?}");
    assert!(!there.contains(&own.name().to_string()), "{there:?}");
}

#[tokio::test]
async fn a_changed_profile_is_another_sandbox() {
    let (_guard, _home) = crate::test_home();
    let mut fx = fixture(executor_config(1));
    let first = fx.executor("r1", "m:1").await.expect("a sandbox");
    fx.checks.executor_rests("r1");
    let mut config = (*fx.config.current()).clone();
    let profile = config.sandbox.profile.get_mut("factory").expect("it");
    if let SandboxNetwork::Proxy(rules) = &mut profile.network {
        rules.deny.push("x.example".to_string());
    }
    fx.config = Arc::new(ConfigHandle::new(config));
    let second = fx.executor("r1", "m:1").await.expect("a new one");
    assert_ne!(first.name(), second.name());
}

/// Its end comes whatever runs in it.
#[tokio::test]
async fn a_cloud_sandbox_near_its_end_is_not_used_again() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(config(0, 1));
    let first = soon(fx.executor_with("r1", None)).await.expect("one");
    fx.checks.executor_rests("r1");
    let again = soon(fx.executor_with("r1", None)).await.expect("it");
    assert_eq!(again.name(), first.name());
    fx.checks.executor_rests("r1");
    {
        let mut slots = fx.checks.slots();
        let slot = slots.executors.get_mut("r1").expect("its place");
        let left = slot.old_at.expect("it has an end") - Instant::now();
        let half = Duration::from_secs(30 * 60);
        assert!(left <= half && left > half - Duration::from_secs(60));
        slot.old_at = Some(Instant::now());
    }
    let next = soon(fx.executor_with("r1", None)).await.expect("another");
    assert_ne!(next.name(), first.name());
    assert_eq!(fx.fake.sandboxes(), [next.name()]);

    let here = fixture(executor_config(1));
    here.executor("r1", "m:1").await.expect("a local one");
    assert_eq!(here.checks.slots().executors["r1"].old_at, None);
}

#[tokio::test]
async fn a_reviewers_command_says_when_its_sandbox_is_gone() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(config(1, 0));
    let sandbox = fx.take("r1", 0).await.expect("a sandbox");
    let place = InCheckout(Arc::clone(&sandbox), StopSignal::default());
    let limit = Duration::from_secs(20);
    place.run("false", limit).await.expect("it ran");
    assert_eq!(place.lost(), None);
    let there = fx.fake.home(sandbox.name());
    std::fs::remove_dir_all(there.parent().expect("it")).expect("gone");
    place.run("true", limit).await.expect_err("nothing runs");
    assert!(place.lost().expect("it is gone").contains(sandbox.name()));
}
