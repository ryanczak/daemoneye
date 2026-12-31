use super::*;

#[test]
fn a_done_result_needs_a_summary_and_takes_notes() {
    let done = |args: Value| parse_work_result(&args);
    assert_eq!(
        done(json!({"outcome": "done", "summary": "did it", "notes": " ", "blocker": ""})),
        Ok(WorkResult::Done {
            summary: "did it".into(),
            notes: None
        })
    );
    assert_eq!(
        done(json!({"outcome": "done", "summary": "did it", "notes": "no e2e"})),
        Ok(WorkResult::Done {
            summary: "did it".into(),
            notes: Some("no e2e".into())
        })
    );
    for refused in [
        json!({"outcome": "done"}),
        json!({"outcome": "done", "summary": " \n"}),
        json!({"outcome": "done", "summary": "x", "blocker": "y"}),
        json!({"outcome": "done", "summary": "x", "commit": "y"}),
        json!({"outcome": "finished", "summary": "x"}),
    ] {
        assert!(done(refused.clone()).is_err(), "{refused}");
    }
}

#[test]
fn a_blocked_result_needs_its_reason_alone() {
    assert_eq!(
        parse_work_result(&json!({"outcome": "blocked", "blocker": "no such crate"})),
        Ok(WorkResult::Blocked {
            blocker: "no such crate".into()
        })
    );
    for refused in [
        json!({"outcome": "blocked"}),
        json!({"outcome": "blocked", "blocker": "x", "summary": "y"}),
        json!({"outcome": "blocked", "blocker": "x", "notes": "y"}),
    ] {
        assert!(parse_work_result(&refused).is_err(), "{refused}");
    }
}
