//! The run registry's tests: start, refuse, queue, resume, all against a
//! temp repo, a temp ledger root and a test runner.

use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;

use super::test_support::repo;
use super::*;
use crate::bus::{Filter, Source};
use crate::config::Config;
use crate::factory::driver::StepReport;
use crate::factory::state::{Action, StepRef};
use crate::factory::{
    FinishReason, LedgerRecord, OutcomeResult, ParkGate, StepKind, append, ledger_path,
};

/// Parks every step as `infra`, as the daemon's runner does, and counts its calls.
#[derive(Default)]
struct ParkingRunner {
    calls: Mutex<u32>,
}

#[async_trait]
impl StepRunner for ParkingRunner {
    async fn run(&self, _s: &RunState, _step: &StepRef, _note: Option<&str>) -> StepReport {
        *self.calls.lock().expect("calls") += 1;
        StepReport {
            cost_usd: 0.0,
            result: OutcomeResult::Park {
                gate: ParkGate::Infra,
                detail: "test runner parks".to_string(),
            },
            facts: None,
        }
    }
}

/// Never returns from a step, so its run stays live.
struct HangingRunner;

#[async_trait]
impl StepRunner for HangingRunner {
    async fn run(&self, _s: &RunState, _step: &StepRef, _note: Option<&str>) -> StepReport {
        std::future::pending::<()>().await;
        unreachable!("pending never resolves")
    }
}

struct Fixture {
    state: Arc<DaemonState>,
    root: tempfile::TempDir,
    _workspace: tempfile::TempDir,
    seen: Arc<Mutex<Vec<Notice>>>,
}

fn fixture(max_runs: usize, runner: Arc<dyn StepRunner + Send + Sync>) -> Fixture {
    let root = tempfile::tempdir().expect("root");
    let workspace = tempfile::tempdir().expect("workspace");
    let mut config = Config::default();
    config.factory.executor.allow_host = true;
    config.factory.workspace_root = workspace.path().to_string_lossy().into_owned();
    config.factory.max_concurrent_runs = max_runs;
    let mut state = DaemonState::new_for_test(config);
    Arc::get_mut(&mut state)
        .expect("the only reference")
        .factory
        .replace(root.path().join("factory"), runner);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    state.bus.subscribe_inline(
        "factory-test",
        Filter {
            sources: vec![Source::Factory],
            ..Filter::default()
        },
        move |n| sink.lock().expect("seen").push(n.clone()),
    );
    Fixture {
        state,
        root,
        _workspace: workspace,
        seen,
    }
}

async fn wait_until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..250 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out waiting: {what}");
}

fn events(state: &DaemonState, run: &RunId) -> Vec<String> {
    crate::factory::read_ledger(&ledger_path(state.factory.root(), run))
        .expect("ledger")
        .iter()
        .map(|r| {
            serde_json::to_value(r).expect("json")["event"]
                .as_str()
                .unwrap_or_default()
                .to_string()
        })
        .collect()
}

fn run_of(outcome: &StartOutcome) -> RunId {
    match outcome {
        StartOutcome::Running(r) | StartOutcome::Queued(r) => r.clone(),
    }
}

#[tokio::test]
async fn a_started_run_parks_and_says_so() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(1, Arc::new(ParkingRunner::default()));
    let repos = tempfile::tempdir().expect("repos");
    let repo = repo(repos.path(), "app", true);
    let outcome = start(&fx.state, &repo, "milestones/M1").expect("start");
    assert!(matches!(outcome, StartOutcome::Running(_)), "{outcome:?}");
    let run = run_of(&outcome);
    let state = Arc::clone(&fx.state);
    let id = run.as_str().to_string();
    wait_until("the run task ends", move || !state.factory.is_live(&id)).await;

    let records =
        crate::factory::read_ledger(&ledger_path(fx.state.factory.root(), &run)).expect("ledger");
    let kinds = events(&fx.state, &run);
    assert_eq!(
        kinds,
        ["run_started", "step_intent", "step_outcome", "parked"],
        "{kinds:?}"
    );
    assert!(
        matches!(&records[1], LedgerRecord::StepIntent { step, .. } if step == "p01-draft-1"),
        "{:?}",
        records[1]
    );
    assert!(
        matches!(
            &records[2],
            LedgerRecord::StepOutcome {
                result: OutcomeResult::Park { .. },
                ..
            }
        ),
        "{:?}",
        records[2]
    );
    assert!(
        matches!(
            &records[3],
            LedgerRecord::Parked {
                gate: ParkGate::Infra,
                ..
            }
        ),
        "{:?}",
        records[3]
    );

    let config = fx.state.config.current();
    let worktree = run_worktree_path(
        &config
            .factory
            .workspace_root_against(Path::new("/nonexistent")),
        &std::fs::canonicalize(&repo).expect("canonical"),
        run.as_str(),
    );
    let head = Command::new("git")
        .arg("-C")
        .arg(&worktree)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .expect("git runs");
    assert_eq!(
        String::from_utf8_lossy(&head.stdout).trim(),
        format!("factory/{}", run.as_str()),
        "the worktree is on the run's branch"
    );

    let seen = fx.seen.lock().expect("seen");
    let names: Vec<&str> = seen.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["factory_started", "factory_park"], "{names:?}");
    assert_eq!(
        seen[1].labels.get("gate").map(String::as_str),
        Some("infra")
    );
    assert!(
        seen[1].title.contains("test runner parks"),
        "{}",
        seen[1].title
    );
}

#[tokio::test]
async fn start_refuses_what_it_cannot_run() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(1, Arc::new(ParkingRunner::default()));
    let repos = tempfile::tempdir().expect("repos");
    let bare = repo(repos.path(), "bare", false);
    let good = repo(repos.path(), "good", true);

    let err = start(&fx.state, &bare, "milestones/M1").expect_err("no factory.toml");
    assert!(err.contains("daemoneye factory add"), "{err}");
    let err = start(&fx.state, &good, "milestones/M2").expect_err("no README");
    assert!(err.contains("README"), "{err}");
    let err = start(&fx.state, &good, "milestones/../milestones/M1").expect_err("..");
    assert!(err.contains(".."), "{err}");
    let err = start(&fx.state, &good, "/etc").expect_err("absolute");
    assert!(err.contains("inside the repo"), "{err}");

    assert!(
        !fx.root.path().join("factory").exists(),
        "a refusal writes no ledger"
    );
    assert!(
        fx.seen.lock().expect("seen").is_empty(),
        "a refusal publishes nothing"
    );
}

/// Parks as [`ParkingRunner`] does; its reviewer's model answers or does not.
struct ProbedRunner(Option<&'static str>, Mutex<u32>);

#[async_trait]
impl StepRunner for ProbedRunner {
    async fn run(&self, s: &RunState, step: &StepRef, note: Option<&str>) -> StepReport {
        ParkingRunner::default().run(s, step, note).await
    }

    async fn probe(&self, repo: Option<&Path>) -> Vec<crate::ipc::FactoryKeyProbe> {
        assert!(repo.is_some_and(Path::is_absolute));
        *self.1.lock().expect("probes") += 1;
        let probe = |role: &str, error: Option<&str>| crate::ipc::FactoryKeyProbe {
            role: role.into(),
            model: "some-model".into(),
            error: error.map(String::from),
        };
        vec![probe("architect", None), probe("reviewer", self.0)]
    }
}

#[tokio::test]
async fn a_start_needs_every_roles_model() {
    let (_guard, _home) = crate::test_home();
    let repos = tempfile::tempdir().expect("repos");
    let repo = repo(repos.path(), "app", true);
    let bad = Arc::new(ProbedRunner(Some("401 no such key"), Mutex::new(0)));
    let fx = fixture(1, Arc::clone(&bad) as _);
    let refused = start_proven(&fx.state, &repo, "milestones/M2".into()).await;
    assert!(refused.expect_err("no README").contains("README"));
    assert_eq!(*bad.1.lock().expect("probes"), 0, "the cheap checks first");

    let refused = start_proven(&fx.state, &repo, Aim::Goal(" ")).await;
    assert!(refused.expect_err("no goal").contains("empty"));
    assert_eq!(
        *bad.1.lock().expect("probes"),
        0,
        "a goal is checked first too"
    );

    let refused = start_proven(&fx.state, &repo, "milestones/M1".into()).await;
    let refused = refused.expect_err("a bad key");
    assert!(
        refused.contains("reviewer (some-model): 401 no such key"),
        "{refused}"
    );
    assert!(!refused.contains("architect"), "{refused}");
    assert!(!fx.root.path().join("factory").exists(), "no ledger");
    let runs = std::fs::read_dir(fx._workspace.path()).expect("workspace");
    assert_eq!(runs.count(), 0, "no worktree");

    let fx = fixture(1, Arc::new(ProbedRunner(None, Mutex::new(0))));
    let started = start_proven(&fx.state, &repo, "milestones/M1".into()).await;
    assert!(matches!(started, Ok(StartOutcome::Running(_))));
    fx.state.factory.stop_all();
}

#[tokio::test]
async fn a_second_run_on_the_same_repo_is_refused() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(2, Arc::new(HangingRunner));
    let repos = tempfile::tempdir().expect("repos");
    let repo = repo(repos.path(), "app", true);
    let first = start(&fx.state, &repo, "milestones/M1").expect("first start");
    assert!(matches!(first, StartOutcome::Running(_)), "{first:?}");
    let err = start(&fx.state, &repo, "milestones/M1").expect_err("second start");
    assert!(err.contains("unfinished run"), "{err}");
    assert!(
        err.contains(run_of(&first).as_str()),
        "names the run: {err}"
    );
    fx.state.factory.stop_all();
}

#[tokio::test]
async fn runs_past_the_cap_queue_and_start_when_a_slot_frees() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(1, Arc::new(ParkingRunner::default()));
    let repos = tempfile::tempdir().expect("repos");
    let a = repo(repos.path(), "a", true);
    let b = repo(repos.path(), "b", true);
    let first = start(&fx.state, &a, "milestones/M1").expect("first");
    let second = start(&fx.state, &b, "milestones/M1").expect("second");
    assert!(matches!(first, StartOutcome::Running(_)), "{first:?}");
    assert!(matches!(second, StartOutcome::Queued(_)), "{second:?}");
    let queued = run_of(&second);
    assert_eq!(
        events(&fx.state, &queued),
        ["run_started"],
        "the queued run waits"
    );

    let state = Arc::clone(&fx.state);
    let q = queued.clone();
    wait_until("the queued run parks", move || {
        events(&state, &q).len() >= 4
    })
    .await;
    let kinds = events(&fx.state, &queued);
    assert_eq!(
        kinds[1], "step_intent",
        "the queued run gained its first intent: {kinds:?}"
    );
}

#[tokio::test]
async fn an_unfinished_run_resumes_at_startup_and_a_parked_one_does_not() {
    let (_guard, _home) = crate::test_home();
    let runner = Arc::new(ParkingRunner::default());
    let fx = fixture(3, runner.clone());
    let root = fx.state.factory.root().to_path_buf();
    let ts = chrono::Utc::now();
    let started = |run: &RunId| LedgerRecord::RunStarted {
        ts,
        run: run.as_str().to_string(),
        repo: format!("/repo/{}", run.as_str()),
        milestone: "milestones/M1".to_string(),
        branch: format!("factory/{}", run.as_str()),
        base_sha: "abc".to_string(),
        goal: None,
    };
    let intent = LedgerRecord::StepIntent {
        ts,
        step: "p01-draft-1".to_string(),
        phase: 1,
        kind: StepKind::Draft,
    };
    let open = RunId::new(ts, "aaaa");
    let parked = RunId::new(ts, "bbbb");
    let finished = RunId::new(ts, "cccc");
    for record in [started(&open), intent.clone()] {
        append(&ledger_path(&root, &open), &record).expect("append");
    }
    for record in [
        started(&parked),
        intent.clone(),
        LedgerRecord::StepOutcome {
            ts,
            step: "p01-draft-1".to_string(),
            cost_usd: 0.0,
            result: OutcomeResult::Park {
                gate: ParkGate::Blocker,
                detail: "waiting".to_string(),
            },
            facts: None,
        },
        LedgerRecord::Parked {
            ts,
            park: "park-1".to_string(),
            gate: ParkGate::Blocker,
            detail: "waiting".to_string(),
            resume: Action::Done,
            budget: None,
        },
    ] {
        append(&ledger_path(&root, &parked), &record).expect("append");
    }
    for record in [
        started(&finished),
        LedgerRecord::RunFinished {
            ts,
            reason: FinishReason::Finished,
        },
    ] {
        append(&ledger_path(&root, &finished), &record).expect("append");
    }
    let parked_before = std::fs::read(ledger_path(&root, &parked)).expect("read");
    let finished_before = std::fs::read(ledger_path(&root, &finished)).expect("read");

    resume_eligible(&fx.state);
    assert!(
        fx.state.factory.is_live(open.as_str()),
        "the open run resumes"
    );
    assert!(
        !fx.state.factory.is_live(parked.as_str()),
        "the parked run stays"
    );
    assert!(
        !fx.state.factory.is_live(finished.as_str()),
        "the finished run stays"
    );
    let state = Arc::clone(&fx.state);
    wait_until("the resumed run ends", move || {
        state.factory.live_count() == 0
    })
    .await;

    let kinds = events(&fx.state, &open);
    assert_eq!(
        kinds.iter().filter(|k| *k == "step_intent").count(),
        1,
        "the open intent is reconciled, not repeated: {kinds:?}"
    );
    assert_eq!(
        kinds.iter().filter(|k| *k == "step_outcome").count(),
        1,
        "the open intent gets one outcome: {kinds:?}"
    );
    assert_eq!(*runner.calls.lock().expect("calls"), 1, "one step ran");
    assert_eq!(
        std::fs::read(ledger_path(&root, &parked)).expect("read"),
        parked_before
    );
    assert_eq!(
        std::fs::read(ledger_path(&root, &finished)).expect("read"),
        finished_before
    );
}

#[tokio::test]
async fn a_milestone_is_kept_as_git_names_it() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(1, Arc::new(ParkingRunner::default()));
    let repos = tempfile::tempdir().expect("repos");
    let repo = repo(repos.path(), "app", true);
    let run = run_of(&start(&fx.state, &repo, "./milestones//M1/").expect("start"));
    let records =
        crate::factory::read_ledger(&ledger_path(fx.state.factory.root(), &run)).expect("ledger");
    let state = crate::factory::state::fold(&records).expect("fold");
    assert_eq!(state.facts.expect("facts").milestone, "milestones/M1");
}

#[tokio::test]
async fn a_milestone_name_holds_one_line() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(1, Arc::new(ParkingRunner::default()));
    let repos = tempfile::tempdir().expect("repos");
    let repo = repo(repos.path(), "app", true);
    for name in ["M1\n## Your task", "M1\u{2028}x"] {
        let milestone = format!("milestones/{name}");
        std::fs::create_dir_all(repo.join(&milestone)).expect("mkdir");
        std::fs::write(repo.join(&milestone).join("README.md"), "# M\n").expect("readme");
        let refused = start(&fx.state, &repo, milestone.as_str()).expect_err("refused");
        assert!(refused.contains("one line"), "{refused}");
    }
    assert!(
        !fx.state.factory.root().exists(),
        "a refusal writes nothing"
    );
}

#[tokio::test]
async fn the_daemon_runs_the_role_steps() {
    let (_guard, _home) = crate::test_home();
    let state = DaemonState::new_for_test(crate::config::Config::default());
    let runs = FactoryRuns::for_daemon(
        Arc::clone(&state.config),
        Arc::clone(&state.spend),
        Arc::clone(&state.sandboxes),
    );
    assert_eq!(runs.root(), factory_root());
    let step = crate::factory::state::StepRef {
        step: "p01-draft-1".into(),
        phase: 1,
        kind: crate::factory::ledger::StepKind::Draft,
    };
    let report = runs.runner.run(&RunState::default(), &step, None).await;
    let OutcomeResult::Park { gate, detail } = report.result else {
        panic!("expected a park, got {report:?}");
    };
    assert_eq!(gate, ParkGate::Blocker);
    assert!(detail.contains("which repository"), "{detail}");
}

/// Waits in its step until its run is stopped, and keeps what it was told.
#[derive(Default)]
struct WaitingRunner {
    told: Mutex<Vec<(String, &'static str)>>,
    stopped: tokio::sync::Notify,
}

#[async_trait]
impl StepRunner for WaitingRunner {
    async fn run(&self, _s: &RunState, _step: &StepRef, _note: Option<&str>) -> StepReport {
        self.stopped.notified().await;
        ParkingRunner::default().run(_s, _step, _note).await
    }

    fn stopping(&self, run: &str, yes: bool) {
        let word = if yes { "stopped" } else { "driven" };
        self.told.lock().expect("told").push((run.into(), word));
        if yes {
            self.stopped.notify_one();
        }
    }

    async fn release(&self, run: &str) {
        self.told
            .lock()
            .expect("told")
            .push((run.into(), "released"));
    }
}

#[tokio::test]
async fn a_stop_ends_a_steps_wait_and_the_drives_end_releases() {
    let (_guard, _home) = crate::test_home();
    let runner = Arc::new(WaitingRunner::default());
    let fx = fixture(1, runner.clone());
    let repos = tempfile::tempdir().expect("repos");
    let repo = repo(repos.path(), "app", true);
    let started = start(&fx.state, &repo, "milestones/M1").expect("starts");
    let run = run_of(&started).as_str().to_string();
    control::stop(&fx.state, &run).expect("stops");
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while fx.state.factory.is_live(&run) {
        assert!(std::time::Instant::now() < limit, "the run still waits");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let told = runner.told.lock().expect("told");
    let expected = ["driven", "stopped", "released"].map(|word| (run.clone(), word));
    assert_eq!(*told, expected);
}

#[tokio::test]
async fn a_start_registers_the_project_and_its_notices_name_it() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(1, Arc::new(ParkingRunner::default()));
    let repos = tempfile::tempdir().expect("repos");
    let repo = repo(repos.path(), "Shop", true);
    let run = run_of(&start(&fx.state, &repo, "milestones/M1").expect("starts"));
    let projects = projects::load(fx.state.factory.root()).expect("loads");
    assert_eq!(projects[0].name, "shop");
    let seen = || fx.seen.lock().expect("seen").clone();
    wait_until("the park", || seen().len() == 2).await;
    for (notice, title) in seen().iter().zip(["started on", "parked (infra)"]) {
        let begins = format!("[Factory] shop {title}");
        assert!(notice.title.starts_with(&begins), "{}", notice.title);
        assert_eq!(notice.labels["project"], "shop");
        assert_eq!(notice.labels["run"], run.as_str());
    }
}

#[tokio::test]
async fn a_milestone_goes_by_its_directory_or_its_number() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(9, Arc::new(HangingRunner));
    let repos = tempfile::tempdir().expect("repos");
    let milestones = |repo: &Path, names: &[&str]| {
        for name in names {
            let at = repo.join("docs/dev/milestones").join(name);
            std::fs::create_dir_all(&at).expect("mkdir");
            std::fs::write(at.join("README.md"), "# M\n").expect("readme");
        }
        commit_all(repo);
    };
    let layout = ["M2-chat", "M20-top", "M3-a", "M3-b"];
    for (n, word, found) in [
        (1, "M2-chat", "docs/dev/milestones/M2-chat"),
        (2, "M2", "docs/dev/milestones/M2-chat"),
        (3, "docs/dev/milestones/M3-a/", "docs/dev/milestones/M3-a"),
    ] {
        let repo = repo(repos.path(), &format!("app{n}"), true);
        milestones(&repo, &layout);
        let run = run_of(&start(&fx.state, &repo, word).expect(word));
        let ledger = read_ledger(&ledger_path(fx.state.factory.root(), &run)).expect("ledger");
        let facts = fold(&ledger).expect("folds").facts.expect("facts");
        assert_eq!(facts.milestone, found);
    }
    let repo = repo(repos.path(), "app4", true);
    milestones(&repo, &layout);
    let refused = start(&fx.state, &repo, "M3").expect_err("two");
    assert!(
        refused.contains("M3-a") && refused.contains("M3-b"),
        "{refused}"
    );
    let refused = start(&fx.state, &repo, "M").expect_err("no part of a name");
    assert!(refused.contains("no README"), "{refused}");
    fx.state.factory.stop_all();
}

#[tokio::test]
async fn two_starts_at_one_instant_make_one_run() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(2, Arc::new(HangingRunner));
    let repos = tempfile::tempdir().expect("repos");
    let repo = repo(repos.path(), "app", true);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let held = fx.state.factory.starting.lock().expect("starting");
        scope.spawn(|| tx.send(start(&fx.state, &repo, "milestones/M1")));
        let waited = rx.recv_timeout(Duration::from_millis(300));
        assert!(waited.is_err(), "the second start waits: {waited:?}");
        start_alone(&fx.state, &repo, "milestones/M1".into(), None).expect("the first");
        drop(held);
        let second = rx.recv_timeout(Duration::from_secs(10)).expect("an end");
        assert!(second.expect_err("refused").contains("unfinished run"));
    });
    fx.state.factory.stop_all();
}

#[tokio::test]
async fn a_milestones_number_ends_at_the_first_dash() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(1, Arc::new(HangingRunner));
    let repos = tempfile::tempdir().expect("repos");
    let repo = repo(repos.path(), "app", true);
    let milestones = repo.join("docs/dev/milestones");
    std::fs::create_dir_all(milestones.join("M2-chat-old")).expect("mkdir");
    std::fs::write(milestones.join("M2-chat-old/README.md"), "# M\n").expect("readme");
    commit_all(&repo);
    // Not a milestone: it has no README.
    std::fs::create_dir(milestones.join("M2-notes")).expect("mkdir");
    let refused = start(&fx.state, &repo, "M2-chat").expect_err("no such milestone");
    assert!(refused.contains("no README"), "{refused}");
    assert!(fx.state.factory.scan().is_empty(), "no run");
    let run = run_of(&start(&fx.state, &repo, "M2").expect("the one with the number"));
    let ledger = read_ledger(&ledger_path(fx.state.factory.root(), &run)).expect("ledger");
    let facts = fold(&ledger).expect("folds").facts.expect("facts");
    assert_eq!(facts.milestone, "docs/dev/milestones/M2-chat-old");
    fx.state.factory.stop_all();
}

fn commit_all(repo: &Path) {
    test_support::git(repo, &["add", "."]);
    test_support::git(repo, &["commit", "-q", "-m", "more"]);
}

#[tokio::test]
async fn a_milestone_in_no_commit_is_refused() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(1, Arc::new(HangingRunner));
    let repos = tempfile::tempdir().expect("repos");
    let repo = repo(repos.path(), "app", true);
    std::fs::create_dir_all(repo.join("milestones/M2")).expect("mkdir");
    std::fs::write(repo.join("milestones/M2/README.md"), "# M2\n").expect("readme");
    let refused = start(&fx.state, &repo, "milestones/M2").expect_err("no commit has it");
    assert!(refused.contains("commit it first"), "{refused}");
    assert!(fx.state.factory.scan().is_empty(), "no run");
    commit_all(&repo);
    start(&fx.state, &repo, "milestones/M2").expect("starts");
    fx.state.factory.stop_all();
}

#[tokio::test]
async fn a_milestone_that_is_only_staged_is_refused() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(1, Arc::new(HangingRunner));
    let repos = tempfile::tempdir().expect("repos");
    let repo = repo(repos.path(), "app", true);
    std::fs::create_dir_all(repo.join("milestones/M2")).expect("mkdir");
    std::fs::write(repo.join("milestones/M2/README.md"), "# M2\n").expect("readme");
    test_support::git(&repo, &["add", "."]);
    let refused = start(&fx.state, &repo, "milestones/M2").expect_err("only staged");
    assert!(refused.contains("commit it first"), "{refused}");
    assert!(fx.state.factory.scan().is_empty(), "no run");
}

#[tokio::test]
async fn a_run_from_a_goal_has_a_milestone_of_its_own() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(1, Arc::new(HangingRunner));
    let repos = tempfile::tempdir().expect("repos");
    let repo = repo(repos.path(), "app", true);
    let refused = start(&fx.state, &repo, Aim::Goal(" ")).expect_err("no goal");
    assert!(refused.contains("empty"), "{refused}");
    assert!(fx.state.factory.scan().is_empty(), "no run");

    let facts_of = |run: &RunId| {
        let ledger = ledger_path(fx.state.factory.root(), run);
        let state = fold(&read_ledger(&ledger).expect("ledger")).expect("folds");
        state.facts.expect("facts")
    };
    std::fs::create_dir_all(repo.join("docs/dev/milestones/M3-there")).expect("mkdir");
    let first = run_of(&start(&fx.state, &repo, Aim::Goal("Add a login")).expect("starts"));
    let facts = facts_of(&first);
    assert_eq!(facts.goal.as_deref(), Some("Add a login"));
    assert_eq!(facts.milestone, "docs/dev/milestones/M4-add-a-login");
    let refused = start(&fx.state, &repo, Aim::Goal("more")).expect_err("one at a time");
    assert!(refused.contains("unfinished"), "{refused}");

    // That milestone is on the run's branch only, and keeps its number.
    let finished = LedgerRecord::RunFinished {
        ts: chrono::Utc::now(),
        reason: FinishReason::Stopped,
    };
    append(&ledger_path(fx.state.factory.root(), &first), &finished).expect("append");
    let second = run_of(&start(&fx.state, &repo, Aim::Goal("more")).expect("starts"));
    assert_eq!(facts_of(&second).milestone, "docs/dev/milestones/M5-more");
    fx.state.factory.stop_all();
}

#[tokio::test]
async fn another_projects_runs_leave_the_number_free() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(2, Arc::new(HangingRunner));
    let repos = tempfile::tempdir().expect("repos");
    let (one, other) = (
        repo(repos.path(), "one", true),
        repo(repos.path(), "other", true),
    );
    std::fs::create_dir_all(one.join("docs/dev/milestones/M7-there")).expect("mkdir");
    start(&fx.state, &one, Aim::Goal("a login")).expect("starts");
    let run = run_of(&start(&fx.state, &other, Aim::Goal("a page")).expect("starts"));
    let ledger = read_ledger(&ledger_path(fx.state.factory.root(), &run)).expect("ledger");
    let facts = fold(&ledger).expect("folds").facts.expect("facts");
    assert_eq!(facts.milestone, "docs/dev/milestones/M1-a-page");
    fx.state.factory.stop_all();
}

#[tokio::test]
async fn a_start_needs_a_place_for_the_executors_commands() {
    let (_guard, _home) = crate::test_home();
    let repos = tempfile::tempdir().expect("repos");
    let repo = repo(repos.path(), "app", true);
    let runner = Arc::new(ProbedRunner(None, Mutex::new(0)));
    let mut fx = fixture(1, Arc::clone(&runner) as _);
    let aim = || Aim::Milestone("milestones/M1");
    let shown = startable(&fx.state, &repo, aim()).expect("it can start");
    assert!(shown.on_host);
    let mut config = (*fx.state.config.current()).clone();
    config.factory.executor.allow_host = false;
    fx.set(config.clone());
    let refused = start_proven(&fx.state, &repo, aim()).await;
    let refused = refused.expect_err("nowhere to run");
    for way_out in ["[sandbox] enabled = true", "allow_host = true"] {
        assert!(refused.contains(way_out), "{refused}");
    }
    assert_eq!(*runner.1.lock().expect("probes"), 0, "no model is called");
    assert!(!fx.root.path().join("factory").exists(), "no ledger");

    // Not where the person was asked about.
    config.sandbox.enabled = true;
    fx.set(config);
    let refused = start_shown(&fx.state, &shown, aim()).expect_err("it has changed");
    assert!(refused.contains("has changed"), "{refused}");
    let now = startable(&fx.state, &repo, aim()).expect("it can start");
    assert!(!now.on_host);
}

impl Fixture {
    fn set(&mut self, config: Config) {
        let state = Arc::get_mut(&mut self.state).expect("no run is live");
        state.config = Arc::new(crate::config::ConfigHandle::new(config));
    }
}
