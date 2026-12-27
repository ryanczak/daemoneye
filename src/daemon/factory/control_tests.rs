//! The run-control tests: status, answer and stop, against hand-written
//! ledgers, a temp repo and the same runner fixtures 06a's tests use.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;

use super::{answer, status, stop};
use crate::config::Config;
use crate::daemon::DaemonState;
use crate::daemon::factory::{Notice, StartOutcome, resume_eligible, start};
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
    assert!(message.contains("current step"), "{message}");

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
