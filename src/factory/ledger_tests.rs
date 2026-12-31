// Included by `ledger.rs` behind `#[cfg(test)]`, so this file is test code
// even though it has no `#[cfg(test)]` of its own.
use super::*;

use chrono::TimeZone;
use tempfile::tempdir;

fn fixed_ts() -> chrono::DateTime<chrono::Utc> {
    chrono::Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap()
}

#[test]
fn a_run_id_round_trips_and_refuses_bad_text() {
    let id = RunId::new(fixed_ts(), "ab12");
    assert_eq!(id.as_str(), "r20260102-030405-ab12");
    let parsed = RunId::parse(id.as_str()).expect("round-trip");
    assert_eq!(parsed, id);

    for bad in ["", "../x", "a/b", "R1"] {
        let err = RunId::parse(bad).expect_err("refused");
        assert!(err.contains(bad), "error {err:?} does not name {bad:?}");
    }
}

fn one_of_each() -> Vec<LedgerRecord> {
    let ts = fixed_ts();
    let resume = crate::factory::Action::Finish {
        reason: FinishReason::Finished,
    };
    vec![
        LedgerRecord::RunStarted {
            ts,
            run: "r20260102-030405-ab12".into(),
            repo: "/repo".into(),
            milestone: "M54".into(),
            branch: "factory/m54".into(),
            base_sha: "abc123".into(),
            goal: None,
        },
        LedgerRecord::StepIntent {
            ts,
            step: "p01-draft-1".into(),
            phase: 1,
            kind: StepKind::Draft,
        },
        LedgerRecord::StepOutcome {
            ts,
            step: "p01-draft-1".into(),
            cost_usd: 0.5,
            result: OutcomeResult::Drafted {
                phase_id: "phase-03".into(),
                doc: "# doc".into(),
            },
            facts: None,
        },
        LedgerRecord::StepOutcome {
            ts,
            step: "p01-draft-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::MilestoneComplete,
            facts: None,
        },
        LedgerRecord::StepOutcome {
            ts,
            step: "p01-draft-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::Dispatched {
                status: DispatchStatus::Complete,
            },
            facts: None,
        },
        LedgerRecord::StepOutcome {
            ts,
            step: "p01-draft-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::Dispatched {
                status: DispatchStatus::HardFail,
            },
            facts: None,
        },
        LedgerRecord::StepOutcome {
            ts,
            step: "p01-draft-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::Dispatched {
                status: DispatchStatus::BudgetExceeded,
            },
            facts: None,
        },
        LedgerRecord::StepOutcome {
            ts,
            step: "p01-draft-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::Dispatched {
                status: DispatchStatus::Cancelled,
            },
            facts: None,
        },
        LedgerRecord::StepOutcome {
            ts,
            step: "p01-draft-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::Gates {
                passed: true,
                summary: "all gates green".into(),
            },
            facts: None,
        },
        LedgerRecord::StepOutcome {
            ts,
            step: "p01-draft-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::Reviewed {
                verdict: ReviewVerdict::Approved,
                commit: Some("deadbeef".into()),
            },
            facts: None,
        },
        LedgerRecord::StepOutcome {
            ts,
            step: "p01-draft-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::Reviewed {
                verdict: ReviewVerdict::Bounced,
                commit: None,
            },
            facts: None,
        },
        LedgerRecord::StepOutcome {
            ts,
            step: "p01-draft-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::Refined,
            facts: None,
        },
        LedgerRecord::StepOutcome {
            ts,
            step: "p01-draft-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::Park {
                gate: ParkGate::Dependency,
                detail: "upstream is down".into(),
            },
            facts: None,
        },
        LedgerRecord::StepOutcome {
            ts,
            step: "p01-draft-1".into(),
            cost_usd: 0.0,
            result: OutcomeResult::Error {
                detail: "no such step".into(),
            },
            facts: None,
        },
        LedgerRecord::Parked {
            ts,
            park: "park-1".into(),
            gate: ParkGate::Budget,
            detail: "cap".into(),
            resume,
            budget: None,
        },
        LedgerRecord::Answered {
            ts,
            park: "park-1".into(),
            answer: AnswerKind::Approve,
            note: None,
        },
        LedgerRecord::Answered {
            ts,
            park: "park-1".into(),
            answer: AnswerKind::Reject,
            note: Some("redo it".into()),
        },
        LedgerRecord::Answered {
            ts,
            park: "park-1".into(),
            answer: AnswerKind::Stop,
            note: None,
        },
        LedgerRecord::RunFinished {
            ts,
            reason: FinishReason::Finished,
        },
    ]
}

#[test]
fn records_round_trip_through_the_ledger() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("ledger.jsonl");

    let records = one_of_each();
    for record in &records {
        append(&path, record).expect("append");
    }

    let read = read_ledger(&path).expect("read");
    assert_eq!(read, records);

    let text = std::fs::read_to_string(&path).expect("read text");
    for line in text.lines() {
        let value: serde_json::Value = serde_json::from_str(line).expect("line is JSON");
        assert!(value.get("event").is_some(), "line has event: {line}");
        assert!(value.get("ts").is_some(), "line has ts: {line}");
    }
}

#[test]
fn a_torn_last_line_is_skipped() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("ledger.jsonl");

    let records = one_of_each();
    for record in &records[..2] {
        append(&path, record).expect("append");
    }
    let mut text = std::fs::read_to_string(&path).expect("read text");
    text.pop(); // drop the newline, leaving a torn last line
    std::fs::write(&path, text).expect("write torn");

    let read = read_ledger(&path).expect("torn last line skipped");
    assert_eq!(read, &records[..2]);

    append(&path, &records[2]).expect("append");
    let mut torn = std::fs::read_to_string(&path).expect("read text");
    torn.pop(); // torn last line again, to prove only the *last* line skips
    std::fs::write(&path, torn).expect("write torn");

    std::fs::write(
        &path,
        concat!(
            "{\"event\":\"run_finished\",\"ts\":\"2026-01-02T03:04:05Z\",\"reason\":\"stopped\"}\n",
            "{\"event\":\"nonsense\"\n",
            "{\"event\":\"run_finished\",\"ts\":\"2026-01-02T03:04:05Z\",\"reason\":\"stopped\"}\n"
        ),
    )
    .expect("write bad middle");
    let err = read_ledger(&path).expect_err("bad middle line refused");
    assert!(err.contains("line 2"), "error names line 2: {err}");
}

#[test]
fn an_answer_serializes_flat_with_an_optional_note() {
    let reject = LedgerRecord::Answered {
        ts: fixed_ts(),
        park: "k1".into(),
        answer: AnswerKind::Reject,
        note: Some("redo it".into()),
    };
    let line = serde_json::to_string(&reject).expect("serialize");
    let value: serde_json::Value = serde_json::from_str(&line).expect("line is JSON");
    assert_eq!(
        value["answer"],
        serde_json::json!("reject"),
        "answer is a JSON string, not an object"
    );
    assert_eq!(
        value["note"],
        serde_json::json!("redo it"),
        "note is a top-level field"
    );
    let back: LedgerRecord = serde_json::from_str(&line).expect("round-trip");
    assert_eq!(back, reject);

    let approve = LedgerRecord::Answered {
        ts: fixed_ts(),
        park: "k1".into(),
        answer: AnswerKind::Approve,
        note: None,
    };
    let line = serde_json::to_string(&approve).expect("serialize");
    let value: serde_json::Value = serde_json::from_str(&line).expect("line is JSON");
    assert_eq!(
        value["answer"],
        serde_json::json!("approve"),
        "approve is a JSON string, not an object"
    );
    let back: LedgerRecord = serde_json::from_str(&line).expect("round-trip");
    assert_eq!(back, approve);
}
