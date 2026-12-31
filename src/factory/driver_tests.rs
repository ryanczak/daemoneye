//! The drive loop over the ledger: fold, ask `next_action`, run the step
//! through a runner, write the outcome. The runner is a trait the real
//! roles/executor/gates implement in later phases; here it is faked.

use crate::factory::facts::StepFacts;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use async_trait::async_trait;
use chrono::{DateTime, TimeZone, Utc};

use crate::factory::ledger::{
    DispatchStatus, LedgerRecord, OutcomeResult, ParkGate, ReviewVerdict, StepKind, read_ledger,
};
use crate::factory::state::{Limits, RunState};
use crate::factory::{RunId, ledger_path, run_dir};

/// One scripted step outcome, used once, in order among its kind.
struct Script {
    kind: StepKind,
    result: OutcomeResult,
}

/// The fake runner: scripted results by step kind, per-step `run` and
/// `reconcile` call counts, and a step whose `run` never returns (the crash).
/// Never a static: the test owns the counts map through the runner itself.
struct FakeRunner {
    script: Mutex<Vec<Script>>,
    runs: Mutex<BTreeMap<String, u32>>,
    /// The note each `run` was given, in order.
    notes: Mutex<Vec<Option<String>>>,
    reconciles: Mutex<BTreeMap<String, u32>>,
    hang_step: Option<String>,
    /// What `reconcile` reports for an open step: `None` runs it again.
    reconcile_reports: BTreeMap<String, OutcomeResult>,
}

impl FakeRunner {
    fn new(script: Vec<(StepKind, OutcomeResult)>) -> FakeRunner {
        FakeRunner {
            script: Mutex::new(
                script
                    .into_iter()
                    .map(|(kind, result)| Script { kind, result })
                    .collect(),
            ),
            runs: Mutex::new(BTreeMap::new()),
            notes: Mutex::new(Vec::new()),
            reconciles: Mutex::new(BTreeMap::new()),
            hang_step: None,
            reconcile_reports: BTreeMap::new(),
        }
    }

    fn hang_on(mut self, step_kind: StepKind) -> FakeRunner {
        self.hang_step = Some(step_kind_name(step_kind).to_string());
        self
    }

    fn reconcile_reports(mut self, kind: StepKind, result: OutcomeResult) -> FakeRunner {
        self.reconcile_reports
            .insert(step_kind_name(kind).to_string(), result);
        self
    }

    fn runs_of(&self, step: &str) -> u32 {
        self.runs
            .lock()
            .expect("runs map")
            .get(step)
            .copied()
            .unwrap_or(0)
    }

    fn reconciles_of(&self, step: &str) -> u32 {
        self.reconciles
            .lock()
            .expect("reconciles map")
            .get(step)
            .copied()
            .unwrap_or(0)
    }
}

fn step_kind_name(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Scope => "scope",
        StepKind::Draft => "draft",
        StepKind::Dispatch => "dispatch",
        StepKind::Gates => "gates",
        StepKind::Review => "review",
        StepKind::Escalate => "escalate",
        StepKind::Takeover => "takeover",
    }
}

#[async_trait]
impl crate::factory::driver::StepRunner for FakeRunner {
    async fn run(
        &self,
        _state: &RunState,
        step: &crate::factory::StepRef,
        note: Option<&str>,
    ) -> crate::factory::driver::StepReport {
        self.notes
            .lock()
            .expect("notes")
            .push(note.map(str::to_string));
        *self
            .runs
            .lock()
            .expect("runs map")
            .entry(step.step.clone())
            .or_insert(0) += 1;
        if self.hang_step.as_deref() == Some(step_kind_name(step.kind)) {
            std::future::pending::<()>().await;
        }
        // Each scripted result is used once, in order, per kind.
        let mut script = self.script.lock().expect("script");
        let result = script
            .iter()
            .position(|s| s.kind == step.kind)
            .map(|i| script.remove(i).result)
            .unwrap_or(OutcomeResult::Error {
                detail: format!("no script for {}", step_kind_name(step.kind)),
            });
        crate::factory::driver::StepReport {
            cost_usd: 0.05,
            result,
            facts: ended_as("run"),
        }
    }

    async fn reconcile(
        &self,
        state: &RunState,
        step: &crate::factory::StepRef,
    ) -> Option<crate::factory::driver::StepReport> {
        *self
            .reconciles
            .lock()
            .expect("reconciles map")
            .entry(step.step.clone())
            .or_insert(0) += 1;
        let result = self
            .reconcile_reports
            .get(step_kind_name(step.kind))
            .cloned();
        result.map(|result| {
            let _ = state;
            crate::factory::driver::StepReport {
                cost_usd: 0.0,
                result,
                facts: ended_as("kept"),
            }
        })
    }
}

fn ended_as(ended: &str) -> Option<Box<StepFacts>> {
    Some(Box::new(StepFacts {
        ended: Some(ended.into()),
        ..StepFacts::default()
    }))
}

/// How the steps of the ledger at `path` ended, as their facts say.
fn ends(path: &Path) -> Vec<String> {
    let records = read_ledger(path).expect("the ledger").into_iter();
    let ended = records.filter_map(|record| match record {
        LedgerRecord::StepOutcome { facts, .. } => facts?.ended,
        _ => None,
    });
    ended.collect()
}

/// The drive clock: pinned, so every record lands at the same instant.
fn pinned() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 27, 10, 0, 0).unwrap()
}

fn limits() -> Limits {
    Limits {
        max_assists: 3,
        cost_cap_usd: None,
    }
}

fn scratch() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().to_path_buf();
    (dir, root)
}

fn facts() -> crate::factory::driver::RunFacts {
    crate::factory::driver::RunFacts {
        repo: "M54-repo".into(),
        milestone: "M54".into(),
        branch: "factory/m54".into(),
        base_sha: "abc123".into(),
        goal: None,
    }
}

fn new_run(root: &Path) -> RunId {
    crate::factory::driver::start_run_at(root, &facts(), pinned(), "ab12").expect("start_run")
}

fn records(path: &Path) -> Vec<LedgerRecord> {
    read_ledger(path).expect("read ledger")
}

fn count_events(path: &Path, event: &str) -> usize {
    let text = std::fs::read_to_string(path).expect("ledger text");
    text.lines()
        .filter(|line| {
            serde_json::from_str::<serde_json::Value>(line)
                .ok()
                .is_some_and(|v| v["event"] == event)
        })
        .count()
}

fn count_for(path: &Path, event: &str, step: &str) -> usize {
    let text = std::fs::read_to_string(path).expect("ledger text");
    text.lines()
        .filter(|line| {
            serde_json::from_str::<serde_json::Value>(line)
                .ok()
                .is_some_and(|v| v["event"] == event && v["step"] == step)
        })
        .count()
}

/// The rest of a phase after its dispatch, ending at the boundary park.
fn after_dispatch() -> Vec<(StepKind, OutcomeResult)> {
    vec![
        (
            StepKind::Gates,
            OutcomeResult::Gates {
                passed: true,
                summary: "gates".into(),
            },
        ),
        (
            StepKind::Review,
            OutcomeResult::Reviewed {
                verdict: ReviewVerdict::Approved,
                commit: Some("deadbeef".into()),
            },
        ),
        (StepKind::Draft, OutcomeResult::MilestoneComplete),
    ]
}

async fn drive_ok<R: crate::factory::driver::StepRunner + Sync>(
    root: &Path,
    run: &RunId,
    runner: &R,
) -> crate::factory::driver::DriveEnd {
    let ctl = crate::factory::driver::DriveControl::new(pinned);
    match crate::factory::driver::drive(&ledger_path(root, run), &limits(), runner, &ctl).await {
        Ok(end) => end,
        Err(e) => panic!("drive failed: {e}"),
    }
}

#[tokio::test]
async fn a_run_drives_to_the_boundary_park() {
    let (_tmp, root) = scratch();
    let run = new_run(&root);
    let path = ledger_path(&root, &run);
    let runner = FakeRunner::new(vec![
        (
            StepKind::Draft,
            OutcomeResult::Drafted {
                phase_id: "phase-04".into(),
                doc: "doc".into(),
            },
        ),
        (
            StepKind::Dispatch,
            OutcomeResult::Dispatched {
                status: DispatchStatus::Complete,
            },
        ),
        (
            StepKind::Gates,
            OutcomeResult::Gates {
                passed: true,
                summary: "gates".into(),
            },
        ),
        (
            StepKind::Review,
            OutcomeResult::Reviewed {
                verdict: crate::factory::ledger::ReviewVerdict::Approved,
                commit: Some("deadbeef".into()),
            },
        ),
        (StepKind::Draft, OutcomeResult::MilestoneComplete),
    ]);
    let end = drive_ok(&root, &run, &runner).await;
    match end {
        crate::factory::driver::DriveEnd::Parked { park, gate } => {
            assert_eq!(park, "park-1");
            assert_eq!(gate, ParkGate::Boundary);
        }
        other => panic!("expected Parked, got {other:?}"),
    }
    let recs = records(&path);
    let events: Vec<&str> = recs
        .iter()
        .map(|r| match r {
            LedgerRecord::RunStarted { .. } => "run_started",
            LedgerRecord::StepIntent { .. } => "step_intent",
            LedgerRecord::StepOutcome { .. } => "step_outcome",
            LedgerRecord::Parked { .. } => "parked",
            LedgerRecord::Answered { .. } => "answered",
            LedgerRecord::Resumed { .. } => "resumed",
            LedgerRecord::RunFinished { .. } => "run_finished",
        })
        .collect();
    assert_eq!(
        events,
        vec![
            "run_started",
            "step_intent",
            "step_outcome",
            "step_intent",
            "step_outcome",
            "step_intent",
            "step_outcome",
            "step_intent",
            "step_outcome",
            "step_intent",
            "step_outcome",
            "parked"
        ],
        "the ledger's shape: five intents and outcomes, then the park"
    );
    match recs.last().expect("parked record") {
        LedgerRecord::Parked { park, gate, .. } => {
            assert_eq!(park, "park-1");
            assert_eq!(gate, &ParkGate::Boundary);
        }
        other => panic!("expected parked, got {other:?}"),
    }
}

#[tokio::test]
async fn a_crash_mid_step_is_reconciled_without_rerunning_finished_steps() {
    let (_tmp, root) = scratch();
    let run = new_run(&root);
    let path = ledger_path(&root, &run);
    let crash = FakeRunner::new(vec![
        (
            StepKind::Draft,
            OutcomeResult::Drafted {
                phase_id: "p".into(),
                doc: "d".into(),
            },
        ),
        (
            StepKind::Dispatch,
            OutcomeResult::Dispatched {
                status: DispatchStatus::Complete,
            },
        ),
    ])
    .hang_on(StepKind::Dispatch);
    let ctl = crate::factory::driver::DriveControl::new(pinned);
    let hung = tokio::time::timeout(
        std::time::Duration::from_millis(50),
        crate::factory::driver::drive(&path, &limits(), &crash, &ctl),
    )
    .await;
    assert!(
        hung.is_err(),
        "the hanging drive times out, leaving the intent open"
    );

    // After the crash the fold shows one draft done and the dispatch open.
    let state = crate::factory::state::fold(&records(&path)).expect("fold");
    assert!(
        state.open_step.is_some(),
        "the dispatch intent is open after the timeout drop"
    );

    let resume = FakeRunner::new(after_dispatch()).reconcile_reports(
        StepKind::Dispatch,
        OutcomeResult::Dispatched {
            status: DispatchStatus::Complete,
        },
    );
    let end = drive_ok(&root, &run, &resume).await;
    assert_eq!(
        ends(&path)[..3],
        ["run", "kept", "run"],
        "each keeps its facts"
    );
    assert!(
        matches!(
            end,
            crate::factory::driver::DriveEnd::Parked {
                gate: ParkGate::Boundary,
                ..
            }
        ),
        "the phase finishes after the reconcile: {end:?}"
    );
    assert_eq!(crash.runs_of("p01-draft-1"), 1, "the draft ran once");
    assert_eq!(crash.runs_of("p01-dispatch-1"), 1, "the dispatch ran once");
    assert_eq!(resume.runs_of("p01-draft-1"), 0, "the draft never reruns");
    assert_eq!(
        resume.runs_of("p01-dispatch-1"),
        0,
        "the dispatch's run never reruns"
    );
    assert_eq!(
        resume.reconciles_of("p01-dispatch-1"),
        1,
        "the open step is reconciled once"
    );
    assert_eq!(
        count_for(&path, "step_intent", "p01-dispatch-1"),
        1,
        "exactly one intent for the dispatch"
    );
    assert_eq!(
        count_events(&path, "step_intent"),
        count_events(&path, "step_outcome"),
        "every intent has one outcome"
    );
}

#[tokio::test]
async fn an_open_step_with_no_artifact_runs_again() {
    let (_tmp, root) = scratch();
    let run = new_run(&root);
    let path = ledger_path(&root, &run);
    let crash = FakeRunner::new(vec![
        (
            StepKind::Draft,
            OutcomeResult::Drafted {
                phase_id: "p".into(),
                doc: "d".into(),
            },
        ),
        (
            StepKind::Dispatch,
            OutcomeResult::Dispatched {
                status: DispatchStatus::Complete,
            },
        ),
    ])
    .hang_on(StepKind::Dispatch);
    let ctl = crate::factory::driver::DriveControl::new(pinned);
    let hung = tokio::time::timeout(
        std::time::Duration::from_millis(50),
        crate::factory::driver::drive(&path, &limits(), &crash, &ctl),
    )
    .await;
    assert!(hung.is_err(), "the hanging drive times out");

    // No artifact: reconcile reports nothing, the step runs again.
    let mut script = vec![(
        StepKind::Dispatch,
        OutcomeResult::Dispatched {
            status: DispatchStatus::Complete,
        },
    )];
    script.extend(after_dispatch());
    let resume = FakeRunner::new(script);
    let end = drive_ok(&root, &run, &resume).await;
    assert!(ends(&path).len() > 2 && ends(&path).iter().all(|end| end == "run"));
    assert!(
        matches!(
            end,
            crate::factory::driver::DriveEnd::Parked {
                gate: ParkGate::Boundary,
                ..
            }
        ),
        "the phase finishes after the rerun: {end:?}"
    );
    assert_eq!(crash.runs_of("p01-dispatch-1"), 1, "the first run hung");
    assert_eq!(
        resume.runs_of("p01-dispatch-1"),
        1,
        "the dispatch runs again"
    );
    assert_eq!(
        resume.reconciles_of("p01-dispatch-1"),
        1,
        "reconcile was asked"
    );
    assert_eq!(
        count_for(&path, "step_intent", "p01-dispatch-1"),
        1,
        "no second intent"
    );
    assert_eq!(
        count_for(&path, "step_outcome", "p01-dispatch-1"),
        1,
        "one outcome"
    );
}

#[tokio::test]
async fn a_torn_tail_is_repaired_before_appending() {
    let (_tmp, root) = scratch();
    let run = new_run(&root);
    let path = ledger_path(&root, &run);
    // A complete ledger plus a torn last line: half a record.
    {
        let text = std::fs::read_to_string(&path).expect("ledger");
        std::fs::write(&path, format!("{text}{{\"event\":\"step_inten")).expect("torn tail");
    }
    let runner = FakeRunner::new(vec![(
        StepKind::Draft,
        OutcomeResult::Drafted {
            phase_id: "p".into(),
            doc: "d".into(),
        },
    )]);
    let end = drive_ok(&root, &run, &runner).await;
    assert!(
        matches!(end, crate::factory::driver::DriveEnd::Parked { .. }),
        "the repaired run drives on to the infra park its unscripted dispatch gives: {end:?}"
    );
    let text = std::fs::read_to_string(&path).expect("ledger");
    for (i, line) in text.lines().enumerate() {
        serde_json::from_str::<serde_json::Value>(line)
            .unwrap_or_else(|e| panic!("line {i} does not parse: {e}: {line:?}"));
    }
}

#[tokio::test]
async fn a_stop_request_ends_the_drive_without_writing() {
    let (_tmp, root) = scratch();
    let run = new_run(&root);
    let path = ledger_path(&root, &run);
    let before = std::fs::read(&path).expect("ledger bytes");
    let runner = FakeRunner::new(vec![(StepKind::Draft, OutcomeResult::MilestoneComplete)]);
    let ctl = crate::factory::driver::DriveControl::new(pinned);
    ctl.stop();
    let end = crate::factory::driver::drive(&path, &limits(), &runner, &ctl)
        .await
        .expect("drive with the stop flag set");
    assert_eq!(
        end,
        crate::factory::driver::DriveEnd::Stopped,
        "the drive stops"
    );
    assert_eq!(
        std::fs::read(&path).expect("after"),
        before,
        "the ledger is byte for byte unchanged"
    );
}

#[tokio::test]
async fn a_parked_run_waits_and_resumes_after_an_answer() {
    let (_tmp, root) = scratch();
    let run = new_run(&root);
    let path = ledger_path(&root, &run);
    // Drive a milestone-complete run to its boundary park.
    let parker = FakeRunner::new(vec![(StepKind::Draft, OutcomeResult::MilestoneComplete)]);
    let end = drive_ok(&root, &run, &parker).await;
    match end {
        crate::factory::driver::DriveEnd::Parked { gate, .. } => {
            assert_eq!(gate, ParkGate::Boundary)
        }
        other => panic!("expected Parked, got {other:?}"),
    }
    let parked_len = std::fs::metadata(&path).expect("size").len();

    // Driving again waits, writing nothing.
    let waiter = FakeRunner::new(vec![]);
    let ctl = crate::factory::driver::DriveControl::new(pinned);
    let end = crate::factory::driver::drive(&path, &limits(), &waiter, &ctl)
        .await
        .expect("drive");
    assert_eq!(
        end,
        crate::factory::driver::DriveEnd::Parked {
            park: "park-1".into(),
            gate: ParkGate::Boundary
        },
        "an open park waits"
    );
    assert_eq!(
        std::fs::metadata(&path).expect("size").len(),
        parked_len,
        "the wait wrote nothing"
    );

    // An answered approve resumes the park's step — here the finish.
    let recs = records(&path);
    let resume = match &recs[recs.len() - 1] {
        LedgerRecord::Parked { resume, .. } => resume.clone(),
        other => panic!("expected parked, got {other:?}"),
    };
    super::append(
        &path,
        &LedgerRecord::Answered {
            ts: pinned(),
            park: "park-1".into(),
            answer: crate::factory::ledger::AnswerKind::Approve,
            note: None,
        },
    )
    .expect("append the answer");
    let finisher = FakeRunner::new(vec![]);
    let end = drive_ok(&root, &run, &finisher).await;
    assert_eq!(
        end,
        crate::factory::driver::DriveEnd::Finished(crate::factory::ledger::FinishReason::Finished),
        "the resumed action runs"
    );
    let recs = records(&path);
    match recs.last().expect("run_finished") {
        LedgerRecord::RunFinished { reason, .. } => {
            assert_eq!(reason, &crate::factory::ledger::FinishReason::Finished)
        }
        other => panic!("expected run_finished, got {other:?}"),
    }
    let _ = resume;
}

#[tokio::test]
async fn start_run_refuses_an_existing_directory() {
    let (_tmp, root) = scratch();
    let run = crate::factory::driver::start_run_at(&root, &facts(), pinned(), "cd34")
        .expect("first start_run");
    let path = ledger_path(&root, &run);
    let recs = records(&path);
    assert_eq!(recs.len(), 1, "the new ledger holds one record");
    match &recs[0] {
        LedgerRecord::RunStarted {
            repo,
            milestone,
            branch,
            base_sha,
            goal: None,
            ..
        } => {
            assert_eq!(repo, "M54-repo");
            assert_eq!(milestone, "M54");
            assert_eq!(branch, "factory/m54");
            assert_eq!(base_sha, "abc123");
        }
        other => panic!("expected run_started, got {other:?}"),
    }
    let again = crate::factory::driver::start_run_at(&root, &facts(), pinned(), "cd34");
    assert!(
        again.is_err(),
        "the same instant and suffix is refused: {again:?}"
    );
    assert!(run_dir(&root, &run).join("ledger.jsonl").exists());
}

#[tokio::test]
async fn a_step_run_again_after_a_crash_gets_its_note() {
    let (_tmp, root) = scratch();
    let run = new_run(&root);
    let path = ledger_path(&root, &run);
    let blocked = FakeRunner::new(vec![(
        StepKind::Draft,
        OutcomeResult::Park {
            gate: ParkGate::Blocker,
            detail: "stuck".into(),
        },
    )]);
    drive_ok(&root, &run, &blocked).await;
    crate::factory::append(
        &path,
        &LedgerRecord::Answered {
            ts: pinned(),
            park: "park-1".into(),
            answer: crate::factory::AnswerKind::Reject,
            note: Some("split it".into()),
        },
    )
    .expect("the answer");
    crate::factory::append(
        &path,
        &LedgerRecord::StepIntent {
            ts: pinned(),
            step: "p01-draft-2".into(),
            phase: 1,
            kind: StepKind::Draft,
        },
    )
    .expect("the intent of the step that crashed");

    let again = FakeRunner::new(vec![(StepKind::Draft, OutcomeResult::MilestoneComplete)]);
    drive_ok(&root, &run, &again).await;
    assert_eq!(again.runs_of("p01-draft-2"), 1);
    let notes = again.notes.lock().expect("notes");
    assert_eq!(*notes, [Some("split it".to_string())]);
}
