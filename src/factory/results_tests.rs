use super::*;
use crate::factory::roles::Severity;
use crate::factory::{FinishReason, append};
use chrono::TimeZone;

/// A run's ledger, a minute for each record.
struct Ledger(Vec<LedgerRecord>);

fn at(minute: usize) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap() + chrono::Duration::minutes(minute as i64)
}

impl Ledger {
    fn of(run: &str, repo: &str) -> Ledger {
        Ledger(vec![LedgerRecord::RunStarted {
            ts: at(0),
            run: run.into(),
            repo: repo.into(),
            milestone: "docs/dev/milestones/M1".into(),
            branch: "b".into(),
            base_sha: "a".into(),
            goal: None,
        }])
    }

    fn step(
        mut self,
        phase: u32,
        kind: StepKind,
        cost_usd: f64,
        result: OutcomeResult,
        facts: Option<StepFacts>,
    ) -> Self {
        let step = format!("s{}", self.0.len());
        self.0.push(LedgerRecord::StepIntent {
            ts: at(self.0.len()),
            step: step.clone(),
            phase,
            kind,
        });
        self.0.push(LedgerRecord::StepOutcome {
            ts: at(self.0.len()),
            step,
            cost_usd,
            result,
            facts: facts.map(Box::new),
        });
        self
    }

    fn drafted(self, phase: u32) -> Self {
        let phase_id = format!("phase-{phase:02}");
        let doc = format!("{phase_id}.md");
        let result = OutcomeResult::Drafted { phase_id, doc };
        self.step(phase, StepKind::Draft, 0.5, result, None)
    }

    fn worked(self, phase: u32, status: DispatchStatus, facts: StepFacts) -> Self {
        let result = OutcomeResult::Dispatched { status };
        self.step(phase, StepKind::Dispatch, 0.0, result, Some(facts))
    }

    fn gates(self, phase: u32, summary: &str) -> Self {
        let result = OutcomeResult::Gates {
            passed: !summary.contains("failed"),
            summary: summary.into(),
        };
        self.step(phase, StepKind::Gates, 0.0, result, None)
    }

    fn reviewed(
        self,
        phase: u32,
        verdict: ReviewVerdict,
        findings: &[(FindingKind, Severity)],
    ) -> Self {
        let result = OutcomeResult::Reviewed {
            verdict,
            commit: None,
        };
        let findings = findings.iter();
        let facts = StepFacts {
            model: "judge".into(),
            findings: findings
                .map(|(kind, severity)| Found {
                    kind: *kind,
                    severity: *severity,
                })
                .collect(),
            size: Some(PhaseSize {
                files: 4,
                added: 100,
                removed: 20,
                tag: Some("m".into()),
            }),
            ..StepFacts::default()
        };
        self.step(phase, StepKind::Review, 0.25, result, Some(facts))
    }

    fn answered(mut self, gate: ParkGate, answer: AnswerKind, note: &str) -> Self {
        let park = format!("park-{}", self.0.len());
        self.0.push(LedgerRecord::Parked {
            ts: at(self.0.len()),
            park: park.clone(),
            gate,
            detail: "d".into(),
            resume: crate::factory::Action::Done,
            budget: None,
        });
        self.0.push(LedgerRecord::Answered {
            ts: at(self.0.len()),
            park,
            answer,
            note: Some(note.into()),
        });
        self
    }
}

fn by(model: &str, ended: &str) -> StepFacts {
    StepFacts {
        model: model.into(),
        ended: Some(ended.into()),
        turns: 10,
        used: Used {
            calls: 20,
            model_secs: 30.0,
            check_secs: 15.0,
            command_secs: 6.0,
            ..Used::default()
        },
        ..StepFacts::default()
    }
}

use DispatchStatus::{Complete, HardFail};
use ReviewVerdict::{Approved, Bounced};

const GREEN: &str = "commit a\nbuild: passed\nlint: passed";
const RED: &str = "commit a\nbuild: passed\nlint: failed(1)\ntest: failed(9) in its own words";

#[test]
fn a_phase_that_went_well() {
    let run = Ledger::of("r1", "/r")
        .drafted(1)
        .worked(1, Complete, by("glm", DONE))
        .gates(1, GREEN)
        .reviewed(1, Approved, &[(FindingKind::Quality, Severity::Nit)]);
    let results = results_of(&run.0);
    let [phase] = &results.phases[..] else {
        panic!("one phase: {results:?}");
    };
    assert_eq!((phase.run.as_str(), phase.repo.as_str()), ("r1", "/r"));
    assert_eq!(
        (phase.phase_id.as_str(), phase.model.as_str()),
        ("phase-01", "glm")
    );
    assert_eq!(
        (phase.gates_first, phase.approved_first),
        (Some(true), Some(true))
    );
    assert!(phase.approved && !phase.taken_over && phase.bounced == 0);
    assert_eq!(phase.findings.as_ref().map(Vec::len), Some(1));
    assert_eq!((phase.ends.len(), phase.failed_gates.len()), (0, 0));
    assert_eq!(phase.size.as_ref().map(|s| s.files), Some(4));
    let total = phase.total();
    assert_eq!((total.secs, total.cost_usd, total.turns), (240.0, 0.75, 10));
    assert_eq!(phase.spent[&Part::Executor].used.check_secs, 15.0);
}

#[test]
fn a_phase_that_did_not_go_well() {
    let grave = (FindingKind::MissingTest, Severity::Major);
    let doc = (FindingKind::DocWrong, Severity::Blocker);
    let nit = (FindingKind::Quality, Severity::Nit);
    let run = Ledger::of("r1", "/r")
        .drafted(1)
        // A step that parked says nothing of the work.
        .step(
            1,
            StepKind::Dispatch,
            0.0,
            OutcomeResult::Park {
                gate: ParkGate::Infra,
                detail: "d".into(),
            },
            Some(by("glm", "network or sandbox")),
        )
        .worked(1, HardFail, by("glm", "stuck: no change"))
        .step(1, StepKind::Escalate, 1.0, OutcomeResult::Refined, None)
        .worked(1, Complete, by("glm-2", DONE))
        .gates(1, RED)
        .worked(1, Complete, by("glm-2", DONE))
        .gates(1, GREEN)
        .reviewed(1, Bounced, &[grave, doc])
        .reviewed(1, Bounced, &[doc, nit])
        .step(
            1,
            StepKind::Escalate,
            1.0,
            OutcomeResult::TakeoverChosen,
            None,
        )
        .step(1, StepKind::Takeover, 2.0, OutcomeResult::TakenOver, None)
        .gates(1, GREEN)
        .reviewed(1, Approved, &[]);
    let results = results_of(&run.0);
    let phase = &results.phases[0];
    assert_eq!(
        (phase.gates_first, phase.approved_first),
        (Some(false), Some(false))
    );
    assert_eq!((phase.bounced, phase.bounced_for_doc), (2, 1));
    assert!(phase.taken_over && phase.approved);
    assert_eq!(phase.model, "glm-2", "the newest");
    assert_eq!(phase.ends, ["stuck: no change"]);
    assert_eq!(phase.failed_gates, ["lint"], "not a line of the gate's own");
    assert_eq!(phase.findings.as_ref().map(Vec::len), Some(4));
    assert_eq!(phase.spent[&Part::Architect].cost_usd, 4.5);
}

/// The architect's help before the first review is not the executor's merit.
#[test]
fn help_before_the_review_counts() {
    let run = Ledger::of("r1", "/r")
        .drafted(1)
        .worked(1, HardFail, by("glm", "blocked"))
        .step(1, StepKind::Escalate, 1.0, OutcomeResult::Refined, None)
        .worked(1, Complete, by("glm", DONE))
        .gates(1, GREEN)
        .reviewed(1, Approved, &[]);
    let phase = &results_of(&run.0).phases[0];
    assert_eq!((phase.approved_first, phase.bounced), (Some(false), 0));
}

/// A ledger from before the facts, and a phase that only has its draft.
#[test]
fn an_older_ledger_is_read() {
    let done = OutcomeResult::Dispatched { status: HardFail };
    let run = Ledger::of("r1", "/r")
        .drafted(1)
        .step(1, StepKind::Dispatch, 0.0, done, None)
        .drafted(2);
    let results = results_of(&run.0);
    assert_eq!(results.phases.len(), 1);
    let phase = &results.phases[0];
    assert_eq!((phase.model.as_str(), &phase.findings), ("", &None));
    assert_eq!(phase.ends, ["failed"]);
    let line = serde_json::to_string(&run.0[4]).expect("json");
    assert!(!line.contains("facts"), "{line}");
    serde_json::from_str::<LedgerRecord>(&line).expect("a line without them");
}

#[test]
fn a_persons_no_is_kept_with_its_phases() {
    let phase = |run: Ledger, n| {
        run.drafted(n)
            .worked(n, Complete, by("glm", DONE))
            .gates(n, GREEN)
            .reviewed(n, Approved, &[])
    };
    let run = phase(phase(Ledger::of("r1", "/r"), 1), 2).answered(
        ParkGate::Boundary,
        AnswerKind::Reject,
        "too slow",
    );
    let run = phase(run, 3)
        .answered(ParkGate::Dependency, AnswerKind::Reject, "no crate")
        .answered(ParkGate::Boundary, AnswerKind::Approve, "good");
    let said: Vec<_> = results_of(&run.0)
        .rejections
        .into_iter()
        .map(|r| {
            (
                r.phases.join(" "),
                r.is_milestone,
                r.note.unwrap_or_default(),
            )
        })
        .collect();
    let all = [
        (
            "phase-01 phase-02".to_string(),
            true,
            "too slow".to_string(),
        ),
        ("phase-03".to_string(), false, "no crate".to_string()),
    ];
    assert_eq!(said, all);
}

#[test]
fn what_reviews_found_most_comes_first() {
    let with = |kinds: &[FindingKind]| PhaseResult {
        findings: Some(
            kinds
                .iter()
                .map(|kind| Found {
                    kind: *kind,
                    severity: Severity::Minor,
                })
                .collect(),
        ),
        ..PhaseResult::default()
    };
    use FindingKind::*;
    let phases = [
        with(&[Bug, Bug, Quality]),
        with(&[Bug, DocWrong, MissingTest, Quality]),
        with(&[DocWrong, MissingTest]),
        with(&[MissingTest, OutOfScope]),
        PhaseResult::default(),
    ];
    let found = frequent(&phases);
    assert_eq!(found, [(MissingTest, 3), (Bug, 2), (Quality, 2)]);
    assert_eq!(frequent(&phases[..1]), [], "once is no pattern");
}

#[test]
fn old_conversations_go_and_the_ledger_stays() {
    let dir = tempfile::tempdir().expect("tempdir");
    let now = at(0) + chrono::Duration::days(31);
    let end = |ts| LedgerRecord::RunFinished {
        ts,
        reason: FinishReason::Finished,
    };
    let runs = [
        ("r20261201-000000-old", Some(at(5))),
        ("r20261201-000000-new", Some(at(2 * 24 * 60))),
        ("r20261201-000000-open", None),
    ];
    let files = |run: &str| {
        let step = dir.path().join(run).join("steps/p01-draft-1");
        let names = ["transcript.json", "conversation.jsonl", "brief.md"];
        let stay = ["dropped-1.patch", "result.json"];
        (names.map(|n| step.join(n)), stay.map(|n| step.join(n)))
    };
    for (run, ended) in runs {
        let (go, stay) = files(run);
        std::fs::create_dir_all(go[0].parent().expect("a step")).expect("mkdir");
        for file in go.iter().chain(&stay) {
            std::fs::write(file, "x").expect("write");
        }
        let ledger = dir.path().join(run).join("ledger.jsonl");
        for record in Ledger::of(run, "/r").0.into_iter().chain(ended.map(end)) {
            append(&ledger, &record).expect("append");
        }
    }
    std::fs::create_dir_all(dir.path().join("r-broken")).expect("mkdir");
    std::fs::write(dir.path().join("r-broken/ledger.jsonl"), "no\nno\n").expect("write");
    // A link leads to what is somebody else's.
    let other = tempfile::tempdir().expect("tempdir");
    std::fs::write(other.path().join("brief.md"), "x").expect("write");
    let link = dir.path().join(runs[0].0).join("steps/link");
    std::os::unix::fs::symlink(other.path(), link).expect("link");
    sweep_conversations(dir.path(), now);
    assert!(other.path().join("brief.md").exists());
    for (run, there) in [(runs[0].0, false), (runs[1].0, true), (runs[2].0, true)] {
        let (go, stay) = files(run);
        assert!(go.iter().all(|f| f.exists() == there), "{run}");
        assert!(stay.iter().all(|f| f.exists()), "{run}");
    }
    let (read, unread) = read_runs(dir.path());
    let read: Vec<&str> = read.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(read, [runs[1].0, runs[0].0, runs[2].0]);
    assert!(
        unread.len() == 1 && unread[0].contains("line 1"),
        "{unread:?}"
    );
}

fn proposed(outcome: OutcomeResult) -> OutcomeResult {
    OutcomeResult::Proposed {
        gate: ParkGate::Dependency,
        detail: "d".into(),
        start: "a".into(),
        outcome: Box::new(outcome),
    }
}

/// Another doc after the executor's work is the architect's help.
#[test]
fn a_phase_that_was_drafted_again_did_not_succeed_at_once() {
    let done = || proposed(OutcomeResult::Dispatched { status: Complete });
    let first = |run: Ledger, result| run.step(1, StepKind::Dispatch, 0.0, result, None);
    let begun = || Ledger::of("r1", "/r").drafted(1);
    let again = |run: Ledger| {
        let run = run.answered(ParkGate::Dependency, AnswerKind::Reject, "no");
        let run = run.drafted(1).worked(1, Complete, by("glm", DONE));
        let run = run.gates(1, GREEN).reviewed(1, Approved, &[]);
        let phase = results_of(&run.0).phases.remove(0);
        (phase.gates_first, phase.approved_first)
    };
    assert_eq!(again(first(begun(), done())), (Some(false), Some(false)));
    let failed = OutcomeResult::Dispatched { status: HardFail };
    assert_eq!(again(first(begun(), failed)), (Some(false), Some(false)));
    // One that never got to work is not the executor's failure.
    let parked = OutcomeResult::Park {
        gate: ParkGate::Infra,
        detail: "d".into(),
    };
    assert_eq!(again(first(begun(), parked)), (Some(true), Some(true)));
}

#[test]
fn a_takeover_is_help_and_an_approved_change_counts() {
    let run = Ledger::of("r1", "/r")
        .step(1, StepKind::Scope, 9.0, OutcomeResult::Scoped, None)
        .drafted(1)
        .step(
            1,
            StepKind::Dispatch,
            0.0,
            proposed(OutcomeResult::Dispatched { status: HardFail }),
            Some(by("glm", "blocked")),
        )
        .step(
            1,
            StepKind::Escalate,
            1.0,
            OutcomeResult::TakeoverChosen,
            None,
        )
        .step(1, StepKind::Takeover, 2.0, OutcomeResult::TakenOver, None)
        .gates(1, GREEN)
        .reviewed(1, Approved, &[]);
    let phase = &results_of(&run.0).phases[0];
    assert_eq!(phase.ends, ["blocked"]);
    assert_eq!(phase.approved_first, Some(false));
    assert_eq!(phase.spent[&Part::Architect].cost_usd, 3.5, "not the plan");

    // A step has one outcome, as the run's state has it.
    let mut twice = run.0.clone();
    let dispatched = |r: &&LedgerRecord| matches!(r, LedgerRecord::StepOutcome { facts: Some(f), .. } if f.model == "glm");
    twice.push(run.0.iter().find(dispatched).expect("one").clone());
    assert_eq!(results_of(&twice).phases[0].ends, ["blocked"]);
}
