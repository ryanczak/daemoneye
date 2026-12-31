// Included by `view.rs` behind `#[cfg(test)]`.
use super::*;
use chrono::TimeZone;

const LIMITS: Limits = Limits {
    max_assists: 3,
    cost_cap_usd: Some(10.0),
};

fn at(secs: i64) -> DateTime<Utc> {
    Utc.timestamp_opt(1_800_000_000 + secs, 0).unwrap()
}

/// A run's ledger: each step takes a minute and costs a dollar.
struct Run(Vec<LedgerRecord>);

impl Run {
    fn new() -> Run {
        Run(vec![LedgerRecord::RunStarted {
            ts: at(0),
            run: "r20270115-080000-ab12".into(),
            repo: "/repo".into(),
            milestone: "docs/dev/milestones/M2".into(),
            branch: "factory/m2".into(),
            base_sha: "abc123".into(),
            goal: None,
        }])
    }

    fn now(&self) -> DateTime<Utc> {
        at(60 * self.0.len() as i64)
    }

    fn begin(&mut self, step: &str, phase: u32, kind: StepKind) {
        self.0.push(LedgerRecord::StepIntent {
            ts: self.now(),
            step: step.into(),
            phase,
            kind,
        });
    }

    fn step(&mut self, step: &str, phase: u32, kind: StepKind, result: OutcomeResult) {
        self.begin(step, phase, kind);
        self.0.push(LedgerRecord::StepOutcome {
            ts: self.now(),
            step: step.into(),
            cost_usd: 1.0,
            result,
            facts: None,
        });
    }

    /// The run stops as it does when it is driven.
    fn park(&mut self) {
        let state = fold(&self.0).expect("fold");
        let Action::Park {
            gate,
            detail,
            resume,
            budget,
        } = next_action(&state, &LIMITS)
        else {
            panic!("the run does not stop here");
        };
        self.0.push(LedgerRecord::Parked {
            ts: self.now(),
            park: "park-1".into(),
            gate,
            detail,
            resume: *resume,
            budget,
        });
    }

    fn effect(&self, answer: AnswerKind) -> String {
        self.effect_after(&[], answer)
    }

    /// The effect when the changes of the steps `undone` are undone already.
    fn effect_after(&self, undone: &[&str], answer: AnswerKind) -> String {
        let undone = undone.iter().map(|step| step.to_string()).collect();
        effect(&self.0, &LIMITS, Some(&undone), answer).expect("an open park")
    }

    fn reject(&mut self) {
        self.0.push(LedgerRecord::Answered {
            ts: self.now(),
            park: "park-1".into(),
            answer: AnswerKind::Reject,
            note: None,
        });
    }
}

fn drafted(phase_id: &str) -> OutcomeResult {
    OutcomeResult::Drafted {
        phase_id: phase_id.into(),
        doc: format!("docs/{phase_id}.md"),
    }
}

fn reviewed(verdict: ReviewVerdict) -> OutcomeResult {
    OutcomeResult::Reviewed {
        verdict,
        commit: None,
    }
}

/// A draft that changed what only a person may change.
fn proposed() -> Run {
    let mut run = Run::new();
    run.step(
        "p01-draft-1",
        1,
        StepKind::Draft,
        OutcomeResult::Proposed {
            gate: ParkGate::Dependency,
            detail: "a dependency manifest changed: Cargo.toml".into(),
            start: "abc123".into(),
            outcome: Box::new(drafted("phase-01")),
        },
    );
    run.park();
    run
}

#[test]
fn a_phase_has_the_cost_of_its_own_steps() {
    let mut run = Run::new();
    // The plan is no phase's.
    run.step("p01-scope-1", 1, StepKind::Scope, OutcomeResult::Scoped);
    run.step("p01-draft-1", 1, StepKind::Draft, drafted("phase-01"));
    run.step(
        "p01-review-1",
        1,
        StepKind::Review,
        reviewed(ReviewVerdict::Approved),
    );
    run.step("p02-draft-1", 2, StepKind::Draft, drafted("phase-02"));
    let state = fold(&run.0).expect("fold");
    let shown: Vec<_> = phases(&run.0, &state)
        .into_iter()
        .map(|p| (p.name, p.doc, p.outcome, p.cost_usd))
        .collect();
    let row = |id: &str, outcome: &str, cost| {
        (
            id.to_string(),
            format!("docs/{id}.md"),
            outcome.to_string(),
            cost,
        )
    };
    assert_eq!(
        shown,
        [
            row("phase-01", "approved", 2.0),
            row("phase-02", "in progress", 1.0)
        ]
    );
}

#[test]
fn the_history_has_every_step_and_what_the_person_said() {
    let mut run = proposed();
    run.0.push(LedgerRecord::Answered {
        ts: run.now(),
        park: "park-1".into(),
        answer: AnswerKind::Reject,
        note: Some("use std".into()),
    });
    run.begin("p01-draft-2", 1, StepKind::Draft);
    let shown: Vec<_> = history(&run.0)
        .into_iter()
        .map(|s| (s.at - 1_800_000_000, s.what, s.end, s.took_secs, s.cost_usd))
        .collect();
    let row = |at, what: &str, end: Option<&str>, took, cost| {
        (at, what.to_string(), end.map(str::to_string), took, cost)
    };
    assert_eq!(
        shown,
        [
            row(0, "the run", Some("started"), None, 0.0),
            row(
                60,
                "phase 1, draft",
                Some("proposed: dependency"),
                Some(60),
                1.0
            ),
            row(180, "the run", Some("asks: dependency"), None, 0.0),
            row(240, "your answer", Some("reject: use std"), None, 0.0),
            row(300, "phase 1, draft", None, None, 0.0),
        ]
    );
}

#[test]
fn a_proposed_change_stays_or_is_undone() {
    let run = proposed();
    assert_eq!(
        run.effect(AnswerKind::Approve),
        "the change stays; the executor works on phase 1"
    );
    assert_eq!(
        run.effect(AnswerKind::Reject),
        "the rejected change is undone, and kept as a patch in the run's record; \
         the architect writes phase 1 again, with your note"
    );
    assert_eq!(
        run.effect(AnswerKind::Stop),
        "the run ends; its work, with this change, is on the branch factory/m2"
    );
}

#[test]
fn a_change_is_undone_once() {
    let mut run = proposed();
    run.reject();
    let gate = ParkGate::Blocker;
    let detail = "needs serde".into();
    let blocked = OutcomeResult::Park { gate, detail };
    run.step("p01-draft-2", 1, StepKind::Draft, blocked);
    run.park();
    let done = |answer| run.effect_after(&["p01-draft-1"], answer);
    assert_eq!(done(AnswerKind::Approve), "the architect writes phase 1");
    assert_eq!(
        done(AnswerKind::Reject),
        "the architect writes phase 1 again, with your note"
    );
    assert_eq!(
        done(AnswerKind::Stop),
        "the run ends; its work is on the branch factory/m2"
    );
    // The draft stopped before it could undo: the next one does.
    let said = run.effect(AnswerKind::Approve);
    assert!(said.starts_with("the rejected change is undone"), "{said}");
    // The run stops when it cannot tell, and says so.
    let said = effect(&run.0, &LIMITS, None, AnswerKind::Approve).expect("a park");
    assert!(said.starts_with("the run asks again: blocker"), "{said}");
}

#[test]
fn an_undo_that_is_still_to_come_is_said() {
    let mut run = proposed();
    // The step that proposed the change reached the cost cap.
    for record in &mut run.0 {
        if let LedgerRecord::StepOutcome { cost_usd, .. } = record {
            *cost_usd = 12.0;
        }
    }
    run.0.pop();
    run.park();
    let again = "the change is on the branch until the run goes on; the run asks again: budget";
    assert_eq!(run.effect(AnswerKind::Reject), again);
    run.reject();
    run.park();
    assert_eq!(
        run.effect(AnswerKind::Approve),
        "the run may cost up to $20.00; the rejected change is undone, and kept as a patch in \
         the run's record; the architect writes phase 1"
    );
    assert_eq!(run.effect(AnswerKind::Reject), again);
    assert_eq!(
        run.effect(AnswerKind::Stop),
        "the run ends; its work, with this change, is on the branch factory/m2"
    );
}

#[test]
fn a_finished_milestone_ends_the_run_when_approved() {
    let mut run = Run::new();
    run.step(
        "p01-draft-1",
        1,
        StepKind::Draft,
        OutcomeResult::MilestoneComplete,
    );
    run.park();
    assert_eq!(
        run.effect(AnswerKind::Approve),
        "the run ends; its work is on the branch factory/m2"
    );
}

#[test]
fn an_approved_cost_cap_says_the_next_one() {
    let mut run = Run::new();
    for n in 1..=2 {
        run.0.push(LedgerRecord::StepIntent {
            ts: run.now(),
            step: format!("p01-draft-{n}"),
            phase: 1,
            kind: StepKind::Draft,
        });
        run.0.push(LedgerRecord::StepOutcome {
            ts: run.now(),
            step: format!("p01-draft-{n}"),
            cost_usd: 6.0,
            result: drafted("phase-01"),
            facts: None,
        });
    }
    run.park();
    assert_eq!(
        run.effect(AnswerKind::Approve),
        "the run may cost up to $20.00; the executor works on phase 1"
    );
}

#[test]
fn approving_spent_assists_gives_as_many_again() {
    let mut run = Run::new();
    run.step("p01-draft-1", 1, StepKind::Draft, drafted("phase-01"));
    let failed = || OutcomeResult::Gates {
        passed: false,
        summary: "test: failed".into(),
    };
    for n in 1..=4 {
        run.step(
            &format!("p01-dispatch-{n}"),
            1,
            StepKind::Dispatch,
            OutcomeResult::Dispatched {
                status: DispatchStatus::Complete,
            },
        );
        run.step(&format!("p01-gates-{n}"), 1, StepKind::Gates, failed());
    }
    run.park();
    assert_eq!(
        run.effect(AnswerKind::Approve),
        "phase 1 gets 3 more assists; the architect decides what to do with phase 1"
    );
}

#[test]
fn no_question_has_no_effect_of_an_answer() {
    assert_eq!(
        effect(&Run::new().0, &LIMITS, None, AnswerKind::Approve),
        None
    );
}
