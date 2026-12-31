//! The self-resume tests: a quota park resumes itself after its backoff,
//! a person's answer wins over the timer, all against hand-written ledgers
//! and tokio's paused clock.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;

use super::{Notice, arm_parked};
use crate::config::Config;
use crate::daemon::DaemonState;
use crate::factory::RunState;
use crate::factory::driver::{StepReport, StepRunner};
use crate::factory::state::{Action, StepRef};
use crate::factory::{LedgerRecord, OutcomeResult, ParkGate, RunId, StepKind, append, ledger_path};

/// Parks every step as `quota`, so a resumed run parks again.
struct QuotaRunner;

#[async_trait]
impl StepRunner for QuotaRunner {
    async fn run(&self, _s: &RunState, _step: &StepRef, _note: Option<&str>) -> StepReport {
        StepReport {
            cost_usd: 0.0,
            result: OutcomeResult::Park {
                gate: ParkGate::Quota,
                detail: "rate limited again".to_string(),
            },
            facts: None,
        }
    }
}

struct Fixture {
    state: Arc<DaemonState>,
    root: std::path::PathBuf,
    seen: Arc<Mutex<Vec<Notice>>>,
}

fn fixture(runner: Arc<dyn StepRunner + Send + Sync>) -> Fixture {
    let root_dir = tempfile::tempdir().expect("root");
    let workspace = tempfile::tempdir().expect("workspace");
    let mut config = Config::default();
    config.factory.executor.allow_host = true;
    config.factory.max_concurrent_runs = 2;
    config.factory.workspace_root = workspace.path().to_string_lossy().into_owned();
    let mut state = DaemonState::new_for_test(config);
    Arc::get_mut(&mut state)
        .expect("the only reference")
        .factory
        .replace(root_dir.path().join("factory"), runner);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    state.bus.subscribe_inline(
        "factory-resume-test",
        crate::bus::Filter {
            sources: vec![crate::bus::Source::Factory],
            ..crate::bus::Filter::default()
        },
        move |n| sink.lock().expect("seen").push(n.clone()),
    );
    Fixture {
        state,
        root: root_dir.path().join("factory"),
        seen,
    }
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

#[tokio::test(start_paused = true)]
async fn a_quota_park_resumes_itself_after_the_backoff() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(QuotaRunner));
    let run = RunId::new(ts(), "aaaa");
    for record in [
        started(&run),
        parked("park-1", ParkGate::Quota, "rate limited"),
    ] {
        append(&ledger_path(&fx.root, &run), &record).expect("append");
    }
    arm_parked(&fx.state);

    // Each 1 s sleep lets tokio's paused clock jump ahead, so 90 sleeps
    // cover the 60 s backoff and the retry park that follows.
    for _ in 0..90 {
        let kinds = events(&fx.state, &run);
        let parked_count = kinds.iter().filter(|k| *k == "parked").count();
        if parked_count >= 2 && kinds.contains(&"resumed".to_string()) {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let kinds = events(&fx.state, &run);
    assert!(
        kinds.contains(&"resumed".to_string()),
        "the ledger gained resumed: {kinds:?}"
    );
    assert!(
        kinds.iter().filter(|k| *k == "parked").count() >= 2,
        "the run parked again after the resume: {kinds:?}"
    );
    assert!(
        kinds.contains(&"step_intent".to_string()),
        "the resume redrove the run: {kinds:?}"
    );

    let seen = fx.seen.lock().expect("seen");
    let names: Vec<&str> = seen.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(
        names.iter().filter(|n| **n == "factory_retry").count(),
        1,
        "the second park published one retry notice: {names:?}"
    );
    assert_eq!(
        names.iter().filter(|n| **n == "factory_park").count(),
        0,
        "a later park in the streak never notifies the chat: {names:?}"
    );
    let retry = seen
        .iter()
        .find(|n| n.name == "factory_retry")
        .expect("retry notice");
    assert_eq!(
        retry.labels.get("park").map(String::as_str),
        Some("park-2"),
        "the retry notice names the streak's second park"
    );
    fx.state.factory.stop_all();
}

#[tokio::test(start_paused = true)]
async fn a_person_answer_beats_the_timer() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(Arc::new(QuotaRunner));
    let run = RunId::new(ts(), "aaaa");
    for record in [
        started(&run),
        parked("park-1", ParkGate::Quota, "rate limited"),
    ] {
        append(&ledger_path(&fx.root, &run), &record).expect("append");
    }
    arm_parked(&fx.state);

    // A person stops the park before the backoff ends.
    super::control::stop(&fx.state, run.as_str()).expect("stop");

    // The backoff elapses on the paused clock before the run's task drains
    // the stop; the timer must still not fire.
    for _ in 0..90 {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }

    let kinds = events(&fx.state, &run);
    assert_eq!(
        kinds.last(),
        Some(&"run_finished".to_string()),
        "the person's stop finished the run: {kinds:?}"
    );
    assert!(
        !kinds.contains(&"resumed".to_string()),
        "the timer never fired: {kinds:?}"
    );
    let stopped = kinds.iter().filter(|k| *k == "parked").count();
    assert_eq!(stopped, 1, "the run stayed parked: {kinds:?}");
    let finished = kinds.iter().filter(|k| *k == "run_finished").count();
    assert_eq!(finished, 1, "the run ends run_finished: {kinds:?}");
    fx.state.factory.stop_all();
}
