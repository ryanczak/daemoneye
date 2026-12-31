// Included by `run_facts.rs` behind `#[cfg(test)]`, so this file is test code
// even though it has no `#[cfg(test)]` of its own.
use super::*;
use crate::factory::ledger::{AnswerKind, LedgerRecord, ParkGate, StepKind};
use crate::factory::state::{Action, Limits, fold, next_action};
use chrono::TimeZone;

fn ts() -> chrono::DateTime<chrono::Utc> {
    chrono::Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap()
}

/// A ledger that grows one step at a time.
struct Run(Vec<LedgerRecord>);

impl Run {
    fn new() -> Run {
        Run(vec![LedgerRecord::RunStarted {
            ts: ts(),
            run: "r20260102-030405-ab12".into(),
            repo: "/repo".into(),
            milestone: "M54".into(),
            branch: "factory/m54".into(),
            base_sha: "abc123".into(),
            goal: None,
        }])
    }

    fn begin(&mut self, step: &str, kind: StepKind) {
        let phase = step[1..3].parse().expect("the phase");
        self.0.push(LedgerRecord::StepIntent {
            ts: ts(),
            step: step.into(),
            phase,
            kind,
        });
    }

    fn step(&mut self, step: &str, kind: StepKind, result: OutcomeResult) {
        self.begin(step, kind);
        self.0.push(LedgerRecord::StepOutcome {
            ts: ts(),
            step: step.into(),
            cost_usd: 0.0,
            result,
            facts: None,
        });
    }

    /// The run asks a person about what the last step proposed.
    fn parks(&mut self, park: &str) {
        let limits = Limits {
            max_assists: 3,
            cost_cap_usd: None,
        };
        let Action::Park {
            gate,
            detail,
            resume,
            budget,
        } = next_action(&self.state(), &limits)
        else {
            panic!("a proposed change parks");
        };
        self.0.push(LedgerRecord::Parked {
            ts: ts(),
            park: park.into(),
            gate,
            detail,
            resume: *resume,
            budget,
        });
    }

    fn draft(&mut self, step: &str, phase_id: &str) {
        self.step(step, StepKind::Draft, drafted(phase_id));
    }

    fn gates(&mut self, step: &str, passed: bool, summary: &str) {
        let summary = summary.into();
        self.step(
            step,
            StepKind::Gates,
            OutcomeResult::Gates { passed, summary },
        );
    }

    fn review(&mut self, step: &str, verdict: ReviewVerdict) {
        let commit = None;
        self.step(
            step,
            StepKind::Review,
            OutcomeResult::Reviewed { verdict, commit },
        );
    }

    fn state(&self) -> RunState {
        fold(&self.0).expect("fold")
    }
}

fn drafted(phase_id: &str) -> OutcomeResult {
    OutcomeResult::Drafted {
        phase_id: phase_id.into(),
        doc: format!("docs/{phase_id}.md"),
    }
}

fn line(phase_id: &str, outcome: &str) -> PhaseLine {
    PhaseLine {
        phase_id: phase_id.into(),
        doc: format!("docs/{phase_id}.md"),
        outcome: outcome.into(),
    }
}

#[test]
fn the_phase_lines_follow_the_latest_draft() {
    let mut run = Run::new();
    assert_eq!(phase_lines(&run.state()), []);
    assert_eq!(current_draft(&run.state()), None);
    for n in 1..=10 {
        run.draft(&format!("p01-draft-{n}"), &format!("01-{n}"));
    }
    assert_eq!(phase_lines(&run.state()), [line("01-10", "in progress")]);
    run.review("p01-review-1", ReviewVerdict::Bounced);
    run.review("p01-review-2", ReviewVerdict::Approved);
    run.draft("p02-draft-1", "02");
    run.review("p02-review-1", ReviewVerdict::Bounced);
    let two = [line("01-10", "approved"), line("02", "bounced")];
    assert_eq!(phase_lines(&run.state()), two);
    assert_eq!(
        current_draft(&run.state()),
        Some(("02".into(), "docs/02.md".into()))
    );
    run.begin("p03-draft-1", StepKind::Draft);
    assert_eq!(phase_lines(&run.state()), two, "phase 3 has no draft yet");
    assert_eq!(current_draft(&run.state()), None);
}

#[test]
fn an_unapproved_change_is_no_draft() {
    let mut run = Run::new();
    let proposed = OutcomeResult::Proposed {
        gate: ParkGate::ContractDoc,
        detail: "a watched file changed".into(),
        start: "c0ffee".into(),
        outcome: Box::new(drafted("01")),
    };
    run.step("p01-draft-1", StepKind::Draft, proposed);
    assert_eq!(phase_lines(&run.state()), []);
    assert_eq!(current_draft(&run.state()), None);

    run.parks("park-1");
    run.0.push(LedgerRecord::Answered {
        ts: ts(),
        park: "park-1".into(),
        answer: AnswerKind::Approve,
        note: None,
    });
    assert_eq!(phase_lines(&run.state()), [line("01", "in progress")]);
    assert_eq!(
        current_draft(&run.state()),
        Some(("01".into(), "docs/01.md".into()))
    );
}

#[test]
fn the_last_gates_are_the_newest() {
    let mut run = Run::new();
    run.draft("p01-draft-1", "01");
    assert_eq!(last_gates(&run.state()), None);
    run.gates("p01-gates-1", false, "test: failed(1)");
    run.gates("p01-gates-2", true, "test: passed");
    assert_eq!(
        last_gates(&run.state()),
        Some((true, "test: passed".into()))
    );
    run.draft("p02-draft-1", "02");
    assert_eq!(last_gates(&run.state()), None, "those were phase 1's");
}

#[test]
fn gates_from_before_the_newest_work_say_nothing_of_it() {
    use crate::factory::ledger::DispatchStatus;
    let failed = OutcomeResult::Dispatched {
        status: DispatchStatus::HardFail,
    };
    for (step, kind, work) in [
        ("p01-dispatch-2", StepKind::Dispatch, failed),
        (
            "p01-takeover-1",
            StepKind::Takeover,
            OutcomeResult::TakenOver,
        ),
    ] {
        let mut run = Run::new();
        run.draft("p01-draft-1", "01");
        run.gates("p01-gates-1", false, "old");
        // A step that did no work leaves them standing.
        let (gate, detail) = (ParkGate::Infra, "down".to_string());
        run.step(
            "p01-escalate-1",
            StepKind::Escalate,
            OutcomeResult::Park { gate, detail },
        );
        assert_eq!(last_gates(&run.state()), Some((false, "old".into())));
        run.step(step, kind, work);
        assert_eq!(last_gates(&run.state()), None, "{step}");
        run.gates("p01-gates-2", false, "new");
        assert_eq!(last_gates(&run.state()), Some((false, "new".into())));
    }
}

#[test]
fn a_takeover_counts_only_after_the_step() {
    let mut run = Run::new();
    run.draft("p01-draft-1", "01");
    run.step(
        "p01-takeover-1",
        StepKind::Takeover,
        OutcomeResult::TakenOver,
    );
    run.gates("p01-gates-1", false, "x");
    let state = run.state();
    assert!(taken_over_since(&state, "p01-draft-1"));
    assert!(!taken_over_since(&state, "p01-takeover-1"));
    assert!(!taken_over_since(&state, "p01-gates-1"));
}

/// What a step leaves on the branch is all that a next try goes on from.
#[test]
fn only_work_that_is_still_there_was_done_before() {
    let done = OutcomeResult::Dispatched {
        status: crate::factory::ledger::DispatchStatus::Complete,
    };
    let park = |detail: &str| OutcomeResult::Park {
        gate: ParkGate::Infra,
        detail: detail.into(),
    };
    let proposed = OutcomeResult::Proposed {
        gate: ParkGate::Dependency,
        detail: "Cargo.toml".into(),
        start: "abc".into(),
        outcome: Box::new(done.clone()),
    };
    for (outcome, answer, expected) in [
        (done, None, Before::Tried),
        (park("the work so far is committed: x"), None, Before::Tried),
        (park("it cannot be kept"), None, Before::Nothing),
        (proposed.clone(), Some(AnswerKind::Reject), Before::Nothing),
        (proposed, Some(AnswerKind::Approve), Before::Tried),
    ] {
        let mut run = Run::new();
        run.draft("p01-draft-1", "01");
        assert_eq!(before(&run.state()), Before::Nothing);
        run.step("p01-dispatch-1", StepKind::Dispatch, outcome);
        if let Some(answer) = answer {
            run.parks("park-1");
            assert!(!was_undone(&run.state(), "p01-dispatch-1"), "not asked yet");
            run.0.push(LedgerRecord::Answered {
                ts: ts(),
                park: "park-1".into(),
                answer,
                note: None,
            });
        }
        let state = run.state();
        assert_eq!(before(&state), expected);
        let undone = answer == Some(AnswerKind::Reject);
        assert_eq!(was_undone(&state, "p01-dispatch-1"), undone);
        // The architect's own step says that it sent the phase back.
        run.step("p01-escalate-1", StepKind::Escalate, OutcomeResult::Refined);
        let back = match expected {
            Before::Nothing => Before::Nothing,
            _ => Before::SentBack,
        };
        assert_eq!(before(&run.state()), back);
    }
}
