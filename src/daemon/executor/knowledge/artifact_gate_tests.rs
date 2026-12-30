//! Tests for the artifact tools through the one gate: `write_script`,
//! `write_runbook`, `create_agent` and the three deletes ask the gate the
//! config names, a session grant covers one name (a writer) or one category
//! (a delete), and an unattended turn is refused.

use super::{
    ArtifactCtx, CreateAgentArgs, create_agent, delete_agent, delete_runbook, delete_script,
    write_runbook, write_script,
};
use crate::config::approvals::{ApprovalMode, ApprovalsConfig, GateSetting};
use crate::daemon::executor::ToolCallOutcome;
use crate::daemon::executor::client::StreamClient;
use crate::daemon::executor::command_gate::approvals_guard;
use crate::daemon::session::{SessionEntry, SessionStore, with_sessions};
use crate::ipc::{ApprovalAnswer, ApprovalPromptFrame, Request, Response};
use crate::scheduler::ScheduleStore;
use std::sync::Arc;

fn cfg(scripts: ApprovalMode, runbooks: ApprovalMode, agents: ApprovalMode) -> ApprovalsConfig {
    ApprovalsConfig {
        scripts: GateSetting::new(scripts),
        runbooks: GateSetting::new(runbooks),
        agents: GateSetting::new(agents),
        deletes: GateSetting::new(ApprovalMode::Ask),
        ..ApprovalsConfig::default()
    }
}

fn all_ask() -> ApprovalsConfig {
    cfg(ApprovalMode::Ask, ApprovalMode::Ask, ApprovalMode::Ask)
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

/// One artifact call, by tool.
enum Op<'a> {
    WriteScript(&'a str),
    WriteRunbook(&'a str),
    WriteAgent(&'a str, &'a str),
    DeleteScript(&'a str),
    DeleteRunbook(&'a str),
    DeleteAgent(&'a str),
}

struct Run {
    outcome: anyhow::Result<ToolCallOutcome>,
    frames: Vec<ApprovalPromptFrame>,
}

fn script_text(name: &str) -> String {
    format!("#!/bin/sh\necho {name}\n")
}

fn runbook_text(name: &str) -> String {
    format!(
        "---\ntags: [probe]\nenabled: true\n---\n# Runbook: {name}\n\n## Alert Criteria\n- always\n\n## Steps\n1. one\n"
    )
}

fn script_path(name: &str) -> std::path::PathBuf {
    crate::scripts::scripts_dir().join(name)
}

fn runbook_path(name: &str) -> std::path::PathBuf {
    crate::runbook::runbooks_dir().join(format!("{name}.md"))
}

fn agent_path(name: &str) -> std::path::PathBuf {
    crate::agents::config_path(name)
}

fn seed_agent(name: &str) {
    let path = agent_path(name);
    std::fs::create_dir_all(path.parent().expect("agent dir")).expect("create agent dir");
    std::fs::write(
        &path,
        format!("name = \"{name}\"\ndescription = \"d\"\nprompt = \"p\"\n"),
    )
    .expect("seed agent");
}

/// Drive one artifact call through its real function, with at most one
/// scripted reply (`None` = the client closes at a prompt) and the turn's
/// human signal; collect every `ApprovalPrompt` frame it sent.
async fn run(
    op: Op<'_>,
    store: &SessionStore,
    schedules: &Arc<ScheduleStore>,
    reply: Option<&ApprovalAnswer>,
    human: bool,
) -> Run {
    let mut rx = match reply {
        Some(answer) => {
            let mut line = serde_json::to_string(&Request::ApprovalResponse {
                id: "t-1".to_string(),
                answer: answer.clone(),
            })
            .expect("ApprovalResponse serialises");
            line.push('\n');
            std::io::Cursor::new(line.into_bytes())
        }
        None => std::io::Cursor::new(Vec::new()),
    };
    let mut tx = std::io::Cursor::new(Vec::new());
    let ns: &[&str] = &["global"];
    let ctx = ArtifactCtx {
        session_id: Some("sess"),
        sessions: store,
        saved_name: None,
        turn_count: 0,
        is_ghost: false,
        namespaces: ns,
    };
    let outcome = {
        let mut client = StreamClient::new(&mut tx, &mut rx);
        match op {
            Op::WriteScript(name) => {
                let content = script_text(name);
                write_script("t-1", name, &content, &ctx, store, human, &mut client).await
            }
            Op::WriteRunbook(name) => {
                let content = runbook_text(name);
                write_runbook("t-1", name, &content, &ctx, store, human, &mut client).await
            }
            Op::WriteAgent(name, description) => {
                let args = CreateAgentArgs {
                    id: "t-1",
                    name,
                    description: Some(description),
                    prompt: Some("p"),
                    model: None,
                    sandbox: None,
                    memory_namespace: Some("global"),
                    max_turns: None,
                    auto_approve_read_only: Some(false),
                    auto_approve_scripts: Some(&[]),
                    read_namespaces: None,
                    skills: None,
                    tools_allow: None,
                    tools_deny: None,
                };
                create_agent(args, &ctx, store, human, &mut client).await
            }
            Op::DeleteScript(name) => {
                delete_script("t-1", name, false, Some("sess"), store, human, &mut client).await
            }
            Op::DeleteRunbook(name) => {
                delete_runbook(
                    "t-1",
                    name,
                    false,
                    Some("sess"),
                    schedules,
                    store,
                    human,
                    &mut client,
                )
                .await
            }
            Op::DeleteAgent(name) => {
                delete_agent("t-1", name, false, Some("sess"), store, human, &mut client).await
            }
        }
    };
    let frames = String::from_utf8(tx.into_inner())
        .expect("frames are UTF-8")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| match serde_json::from_str::<Response>(l) {
            Ok(Response::ApprovalPrompt(frame)) => Some(frame),
            _ => None,
        })
        .collect();
    Run { outcome, frames }
}

fn schedules() -> Arc<ScheduleStore> {
    Arc::new(ScheduleStore::new_empty())
}

fn result_text(run: &Run) -> &str {
    match &run.outcome {
        Ok(ToolCallOutcome::Result(text)) => text,
        other => panic!("expected a Result outcome, got {other:?}"),
    }
}

fn one_frame(run: &Run) -> &ApprovalPromptFrame {
    let [frame] = run.frames.as_slice() else {
        panic!("expected one ApprovalPrompt frame, got {:?}", run.frames);
    };
    frame
}

fn diff_adds(frame: &ApprovalPromptFrame, needle: &str) -> bool {
    frame
        .diff
        .as_deref()
        .is_some_and(|d| d.lines().any(|l| l.starts_with('+') && l.contains(needle)))
}

#[tokio::test]
async fn a_script_write_asks_the_scripts_gate_per_name() {
    let (_home, _dir) = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let store = store_with_session();
    let sched = schedules();

    let first = run(
        Op::WriteScript("one.sh"),
        &store,
        &sched,
        Some(&ApprovalAnswer::Session),
        true,
    )
    .await;
    let frame = one_frame(&first);
    assert_eq!(frame.gate, "scripts");
    assert_eq!(
        frame.session_offer.as_deref(),
        Some("one.sh"),
        "the offer is the name"
    );
    assert!(
        diff_adds(frame, "echo one.sh"),
        "the diff adds the content: {:?}",
        frame.diff
    );
    assert!(
        result_text(&first).contains("written"),
        "{}",
        result_text(&first)
    );
    assert!(
        script_path("one.sh").exists(),
        "a Session answer writes the script"
    );

    let again = run(Op::WriteScript("one.sh"), &store, &sched, None, true).await;
    assert!(
        again.frames.is_empty(),
        "the grant covers the same name: {:?}",
        again.frames
    );
    assert!(
        result_text(&again).contains("written"),
        "{}",
        result_text(&again)
    );

    let other = run(Op::WriteScript("two.sh"), &store, &sched, None, true).await;
    assert_eq!(other.frames.len(), 1, "another name is asked");
    assert!(
        !script_path("two.sh").exists(),
        "an unanswered prompt writes nothing"
    );
}

#[tokio::test]
async fn a_runbook_write_asks_the_runbooks_gate_per_name() {
    let (_home, _dir) = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let store = store_with_session();
    let sched = schedules();

    let first = run(
        Op::WriteRunbook("rb-one"),
        &store,
        &sched,
        Some(&ApprovalAnswer::Session),
        true,
    )
    .await;
    let frame = one_frame(&first);
    assert_eq!(frame.gate, "runbooks");
    assert_eq!(
        frame.session_offer.as_deref(),
        Some("rb-one"),
        "the offer is the name"
    );
    assert!(
        diff_adds(frame, "# Runbook: rb-one"),
        "the diff adds the content: {:?}",
        frame.diff
    );
    assert!(
        runbook_path("rb-one").exists(),
        "a Session answer writes the runbook"
    );

    let again = run(Op::WriteRunbook("rb-one"), &store, &sched, None, true).await;
    assert!(
        again.frames.is_empty(),
        "the grant covers the same name: {:?}",
        again.frames
    );
    assert!(
        result_text(&again).contains("written"),
        "{}",
        result_text(&again)
    );

    let other = run(Op::WriteRunbook("rb-two"), &store, &sched, None, true).await;
    assert_eq!(other.frames.len(), 1, "another name is asked");
    assert!(
        !runbook_path("rb-two").exists(),
        "an unanswered prompt writes nothing"
    );
}

#[tokio::test]
async fn an_agent_write_asks_the_agents_gate_per_name() {
    let (_home, _dir) = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let store = store_with_session();
    let sched = schedules();

    let first = run(
        Op::WriteAgent("ag-one", "d"),
        &store,
        &sched,
        Some(&ApprovalAnswer::Session),
        true,
    )
    .await;
    let frame = one_frame(&first);
    assert_eq!(frame.gate, "agents");
    assert_eq!(
        frame.session_offer.as_deref(),
        Some("ag-one"),
        "the offer is the name"
    );
    assert!(
        diff_adds(frame, "ag-one"),
        "the diff adds the new config: {:?}",
        frame.diff
    );
    assert!(
        agent_path("ag-one").exists(),
        "a Session answer writes the agent"
    );

    // A real change, so the update reaches the gate rather than stopping at
    // "nothing changed".
    let again = run(Op::WriteAgent("ag-one", "d2"), &store, &sched, None, true).await;
    assert!(
        again.frames.is_empty(),
        "the grant covers the same name: {:?}",
        again.frames
    );
    assert!(
        result_text(&again).contains("updated"),
        "{}",
        result_text(&again)
    );

    let other = run(Op::WriteAgent("ag-two", "d"), &store, &sched, None, true).await;
    assert_eq!(other.frames.len(), 1, "another name is asked");
    assert!(
        !agent_path("ag-two").exists(),
        "an unanswered prompt writes nothing"
    );
}

#[tokio::test]
async fn each_delete_asks_the_deletes_gate_by_category() {
    let (_home, _dir) = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let store = store_with_session();
    let sched = schedules();
    crate::scripts::write_script("del1.sh", &script_text("del1.sh")).expect("seed script");
    crate::scripts::write_script("del2.sh", &script_text("del2.sh")).expect("seed script");
    crate::runbook::write_runbook("rbdel", &runbook_text("rbdel")).expect("seed runbook");
    seed_agent("agdel");

    let first = run(
        Op::DeleteScript("del1.sh"),
        &store,
        &sched,
        Some(&ApprovalAnswer::Session),
        true,
    )
    .await;
    let frame = one_frame(&first);
    assert_eq!(frame.gate, "deletes");
    assert_eq!(frame.session_offer.as_deref(), Some("script"));
    assert!(
        !script_path("del1.sh").exists(),
        "the approved delete removes the script"
    );

    let next = run(Op::DeleteScript("del2.sh"), &store, &sched, None, true).await;
    assert!(
        next.frames.is_empty(),
        "the grant covers the next script delete: {:?}",
        next.frames
    );
    assert!(
        !script_path("del2.sh").exists(),
        "the covered delete removes the script"
    );

    let rb = run(
        Op::DeleteRunbook("rbdel"),
        &store,
        &sched,
        Some(&ApprovalAnswer::Once),
        true,
    )
    .await;
    let frame = one_frame(&rb);
    assert_eq!(frame.gate, "deletes");
    assert_eq!(
        frame.session_offer.as_deref(),
        Some("runbook"),
        "the script grant does not cover a runbook"
    );
    assert!(
        !runbook_path("rbdel").exists(),
        "the approved delete removes the runbook"
    );

    let ag = run(
        Op::DeleteAgent("agdel"),
        &store,
        &sched,
        Some(&ApprovalAnswer::Once),
        true,
    )
    .await;
    let frame = one_frame(&ag);
    assert_eq!(frame.gate, "deletes");
    assert_eq!(frame.session_offer.as_deref(), Some("agent"));
    assert!(
        !agent_path("agdel").exists(),
        "the approved delete removes the agent"
    );
}

#[tokio::test]
async fn a_runbook_delete_names_its_scheduled_jobs() {
    let (_home, _dir) = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let store = store_with_session();
    let sched = schedules();
    crate::runbook::write_runbook("rbjob", &runbook_text("rbjob")).expect("seed runbook");
    let job = crate::scheduler::ScheduledJob::new(
        "nightly-check".to_string(),
        crate::scheduler::ScheduleKind::Once {
            at: chrono::Utc::now() + chrono::Duration::hours(1),
        },
        crate::scheduler::ActionOn::Alert,
        Some("rbjob".to_string()),
    );
    sched.add(job).expect("add the job");

    let run = run(
        Op::DeleteRunbook("rbjob"),
        &store,
        &sched,
        Some(&ApprovalAnswer::Deny),
        true,
    )
    .await;
    let frame = one_frame(&run);
    assert!(
        frame.lines.iter().any(|l| l.contains("nightly-check")),
        "the panel names the job: {:?}",
        frame.lines
    );
    assert!(
        runbook_path("rbjob").exists(),
        "a denied delete keeps the runbook"
    );
}

#[tokio::test]
async fn artifact_gates_follow_allow_and_deny() {
    let (_home, _dir) = crate::test_home();
    let _guard = approvals_guard(cfg(
        ApprovalMode::Allow,
        ApprovalMode::Deny,
        ApprovalMode::Ask,
    ));
    let store = store_with_session();
    let sched = schedules();

    let approved = crate::daemon::stats::get_scripts_approved();
    let allowed = run(Op::WriteScript("allowed.sh"), &store, &sched, None, true).await;
    assert!(
        allowed.frames.is_empty(),
        "allow asks nothing: {:?}",
        allowed.frames
    );
    assert!(
        script_path("allowed.sh").exists(),
        "allow writes the script"
    );
    assert!(
        crate::daemon::stats::get_scripts_approved() > approved,
        "an allowed write counts as approved"
    );

    let denied = crate::daemon::stats::get_runbooks_denied();
    let refused = run(Op::WriteRunbook("denied-rb"), &store, &sched, None, true).await;
    assert!(
        refused.frames.is_empty(),
        "deny asks nothing: {:?}",
        refused.frames
    );
    assert!(
        result_text(&refused).contains("runbooks"),
        "{}",
        result_text(&refused)
    );
    assert!(!runbook_path("denied-rb").exists(), "deny writes nothing");
    assert!(
        crate::daemon::stats::get_runbooks_denied() > denied,
        "a denied write counts as denied"
    );
}

#[tokio::test]
async fn an_unattended_artifact_call_refuses() {
    let (_home, _dir) = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let store = store_with_session();
    let sched = schedules();
    crate::scripts::write_script("keep.sh", &script_text("keep.sh")).expect("seed script");
    crate::runbook::write_runbook("keep-rb", &runbook_text("keep-rb")).expect("seed runbook");
    seed_agent("keep-ag");

    let ops = [
        ("write_script", Op::WriteScript("new.sh")),
        ("write_runbook", Op::WriteRunbook("new-rb")),
        ("create_agent", Op::WriteAgent("new-ag", "d")),
        ("delete_script", Op::DeleteScript("keep.sh")),
        ("delete_runbook", Op::DeleteRunbook("keep-rb")),
        ("delete_agent", Op::DeleteAgent("keep-ag")),
    ];
    for (tool, op) in ops {
        let run = run(op, &store, &sched, None, false).await;
        assert!(
            run.frames.is_empty(),
            "{tool}: no human, no prompt: {:?}",
            run.frames
        );
        assert!(
            result_text(&run).contains("/approvals"),
            "{tool}: {}",
            result_text(&run)
        );
    }
    assert!(!script_path("new.sh").exists());
    assert!(!runbook_path("new-rb").exists());
    assert!(!agent_path("new-ag").exists());
    assert!(script_path("keep.sh").exists());
    assert!(runbook_path("keep-rb").exists());
    assert!(agent_path("keep-ag").exists());
}

#[tokio::test]
async fn a_redirect_answer_becomes_a_user_message() {
    let (_home, _dir) = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let store = store_with_session();
    let sched = schedules();

    let denied = crate::daemon::stats::get_scripts_denied();
    let answer = ApprovalAnswer::Redirect {
        text: "call it other.sh".to_string(),
    };
    let run = run(
        Op::WriteScript("redir.sh"),
        &store,
        &sched,
        Some(&answer),
        true,
    )
    .await;
    assert_eq!(run.frames.len(), 1);
    match &run.outcome {
        Ok(ToolCallOutcome::UserMessage(text)) => assert_eq!(text, "call it other.sh"),
        other => panic!("expected a UserMessage, got {other:?}"),
    }
    assert!(
        !script_path("redir.sh").exists(),
        "a redirect writes nothing"
    );
    assert!(
        crate::daemon::stats::get_scripts_denied() > denied,
        "a redirect counts as denied"
    );
}

#[tokio::test]
async fn the_artifact_route_carries_the_turns_human() {
    use crate::ai::types::CreateAgentCall;
    use crate::ai::{ArtifactCall, CallKind, PendingCall};
    let (_home, _dir) = crate::test_home();
    let _guard = approvals_guard(all_ask());
    crate::scripts::write_script("route.sh", &script_text("route.sh")).expect("seed script");
    crate::runbook::write_runbook("route-rb", &runbook_text("route-rb")).expect("seed runbook");
    seed_agent("route-ag");

    let calls = [
        ArtifactCall::WriteScript {
            script_name: "route-new.sh".to_string(),
            content: script_text("route-new.sh"),
        },
        ArtifactCall::WriteRunbook {
            name: "route-new-rb".to_string(),
            content: runbook_text("route-new-rb"),
        },
        ArtifactCall::CreateAgent(Box::new(CreateAgentCall {
            name: "route-new-ag".to_string(),
            description: Some("d".to_string()),
            prompt: Some("p".to_string()),
            model: None,
            sandbox: None,
            memory_namespace: Some("global".to_string()),
            max_turns: None,
            auto_approve_read_only: Some(false),
            auto_approve_scripts: Some(Vec::new()),
            read_namespaces: None,
            skills: None,
            tools_allow: None,
            tools_deny: None,
        })),
        ArtifactCall::DeleteScript {
            script_name: "route.sh".to_string(),
        },
        ArtifactCall::DeleteRunbook {
            name: "route-rb".to_string(),
        },
        ArtifactCall::DeleteAgent {
            name: "route-ag".to_string(),
        },
    ];
    for call in calls {
        let label = format!("{call:?}");
        let mut rx = std::io::Cursor::new(Vec::new());
        let mut tx = std::io::Cursor::new(Vec::new());
        let outcome = {
            let mut client = StreamClient::new(&mut tx, &mut rx);
            crate::daemon::executor::execute_tool_call(
                &PendingCall {
                    id: "ra-1".to_string(),
                    thought_signature: None,
                    kind: CallKind::Artifact(call),
                },
                &mut client,
                crate::daemon::executor::SessionCtx {
                    session_id: Some("sess-ra"),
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
                &schedules(),
            )
            .await
            .expect("the route must not error")
        };
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("{label}: an unattended call is refused, got {outcome:?}");
        };
        assert!(text.contains("/approvals"), "{label}: {text:?}");
        let frames: Vec<Response> = String::from_utf8_lossy(&tx.into_inner())
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("a Response frame"))
            .filter(|r| {
                !matches!(
                    r,
                    Response::ToolStarted { .. }
                        | Response::ToolFinished { .. }
                        | Response::ToolApproved { .. }
                )
            })
            .collect();
        assert!(frames.is_empty(), "{label}: no frame is sent: {frames:?}");
    }
    assert!(!script_path("route-new.sh").exists());
    assert!(!runbook_path("route-new-rb").exists());
    assert!(!agent_path("route-new-ag").exists());
    assert!(script_path("route.sh").exists());
    assert!(runbook_path("route-rb").exists());
    assert!(agent_path("route-ag").exists());
}
