//! Parse tests for the schedule tools' dispatch arms. Kept beside
//! `dispatch_tests.rs` (which sits at its hygiene test-line cap) so each
//! schedule parse case lands here instead of growing that file.

use super::*;
use crate::ai::types::AiEvent;
use serde_json::json;

/// `update_schedule` takes a full job UUID and a sandbox value, both required.
#[test]
fn update_schedule_parses_its_arguments() {
    let ev = dispatch_tool_event(
        "tc_1",
        "update_schedule",
        &json!({"job_id": "00000000-0000-0000-0000-000000000001", "sandbox": "host"}),
        None,
    );
    let Some(AiEvent::Tool(call)) = ev else {
        panic!("expected a Tool event");
    };
    assert_eq!(call.tool_name(), "update_schedule");
    let CallKind::Schedule(ScheduleCall::UpdateSchedule { job_id, sandbox }) = call.kind else {
        panic!("expected the UpdateSchedule variant, got: {:?}", call.kind);
    };
    assert_eq!(job_id, "00000000-0000-0000-0000-000000000001");
    assert_eq!(sandbox, "host");

    // Both fields required: a missing sandbox parses to nothing.
    let ev = dispatch_tool_event(
        "tc_2",
        "update_schedule",
        &json!({"job_id": "00000000-0000-0000-0000-000000000001"}),
        None,
    );
    assert!(ev.is_none(), "a missing sandbox must not parse");
}

/// The call written back into history (`to_tool_call`) must parse again
/// under the tool's own schema: the model copies what it sees there.
#[test]
fn update_schedule_history_round_trips() {
    let ev = dispatch_tool_event(
        "tc_3",
        "update_schedule",
        &json!({"job_id": "00000000-0000-0000-0000-000000000002", "sandbox": "nightly"}),
        None,
    );
    let Some(AiEvent::Tool(call)) = ev else {
        panic!("expected a Tool event");
    };
    let history = call.to_tool_call();
    let args: serde_json::Value =
        serde_json::from_str(&history.arguments).expect("history arguments are JSON");
    let again = dispatch_tool_event("tc_3", &history.name, &args, None);
    let Some(AiEvent::Tool(again)) = again else {
        panic!("the history call must parse again: {}", history.arguments);
    };
    let CallKind::Schedule(ScheduleCall::UpdateSchedule { job_id, sandbox }) = again.kind else {
        panic!("expected the UpdateSchedule variant, got: {:?}", again.kind);
    };
    assert_eq!(job_id, "00000000-0000-0000-0000-000000000002");
    assert_eq!(sandbox, "nightly");
}
