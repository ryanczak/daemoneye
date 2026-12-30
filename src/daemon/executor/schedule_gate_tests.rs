//! Tests for the four schedule tools through the one gate: a grant covers
//! one operation (`create`, `update`, `cancel` or `delete`), the panel names
//! the job, and an unattended turn is refused.

use super::{
    ScheduleArgs, cancel_schedule, delete_schedule, run_schedule_command, update_schedule,
};
use crate::config::approvals::{ApprovalMode, ApprovalsConfig, GateSetting};
use crate::daemon::executor::ToolCallOutcome;
use crate::daemon::executor::client::StreamClient;
use crate::daemon::executor::command_gate::approvals_guard;
use crate::daemon::session::{SessionEntry, SessionStore, with_sessions};
use crate::ipc::{ApprovalAnswer, ApprovalPromptFrame, Request, Response};
use crate::scheduler::{ActionOn, JobSandbox, ScheduleKind, ScheduleStore, ScheduledJob};
use std::io::Cursor;
use std::sync::Arc;

fn cfg(schedules: ApprovalMode) -> ApprovalsConfig {
    ApprovalsConfig {
        schedules: GateSetting::new(schedules),
        ..ApprovalsConfig::default()
    }
}

fn all_ask() -> ApprovalsConfig {
    cfg(ApprovalMode::Ask)
}

/// A session store holding the interactive session `sess`, so a `Session`
/// answer has somewhere to keep its grant.
fn store_with_session() -> SessionStore {
    let store = SessionStore::default();
    with_sessions(&store, |s| {
        s.insert("sess".to_string(), SessionEntry::new_interactive());
    });
    store
}

fn schedules() -> Arc<ScheduleStore> {
    Arc::new(ScheduleStore::new_empty())
}

fn line_of<'a>(frame: &'a ApprovalPromptFrame, prefix: &str) -> &'a str {
    frame
        .lines
        .iter()
        .find_map(|l| l.strip_prefix(prefix))
        .unwrap_or_else(|| panic!("no line starting {prefix:?}: {:?}", frame.lines))
}

fn seed_job(store: &ScheduleStore, name: &str) -> String {
    let mut job = ScheduledJob::new(
        name.to_string(),
        ScheduleKind::Once {
            at: chrono::Utc::now() + chrono::Duration::hours(1),
        },
        ActionOn::Script("check.sh".to_string()),
        None,
    );
    job.sandbox = JobSandbox::Inherit;
    store.add(job).expect("seed job")
}

#[tokio::test]
async fn a_schedule_create_asks_the_schedules_gate_by_operation() {
    let _home = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let store = schedules();
    let sessions = store_with_session();

    let (mut tx, mut rx) = (Cursor::new(Vec::new()), one_reply(ApprovalAnswer::Session));
    let outcome = {
        let mut client = StreamClient::new(&mut tx, &mut rx);
        run_schedule_command(
            schedule_args("t-1", "check.sh", None),
            Some("sess"),
            false,
            &store,
            &sessions,
            true,
            &mut client,
        )
        .await
        .expect("create returns Ok")
    };
    let frames = frames_of(&tx);
    let [frame] = frames.as_slice() else {
        panic!("expected one frame, got {frames:?}");
    };
    assert_eq!(frame.gate, "schedules");
    assert_eq!(frame.session_offer.as_deref(), Some("create"));
    assert!(
        frame.lines.iter().any(|l| l.starts_with("action: ")),
        "the panel names the action: {:?}",
        frame.lines
    );
    assert!(
        outcome_text(&outcome).contains("created"),
        "{}",
        outcome_text(&outcome)
    );
    assert_eq!(store.list().len(), 1, "a Session answer creates the job");

    // The grant covers the next create.
    let (mut tx2, mut rx2) = (Cursor::new(Vec::new()), empty_rx());
    let _ = {
        let mut client = StreamClient::new(&mut tx2, &mut rx2);
        run_schedule_command(
            schedule_args("t-2", "other.sh", None),
            Some("sess"),
            false,
            &store,
            &sessions,
            true,
            &mut client,
        )
        .await
        .expect("second create returns Ok")
    };
    assert!(
        frames_of(&tx2).is_empty(),
        "the grant covers the next create"
    );
    assert_eq!(store.list().len(), 2);

    let job_id = store.list()[0].id.clone();
    let (mut tx3, mut rx3) = (Cursor::new(Vec::new()), one_reply(ApprovalAnswer::Deny));
    let _ = {
        let mut client = StreamClient::new(&mut tx3, &mut rx3);
        cancel_schedule(
            "t-3",
            &job_id,
            false,
            &store,
            Some("sess"),
            &sessions,
            true,
            &mut client,
        )
        .await
        .expect("cancel returns Ok")
    };
    let frames = frames_of(&tx3);
    let [frame] = frames.as_slice() else {
        panic!("expected one frame, got {frames:?}");
    };
    assert_eq!(frame.session_offer.as_deref(), Some("cancel"));
}

#[tokio::test]
async fn an_update_panel_names_its_change() {
    let _home = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let store = schedules();
    let sessions = store_with_session();
    let job_id = seed_job(&store, "nightly");

    let (mut tx, mut rx) = (Cursor::new(Vec::new()), one_reply(ApprovalAnswer::Deny));
    let outcome = {
        let mut client = StreamClient::new(&mut tx, &mut rx);
        update_schedule(
            "t-1",
            &job_id,
            "host",
            false,
            &store,
            Some("sess"),
            &sessions,
            true,
            &mut client,
        )
        .await
        .expect("update returns Ok")
    };
    let frames = frames_of(&tx);
    let [frame] = frames.as_slice() else {
        panic!("expected one frame, got {frames:?}");
    };
    assert_eq!(frame.session_offer.as_deref(), Some("update"));
    let change = line_of(frame, "change: ");
    assert!(
        change.contains("inherit") && change.contains("host"),
        "the change names old and new: {change}"
    );
    assert!(
        outcome_text(&outcome).contains("denied"),
        "{}",
        outcome_text(&outcome)
    );
    assert_eq!(
        store.list()[0].sandbox,
        JobSandbox::Inherit,
        "a denied update leaves the sandbox unchanged"
    );
}

#[tokio::test]
async fn cancel_and_delete_ask_by_operation() {
    let _home = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let store = schedules();
    let sessions = store_with_session();
    let job_id = seed_job(&store, "nightly");

    let (mut tx, mut rx) = (Cursor::new(Vec::new()), one_reply(ApprovalAnswer::Once));
    let outcome = {
        let mut client = StreamClient::new(&mut tx, &mut rx);
        cancel_schedule(
            "t-1",
            &job_id,
            false,
            &store,
            Some("sess"),
            &sessions,
            true,
            &mut client,
        )
        .await
        .expect("cancel returns Ok")
    };
    let frames = frames_of(&tx);
    let [frame] = frames.as_slice() else {
        panic!("expected one frame, got {frames:?}");
    };
    assert_eq!(frame.session_offer.as_deref(), Some("cancel"));
    assert!(
        frame.lines.iter().any(|l| l.contains(&job_id)),
        "the panel names the job id: {:?}",
        frame.lines
    );
    assert!(
        outcome_text(&outcome).contains("cancelled"),
        "{}",
        outcome_text(&outcome)
    );

    let job_id2 = seed_job(&store, "weekly");
    let (mut tx2, mut rx2) = (
        Cursor::new(Vec::new()),
        one_reply_for("t-2", ApprovalAnswer::Once),
    );
    let outcome = {
        let mut client = StreamClient::new(&mut tx2, &mut rx2);
        delete_schedule(
            "t-2",
            &job_id2,
            false,
            &store,
            Some("sess"),
            &sessions,
            true,
            &mut client,
        )
        .await
        .expect("delete returns Ok")
    };
    let frames = frames_of(&tx2);
    let [frame] = frames.as_slice() else {
        panic!("expected one frame, got {frames:?}");
    };
    assert_eq!(frame.session_offer.as_deref(), Some("delete"));
    assert!(
        frame.lines.iter().any(|l| l.contains(&job_id2)),
        "the panel names the job id: {:?}",
        frame.lines
    );
    assert!(
        outcome_text(&outcome).contains("deleted permanently"),
        "{}",
        outcome_text(&outcome)
    );

    // A Session answer on a cancel covers the next cancel, not a delete.
    let store = schedules();
    let sessions = store_with_session();
    let first = seed_job(&store, "j1");
    let second = seed_job(&store, "j2");
    let (mut tx3, mut rx3) = (
        Cursor::new(Vec::new()),
        one_reply_for("t-3", ApprovalAnswer::Session),
    );
    let _ = {
        let mut client = StreamClient::new(&mut tx3, &mut rx3);
        cancel_schedule(
            "t-3",
            &first,
            false,
            &store,
            Some("sess"),
            &sessions,
            true,
            &mut client,
        )
        .await
        .expect("cancel returns Ok")
    };
    let (mut tx4, mut rx4) = (Cursor::new(Vec::new()), empty_rx());
    let _ = {
        let mut client = StreamClient::new(&mut tx4, &mut rx4);
        cancel_schedule(
            "t-4",
            &second,
            false,
            &store,
            Some("sess"),
            &sessions,
            true,
            &mut client,
        )
        .await
        .expect("covered cancel returns Ok")
    };
    assert!(
        frames_of(&tx4).is_empty(),
        "the cancel grant covers the next cancel"
    );
    let (mut tx5, mut rx5) = (
        Cursor::new(Vec::new()),
        one_reply_for("t-5", ApprovalAnswer::Deny),
    );
    let _ = {
        let mut client = StreamClient::new(&mut tx5, &mut rx5);
        delete_schedule(
            "t-5",
            &second,
            false,
            &store,
            Some("sess"),
            &sessions,
            true,
            &mut client,
        )
        .await
        .expect("delete returns Ok")
    };
    assert_eq!(
        frames_of(&tx5).len(),
        1,
        "the cancel grant does not cover a delete"
    );
    assert_eq!(store.list().len(), 2, "the denied delete changed nothing");
}

#[tokio::test]
async fn schedule_gates_follow_allow_and_deny() {
    let _home = crate::test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Allow));
    let store = schedules();
    let sessions = store_with_session();
    let (mut tx, mut rx) = (Cursor::new(Vec::new()), empty_rx());
    let _ = {
        let mut client = StreamClient::new(&mut tx, &mut rx);
        run_schedule_command(
            schedule_args("t-1", "check.sh", None),
            Some("sess"),
            false,
            &store,
            &sessions,
            true,
            &mut client,
        )
        .await
        .expect("allowed create returns Ok")
    };
    assert!(
        frames_of(&tx).is_empty(),
        "allow asks nothing: {:?}",
        frames_of(&tx)
    );
    assert_eq!(store.list().len(), 1, "allow creates the job");

    let _guard2 = approvals_guard(cfg(ApprovalMode::Deny));
    let store2 = schedules();
    let (mut tx2, mut rx2) = (Cursor::new(Vec::new()), empty_rx());
    let outcome = {
        let mut client = StreamClient::new(&mut tx2, &mut rx2);
        run_schedule_command(
            schedule_args("t-2", "check.sh", None),
            Some("sess"),
            false,
            &store2,
            &sessions,
            true,
            &mut client,
        )
        .await
        .expect("denied create returns Ok")
    };
    assert!(
        frames_of(&tx2).is_empty(),
        "deny asks nothing: {:?}",
        frames_of(&tx2)
    );
    assert!(
        outcome_text(&outcome).contains("schedules"),
        "{}",
        outcome_text(&outcome)
    );
    assert!(store2.list().is_empty(), "deny adds no job");
}

#[tokio::test]
async fn an_unattended_schedule_call_refuses() {
    let _home = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let sessions = store_with_session();

    let store = schedules();
    seed_job(&store, "nightly");
    let (mut tx, mut rx) = (Cursor::new(Vec::new()), empty_rx());
    let _ = {
        let mut client = StreamClient::new(&mut tx, &mut rx);
        run_schedule_command(
            schedule_args("t-1", "check.sh", None),
            Some("sess"),
            false,
            &store,
            &sessions,
            false,
            &mut client,
        )
        .await
        .expect("refusal returns Ok")
    };
    assert!(
        frames_of(&tx).is_empty(),
        "no human, no prompt: {:?}",
        frames_of(&tx)
    );
    assert_eq!(store.list().len(), 1, "nothing is added");

    for tool in ["cancel", "delete", "update"] {
        let store = schedules();
        let job_id = seed_job(&store, "nightly");
        let (mut tx, mut rx) = (Cursor::new(Vec::new()), empty_rx());
        let outcome = {
            let mut client = StreamClient::new(&mut tx, &mut rx);
            match tool {
                "cancel" => cancel_schedule(
                    "t",
                    &job_id,
                    false,
                    &store,
                    Some("sess"),
                    &sessions,
                    false,
                    &mut client,
                )
                .await
                .expect("refusal returns Ok"),
                "delete" => delete_schedule(
                    "t",
                    &job_id,
                    false,
                    &store,
                    Some("sess"),
                    &sessions,
                    false,
                    &mut client,
                )
                .await
                .expect("refusal returns Ok"),
                _ => update_schedule(
                    "t",
                    &job_id,
                    "host",
                    false,
                    &store,
                    Some("sess"),
                    &sessions,
                    false,
                    &mut client,
                )
                .await
                .expect("refusal returns Ok"),
            }
        };
        assert!(
            frames_of(&tx).is_empty(),
            "{tool}: no human, no prompt: {:?}",
            frames_of(&tx)
        );
        assert!(
            outcome_text(&outcome).contains("/approvals"),
            "{tool}: {}",
            outcome_text(&outcome)
        );
    }
}

#[tokio::test]
async fn a_schedule_redirect_becomes_a_user_message() {
    let _home = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let store = schedules();
    let sessions = store_with_session();
    let answer = ApprovalAnswer::Redirect {
        text: "name it nightly-check instead".to_string(),
    };
    let (mut tx, mut rx) = (Cursor::new(Vec::new()), one_reply(answer));
    let outcome = {
        let mut client = StreamClient::new(&mut tx, &mut rx);
        run_schedule_command(
            schedule_args("t-1", "check.sh", None),
            Some("sess"),
            false,
            &store,
            &sessions,
            true,
            &mut client,
        )
        .await
    };
    let outcome = outcome.expect("redirect returns Ok");
    assert_eq!(frames_of(&tx).len(), 1);
    match outcome {
        ToolCallOutcome::UserMessage(text) => {
            assert_eq!(text, "name it nightly-check instead")
        }
        other => panic!("expected a UserMessage, got {other:?}"),
    }
    assert!(store.list().is_empty(), "a redirect adds no job");
}

#[tokio::test]
async fn the_schedule_route_carries_the_turns_human() {
    use crate::ai::{CallKind, PendingCall};
    let _home = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let store = schedules();
    let job_id = seed_job(&store, "nightly");

    let calls = [
        CallKind::Schedule(crate::ai::ScheduleCall::ScheduleCommand {
            name: "new-job".to_string(),
            command: "check.sh".to_string(),
            is_script: true,
            run_at: None,
            interval: Some("PT5M".to_string()),
            runbook: None,
            ghost_runbook: None,
            cron: None,
            tz: None,
            sandbox: None,
        }),
        CallKind::Schedule(crate::ai::ScheduleCall::UpdateSchedule {
            job_id: job_id.clone(),
            sandbox: "host".to_string(),
        }),
        CallKind::Schedule(crate::ai::ScheduleCall::CancelSchedule {
            job_id: job_id.clone(),
        }),
        CallKind::Schedule(crate::ai::ScheduleCall::DeleteSchedule {
            job_id: job_id.clone(),
        }),
    ];
    for call in calls {
        let label = format!("{call:?}");
        let (mut tx, mut rx) = (Cursor::new(Vec::new()), empty_rx());
        let outcome = {
            let mut client = StreamClient::new(&mut tx, &mut rx);
            crate::daemon::executor::execute_tool_call(
                &PendingCall {
                    id: "rs-1".to_string(),
                    thought_signature: None,
                    kind: call,
                },
                &mut client,
                crate::daemon::executor::SessionCtx {
                    session_id: Some("sess-rs"),
                    sessions: &SessionStore::default(),
                    shells: crate::shell::registry(),
                    bus: crate::bus::global(),
                    sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState::default(),
                    mcp: &crate::mcp::McpSupervisor::new(),
                    cancel: None,
                    daemon: None,
                    runs: &crate::daemon::run::RunRegistry::default(),
                    human: false,
                },
                &store,
            )
            .await
            .expect("the route must not error")
        };
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("{label}: an unattended call is refused, got {outcome:?}");
        };
        assert!(text.contains("/approvals"), "{label}: {text:?}");
        assert!(
            frames_of(&tx).is_empty(),
            "{label}: no approval prompt is sent: {:?}",
            frames_of(&tx)
        );
    }
    assert_eq!(store.list()[0].sandbox, JobSandbox::Inherit);
    assert_eq!(store.list()[0].status, crate::scheduler::JobStatus::Pending);
    assert_eq!(
        store.list().len(),
        1,
        "nothing changed, cancelled or deleted"
    );
}

// ── helpers ──────────────────────────────────────────────────────────────────

fn schedule_args<'a>(
    call_id: &'static str,
    command: &'a str,
    sandbox: Option<&'a str>,
) -> ScheduleArgs<'a> {
    ScheduleArgs {
        call_id,
        name: "job",
        command,
        is_script: true,
        run_at: None,
        interval: Some("PT5M"),
        runbook: None,
        ghost_runbook: None,
        cron: None,
        tz: None,
        sandbox,
    }
}

fn one_reply(answer: ApprovalAnswer) -> tokio::io::BufReader<Cursor<std::vec::Vec<u8>>> {
    one_reply_for("t-1", answer)
}

fn one_reply_for(
    id: &str,
    answer: ApprovalAnswer,
) -> tokio::io::BufReader<Cursor<std::vec::Vec<u8>>> {
    let line = serde_json::to_string(&Request::ApprovalResponse {
        id: id.to_string(),
        answer,
    })
    .expect("ApprovalResponse serialises");
    tokio::io::BufReader::new(Cursor::new(format!("{line}\n").into_bytes()))
}

fn empty_rx() -> tokio::io::BufReader<tokio::io::Empty> {
    tokio::io::BufReader::new(tokio::io::empty())
}

fn frames_of(tx: &Cursor<Vec<u8>>) -> Vec<ApprovalPromptFrame> {
    String::from_utf8_lossy(tx.get_ref())
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| match serde_json::from_str::<Response>(l) {
            Ok(Response::ApprovalPrompt(frame)) => Some(frame),
            _ => None,
        })
        .collect()
}

fn outcome_text(outcome: &ToolCallOutcome) -> &str {
    match outcome {
        ToolCallOutcome::Result(text) => text,
        other => panic!("expected a Result outcome, got {other:?}"),
    }
}
