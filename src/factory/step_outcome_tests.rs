// Included by `step_outcome.rs` behind `#[cfg(test)]`, so this file is test
// code even though it has no `#[cfg(test)]` of its own.
use super::*;
use crate::ai::filter::init_masking;
use crate::factory::ledger::ReviewVerdict;
use crate::factory::roles::{ArchitectResult, Finding, ReviewResult, ReviewerResult, Severity};

fn detail_of(outcome: &OutcomeResult) -> Option<&str> {
    match outcome {
        OutcomeResult::Park { gate: _, detail } => Some(detail),
        _ => None,
    }
}

fn gate_of(outcome: &OutcomeResult) -> Option<ParkGate> {
    match outcome {
        OutcomeResult::Park { gate, .. } => Some(*gate),
        _ => None,
    }
}

fn assert_parks(outcome: &OutcomeResult, gate: ParkGate) {
    assert_eq!(gate_of(outcome), Some(gate), "gate: {outcome:?}");
    assert!(detail_of(outcome).is_some(), "a park has a detail");
}

#[test]
fn every_step_end_has_an_outcome() {
    let _masking =
        crate::util::UnpoisonExt::unwrap_or_log(crate::ai::filter::MASKING_TEST_LOCK.lock());
    init_masking(&[]);

    let review = ReviewerResult::Reviewed(ReviewResult {
        verdict: ReviewVerdict::Approved,
        summary: "fine".into(),
        findings: vec![],
        checks_run: vec![],
    });
    let drafted = ArchitectResult::Drafted {
        path: "docs/dev/phase-03.md".into(),
        phase_id: "03".into(),
    };
    let ends: Vec<(StepEnd, OutcomeResult)> = vec![
        (
            StepEnd::Architect(drafted.clone()),
            OutcomeResult::Drafted {
                phase_id: "03".into(),
                doc: "docs/dev/phase-03.md".into(),
            },
        ),
        (
            StepEnd::Review(review.clone()),
            OutcomeResult::Reviewed {
                verdict: ReviewVerdict::Approved,
                commit: None,
            },
        ),
        (
            StepEnd::Review(review),
            OutcomeResult::Reviewed {
                verdict: ReviewVerdict::Approved,
                commit: None,
            },
        ),
        (
            StepEnd::Review(ReviewerResult::Reviewed(ReviewResult {
                verdict: ReviewVerdict::Bounced,
                summary: "no".into(),
                findings: vec![Finding {
                    file: "a.rs".into(),
                    line: Some(1),
                    summary: "b".into(),
                    severity: Severity::Blocker,
                    kind: crate::factory::facts::FindingKind::Bug,
                }],
                checks_run: vec![],
            })),
            OutcomeResult::Reviewed {
                verdict: ReviewVerdict::Bounced,
                commit: None,
            },
        ),
    ];
    for (end, expected) in ends {
        let outcome = step_outcome(&end, None);
        assert_eq!(outcome, expected, "the end maps to its outcome: {end:?}");
    }
    let outcome = step_outcome(
        &StepEnd::Review(ReviewerResult::Reviewed(ReviewResult {
            verdict: ReviewVerdict::Approved,
            summary: "fine".into(),
            findings: vec![],
            checks_run: vec![],
        })),
        Some("abc".into()),
    );
    assert_eq!(
        outcome,
        OutcomeResult::Reviewed {
            verdict: ReviewVerdict::Approved,
            commit: Some("abc".into()),
        },
        "a commit goes through"
    );

    let parked: Vec<(StepEnd, ParkGate)> = vec![
        (
            StepEnd::Architect(ArchitectResult::Blocked {
                blocker: "cannot draft".into(),
            }),
            ParkGate::Blocker,
        ),
        (
            StepEnd::Review(ReviewerResult::Blocked {
                blocker: "cannot review".into(),
            }),
            ParkGate::Blocker,
        ),
        (
            StepEnd::InvalidResult("bad result twice".into()),
            ParkGate::Blocker,
        ),
        (StepEnd::NoResult, ParkGate::Blocker),
        (
            StepEnd::Rejected("the request was wrong".into()),
            ParkGate::Blocker,
        ),
        (StepEnd::TurnBudget, ParkGate::Budget),
        (StepEnd::CostCap { spent_usd: 1.25 }, ParkGate::Budget),
        (StepEnd::Quota("rate limited".into()), ParkGate::Quota),
        (StepEnd::DailyCap("daily cap".into()), ParkGate::Quota),
        (
            StepEnd::Infra("the stream never finished".into()),
            ParkGate::Infra,
        ),
    ];
    for (end, gate) in parked {
        assert_parks(&step_outcome(&end, None), gate);
    }
}

/// A blocked executor is no park: the architect looks at it first.
#[test]
fn an_executors_end_is_a_dispatch() {
    let done = WorkResult::Done {
        summary: "s".into(),
        notes: None,
    };
    let blocked = WorkResult::Blocked {
        blocker: "b".into(),
    };
    for (work, status) in [
        (done, DispatchStatus::Complete),
        (blocked, DispatchStatus::HardFail),
    ] {
        assert_eq!(
            step_outcome(&StepEnd::Work(work), None),
            OutcomeResult::Dispatched { status }
        );
    }
}

#[test]
fn a_secret_in_a_detail_is_masked() {
    let _masking =
        crate::util::UnpoisonExt::unwrap_or_log(crate::ai::filter::MASKING_TEST_LOCK.lock());
    init_masking(&[]);

    let secret = "ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefgh01";
    for end in [
        StepEnd::Rejected(format!("the request carried {secret}")),
        StepEnd::Infra(format!("the error carried {secret}")),
        StepEnd::Architect(ArchitectResult::Blocked {
            blocker: format!("blocked by {secret}"),
        }),
        StepEnd::Review(ReviewerResult::Blocked {
            blocker: format!("blocked by {secret}"),
        }),
    ] {
        let outcome = step_outcome(&end, None);
        let detail = detail_of(&outcome).expect("a park");
        assert!(
            !detail.contains(secret),
            "{end:?}: the secret is masked: {detail}"
        );
        assert!(
            detail.contains("<GITHUB_TOKEN>"),
            "{end:?}: the mask token is there: {detail}"
        );
    }
}

#[test]
fn a_control_character_does_not_hide_a_secret() {
    let _masking =
        crate::util::UnpoisonExt::unwrap_or_log(crate::ai::filter::MASKING_TEST_LOCK.lock());
    init_masking(&[]);
    let end = StepEnd::Infra("a\x1b[31m\r\nghp_ABCDEFGHIJ\0KLMNOPQRSTUVWXYZabcdefgh01".into());
    let outcome = step_outcome(&end, None);
    assert_eq!(detail_of(&outcome), Some("a[31m\n<GITHUB_TOKEN>"));
    let outcome = step_outcome(&StepEnd::Infra(String::new()), None);
    assert!(detail_of(&outcome).is_some_and(|d| !d.is_empty()));
}

#[test]
fn a_detail_of_5000_bytes_is_cut_to_2000_on_a_character_boundary() {
    let long = "é".repeat(5000);
    let outcome = step_outcome(&StepEnd::Infra(long), None);
    let detail = detail_of(&outcome).expect("a park");
    assert!(
        detail.len() <= 2000,
        "cut to at most 2,000 bytes: {}",
        detail.len()
    );
    assert!(detail.is_char_boundary(detail.len()), "on a boundary");
    assert!(detail.chars().all(|c| c == 'é'), "only é");
}

#[test]
fn a_proposed_detail_is_masked_and_cut() {
    let _masking =
        crate::util::UnpoisonExt::unwrap_or_log(crate::ai::filter::MASKING_TEST_LOCK.lock());
    init_masking(&[]);
    let text = format!(
        "ghp_ABCDEFGHIJ\0KLMNOPQRSTUVWXYZabcdefgh01 {}",
        "é".repeat(5000)
    );
    let as_a_park = step_outcome(&StepEnd::Infra(text.clone()), None);
    let detail = detail_of(&as_a_park).expect("a park");
    assert!(detail.starts_with("<GITHUB_TOKEN>") && detail.len() <= 2000);
    assert_eq!(
        proposed(
            OutcomeResult::MilestoneComplete,
            ParkGate::Dependency,
            &text,
            "c0ffee"
        ),
        OutcomeResult::Proposed {
            gate: ParkGate::Dependency,
            detail: detail.to_string(),
            start: "c0ffee".into(),
            outcome: Box::new(OutcomeResult::MilestoneComplete),
        }
    );
}
