//! The run-control tests: status, answer and stop, against hand-written
//! ledgers, a temp repo and the same runner fixtures 06a's tests use.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;

use super::{AnswerKind, answer, status, stop};
use crate::config::Config;
use crate::daemon::DaemonState;
use crate::daemon::factory::{LiveRun, Notice, StartOutcome, resume_eligible, start};
use crate::factory::RunState;
use crate::factory::driver::{StepReport, StepRunner};
use crate::factory::state::{Action, StepRef};
use crate::factory::{
    FinishReason, LedgerRecord, OutcomeResult, ParkGate, RunId, StepKind, append, ledger_path,
};

/// Sleeps 200 ms, then parks, as the spec's live-stop runner does.
struct SlowParkingRunner;

#[async_trait]
impl StepRunner for SlowParkingRunner {
    async fn run(&self, _s: &RunState, _step: &StepRef, _note: Option<&str>) -> StepReport {
        tokio::time::sleep(Duration::from_millis(200)).await;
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

/// Parks every step immediately, for the answer and status tests.
struct ParkingRunner;

#[async_trait]
impl StepRunner for ParkingRunner {
    async fn run(&self, _s: &RunState, _step: &StepRef, _note: Option<&str>) -> StepReport {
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

/// Its step waits for a sandbox, for ever.
struct WaitingRunner;

#[async_trait]
impl StepRunner for WaitingRunner {
    async fn run(&self, s: &RunState, step: &StepRef, note: Option<&str>) -> StepReport {
        HangingRunner.run(s, step, note).await
    }

    fn waits(&self, _run: &str) -> Option<&'static str> {
        Some("a sandbox")
    }
}

struct Fixture {
    state: Arc<DaemonState>,
    root: std::path::PathBuf,
    seen: Arc<Mutex<Vec<Notice>>>,
    _dirs: Arc<(tempfile::TempDir, tempfile::TempDir)>,
}

fn fixture(runner: Arc<dyn StepRunner + Send + Sync>) -> Fixture {
    fixture_max(2, runner)
}

fn fixture_max(max_runs: usize, runner: Arc<dyn StepRunner + Send + Sync>) -> Fixture {
    let dirs = Arc::new((
        tempfile::tempdir().expect("root"),
        tempfile::tempdir().expect("workspace"),
    ));
    fixture_at(dirs, max_runs, runner)
}

/// A fresh daemon state over the same ledger root and workspace: what a
/// restart sees.
fn fixture_at(
    dirs: Arc<(tempfile::TempDir, tempfile::TempDir)>,
    max_runs: usize,
    runner: Arc<dyn StepRunner + Send + Sync>,
) -> Fixture {
    let root = dirs.0.path().join("factory");
    let mut config = Config::default();
    config.factory.executor.allow_host = true;
    config.factory.max_concurrent_runs = max_runs;
    config.factory.workspace_root = dirs.1.path().to_string_lossy().into_owned();
    let mut state = DaemonState::new_for_test(config);
    Arc::get_mut(&mut state)
        .expect("the only reference")
        .factory
        .replace(root.clone(), runner);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    state.bus.subscribe_inline(
        "factory-control-test",
        crate::bus::Filter {
            sources: vec![crate::bus::Source::Factory],
            ..crate::bus::Filter::default()
        },
        move |n| sink.lock().expect("seen").push(n.clone()),
    );
    Fixture {
        state,
        root,
        seen,
        _dirs: dirs,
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

fn write_ledger(root: &Path, run: &RunId, records: &[LedgerRecord]) {
    for record in records {
        append(&ledger_path(root, run), record).expect("append");
    }
}

fn ts() -> chrono::DateTime<chrono::Utc> {
    chrono::Utc::now()
}

fn started(run: &RunId) -> LedgerRecord {
    LedgerRecord::RunStarted {
        ts: ts(),
        run: run.as_str().to_string(),
        repo: format!("/repo/{}", run.as_str()),
        milestone: "milestones/M1".to_string(),
        branch: format!("factory/{}", run.as_str()),
        base_sha: "abc".to_string(),
        goal: None,
    }
}

fn parked(park: &str, gate: ParkGate, detail: &str) -> LedgerRecord {
    LedgerRecord::Parked {
        ts: ts(),
        park: park.to_string(),
        gate,
        detail: detail.to_string(),
        resume: Action::Step {
            step: "p01-draft-1".to_string(),
            phase: 1,
            kind: StepKind::Draft,
            note: None,
        },
        budget: None,
    }
}

fn run_of(outcome: &StartOutcome) -> RunId {
    match outcome {
        StartOutcome::Running(r) | StartOutcome::Queued(r) => r.clone(),
    }
}

fn state_word(summaries: &[crate::ipc::FactoryRunSummary], run: &str) -> String {
    summaries
        .iter()
        .find(|s| s.run == run)
        .unwrap_or_else(|| panic!("no summary for {run}"))
        .state_word
        .clone()
}

#[tokio::test]
async fn status_lists_runs_newest_first_with_their_state() {
    let (_guard, _home) = crate::test_home();
    // One slot: the live run takes it, so the queued run stays queued.
    let fx = fixture_max(1, Arc::new(HangingRunner));
    let now = ts();
    let finished = RunId::new(now, "aaaa");
    let parked_run = RunId::new(now, "bbbb");
    let queued = RunId::new(now, "cccc");
    write_ledger(
        &fx.root,
        &finished,
        &[
            started(&finished),
            LedgerRecord::RunFinished {
                ts: ts(),
                reason: FinishReason::Finished,
            },
        ],
    );
    write_ledger(
        &fx.root,
        &parked_run,
        &[
            started(&parked_run),
            LedgerRecord::StepIntent {
                ts: ts(),
                step: "p01-draft-1".to_string(),
                phase: 1,
                kind: StepKind::Draft,
            },
            parked("park-1", ParkGate::Blocker, "waiting on a person"),
        ],
    );
    write_ledger(&fx.root, &queued, &[started(&queued)]);
    // Oldest eligible first: "bbba" sorts before the queued "cccc".
    let live = RunId::new(now, "bbba");
    write_ledger(&fx.root, &live, &[started(&live)]);
    resume_eligible(&fx.state);
    assert!(
        fx.state.factory.is_live(live.as_str()),
        "the live run took the slot"
    );

    let summaries = status(&fx.state, None).expect("status");
    let ids: Vec<&str> = summaries.iter().map(|s| s.run.as_str()).collect();
    let mut sorted = ids.clone();
    sorted.sort();
    sorted.reverse();
    assert_eq!(ids, sorted, "newest first: {ids:?}");
    assert_eq!(state_word(&summaries, finished.as_str()), "finished");
    assert_eq!(state_word(&summaries, queued.as_str()), "queued");
    assert_eq!(state_word(&summaries, parked_run.as_str()), "parked");
    assert_eq!(state_word(&summaries, live.as_str()), "running");

    let parked_summary = summaries
        .iter()
        .find(|s| s.run == parked_run.as_str())
        .expect("parked summary");
    assert_eq!(parked_summary.park.as_deref(), Some("park-1"));
    assert_eq!(parked_summary.park_gate.as_deref(), Some("blocker"));
    assert_eq!(
        parked_summary.park_detail.as_deref(),
        Some("waiting on a person")
    );

    let one = status(&fx.state, Some(parked_run.as_str())).expect("one run");
    assert_eq!(one.len(), 1, "only the named run");
    let err = status(&fx.state, Some("r20990101-000000-zzzz")).expect_err("unknown");
    assert!(err.contains("no factory run"), "{err}");
    fx.state.factory.stop_all();
}

#[tokio::test]
async fn an_answer_resumes_a_parked_run() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(ParkingRunner));
    let run = RunId::new(ts(), "aaaa");
    write_ledger(
        &fx.root,
        &run,
        &[
            started(&run),
            parked("park-1", ParkGate::Infra, "test runner parks"),
        ],
    );
    let message = answer(
        &fx.state,
        run.as_str(),
        None,
        crate::factory::AnswerKind::Approve,
        Some("  go  ".to_string()),
    )
    .expect("answer");
    assert!(message.contains("park-1"), "{message}");
    assert!(message.contains("approved"), "{message}");

    wait_until("the run parks again", || {
        let events = events(&fx.state, &run);
        events.iter().any(|e| e == "parked") && events.len() >= 6
    })
    .await;
    let kinds = events(&fx.state, &run);
    assert_eq!(kinds[2], "answered", "{kinds:?}");
    let records =
        crate::factory::read_ledger(&ledger_path(fx.state.factory.root(), &run)).expect("ledger");
    match &records[2] {
        LedgerRecord::Answered {
            park, note, answer, ..
        } => {
            assert_eq!(park, "park-1");
            assert_eq!(*answer, crate::factory::AnswerKind::Approve);
            assert_eq!(note.as_deref(), Some("go"), "the note is trimmed");
        }
        other => panic!("wrong record: {other:?}"),
    }
    assert_eq!(
        kinds[kinds.len() - 1],
        "parked",
        "it parks again: {kinds:?}"
    );
    let last = records.last().expect("a record");
    assert!(
        matches!(&last, LedgerRecord::Parked { park, .. } if park == "park-2"),
        "under park-2: {last:?}"
    );
}

#[tokio::test]
async fn an_answer_refuses_what_it_cannot_answer() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(ParkingRunner));
    let wrong_park = RunId::new(ts(), "aaaa");
    let no_park = RunId::new(ts(), "bbbb");
    write_ledger(
        &fx.root,
        &wrong_park,
        &[
            started(&wrong_park),
            parked("park-1", ParkGate::Infra, "waiting"),
        ],
    );
    write_ledger(&fx.root, &no_park, &[started(&no_park)]);
    let before_wrong = std::fs::read(ledger_path(&fx.root, &wrong_park)).expect("read");
    let before_no = std::fs::read(ledger_path(&fx.root, &no_park)).expect("read");

    let err = answer(
        &fx.state,
        wrong_park.as_str(),
        Some("park-9"),
        crate::factory::AnswerKind::Approve,
        None,
    )
    .expect_err("wrong park id");
    assert!(err.contains("park-9"), "{err}");
    let err = answer(
        &fx.state,
        no_park.as_str(),
        None,
        crate::factory::AnswerKind::Approve,
        None,
    )
    .expect_err("no open park");
    assert!(err.contains("no open park"), "{err}");
    let err = answer(
        &fx.state,
        "r20990101-000000-zzzz",
        None,
        crate::factory::AnswerKind::Approve,
        None,
    )
    .expect_err("unknown run");
    assert!(err.contains("no factory run"), "{err}");
    let long_note = "x".repeat(2001);
    let err = answer(
        &fx.state,
        wrong_park.as_str(),
        Some("park-1"),
        crate::factory::AnswerKind::Approve,
        Some(long_note),
    )
    .expect_err("2001-char note");
    assert!(err.contains("2000"), "{err}");

    assert_eq!(
        std::fs::read(ledger_path(&fx.root, &wrong_park)).expect("read"),
        before_wrong,
        "a refusal writes nothing"
    );
    assert_eq!(
        std::fs::read(ledger_path(&fx.root, &no_park)).expect("read"),
        before_no,
        "a refusal writes nothing"
    );
}

#[tokio::test]
async fn a_stop_finishes_a_live_run_after_its_step() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(SlowParkingRunner));
    let repos = tempfile::tempdir().expect("repos");
    let repo_dir = crate::daemon::factory::test_support::repo(repos.path(), "app", true);

    let outcome = start(&fx.state, &repo_dir, "milestones/M1").expect("start");
    let run = run_of(&outcome);
    let state = Arc::clone(&fx.state);
    let id = run.as_str().to_string();
    wait_until("the step is in flight", move || {
        events(&state, &RunId::parse(&id).expect("parse")).contains(&"step_intent".to_string())
    })
    .await;
    let message = stop(&fx.state, run.as_str()).expect("stop");
    assert!(message.contains("stops now"), "{message}");

    let state = Arc::clone(&fx.state);
    let id = run.as_str().to_string();
    wait_until("the run leaves the live map", move || {
        !state.factory.is_live(&id)
    })
    .await;

    let kinds = events(&fx.state, &run);
    assert_eq!(
        kinds.last(),
        Some(&"run_finished".to_string()),
        "the run finished: {kinds:?}"
    );
    assert_eq!(
        kinds,
        ["run_started", "step_intent", "step_outcome", "run_finished"],
        "the step finished, then the run; no park: {kinds:?}"
    );
    let records =
        crate::factory::read_ledger(&ledger_path(fx.state.factory.root(), &run)).expect("ledger");
    match records.last().expect("a record") {
        LedgerRecord::RunFinished { reason, .. } => {
            assert_eq!(*reason, FinishReason::Stopped);
        }
        other => panic!("wrong record: {other:?}"),
    }
    wait_until("the notice lands", || {
        fx.seen
            .lock()
            .expect("seen")
            .iter()
            .any(|n| n.name == "factory_finished")
    })
    .await;
}

#[tokio::test]
async fn a_shutdown_stop_leaves_the_run_resumable() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(SlowParkingRunner));
    let repos = tempfile::tempdir().expect("repos");
    let repo_dir = crate::daemon::factory::test_support::repo(repos.path(), "app", true);

    let outcome = start(&fx.state, &repo_dir, "milestones/M1").expect("start");
    let run = run_of(&outcome);
    let state = Arc::clone(&fx.state);
    let id = run.as_str().to_string();
    wait_until("the run's first intent lands", || {
        events(&state, &crate::factory::RunId::parse(&id).expect("parse"))
            .contains(&"step_intent".to_string())
    })
    .await;
    fx.state.factory.stop_all();

    let state = Arc::clone(&fx.state);
    let id = run.as_str().to_string();
    wait_until("the run leaves the live map", move || {
        !state.factory.is_live(&id)
    })
    .await;

    let kinds = events(&fx.state, &run);
    assert!(
        !kinds.contains(&"run_finished".to_string()),
        "the ledger gains no run_finished: {kinds:?}"
    );
    assert_eq!(
        kinds,
        ["run_started", "step_intent", "step_outcome"],
        "the step in flight finished and nothing ran after it: {kinds:?}"
    );
    // Still stopping: nothing starts again in this process.
    resume_eligible(&fx.state);
    assert!(
        !fx.state.factory.is_live(run.as_str()),
        "no resume during shutdown"
    );

    // The next daemon over the same root drives it again.
    let next = fixture_at(Arc::clone(&fx._dirs), 2, Arc::new(ParkingRunner));
    resume_eligible(&next.state);
    let state = Arc::clone(&next.state);
    let id = run.as_str().to_string();
    wait_until("the next daemon's run parks", move || {
        !state.factory.is_live(&id)
            && events(&state, &RunId::parse(&id).expect("parse"))
                .last()
                .is_some_and(|k| k == "parked")
    })
    .await;
}

#[tokio::test]
async fn a_stop_finishes_a_parked_or_queued_run() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(ParkingRunner));
    let parked_run = RunId::new(ts(), "aaaa");
    let queued = RunId::new(ts(), "bbbb");
    write_ledger(
        &fx.root,
        &parked_run,
        &[
            started(&parked_run),
            parked("park-1", ParkGate::Infra, "waiting"),
        ],
    );
    write_ledger(&fx.root, &queued, &[started(&queued)]);

    // Stopped first, before anything resumes: the direct write.
    let message = stop(&fx.state, queued.as_str()).expect("queued stop");
    assert!(message.contains(queued.as_str()), "{message}");
    assert!(!fx.state.factory.is_live(queued.as_str()));
    assert_eq!(
        events(&fx.state, &queued),
        ["run_started", "run_finished"],
        "the queued run finishes at once, with no answer"
    );

    let message = stop(&fx.state, parked_run.as_str()).expect("parked stop");
    assert!(message.contains(parked_run.as_str()), "{message}");
    let state = Arc::clone(&fx.state);
    let parked_id = parked_run.as_str().to_string();
    wait_until("the parked run finishes", move || {
        !state.factory.is_live(&parked_id)
            && events(
                &state,
                &crate::factory::RunId::parse(&parked_id).expect("parse"),
            )
            .last()
            .is_some_and(|k| k == "run_finished")
    })
    .await;
    let kinds = events(&fx.state, &parked_run);
    assert_eq!(kinds[2], "answered", "{kinds:?}");
    assert_eq!(*kinds.last().unwrap(), "run_finished", "{kinds:?}");

    let summaries = status(&fx.state, None).expect("status");
    assert_eq!(state_word(&summaries, parked_run.as_str()), "finished");
    assert_eq!(state_word(&summaries, queued.as_str()), "finished");

    let err = stop(&fx.state, parked_run.as_str()).expect_err("second stop");
    assert!(err.contains("already finished"), "{err}");
}

/// A run of `repo` that is parked at `gate`.
fn parked_in(fx: &Fixture, suffix: &str, repo: &Path, gate: ParkGate) -> RunId {
    let run = RunId::new(ts(), suffix);
    let mut first = started(&run);
    if let LedgerRecord::RunStarted { repo: at, .. } = &mut first {
        *at = repo.to_string_lossy().into_owned();
    }
    write_ledger(&fx.root, &run, &[first, parked("park-1", gate, "why")]);
    run
}

/// A stopped run writes its end in a task of its own.
async fn until_finished(fx: &Fixture, run: &RunId) {
    let word = || status(&fx.state, Some(run.as_str())).expect("status")[0].clone();
    wait_until("the end", || word().state_word == "finished").await;
}

#[tokio::test]
async fn a_projects_name_stands_for_its_unfinished_run() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(HangingRunner));
    let repos = tempfile::tempdir().expect("repos");
    let app = repos.path().canonicalize().expect("real").join("app");
    std::fs::create_dir(&app).expect("mkdir");
    crate::factory::projects::register(&fx.root, &app, None).expect("registered");
    let refused = answer(&fx.state, "app", None, AnswerKind::Approve, None);
    assert!(refused.expect_err("no run").contains("no unfinished run"));
    let refused = status(&fx.state, Some("app")).expect_err("no run");
    assert!(refused.contains("no run yet"), "{refused}");

    let old = parked_in(&fx, "aaaa", &app, ParkGate::Blocker);
    let said = stop(&fx.state, "app").expect("stopped");
    assert!(said.ends_with("the run ends"), "{said}");
    until_finished(&fx, &old).await;
    let run = parked_in(&fx, "bbbb", &app, ParkGate::Blocker);
    let other = parked_in(&fx, "cccc", Path::new("/elsewhere"), ParkGate::Blocker);
    let runs = status(&fx.state, Some("APP")).expect("the project's runs");
    let ids: Vec<_> = runs.iter().map(|r| r.run.as_str()).collect();
    assert_eq!(ids, [run.as_str(), old.as_str()]);
    assert!(runs.iter().all(|r| r.project == "app"));

    let said = answer(&fx.state, "app", None, AnswerKind::Approve, None).expect("answered");
    assert!(said.contains(run.as_str()), "{said}");
    assert!(fx.state.factory.is_live(run.as_str()));
    assert!(said.ends_with("the run is running"), "{said}");
    let refused = stop(&fx.state, "nope").expect_err("no such project");
    assert!(refused.contains("no factory run or project"), "{refused}");
    assert!(!fx.state.factory.is_live(other.as_str()));
    fx.state.factory.stop_all();
}

#[tokio::test]
async fn the_overview_has_every_project_and_the_run_that_counts() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(HangingRunner));
    let repos = tempfile::tempdir().expect("repos");
    let real = repos.path().canonicalize().expect("real");
    for name in ["app", "bare", "web"] {
        std::fs::create_dir(real.join(name)).expect("mkdir");
        crate::factory::projects::register(&fx.root, &real.join(name), None).expect("registered");
    }
    let waits = parked_in(&fx, "aaaa", &real.join("app"), ParkGate::Quota);
    let person = parked_in(&fx, "bbbb", &real.join("web"), ParkGate::Blocker);
    // Newer, and finished: the unfinished one still counts.
    let done = parked_in(&fx, "cccc", &real.join("app"), ParkGate::Blocker);
    stop(&fx.state, done.as_str()).expect("stopped");
    until_finished(&fx, &done).await;
    let stray = parked_in(&fx, "dddd", Path::new("/no/such/place"), ParkGate::Blocker);
    std::fs::remove_dir(real.join("bare")).expect("rmdir");

    let shown = super::overview(&fx.state).expect("the overview");
    let names: Vec<_> = shown.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["app", "bare", stray.as_str(), "web"]);
    let there: Vec<_> = shown.iter().map(|p| p.present).collect();
    assert_eq!(there, [true, false, false, true]);
    let run = |i: usize| shown[i].run.clone();
    assert_eq!(run(1), None);
    let quota = run(0).expect("a run");
    assert_eq!(quota.run, waits.as_str());
    let since = quota.since.expect("since when");
    assert_eq!(quota.retry_at, Some(since + 60));
    let blocked = run(3).expect("a run");
    assert_eq!(
        (blocked.run.as_str(), blocked.retry_at),
        (person.as_str(), None)
    );
}

#[tokio::test]
async fn a_run_at_work_says_which_step_and_since_when() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(HangingRunner));
    let run = RunId::new(ts(), "aaaa");
    write_ledger(&fx.root, &run, &[started(&run)]);
    let before = ts().timestamp();
    resume_eligible(&fx.state);
    let step = || status(&fx.state, Some(run.as_str())).expect("status")[0].clone();
    wait_until("the step", || step().step.is_some()).await;
    assert_eq!(step().step.as_deref(), Some("draft"));
    assert!((before..=ts().timestamp()).contains(&step().since.expect("since when")));
    assert_eq!(step().waits_for, None);
    assert_eq!(step().at_work, None, "its model said nothing yet");
    let dir = fx.root.join(run.as_str()).join("steps/p01-draft-1");
    std::fs::create_dir_all(&dir).expect("mkdir");
    let line = r#"{"turns": 7, "cost_usd": 0.5, "messages": []}"#;
    std::fs::write(dir.join("conversation.jsonl"), format!("{line}\n")).expect("write");
    let at = step().at_work.expect("at work");
    assert_eq!((at.turns, at.cost_usd), (7, 0.5));
    fx.state.factory.stop_all();
}

#[tokio::test]
async fn a_step_that_waits_for_a_sandbox_says_so() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(WaitingRunner));
    let run = RunId::parse("r20260102-030405-ab12").expect("run");
    write_ledger(&fx.root, &run, &[started(&run)]);
    let waits = || {
        status(&fx.state, None).expect("status")[0]
            .waits_for
            .clone()
    };
    assert_eq!(waits(), None, "no step is at work");
    resume_eligible(&fx.state);
    assert_eq!(waits().as_deref(), Some("a sandbox"));
    fx.state.factory.stop_all();
}

#[tokio::test]
async fn a_name_reaches_only_its_own_projects_run() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(HangingRunner));
    let repos = tempfile::tempdir().expect("repos");
    let real = repos.path().canonicalize().expect("real");
    for name in ["web", "app"] {
        std::fs::create_dir(real.join(name)).expect("mkdir");
        crate::factory::projects::register(&fx.root, &real.join(name), None).expect("registered");
    }
    // The other project's run is the older one, and waits for a person too.
    let other = parked_in(&fx, "aaaa", &real.join("web"), ParkGate::Blocker);
    let run = parked_in(&fx, "bbbb", &real.join("app"), ParkGate::Blocker);
    let others = || std::fs::read(ledger_path(&fx.root, &other)).expect("ledger");
    let before = others();
    let said = answer(&fx.state, "app", None, AnswerKind::Approve, None).expect("answered");
    assert!(said.contains(run.as_str()), "{said}");
    let said = stop(&fx.state, "app").expect("stopped");
    assert!(said.contains(run.as_str()), "{said}");
    assert_eq!(others(), before);
    assert!(!fx.state.factory.is_live(other.as_str()));
    fx.state.factory.stop_all();
}

#[tokio::test]
async fn the_bar_counts_the_unfinished_runs_and_the_ones_that_ask() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(HangingRunner));
    let counts = |runs, needs_you| crate::ipc::FactoryCounts { runs, needs_you };
    let factory = &fx.state.factory;
    assert_eq!(factory.counts(), counts(0, 0), "no directory yet");

    let repo = Path::new("/repo/app");
    let asks = parked_in(&fx, "aaaa", repo, ParkGate::Blocker);
    parked_in(&fx, "bbbb", repo, ParkGate::Quota);
    let over = RunId::new(ts(), "cccc");
    write_ledger(
        &fx.root,
        &over,
        &[
            started(&over),
            LedgerRecord::RunFinished {
                ts: ts(),
                reason: FinishReason::Finished,
            },
        ],
    );
    assert_eq!(factory.counts(), counts(2, 1));

    // A run that is driven has its answer, whatever its ledger says yet.
    let driven = LiveRun {
        ctl: Arc::new(crate::factory::driver::DriveControl::new(ts)),
        finish_on_stop: Arc::default(),
        _task: tokio::spawn(async {}),
    };
    factory.live_lock().insert(asks.to_string(), driven);
    assert_eq!(factory.counts(), counts(2, 0));
    factory.live_lock().remove(asks.as_str());

    // Pushed when it changes, and given to a chat that attaches.
    let pushed = Mutex::new(Vec::new());
    let push = |frame: &crate::ipc::Response| match frame {
        crate::ipc::Response::FactoryCounts(counts) => pushed.lock().expect("pushed").push(*counts),
        other => panic!("another frame: {other:?}"),
    };
    factory.push_counts(factory.counts(), push);
    factory.push_counts(factory.counts(), push);
    factory.greet_with_counts(push);
    assert_eq!(*pushed.lock().expect("pushed"), [counts(2, 1); 2]);

    // An answer sets the run going again, and a stop ends it.
    answer(&fx.state, asks.as_str(), None, AnswerKind::Approve, None).expect("answered");
    assert_eq!(factory.counts(), counts(2, 0));
    stop(&fx.state, asks.as_str()).expect("stopped");
    until_finished(&fx, &asks).await;
    assert_eq!(factory.counts(), counts(1, 0));
}

#[test]
fn an_unchanged_ledger_is_not_read_again() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(HangingRunner));
    let run = parked_in(&fx, "aaaa", Path::new("/repo/app"), ParkGate::Blocker);
    let ledger = ledger_path(&fx.root, &run);
    assert_eq!(fx.state.factory.counts().runs, 1);
    // Other bytes of the same length and time: what was read before stays.
    let meta = std::fs::metadata(&ledger).expect("metadata");
    let rewrite = |time| {
        std::fs::write(&ledger, vec![b'x'; meta.len() as usize]).expect("write");
        let file = std::fs::File::options()
            .write(true)
            .open(&ledger)
            .expect("open");
        file.set_modified(time).expect("the time");
    };
    let time = meta.modified().expect("time");
    rewrite(time);
    assert_eq!(fx.state.factory.counts().runs, 1);
    rewrite(time + Duration::from_secs(1));
    assert_eq!(fx.state.factory.counts().runs, 0, "no run in it now");
}

#[test]
fn a_ledger_that_could_not_be_read_is_tried_again() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(HangingRunner));
    let run = parked_in(&fx, "aaaa", Path::new("/repo/app"), ParkGate::Blocker);
    let ledger = ledger_path(&fx.root, &run);
    let good = std::fs::read(&ledger).expect("read");
    let time = std::fs::metadata(&ledger)
        .expect("metadata")
        .modified()
        .expect("time");
    // The length and the time stay, so that only the retry can find it.
    let put = |bytes: &[u8]| {
        std::fs::write(&ledger, bytes).expect("write");
        let file = std::fs::File::options()
            .write(true)
            .open(&ledger)
            .expect("open");
        file.set_modified(time).expect("the time");
    };
    put(&vec![0xff; good.len()]);
    assert_eq!(fx.state.factory.counts().runs, 0);
    put(&good);
    assert_eq!(fx.state.factory.counts().needs_you, 1);
}

#[tokio::test]
async fn a_projects_page_has_its_question_and_its_other_runs() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(ParkingRunner));
    let repo = tempfile::tempdir().expect("repo");
    let earlier = parked_in(&fx, "aaaa", repo.path(), ParkGate::Blocker);
    stop(&fx.state, earlier.as_str()).expect("stopped");
    until_finished(&fx, &earlier).await;
    let run = parked_in(&fx, "bbbb", repo.path(), ParkGate::Blocker);
    let elsewhere = tempfile::tempdir().expect("repo");
    parked_in(&fx, "cccc", elsewhere.path(), ParkGate::Blocker);
    let projects = super::overview(&fx.state).expect("projects");
    let own = projects.iter().find(|p| Path::new(&p.repo) == repo.path());
    let name = &own.expect("the project").name;

    let page = super::view(&fx.state, &name.to_uppercase()).expect("a page");
    assert_eq!(
        page.project.run.as_ref().map(|r| r.run.as_str()),
        Some(run.as_str())
    );
    assert_eq!(
        page.history.last().map(|s| s.what.as_str()),
        Some("the run")
    );
    let ask = page.ask.expect("a question");
    assert_eq!(ask.approve, "the architect writes phase 1");
    assert!(ask.stop.starts_with("the run ends"), "{}", ask.stop);
    let others: Vec<&str> = page.others.iter().map(|r| r.run.as_str()).collect();
    assert_eq!(others, [earlier.as_str()]);

    // By its id, an earlier run has a page of its own.
    let page = super::view(&fx.state, earlier.as_str()).expect("a page");
    assert_eq!(page.project.name, *name);
    assert_eq!(page.project.run.expect("a run").run, earlier.as_str());
    assert_eq!(page.ask, None, "a finished run asks nothing");
    assert!(super::view(&fx.state, "nope").is_err());
}

/// A run that goes on has its answer, though its ledger may not say so yet.
#[tokio::test]
async fn a_live_runs_page_asks_nothing() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(HangingRunner));
    let repo = tempfile::tempdir().expect("repo");
    let run = parked_in(&fx, "aaaa", repo.path(), ParkGate::Blocker);
    let live = LiveRun {
        ctl: Arc::new(crate::factory::driver::DriveControl::new(ts)),
        finish_on_stop: Arc::default(),
        _task: tokio::spawn(async {}),
    };
    fx.state.factory.live_lock().insert(run.to_string(), live);
    assert_eq!(
        super::view(&fx.state, run.as_str()).expect("a page").ask,
        None
    );
}

#[tokio::test]
async fn a_page_has_the_newest_steps_of_a_long_run() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(ParkingRunner));
    let run = RunId::new(ts(), "aaaa");
    let mut records = vec![started(&run)];
    for n in 1..=250 {
        let step = format!("p01-draft-{n}");
        records.push(LedgerRecord::StepIntent {
            ts: ts(),
            step: step.clone(),
            phase: 1,
            kind: StepKind::Draft,
        });
        records.push(LedgerRecord::StepOutcome {
            ts: ts(),
            step,
            cost_usd: f64::from(n),
            result: OutcomeResult::Refined,
            facts: None,
        });
    }
    write_ledger(&fx.root, &run, &records);
    let history = super::view(&fx.state, run.as_str())
        .expect("a page")
        .history;
    assert_eq!(history.len(), 200);
    assert_eq!(history.last().map(|step| step.cost_usd), Some(250.0));
}

/// What the page says of a park follows what the run's directory holds.
#[tokio::test]
async fn a_page_has_the_goal_the_phases_and_the_executors_words() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(ParkingRunner));
    let run = RunId::new(ts(), "aaaa");
    let mut first = started(&run);
    if let LedgerRecord::RunStarted { goal, .. } = &mut first {
        *goal = Some("sell postgres://bob:hunter2pw@db/x".to_string());
    }
    let mut records = vec![first];
    let mut step = |step: &str, kind, result| {
        records.push(LedgerRecord::StepIntent {
            ts: ts(),
            step: step.to_string(),
            phase: 1,
            kind,
        });
        records.push(LedgerRecord::StepOutcome {
            ts: ts(),
            step: step.to_string(),
            cost_usd: 1.0,
            result,
            facts: None,
        });
    };
    let drafted = OutcomeResult::Drafted {
        phase_id: "phase-01".to_string(),
        doc: "docs/phase-01.md".to_string(),
    };
    step("p01-draft-1", StepKind::Draft, drafted);
    let failed = OutcomeResult::Dispatched {
        status: crate::factory::ledger::DispatchStatus::HardFail,
    };
    step("p01-dispatch-1", StepKind::Dispatch, failed);
    records.push(parked("park-1", ParkGate::Blocker, "why"));
    write_ledger(&fx.root, &run, &records);
    let dir = fx.root.join(run.as_str()).join("steps/p01-dispatch-1");
    std::fs::create_dir_all(&dir).expect("mkdir");
    let said = r#"{"status": "hard_fail", "briefing": "it broke"}"#;
    std::fs::write(dir.join("executor.json"), said).expect("write");

    let page = super::view(&fx.state, run.as_str()).expect("a page");
    let goal = page.goal.expect("a goal");
    assert!(
        goal.starts_with("sell ") && !goal.contains("hunter2pw"),
        "{goal}"
    );
    let phases: Vec<&str> = page.phases.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(phases, ["phase-01"]);
    let evidence = page.ask.expect("a question").evidence;
    assert!(evidence[0].text.contains("it broke"), "{evidence:?}");
}

#[tokio::test]
async fn a_page_has_twenty_other_runs() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(ParkingRunner));
    let repo = tempfile::tempdir().expect("repo");
    let runs: Vec<RunId> = (0..25)
        .map(|n| parked_in(&fx, &format!("aa{n:02}"), repo.path(), ParkGate::Blocker))
        .collect();
    let page = super::view(&fx.state, runs[24].as_str()).expect("a page");
    let others: Vec<&str> = page.others.iter().map(|r| r.run.as_str()).collect();
    let newest: Vec<&str> = runs[4..24].iter().rev().map(RunId::as_str).collect();
    assert_eq!(others, newest);
}

/// A rejected change that a draft undid, and then stopped.
#[tokio::test]
async fn a_page_knows_which_changes_are_undone() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(ParkingRunner));
    let run = RunId::new(ts(), "aaaa");
    let proposed = OutcomeResult::Proposed {
        gate: ParkGate::Dependency,
        detail: "why".to_string(),
        start: "abc".to_string(),
        outcome: Box::new(OutcomeResult::Refined),
    };
    let step = "p01-draft-1".to_string();
    let records = [
        started(&run),
        LedgerRecord::StepIntent {
            ts: ts(),
            step: step.clone(),
            phase: 1,
            kind: StepKind::Draft,
        },
        LedgerRecord::StepOutcome {
            ts: ts(),
            step,
            cost_usd: 1.0,
            result: proposed,
            facts: None,
        },
        parked("park-1", ParkGate::Dependency, "why"),
        LedgerRecord::Answered {
            ts: ts(),
            park: "park-1".to_string(),
            answer: AnswerKind::Reject,
            note: None,
        },
        parked("park-2", ParkGate::Blocker, "why"),
    ];
    write_ledger(&fx.root, &run, &records);
    let approve = || {
        let page = super::view(&fx.state, run.as_str()).expect("a page");
        page.ask.expect("a question").approve
    };
    assert!(approve().contains("is undone"), "{}", approve());
    let undone = fx.root.join(run.as_str()).join("undone.json");
    std::fs::write(&undone, r#"["p01-draft-1"]"#).expect("write");
    assert!(!approve().contains("undone"), "{}", approve());
    std::fs::write(&undone, "[").expect("write");
    assert!(approve().starts_with("the run asks again"), "{}", approve());
}

#[tokio::test]
async fn a_page_names_the_worktree_while_it_is_there() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(HangingRunner));
    let run = RunId::new(ts(), "aaaa");
    write_ledger(&fx.root, &run, &[started(&run)]);
    let page = || crate::daemon::factory::control::view(&fx.state, run.as_str()).expect("the page");
    assert_eq!(page().worktree, None);
    let root = fx
        .state
        .config
        .current()
        .factory
        .workspace_root_against(&crate::daemon::factory::home_dir());
    let at = crate::factory::workspace::run_worktree_path(
        &root,
        std::path::Path::new(&page().project.repo),
        run.as_str(),
    );
    std::fs::create_dir_all(&at).expect("mkdir");
    assert_eq!(page().worktree, Some(at.display().to_string()));
}
