// Included by `state.rs` behind `#[cfg(test)]`, so this file is test code
// even though it has no `#[cfg(test)]` of its own.
use super::*;
use crate::factory::ledger::AnswerKind;
use chrono::TimeZone;

fn ts() -> chrono::DateTime<chrono::Utc> {
    chrono::Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap()
}

fn limits() -> Limits {
    Limits {
        max_assists: 3,
        cost_cap_usd: None,
    }
}

fn run_started() -> LedgerRecord {
    LedgerRecord::RunStarted {
        ts: ts(),
        run: "r20260102-030405-ab12".into(),
        repo: "/repo".into(),
        milestone: "M54".into(),
        branch: "factory/m54".into(),
        base_sha: "abc123".into(),
        goal: None,
    }
}

fn intent(step: &str, phase: u32, kind: StepKind) -> LedgerRecord {
    LedgerRecord::StepIntent {
        ts: ts(),
        step: step.into(),
        phase,
        kind,
    }
}

fn drafted(step: &str, phase_id: &str) -> LedgerRecord {
    LedgerRecord::StepOutcome {
        ts: ts(),
        step: step.into(),
        cost_usd: 0.0,
        result: OutcomeResult::Drafted {
            phase_id: phase_id.into(),
            doc: "doc".into(),
        },
        facts: None,
    }
}

fn dispatched(step: &str, status: DispatchStatus) -> LedgerRecord {
    LedgerRecord::StepOutcome {
        ts: ts(),
        step: step.into(),
        cost_usd: 0.0,
        result: OutcomeResult::Dispatched { status },
        facts: None,
    }
}

fn gates(step: &str, passed: bool) -> LedgerRecord {
    LedgerRecord::StepOutcome {
        ts: ts(),
        step: step.into(),
        cost_usd: 0.0,
        result: OutcomeResult::Gates {
            passed,
            summary: "gates".into(),
        },
        facts: None,
    }
}

fn reviewed(step: &str, verdict: ReviewVerdict) -> LedgerRecord {
    LedgerRecord::StepOutcome {
        ts: ts(),
        step: step.into(),
        cost_usd: 0.0,
        result: OutcomeResult::Reviewed {
            verdict,
            commit: Some("deadbeef".into()),
        },
        facts: None,
    }
}

fn cost(step: &str, usd: f64) -> LedgerRecord {
    LedgerRecord::StepOutcome {
        ts: ts(),
        step: step.into(),
        cost_usd: usd,
        result: OutcomeResult::Dispatched {
            status: DispatchStatus::Complete,
        },
        facts: None,
    }
}

fn assert_step(action: &Action, step: &str, kind: StepKind) {
    match action {
        Action::Step {
            step: s, kind: k, ..
        } => {
            assert_eq!(s, step, "step id");
            assert_eq!(*k, kind, "kind");
        }
        other => panic!("expected Step, got {other:?}"),
    }
}

#[test]
fn the_happy_path_drafts_the_next_phase() {
    let records = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        drafted("p01-draft-1", "phase-03"),
        intent("p01-dispatch-1", 1, StepKind::Dispatch),
        dispatched("p01-dispatch-1", DispatchStatus::Complete),
        intent("p01-gates-1", 1, StepKind::Gates),
        gates("p01-gates-1", true),
        intent("p01-review-1", 1, StepKind::Review),
        reviewed("p01-review-1", ReviewVerdict::Approved),
    ];
    let state = fold(&records).expect("fold");
    let action = next_action(&state, &limits());
    assert_step(&action, "p02-draft-1", StepKind::Draft);
    match &action {
        Action::Step { phase, .. } => assert_eq!(*phase, 2),
        _ => unreachable!(),
    }
    assert_eq!(state.assists, 0);
}

#[test]
fn a_finished_milestone_parks_at_the_boundary() {
    let records = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        LedgerRecord::StepOutcome {
            ts: ts(),
            step: "p01-draft-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::MilestoneComplete,
            facts: None,
        },
    ];
    let state = fold(&records).expect("fold");
    let action = next_action(&state, &limits());
    match &action {
        Action::Park { gate, resume, .. } => {
            assert_eq!(*gate, ParkGate::Boundary);
            match resume.as_ref() {
                Action::Finish { reason } => {
                    assert_eq!(*reason, FinishReason::Finished)
                }
                other => panic!("resume is Finish(finished), got {other:?}"),
            }
        }
        other => panic!("expected Park(boundary), got {other:?}"),
    }
}

#[test]
fn an_intent_without_an_outcome_is_reconciled() {
    let records = vec![run_started(), intent("p01-draft-1", 1, StepKind::Draft)];
    let state = fold(&records).expect("fold");
    match next_action(&state, &limits()) {
        Action::Reconcile { step } => assert_eq!(step, "p01-draft-1"),
        other => panic!("expected Reconcile, got {other:?}"),
    }
}

#[test]
fn a_bounce_goes_to_the_architect() {
    let records = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        drafted("p01-draft-1", "phase-03"),
        intent("p01-dispatch-1", 1, StepKind::Dispatch),
        dispatched("p01-dispatch-1", DispatchStatus::Complete),
        intent("p01-gates-1", 1, StepKind::Gates),
        gates("p01-gates-1", true),
        intent("p01-review-1", 1, StepKind::Review),
        reviewed("p01-review-1", ReviewVerdict::Bounced),
    ];
    let state = fold(&records).expect("fold");
    let action = next_action(&state, &limits());
    assert_step(&action, "p01-escalate-1", StepKind::Escalate);

    let mut records = records;
    records.push(intent("p01-escalate-1", 1, StepKind::Escalate));
    let state = fold(&records).expect("fold");
    assert_eq!(state.assists, 1);
}

#[test]
fn failed_gates_go_back_to_the_executor() {
    let records = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        drafted("p01-draft-1", "phase-03"),
        intent("p01-dispatch-1", 1, StepKind::Dispatch),
        dispatched("p01-dispatch-1", DispatchStatus::Complete),
        intent("p01-gates-1", 1, StepKind::Gates),
        gates("p01-gates-1", false),
    ];
    let state = fold(&records).expect("fold");
    let action = next_action(&state, &limits());
    assert_step(&action, "p01-dispatch-2", StepKind::Dispatch);
}

#[test]
fn assists_past_the_budget_park_the_run() {
    let budget = Limits {
        max_assists: 1,
        cost_cap_usd: None,
    };
    let records = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        drafted("p01-draft-1", "phase-03"),
        intent("p01-dispatch-1", 1, StepKind::Dispatch),
        dispatched("p01-dispatch-1", DispatchStatus::Complete),
        intent("p01-gates-1", 1, StepKind::Gates),
        gates("p01-gates-1", false),
        intent("p01-dispatch-2", 1, StepKind::Dispatch),
        dispatched("p01-dispatch-2", DispatchStatus::Complete),
        intent("p01-gates-2", 1, StepKind::Gates),
        gates("p01-gates-2", false),
    ];
    let state = fold(&records).expect("fold");
    match next_action(&state, &budget) {
        Action::Park { gate, resume, .. } => {
            assert_eq!(gate, ParkGate::Budget);
            match resume.as_ref() {
                Action::Step { kind, .. } => assert_eq!(kind, &StepKind::Escalate),
                other => panic!("resume is an escalation, got {other:?}"),
            }
        }
        other => panic!("expected Park(budget), got {other:?}"),
    }

    let mut records = records;
    records.push(LedgerRecord::Parked {
        ts: ts(),
        park: "park-budget".into(),
        gate: ParkGate::Budget,
        detail: "assists".into(),
        resume: Action::Step {
            step: "p01-dispatch-3".into(),
            phase: 1,
            kind: StepKind::Dispatch,
            note: None,
        },
        budget: Some(BudgetKind::Assists),
    });
    records.push(LedgerRecord::Answered {
        ts: ts(),
        park: "park-budget".into(),
        answer: AnswerKind::Approve,
        note: None,
    });
    let state = fold(&records).expect("fold");
    assert_eq!(state.assists, 0);
    assert_step(
        &next_action(&state, &budget),
        "p01-dispatch-3",
        StepKind::Dispatch,
    );
}

#[test]
fn the_cost_cap_parks_the_run() {
    let capped = Limits {
        max_assists: 3,
        cost_cap_usd: Some(5.0),
    };
    let records = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        cost("p01-draft-1", 3.0),
        intent("p01-dispatch-1", 1, StepKind::Dispatch),
        cost("p01-dispatch-1", 2.0),
    ];
    let state = fold(&records).expect("fold");
    match next_action(&state, &capped) {
        Action::Park { gate, detail, .. } => {
            assert_eq!(gate, ParkGate::Budget);
            assert!(detail.contains('5'), "detail names the cap: {detail}");
        }
        other => panic!("expected Park(budget), got {other:?}"),
    }

    let mut records = records;
    records.push(LedgerRecord::Parked {
        ts: ts(),
        park: "park-cap".into(),
        gate: ParkGate::Budget,
        detail: "cost cap".into(),
        resume: Action::Step {
            step: "p01-gates-1".into(),
            phase: 1,
            kind: StepKind::Gates,
            note: None,
        },
        budget: Some(BudgetKind::CostCap),
    });
    records.push(LedgerRecord::Answered {
        ts: ts(),
        park: "park-cap".into(),
        answer: AnswerKind::Approve,
        note: None,
    });
    let state = fold(&records).expect("fold");
    assert_step(
        &next_action(&state, &capped),
        "p01-gates-1",
        StepKind::Gates,
    );

    records.push(intent("p01-gates-1", 1, StepKind::Gates));
    records.push(cost("p01-gates-1", 5.0));
    let state = fold(&records).expect("fold");
    match next_action(&state, &capped) {
        Action::Park { gate, detail, .. } => {
            assert_eq!(gate, ParkGate::Budget);
            assert!(
                detail.contains("10.00"),
                "the second park names the cap in force (10.00): {detail}"
            );
        }
        other => panic!("expected Park(budget) at 10.0, got {other:?}"),
    }
}

#[test]
fn a_park_waits_for_a_person() {
    let base = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        LedgerRecord::StepOutcome {
            ts: ts(),
            step: "p01-draft-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::Park {
                gate: ParkGate::Dependency,
                detail: "upstream is down".into(),
            },
            facts: None,
        },
        LedgerRecord::Parked {
            ts: ts(),
            park: "park-1".into(),
            gate: ParkGate::Dependency,
            detail: "upstream is down".into(),
            resume: Action::Step {
                step: "p01-draft-2".into(),
                phase: 1,
                kind: StepKind::Draft,
                note: None,
            },
            budget: None,
        },
    ];
    let state = fold(&base).expect("fold");
    match next_action(&state, &limits()) {
        Action::Wait { park } => assert_eq!(park, "park-1"),
        other => panic!("expected Wait, got {other:?}"),
    }

    let approved = fold(&{
        let mut r = base.clone();
        r.push(LedgerRecord::Answered {
            ts: ts(),
            park: "park-1".into(),
            answer: AnswerKind::Approve,
            note: None,
        });
        r
    })
    .expect("fold");
    assert_step(
        &next_action(&approved, &limits()),
        "p01-draft-2",
        StepKind::Draft,
    );

    let rejected = fold(&{
        let mut r = base.clone();
        r.push(LedgerRecord::Answered {
            ts: ts(),
            park: "park-1".into(),
            answer: AnswerKind::Reject,
            note: Some("use the other gate".into()),
        });
        r
    })
    .expect("fold");
    match next_action(&rejected, &limits()) {
        Action::Step { note, kind, .. } => {
            assert_eq!(kind, StepKind::Draft);
            assert_eq!(note.as_deref(), Some("use the other gate"));
        }
        other => panic!("expected a draft step with the note, got {other:?}"),
    }

    let stopped = fold(&{
        let mut r = base.clone();
        r.push(LedgerRecord::Answered {
            ts: ts(),
            park: "park-1".into(),
            answer: AnswerKind::Stop,
            note: None,
        });
        r
    })
    .expect("fold");
    match next_action(&stopped, &limits()) {
        Action::Finish { reason } => assert_eq!(reason, FinishReason::Stopped),
        other => panic!("expected Finish(stopped), got {other:?}"),
    }
}

#[test]
fn a_duplicate_outcome_is_ignored() {
    let records = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        drafted("p01-draft-1", "phase-03"),
        intent("p01-dispatch-1", 1, StepKind::Dispatch),
        dispatched("p01-dispatch-1", DispatchStatus::Complete),
        LedgerRecord::StepOutcome {
            ts: ts(),
            step: "p01-dispatch-1".into(),
            cost_usd: 9.0,
            result: OutcomeResult::Dispatched {
                status: DispatchStatus::HardFail,
            },
            facts: None,
        },
    ];
    let state = fold(&records).expect("fold");
    let (_, result) = state.last_result.clone().expect("last result");
    assert_eq!(
        result,
        OutcomeResult::Dispatched {
            status: DispatchStatus::Complete
        },
        "the first outcome wins"
    );
    assert_eq!(state.total_cost, 0.0, "the duplicate cost is not counted");
    assert_step(
        &next_action(&state, &limits()),
        "p01-gates-1",
        StepKind::Gates,
    );
}

#[test]
fn out_of_order_records_are_refused() {
    let outcome_with_no_intent = vec![
        run_started(),
        LedgerRecord::StepOutcome {
            ts: ts(),
            step: "p01-draft-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::Drafted {
                phase_id: "p".into(),
                doc: "d".into(),
            },
            facts: None,
        },
    ];
    assert!(fold(&outcome_with_no_intent).is_err(), "no intent");

    let second_intent = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        intent("p01-dispatch-1", 1, StepKind::Dispatch),
    ];
    assert!(fold(&second_intent).is_err(), "second intent while open");

    let answer_no_park = vec![
        run_started(),
        LedgerRecord::Answered {
            ts: ts(),
            park: "park-1".into(),
            answer: AnswerKind::Approve,
            note: None,
        },
    ];
    assert!(fold(&answer_no_park).is_err(), "answer with no park");

    let after_finish = vec![
        run_started(),
        LedgerRecord::RunFinished {
            ts: ts(),
            reason: FinishReason::Finished,
        },
        intent("p01-draft-1", 1, StepKind::Draft),
    ];
    assert!(fold(&after_finish).is_err(), "record after run_finished");

    let no_run_started = vec![intent("p01-draft-1", 1, StepKind::Draft)];
    let err = fold(&no_run_started).expect_err("ledger must start with run_started");
    assert!(err.contains("record 0"), "error names the index: {err}");
}

#[test]
fn an_approved_cost_cap_park_after_a_bounce_raises_the_cap() {
    let capped = Limits {
        max_assists: 3,
        cost_cap_usd: Some(5.0),
    };
    // A failed gate spends an assist (counted when p01-dispatch-2 lands), so
    // assists are 1 when the bounced review crosses the cap.
    let records = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        drafted("p01-draft-1", "phase-03"),
        intent("p01-dispatch-1", 1, StepKind::Dispatch),
        dispatched("p01-dispatch-1", DispatchStatus::Complete),
        intent("p01-gates-1", 1, StepKind::Gates),
        gates("p01-gates-1", false),
        intent("p01-dispatch-2", 1, StepKind::Dispatch),
        dispatched("p01-dispatch-2", DispatchStatus::Complete),
        intent("p01-gates-2", 1, StepKind::Gates),
        gates("p01-gates-2", true),
        intent("p01-review-1", 1, StepKind::Review),
        LedgerRecord::StepOutcome {
            ts: ts(),
            step: "p01-review-1".into(),
            cost_usd: 5.0,
            result: OutcomeResult::Reviewed {
                verdict: ReviewVerdict::Bounced,
                commit: None,
            },
            facts: None,
        },
    ];
    let state = fold(&records).expect("fold");
    assert_eq!(state.assists, 1, "the failed gate's assist");
    match next_action(&state, &capped) {
        Action::Park {
            gate,
            resume,
            budget,
            ..
        } => {
            assert_eq!(gate, ParkGate::Budget);
            assert_eq!(budget, Some(BudgetKind::CostCap));
            assert_step(&resume, "p01-escalate-1", StepKind::Escalate);
        }
        other => panic!("expected Park(budget), got {other:?}"),
    }

    let mut records = records;
    records.push(LedgerRecord::Parked {
        ts: ts(),
        park: "park-cap".into(),
        gate: ParkGate::Budget,
        detail: "cost cap".into(),
        resume: Action::Step {
            step: "p01-dispatch-3".into(),
            phase: 1,
            kind: StepKind::Dispatch,
            note: None,
        },
        budget: Some(BudgetKind::CostCap),
    });
    records.push(LedgerRecord::Answered {
        ts: ts(),
        park: "park-cap".into(),
        answer: AnswerKind::Approve,
        note: None,
    });
    let state = fold(&records).expect("fold");
    assert_eq!(state.cap_approvals, 1, "the approval raises the cap");
    assert_eq!(
        state.assists, 1,
        "a cost-cap approval leaves a nonzero assists count alone"
    );
    assert_step(
        &next_action(&state, &capped),
        "p01-dispatch-3",
        StepKind::Dispatch,
    );

    // The run spends a second cap's worth and parks again, naming the cap
    // in force.
    records.push(intent("p01-dispatch-3", 1, StepKind::Dispatch));
    records.push(cost("p01-dispatch-3", 5.0));
    let state = fold(&records).expect("fold");
    match next_action(&state, &capped) {
        Action::Park { detail, budget, .. } => {
            assert_eq!(budget, Some(BudgetKind::CostCap));
            assert!(
                detail.contains("10.00"),
                "the second park names the cap in force: {detail}"
            );
        }
        other => panic!("expected a second Park(budget), got {other:?}"),
    }

    let assist = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        drafted("p01-draft-1", "phase-03"),
        intent("p01-dispatch-1", 1, StepKind::Dispatch),
        dispatched("p01-dispatch-1", DispatchStatus::Complete),
        intent("p01-gates-1", 1, StepKind::Gates),
        gates("p01-gates-1", false),
        intent("p01-dispatch-2", 1, StepKind::Dispatch),
        dispatched("p01-dispatch-2", DispatchStatus::Complete),
        intent("p01-gates-2", 1, StepKind::Gates),
        gates("p01-gates-2", false),
        LedgerRecord::Parked {
            ts: ts(),
            park: "park-assists".into(),
            gate: ParkGate::Budget,
            detail: "assists".into(),
            resume: Action::Step {
                step: "p01-dispatch-3".into(),
                phase: 1,
                kind: StepKind::Dispatch,
                note: None,
            },
            budget: Some(BudgetKind::Assists),
        },
        LedgerRecord::Answered {
            ts: ts(),
            park: "park-assists".into(),
            answer: AnswerKind::Approve,
            note: None,
        },
    ];
    let state = fold(&assist).expect("fold");
    assert_eq!(state.assists, 0, "an assist-park approval resets assists");
    assert_eq!(
        state.cap_approvals, 0,
        "an assist-park approval does not raise the cap"
    );
}

#[test]
fn a_duplicate_outcome_of_an_earlier_step_is_ignored() {
    let records = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        drafted("p01-draft-1", "phase-03"),
        intent("p01-dispatch-1", 1, StepKind::Dispatch),
        dispatched("p01-dispatch-1", DispatchStatus::Complete),
        LedgerRecord::StepOutcome {
            ts: ts(),
            step: "p01-draft-1".into(),
            cost_usd: 4.0,
            result: OutcomeResult::Drafted {
                phase_id: "phase-03".into(),
                doc: "doc 2".into(),
            },
            facts: None,
        },
    ];
    let state = fold(&records).expect("the duplicate folds");
    let (_, result) = state.last_result.clone().expect("last result");
    assert_eq!(
        result,
        OutcomeResult::Dispatched {
            status: DispatchStatus::Complete
        },
        "the last result stays the dispatch"
    );
    assert_eq!(state.total_cost, 0.0, "the duplicate cost is not counted");
}

#[test]
fn a_reject_without_a_note_redrafts() {
    let park_outcome = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        drafted("p01-draft-1", "phase-03"),
        intent("p01-dispatch-1", 1, StepKind::Dispatch),
        LedgerRecord::StepOutcome {
            ts: ts(),
            step: "p01-dispatch-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::Park {
                gate: ParkGate::Dependency,
                detail: "d".into(),
            },
            facts: None,
        },
    ];
    let mut assist_budget = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        drafted("p01-draft-1", "phase-03"),
        intent("p01-dispatch-1", 1, StepKind::Dispatch),
        dispatched("p01-dispatch-1", DispatchStatus::Complete),
        intent("p01-gates-1", 1, StepKind::Gates),
        gates("p01-gates-1", false),
    ];
    let no_assists = Limits {
        max_assists: 0,
        cost_cap_usd: None,
    };
    let state = fold(&assist_budget).expect("fold");
    match next_action(&state, &no_assists) {
        Action::Park { budget, .. } => assert_eq!(budget, Some(BudgetKind::Assists)),
        other => panic!("expected Park(assists), got {other:?}"),
    }
    assist_budget.push(LedgerRecord::Parked {
        ts: ts(),
        park: "park-a".into(),
        gate: ParkGate::Budget,
        detail: "assists".into(),
        resume: Action::Step {
            step: "p01-dispatch-2".into(),
            phase: 1,
            kind: StepKind::Dispatch,
            note: None,
        },
        budget: Some(BudgetKind::Assists),
    });
    let mut park_outcome = park_outcome;
    park_outcome.push(LedgerRecord::Parked {
        ts: ts(),
        park: "park-d".into(),
        gate: ParkGate::Dependency,
        detail: "d".into(),
        resume: Action::Step {
            step: "p01-dispatch-2".into(),
            phase: 1,
            kind: StepKind::Dispatch,
            note: None,
        },
        budget: None,
    });
    for (mut records, park, limits) in [
        (park_outcome, "park-d", limits()),
        (assist_budget, "park-a", no_assists),
    ] {
        records.push(LedgerRecord::Answered {
            ts: ts(),
            park: park.into(),
            answer: AnswerKind::Reject,
            note: None,
        });
        let state = fold(&records).expect("fold");
        match next_action(&state, &limits) {
            Action::Step {
                step,
                phase,
                kind,
                note,
            } => {
                assert_eq!(step, "p01-draft-2", "{park}: the next draft id");
                assert_eq!(phase, 1, "{park}: the current phase");
                assert_eq!(kind, StepKind::Draft, "{park}: a redraft");
                assert_eq!(note, None, "{park}: no note");
            }
            other => panic!("{park}: expected a draft step, got {other:?}"),
        }
        // Once the redraft's intent lands, the reject is spent.
        records.push(intent("p01-draft-2", 1, StepKind::Draft));
        let state = fold(&records).expect("fold");
        assert!(!state.reject_pending, "{park}: the reject is spent");
    }
}

fn quota_parked(park: &str, gate: ParkGate) -> LedgerRecord {
    LedgerRecord::Parked {
        ts: ts(),
        park: park.into(),
        gate,
        detail: "rate limited".into(),
        resume: Action::Step {
            step: "p01-draft-2".into(),
            phase: 1,
            kind: StepKind::Draft,
            note: None,
        },
        budget: None,
    }
}

#[test]
fn a_resumed_record_reopens_a_quota_or_infra_park_only() {
    let base = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        LedgerRecord::StepOutcome {
            ts: ts(),
            step: "p01-draft-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::Park {
                gate: ParkGate::Quota,
                detail: "rate limited".into(),
            },
            facts: None,
        },
        quota_parked("park-1", ParkGate::Quota),
    ];
    let state = fold(&base).expect("fold");
    match auto_resume_delay(&state) {
        Some(d) => assert_eq!(d, std::time::Duration::from_secs(60), "first backoff"),
        None => panic!("a quota park resumes itself"),
    }

    let mut records = base.clone();
    records.push(LedgerRecord::Resumed {
        ts: ts(),
        park: "park-1".into(),
    });
    let state = fold(&records).expect("fold");
    assert_eq!(state.open_park, None, "the park is closed");
    assert_eq!(
        state.resumed,
        Some(Action::Step {
            step: "p01-draft-2".into(),
            phase: 1,
            kind: StepKind::Draft,
            note: None,
        }),
        "the recorded resume redrives"
    );
    assert_eq!(state.auto_resumes, 1, "the streak counts one resume");

    let infra = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        LedgerRecord::StepOutcome {
            ts: ts(),
            step: "p01-draft-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::Park {
                gate: ParkGate::Infra,
                detail: "sbx down".into(),
            },
            facts: None,
        },
        quota_parked("park-1", ParkGate::Infra),
        LedgerRecord::Resumed {
            ts: ts(),
            park: "park-1".into(),
        },
    ];
    let state = fold(&infra).expect("fold");
    assert_eq!(state.open_park, None, "an infra park closes too");
    assert_eq!(state.auto_resumes, 1);

    let blocker = vec![
        run_started(),
        quota_parked("park-1", ParkGate::Blocker),
        LedgerRecord::Resumed {
            ts: ts(),
            park: "park-1".into(),
        },
    ];
    let err = fold(&blocker).expect_err("a blocker park never resumes itself");
    assert!(err.contains("never resumes"), "{err}");

    let wrong_id = vec![
        run_started(),
        quota_parked("park-1", ParkGate::Quota),
        LedgerRecord::Resumed {
            ts: ts(),
            park: "park-2".into(),
        },
    ];
    let err = fold(&wrong_id).expect_err("a wrong park id is refused");
    assert!(err.contains("park-2"), "{err}");
}

#[test]
fn auto_resumes_resets_on_progress_and_on_an_answer() {
    let base = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        LedgerRecord::StepOutcome {
            ts: ts(),
            step: "p01-draft-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::Park {
                gate: ParkGate::Quota,
                detail: "rate limited".into(),
            },
            facts: None,
        },
        quota_parked("park-1", ParkGate::Quota),
        LedgerRecord::Resumed {
            ts: ts(),
            park: "park-1".into(),
        },
        intent("p01-draft-2", 1, StepKind::Draft),
        LedgerRecord::StepOutcome {
            ts: ts(),
            step: "p01-draft-2".into(),
            cost_usd: 0.0,
            result: OutcomeResult::Park {
                gate: ParkGate::Quota,
                detail: "still limited".into(),
            },
            facts: None,
        },
        quota_parked("park-2", ParkGate::Quota),
        LedgerRecord::Resumed {
            ts: ts(),
            park: "park-2".into(),
        },
    ];
    let state = fold(&base).expect("fold");
    assert_eq!(state.auto_resumes, 2, "two resumes in the streak");

    let mut progressed = base.clone();
    progressed.push(intent("p01-draft-3", 1, StepKind::Draft));
    progressed.push(drafted("p01-draft-3", "phase-03"));
    let state = fold(&progressed).expect("fold");
    assert_eq!(state.auto_resumes, 0, "a drafted outcome resets the streak");

    let mut answered = base.clone();
    answered.push(LedgerRecord::Answered {
        ts: ts(),
        park: "park-3".into(),
        answer: AnswerKind::Approve,
        note: None,
    });
    assert!(
        fold(&answered).is_err(),
        "no open park: the streak test uses its own park"
    );
    let mut answered = base.clone();
    answered.push(quota_parked("park-3", ParkGate::Quota));
    answered.push(LedgerRecord::Answered {
        ts: ts(),
        park: "park-3".into(),
        answer: AnswerKind::Approve,
        note: None,
    });
    let state = fold(&answered).expect("fold");
    assert_eq!(state.auto_resumes, 0, "a person's answer resets the streak");
}

#[test]
fn the_backoff_doubles_to_an_hour() {
    let parked = |gate, resumes| {
        let mut records = vec![run_started(), quota_parked("park-1", gate)];
        for _ in 0..resumes {
            records.push(LedgerRecord::Resumed {
                ts: ts(),
                park: "park-1".into(),
            });
            records.push(quota_parked("park-1", gate));
        }
        fold(&records).expect("fold")
    };
    for (resumes, secs) in [(0, 60), (1, 120), (2, 240)] {
        let state = parked(ParkGate::Quota, resumes);
        match auto_resume_delay(&state) {
            Some(d) => assert_eq!(d, std::time::Duration::from_secs(secs), "{resumes} resumes"),
            None => panic!("{resumes} resumes: a quota park resumes itself"),
        }
    }
    for resumes in [6u32, u32::MAX] {
        let state = parked(ParkGate::Quota, 6);
        let state = RunState {
            auto_resumes: resumes,
            ..state
        };
        assert_eq!(
            auto_resume_delay(&state),
            Some(std::time::Duration::from_secs(3600)),
            "{resumes} resumes cap at an hour"
        );
    }
    let blocker = parked(ParkGate::Blocker, 0);
    assert_eq!(auto_resume_delay(&blocker), None, "a blocker never resumes");
    let no_park = fold(&[run_started()]).expect("fold");
    assert_eq!(auto_resume_delay(&no_park), None, "no park, no delay");
}

#[test]
fn the_backoff_never_wraps_to_zero() {
    let parked = fold(&[run_started(), quota_parked("park-1", ParkGate::Quota)]).expect("fold");
    for resumes in (6u32..=128).chain([u32::MAX]) {
        let state = RunState {
            auto_resumes: resumes,
            ..parked.clone()
        };
        assert_eq!(
            auto_resume_delay(&state),
            Some(std::time::Duration::from_secs(3600)),
            "{resumes} resumes stay at the one-hour cap"
        );
    }
}

/// A ledger whose draft step parked on `gate` and took the run to its cap.
fn capped_inside_a_step(gate: ParkGate) -> Vec<LedgerRecord> {
    vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        LedgerRecord::StepOutcome {
            ts: ts(),
            step: "p01-draft-1".into(),
            cost_usd: 5.0,
            result: OutcomeResult::Park {
                gate,
                detail: "why".into(),
            },
            facts: None,
        },
    ]
}

#[test]
fn a_cap_reached_inside_a_step_parks_once() {
    let capped = Limits {
        max_assists: 3,
        cost_cap_usd: Some(5.0),
    };
    let mut records = capped_inside_a_step(ParkGate::Budget);
    let action = next_action(&fold(&records).expect("fold"), &capped);
    let Action::Park {
        gate,
        detail,
        resume,
        budget,
    } = action
    else {
        panic!("expected a park, got {action:?}");
    };
    assert_eq!(
        (gate, budget),
        (ParkGate::Budget, Some(BudgetKind::CostCap))
    );
    assert_step(&resume, "p01-draft-2", StepKind::Draft);

    records.push(LedgerRecord::Parked {
        ts: ts(),
        park: "park-1".into(),
        gate,
        detail,
        resume: *resume,
        budget,
    });
    records.push(LedgerRecord::Answered {
        ts: ts(),
        park: "park-1".into(),
        answer: AnswerKind::Approve,
        note: None,
    });
    assert_step(
        &next_action(&fold(&records).expect("fold"), &capped),
        "p01-draft-2",
        StepKind::Draft,
    );

    // A park a person must still see is not swallowed by the cap's.
    let records = capped_inside_a_step(ParkGate::ContractDoc);
    match next_action(&fold(&records).expect("fold"), &capped) {
        Action::Park { resume, .. } => assert!(
            matches!(
                *resume,
                Action::Park {
                    gate: ParkGate::ContractDoc,
                    ..
                }
            ),
            "the contract-doc park is next: {resume:?}"
        ),
        other => panic!("expected a park, got {other:?}"),
    }
}

fn outcome(step: &str, cost_usd: f64, result: OutcomeResult) -> LedgerRecord {
    LedgerRecord::StepOutcome {
        ts: ts(),
        step: step.into(),
        cost_usd,
        result,
        facts: None,
    }
}

fn proposed(gate: ParkGate, outcome: OutcomeResult) -> OutcomeResult {
    OutcomeResult::Proposed {
        gate,
        detail: "a watched file changed".into(),
        start: "c0ffee".into(),
        outcome: Box::new(outcome),
    }
}

fn a_draft() -> OutcomeResult {
    OutcomeResult::Drafted {
        phase_id: "phase-03".into(),
        doc: "doc".into(),
    }
}

fn parked_on(gate: ParkGate) -> OutcomeResult {
    OutcomeResult::Park {
        gate,
        detail: "stopped".into(),
    }
}

fn capped(cap: f64) -> Limits {
    Limits {
        max_assists: 3,
        cost_cap_usd: Some(cap),
    }
}

/// Writes the park the driver would write now, which must be at `gate`, and
/// a person's answer to it.
fn park_and_answer(
    records: &mut Vec<LedgerRecord>,
    limits: &Limits,
    gate: ParkGate,
    answer: AnswerKind,
    note: Option<&str>,
) {
    let state = fold(records).expect("fold");
    let Action::Park {
        gate: found,
        detail,
        resume,
        budget,
    } = next_action(&state, limits)
    else {
        panic!("no park: {:?}", next_action(&state, limits));
    };
    assert_eq!(found, gate, "{detail}");
    let park = format!("park-{}", records.len());
    records.push(LedgerRecord::Parked {
        ts: ts(),
        park: park.clone(),
        gate: found,
        detail,
        resume: *resume,
        budget,
    });
    records.push(LedgerRecord::Answered {
        ts: ts(),
        park,
        answer,
        note: note.map(str::to_string),
    });
}

/// The next action, which must be the step `step`, and its note.
fn next_note(records: &[LedgerRecord], limits: &Limits, step: &str) -> Option<String> {
    let state = fold(records).expect("fold");
    match next_action(&state, limits) {
        Action::Step { step: s, note, .. } => {
            assert_eq!(s, step);
            note
        }
        other => panic!("expected {step}, got {other:?}"),
    }
}

fn undo_of(records: &[LedgerRecord]) -> Option<String> {
    fold(records).expect("fold").undo_to
}

#[test]
fn approving_a_proposed_change_keeps_it() {
    let mut records = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        outcome(
            "p01-draft-1",
            0.0,
            proposed(ParkGate::ContractDoc, a_draft()),
        ),
    ];
    let state = fold(&records).expect("fold");
    assert_eq!(state.phase_id, None, "nobody approved it yet");
    match next_action(&state, &limits()) {
        Action::Park {
            gate,
            detail,
            resume,
            budget,
        } => {
            assert_eq!(gate, ParkGate::ContractDoc);
            assert_eq!(detail, "a watched file changed");
            assert_eq!(budget, None);
            assert_step(&resume, "p01-dispatch-1", StepKind::Dispatch);
        }
        other => panic!("expected a park, got {other:?}"),
    }
    park_and_answer(
        &mut records,
        &limits(),
        ParkGate::ContractDoc,
        AnswerKind::Approve,
        None,
    );
    let state = fold(&records).expect("fold");
    assert_eq!(state.phase_id.as_deref(), Some("phase-03"));
    assert_eq!(state.outcomes.get("p01-draft-1"), Some(&a_draft()));
    assert_eq!(state.last_result.map(|(_, r)| r), Some(a_draft()));
    assert_eq!(undo_of(&records), None);
    assert_eq!(next_note(&records, &limits(), "p01-dispatch-1"), None);

    let done = OutcomeResult::Dispatched {
        status: DispatchStatus::Complete,
    };
    records.push(intent("p01-dispatch-1", 1, StepKind::Dispatch));
    records.push(outcome(
        "p01-dispatch-1",
        0.0,
        proposed(ParkGate::Dependency, done),
    ));
    park_and_answer(
        &mut records,
        &limits(),
        ParkGate::Dependency,
        AnswerKind::Approve,
        None,
    );
    assert_eq!(next_note(&records, &limits(), "p01-gates-1"), None);
}

#[test]
fn an_approved_last_change_goes_on_to_the_boundary() {
    let mut records = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        outcome(
            "p01-draft-1",
            0.0,
            proposed(ParkGate::ContractDoc, OutcomeResult::MilestoneComplete),
        ),
    ];
    for gate in [ParkGate::ContractDoc, ParkGate::Boundary] {
        park_and_answer(&mut records, &limits(), gate, AnswerKind::Approve, None);
    }
    let action = next_action(&fold(&records).expect("fold"), &limits());
    assert_eq!(
        action,
        Action::Finish {
            reason: FinishReason::Finished
        }
    );
}

#[test]
fn a_kept_change_of_a_step_the_endpoint_ended_runs_on() {
    let mut records = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        outcome("p01-draft-1", 0.0, a_draft()),
        intent("p01-dispatch-1", 1, StepKind::Dispatch),
        outcome(
            "p01-dispatch-1",
            0.0,
            proposed(ParkGate::Dependency, parked_on(ParkGate::Infra)),
        ),
    ];
    for gate in [ParkGate::Dependency, ParkGate::Infra] {
        park_and_answer(&mut records, &limits(), gate, AnswerKind::Approve, None);
    }
    let state = fold(&records).expect("the run");
    match next_action(&state, &limits()) {
        Action::Step { step, .. } => assert_eq!(step, "p01-dispatch-2"),
        other => panic!("expected the next dispatch, got {other:?}"),
    }
}

#[test]
fn rejecting_a_proposed_change_asks_for_its_undo() {
    let mut records = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        outcome(
            "p01-draft-1",
            0.0,
            proposed(ParkGate::ContractDoc, a_draft()),
        ),
    ];
    park_and_answer(
        &mut records,
        &limits(),
        ParkGate::ContractDoc,
        AnswerKind::Reject,
        Some("leave it alone"),
    );
    assert_eq!(undo_of(&records).as_deref(), Some("c0ffee"));
    assert_eq!(
        next_note(&records, &limits(), "p01-draft-2").as_deref(),
        Some("leave it alone")
    );
    records.push(intent("p01-draft-2", 1, StepKind::Draft));
    assert_eq!(undo_of(&records).as_deref(), Some("c0ffee"), "not done yet");
    records.push(outcome("p01-draft-2", 0.0, parked_on(ParkGate::Quota)));
    assert_eq!(undo_of(&records).as_deref(), Some("c0ffee"), "a park");
    park_and_answer(
        &mut records,
        &limits(),
        ParkGate::Quota,
        AnswerKind::Approve,
        None,
    );
    records.push(intent("p01-draft-3", 1, StepKind::Draft));
    let error = OutcomeResult::Error {
        detail: "broken".into(),
    };
    records.push(outcome("p01-draft-3", 0.0, error));
    assert_eq!(undo_of(&records).as_deref(), Some("c0ffee"), "an error");
    park_and_answer(
        &mut records,
        &limits(),
        ParkGate::Infra,
        AnswerKind::Approve,
        None,
    );
    records.push(intent("p01-draft-4", 1, StepKind::Draft));
    records.push(drafted("p01-draft-4", "phase-03"));
    assert_eq!(undo_of(&records), None, "the step finished");

    let mut blocked = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        outcome("p01-draft-1", 0.0, parked_on(ParkGate::Blocker)),
    ];
    park_and_answer(
        &mut blocked,
        &limits(),
        ParkGate::Blocker,
        AnswerKind::Reject,
        None,
    );
    assert_eq!(undo_of(&blocked), None, "no change to undo");
}

#[test]
fn a_cap_over_a_proposed_change_decides_nothing() {
    let cap = capped(1.0);
    let over = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        outcome(
            "p01-draft-1",
            1.5,
            proposed(ParkGate::ContractDoc, a_draft()),
        ),
    ];
    let approve = AnswerKind::Approve;
    let mut records = over.clone();
    park_and_answer(&mut records, &cap, ParkGate::Budget, approve, None);
    assert_eq!(fold(&records).expect("fold").phase_id, None);
    park_and_answer(&mut records, &cap, ParkGate::ContractDoc, approve, None);
    assert_eq!(next_note(&records, &cap, "p01-dispatch-1"), None);

    let mut rejected = over;
    park_and_answer(
        &mut rejected,
        &cap,
        ParkGate::Budget,
        AnswerKind::Reject,
        None,
    );
    assert_eq!(undo_of(&rejected).as_deref(), Some("c0ffee"));

    // The cap is only reached for a run whose change is already approved.
    let mut later = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        outcome(
            "p01-draft-1",
            1.5,
            proposed(ParkGate::ContractDoc, a_draft()),
        ),
    ];
    park_and_answer(&mut later, &limits(), ParkGate::ContractDoc, approve, None);
    park_and_answer(&mut later, &cap, ParkGate::Budget, AnswerKind::Reject, None);
    assert_eq!(undo_of(&later), None, "the change was approved");
}

#[test]
fn a_reject_over_the_cost_cap_is_not_lost() {
    let cap = capped(1.0);
    let mut records = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        outcome("p01-draft-1", 0.5, parked_on(ParkGate::Blocker)),
    ];
    let reject = AnswerKind::Reject;
    let note = Some("split it");
    park_and_answer(&mut records, &cap, ParkGate::Blocker, reject, note);
    let mut again = records.clone();

    // The person lowered the cap meanwhile.
    let cap = capped(0.4);
    park_and_answer(
        &mut records,
        &cap,
        ParkGate::Budget,
        AnswerKind::Approve,
        None,
    );
    assert_eq!(
        next_note(&records, &cap, "p01-draft-2").as_deref(),
        Some("split it")
    );

    // A second reject, at the cap's park: without a note it keeps the first's.
    park_and_answer(&mut again, &cap, ParkGate::Budget, reject, None);
    let state = fold(&again).expect("fold");
    assert_eq!(state.pending_note.as_deref(), Some("split it"));
}

#[test]
fn a_step_that_parks_keeps_its_note() {
    let mut records = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        outcome("p01-draft-1", 0.0, parked_on(ParkGate::Blocker)),
    ];
    park_and_answer(
        &mut records,
        &limits(),
        ParkGate::Blocker,
        AnswerKind::Reject,
        Some("split it"),
    );
    // Twice: the note must also survive the resumed step's own park.
    for n in 2..4 {
        let step = format!("p01-draft-{n}");
        assert_eq!(
            next_note(&records, &limits(), &step).as_deref(),
            Some("split it")
        );
        records.push(intent(&step, 1, StepKind::Draft));
        records.push(outcome(&step, 0.0, parked_on(ParkGate::Quota)));
        park_and_answer(
            &mut records,
            &limits(),
            ParkGate::Quota,
            AnswerKind::Approve,
            None,
        );
    }
    records.push(intent("p01-draft-4", 1, StepKind::Draft));
    records.push(drafted("p01-draft-4", "phase-03"));
    assert_eq!(next_note(&records, &limits(), "p01-dispatch-1"), None);
    records.push(intent("p01-dispatch-1", 1, StepKind::Dispatch));
    records.push(outcome("p01-dispatch-1", 0.0, parked_on(ParkGate::Quota)));
    park_and_answer(
        &mut records,
        &limits(),
        ParkGate::Quota,
        AnswerKind::Approve,
        None,
    );
    assert_eq!(next_note(&records, &limits(), "p01-dispatch-2"), None);
}

#[test]
fn the_architects_steps_are_kept_in_order() {
    let mut state = RunState::default();
    for (step, kind) in [
        ("p01-draft-1", StepKind::Draft),
        ("p01-dispatch-1", StepKind::Dispatch),
        ("p01-escalate-1", StepKind::Escalate),
        ("p01-draft-2", StepKind::Draft),
    ] {
        state.open_step = Some(StepRef {
            step: step.into(),
            phase: 1,
            kind,
        });
        let outcome = LedgerRecord::StepOutcome {
            step: step.into(),
            cost_usd: 0.0,
            result: OutcomeResult::Refined,
            ts: Utc::now(),
            facts: None,
        };
        apply(&mut state, &outcome).expect("the outcome");
        apply(&mut state, &outcome).expect("a duplicate");
    }
    let steps = ["p01-draft-1", "p01-escalate-1", "p01-draft-2"];
    assert_eq!(state.architect_steps, steps);
}

/// An outcome that carries nothing.
fn ended(step: &str, result: OutcomeResult) -> LedgerRecord {
    LedgerRecord::StepOutcome {
        ts: ts(),
        step: step.into(),
        cost_usd: 0.0,
        result,
        facts: None,
    }
}

/// Phase 1 up to its first dispatch, which ended as `status`.
fn first_dispatch(status: DispatchStatus) -> Vec<LedgerRecord> {
    vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        drafted("p01-draft-1", "01"),
        intent("p01-dispatch-1", 1, StepKind::Dispatch),
        dispatched("p01-dispatch-1", status),
    ]
}

/// The next action after `records`, and the assists spent by then.
fn after(records: &[LedgerRecord]) -> (Action, u32) {
    let state = fold(records).expect("fold");
    (next_action(&state, &limits()), state.assists)
}

#[test]
fn a_failed_executor_goes_to_the_architect() {
    for status in [DispatchStatus::HardFail, DispatchStatus::BudgetExceeded] {
        let mut records = first_dispatch(status);
        assert_step(&after(&records).0, "p01-escalate-1", StepKind::Escalate);
        // Its assists have a limit too.
        let none_left = Limits {
            max_assists: 0,
            cost_cap_usd: None,
        };
        let state = fold(&records).expect("fold");
        match next_action(&state, &none_left) {
            Action::Park { resume, budget, .. } => {
                assert_eq!(budget, Some(BudgetKind::Assists));
                assert_step(&resume, "p01-escalate-1", StepKind::Escalate);
            }
            other => panic!("expected a park, got {other:?}"),
        }
        records.push(intent("p01-escalate-1", 1, StepKind::Escalate));
        assert_eq!(after(&records).1, 1);
    }
}

#[test]
fn gates_go_back_to_the_executor_once() {
    let mut records = first_dispatch(DispatchStatus::Complete);
    records.push(intent("p01-gates-1", 1, StepKind::Gates));
    records.push(gates("p01-gates-1", false));
    assert_step(&after(&records).0, "p01-dispatch-2", StepKind::Dispatch);
    records.push(intent("p01-dispatch-2", 1, StepKind::Dispatch));
    records.push(dispatched("p01-dispatch-2", DispatchStatus::Complete));
    records.push(intent("p01-gates-2", 1, StepKind::Gates));
    records.push(gates("p01-gates-2", false));
    let (next, assists) = after(&records);
    assert_step(&next, "p01-escalate-1", StepKind::Escalate);
    assert_eq!(assists, 1);

    // The next phase begins anew.
    records.push(intent("p02-draft-1", 2, StepKind::Draft));
    records.push(drafted("p02-draft-1", "02"));
    records.push(intent("p02-dispatch-1", 2, StepKind::Dispatch));
    records.push(dispatched("p02-dispatch-1", DispatchStatus::Complete));
    records.push(intent("p02-gates-1", 2, StepKind::Gates));
    records.push(gates("p02-gates-1", false));
    assert_step(&after(&records).0, "p02-dispatch-2", StepKind::Dispatch);
}

#[test]
fn an_escalation_counts_one_assist() {
    // Refined: the dispatch is not counted again.
    let mut records = first_dispatch(DispatchStatus::HardFail);
    records.push(intent("p01-escalate-1", 1, StepKind::Escalate));
    let decided = records.len();
    records.push(ended("p01-escalate-1", OutcomeResult::Refined));
    assert_step(&after(&records).0, "p01-dispatch-2", StepKind::Dispatch);
    records.push(intent("p01-dispatch-2", 1, StepKind::Dispatch));
    assert_eq!(after(&records).1, 1);
    // Once the architect had the phase, failed gates go to it.
    records.push(dispatched("p01-dispatch-2", DispatchStatus::Complete));
    records.push(intent("p01-gates-1", 1, StepKind::Gates));
    records.push(gates("p01-gates-1", false));
    assert_step(&after(&records).0, "p01-escalate-2", StepKind::Escalate);

    // Taken over: neither the takeover nor its gates count.
    records.truncate(decided);
    records.push(ended("p01-escalate-1", OutcomeResult::TakeoverChosen));
    assert_step(&after(&records).0, "p01-takeover-1", StepKind::Takeover);
    records.push(intent("p01-takeover-1", 1, StepKind::Takeover));
    records.push(ended("p01-takeover-1", OutcomeResult::TakenOver));
    let (next, assists) = after(&records);
    assert_step(&next, "p01-gates-1", StepKind::Gates);
    assert_eq!(assists, 1);
    records.push(intent("p01-gates-1", 1, StepKind::Gates));
    records.push(gates("p01-gates-1", false));
    assert_step(&after(&records).0, "p01-escalate-2", StepKind::Escalate);
    let state = fold(&records).expect("fold");
    assert_eq!(
        state.architect_steps.last().map(String::as_str),
        Some("p01-takeover-1")
    );

    // One that runs again after a park is the same assist.
    records.truncate(decided);
    let gate = ParkGate::Infra;
    let detail = "down".to_string();
    records.push(ended(
        "p01-escalate-1",
        OutcomeResult::Park { gate, detail },
    ));
    let Action::Park { resume, .. } = after(&records).0 else {
        panic!("expected a park");
    };
    assert_step(&resume, "p01-escalate-2", StepKind::Escalate);
    records.push(LedgerRecord::Parked {
        ts: ts(),
        park: "k".into(),
        gate,
        detail: "down".into(),
        resume: *resume,
        budget: None,
    });
    records.push(LedgerRecord::Resumed {
        ts: ts(),
        park: "k".into(),
    });
    records.push(intent("p01-escalate-2", 1, StepKind::Escalate));
    assert_eq!(after(&records).1, 1);
}

#[test]
fn a_step_that_runs_again_counts_its_assist_once() {
    let mut records = first_dispatch(DispatchStatus::HardFail);
    let step = StepRef {
        step: "p01-escalate-1".into(),
        phase: 1,
        kind: StepKind::Escalate,
    };
    assert_eq!(assists_with(&fold(&records).expect("fold"), &step), 1);
    records.push(intent("p01-escalate-1", 1, StepKind::Escalate));
    assert_eq!(assists_with(&fold(&records).expect("fold"), &step), 1);
}

#[test]
fn the_time_shown_is_the_newest_steps() {
    let later = ts() + chrono::Duration::minutes(7);
    let mut second = intent("p01-dispatch-1", 1, StepKind::Dispatch);
    if let LedgerRecord::StepIntent { ts, .. } = &mut second {
        *ts = later;
    }
    let first = [
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        drafted("p01-draft-1", "phase-01"),
    ];
    assert_eq!(fold(&first).expect("folds").step_started, Some(ts()));
    let both = [&first[..], &[second]].concat();
    assert_eq!(fold(&both).expect("folds").step_started, Some(later));
}

/// A run from a goal, whose planning step ended with `result`.
fn planned(result: OutcomeResult) -> Vec<LedgerRecord> {
    let mut first = run_started();
    if let LedgerRecord::RunStarted { goal, .. } = &mut first {
        *goal = Some("a login page".into());
    }
    let begun = intent("p01-scope-1", 1, StepKind::Scope);
    vec![first, begun, ended("p01-scope-1", result)]
}

fn a_scope() -> OutcomeResult {
    OutcomeResult::Proposed {
        gate: ParkGate::Boundary,
        detail: "approve the scope".into(),
        start: "abc123".into(),
        outcome: Box::new(OutcomeResult::Scoped),
    }
}

/// `records`, parked as the machine says and answered.
fn answered(mut records: Vec<LedgerRecord>, answer: AnswerKind) -> Vec<LedgerRecord> {
    let Action::Park {
        gate,
        detail,
        resume,
        budget,
    } = after(&records).0
    else {
        panic!("expected a park");
    };
    let park = format!("k{}", records.len());
    records.push(LedgerRecord::Parked {
        ts: ts(),
        park: park.clone(),
        gate,
        detail,
        resume: *resume,
        budget,
    });
    records.push(LedgerRecord::Answered {
        ts: ts(),
        park,
        answer,
        note: Some("smaller".into()),
    });
    records
}

#[test]
fn a_goal_is_planned_and_approved_before_the_first_draft() {
    let records = planned(a_scope());
    assert_step(&after(&records[..1]).0, "p01-scope-1", StepKind::Scope);
    let Action::Park { gate, .. } = after(&records).0 else {
        panic!("a scope waits for a person");
    };
    assert_eq!(gate, ParkGate::Boundary);
    let mut approved = answered(records, AnswerKind::Approve);
    let state = fold(&approved).expect("folds");
    assert_eq!(state.outcomes["p01-scope-1"], OutcomeResult::Scoped);
    assert_eq!(state.architect_steps, ["p01-scope-1"]);
    assert_step(&after(&approved).0, "p01-draft-1", StepKind::Draft);

    // From here on a reject is about the phase.
    approved.push(intent("p01-draft-1", 1, StepKind::Draft));
    let detail = "why".to_string();
    let gate = ParkGate::Blocker;
    approved.push(ended("p01-draft-1", OutcomeResult::Park { gate, detail }));
    let rejected = answered(approved, AnswerKind::Reject);
    assert_step(&after(&rejected).0, "p01-draft-2", StepKind::Draft);
}

#[test]
fn a_rejected_scope_is_undone_and_planned_again() {
    let rejected = answered(planned(a_scope()), AnswerKind::Reject);
    let state = fold(&rejected).expect("folds");
    assert_eq!(state.undo_to.as_deref(), Some("abc123"));
    let Action::Step { step, note, .. } = after(&rejected).0 else {
        panic!("expected a step");
    };
    assert_eq!(step, "p01-scope-2");
    assert_eq!(note.as_deref(), Some("smaller"));

    // One that found no plan is asked for one again too.
    let gate = ParkGate::Blocker;
    let detail = "what page?".to_string();
    let stuck = planned(OutcomeResult::Park { gate, detail });
    let rejected = answered(stuck, AnswerKind::Reject);
    assert_step(&after(&rejected).0, "p01-scope-2", StepKind::Scope);
}

#[test]
fn a_cap_reached_around_the_plan_keeps_the_way() {
    let cap = Limits {
        cost_cap_usd: Some(0.0),
        ..limits()
    };
    let rejected = |mut records: Vec<LedgerRecord>| {
        records.push(LedgerRecord::Parked {
            ts: ts(),
            park: "cap".into(),
            gate: ParkGate::Budget,
            detail: "cap".into(),
            resume: match next_action(&fold(&records).expect("folds"), &cap) {
                Action::Park { resume, .. } => *resume,
                other => panic!("expected the cap, got {other:?}"),
            },
            budget: Some(BudgetKind::CostCap),
        });
        records.push(LedgerRecord::Answered {
            ts: ts(),
            park: "cap".into(),
            answer: AnswerKind::Reject,
            note: None,
        });
        after(&records).0
    };
    let first = planned(a_scope())[..1].to_vec();
    assert_step(&rejected(first), "p01-scope-1", StepKind::Scope);
    let approved = answered(planned(a_scope()), AnswerKind::Approve);
    assert_step(&rejected(approved), "p01-draft-1", StepKind::Draft);
}

#[test]
fn an_approvals_note_waits_for_the_architects_work() {
    const SERDE: &str = "In phase 01, asked about a dependency: serde is fine";
    let said = |records: &[LedgerRecord]| {
        let state = fold(records).expect("folds");
        (state.approval_notes, state.approval_is_newer)
    };
    let answer = |records: &mut Vec<LedgerRecord>, gate, answer, note| {
        park_and_answer(records, &limits(), gate, answer, Some(note));
    };
    let (yes, no) = (AnswerKind::Approve, AnswerKind::Reject);
    let list = |notes: &[&str]| notes.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    let complete = OutcomeResult::Dispatched {
        status: DispatchStatus::Complete,
    };
    let mut records = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        drafted("p01-draft-1", "01"),
        intent("p01-dispatch-1", 1, StepKind::Dispatch),
        ended("p01-dispatch-1", proposed(ParkGate::Dependency, complete)),
    ];
    answer(&mut records, ParkGate::Dependency, yes, "serde is fine");

    // The gates read no note. The reviewer reads it, and the architect after it.
    records.push(intent("p01-gates-1", 1, StepKind::Gates));
    records.push(gates("p01-gates-1", true));
    records.push(intent("p01-review-1", 1, StepKind::Review));
    records.push(reviewed("p01-review-1", ReviewVerdict::Bounced));
    records.push(intent("p01-escalate-1", 1, StepKind::Escalate));
    assert_eq!(said(&records), (list(&[SERDE]), true));

    // A step that parks has not used it up, nor has a change that is rejected.
    records.push(ended("p01-escalate-1", parked_on(ParkGate::Blocker)));
    answer(&mut records, ParkGate::Blocker, yes, "look again");
    records.push(intent("p01-escalate-2", 1, StepKind::Escalate));
    let change = proposed(ParkGate::ContractDoc, OutcomeResult::Refined);
    records.push(ended("p01-escalate-2", change.clone()));
    let both = list(&[SERDE, "In phase 01, asked about a blocker: look again"]);
    let mut rejected = records.clone();
    answer(&mut rejected, ParkGate::ContractDoc, no, "not that file");
    assert_eq!(said(&rejected), (both, false));

    // A change that is kept has.
    answer(&mut records, ParkGate::ContractDoc, yes, "and the tests");
    assert_eq!(
        said(&records),
        (
            list(&["In phase 01, asked about a contract doc: and the tests"]),
            true
        )
    );
    records.push(intent("p01-dispatch-2", 1, StepKind::Dispatch));
    records.push(dispatched("p01-dispatch-2", DispatchStatus::HardFail));
    records.push(intent("p01-escalate-3", 1, StepKind::Escalate));
    records.push(ended("p01-escalate-3", OutcomeResult::Refined));
    assert!(said(&records).0.is_empty());
}

#[test]
fn a_note_names_no_earlier_phase_before_the_draft() {
    let mut records = vec![
        run_started(),
        intent("p01-draft-1", 1, StepKind::Draft),
        drafted("p01-draft-1", "01a"),
        intent("p02-draft-1", 2, StepKind::Draft),
        ended("p02-draft-1", parked_on(ParkGate::Blocker)),
    ];
    let yes = AnswerKind::Approve;
    park_and_answer(&mut records, &limits(), ParkGate::Blocker, yes, Some("go"));
    let notes = fold(&records).expect("folds").approval_notes;
    assert_eq!(notes, ["In phase 2, asked about a blocker: go"]);
}
