//! Tests for `ask_sandbox_gate` (M51 05d1): a `sandbox_shells` grant covers
//! one profile, `sandbox_runs` and `sandbox_changes` are never granted, the
//! panel masks its lines, command and action, and an unattended turn is
//! refused.

use super::ask_sandbox_gate;
use crate::config::approvals::{ApprovalMode, ApprovalsConfig, GateSetting};
use crate::daemon::approval::gate::Gate;
use crate::daemon::executor::ToolCallOutcome;
use crate::daemon::executor::client::StreamClient;
use crate::daemon::executor::command_gate::approvals_guard;
use crate::daemon::executor::knowledge::artifact_gate::Asker;
use crate::daemon::session::{SessionEntry, SessionStore, with_sessions};
use crate::ipc::{ApprovalAnswer, ApprovalPromptFrame, Request, Response};
use std::io::Cursor;

fn all_ask() -> ApprovalsConfig {
    ApprovalsConfig {
        sandbox_shells: GateSetting::new(ApprovalMode::Ask),
        sandbox_runs: GateSetting::new(ApprovalMode::Ask),
        sandbox_changes: GateSetting::new(ApprovalMode::Ask),
        ..ApprovalsConfig::default()
    }
}

fn store_with_session() -> SessionStore {
    let store = SessionStore::default();
    with_sessions(&store, |s| {
        s.insert("sess".to_string(), SessionEntry::new_interactive());
    });
    store
}

fn one_reply(answer: ApprovalAnswer) -> tokio::io::BufReader<Cursor<Vec<u8>>> {
    let line = serde_json::to_string(&Request::ApprovalResponse {
        id: "c1".to_string(),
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

fn outcome_text(outcome: ToolCallOutcome) -> String {
    match outcome {
        ToolCallOutcome::Result(text) => text,
        other => panic!("expected a Result outcome, got {other:?}"),
    }
}

async fn ask<W, R>(
    gate: Gate,
    scope: &str,
    sessions: &SessionStore,
    client: &mut StreamClient<'_, W, R>,
) -> anyhow::Result<Result<(), ToolCallOutcome>>
where
    W: tokio::io::AsyncWrite + Unpin + Send,
    R: tokio::io::AsyncBufRead + Unpin + Send,
{
    let who = Asker {
        id: "c1",
        session_id: Some("sess"),
        human: true,
    };
    ask_sandbox_gate(
        who,
        gate,
        "open_shell",
        scope,
        "Open sandbox shell",
        scope.to_string(),
        vec!["profile: p".to_string()],
        Some("echo hi"),
        Some("run it"),
        sessions,
        client,
    )
    .await
}

#[tokio::test]
async fn a_sandbox_shell_grant_covers_one_profile() {
    let _home = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let sessions = store_with_session();

    let (mut tx, mut rx) = (Cursor::new(Vec::new()), one_reply(ApprovalAnswer::Session));
    let got = {
        let mut client = StreamClient::new(&mut tx, &mut rx);
        ask(Gate::SandboxShells, "p", &sessions, &mut client)
            .await
            .expect("the gate ask must not error")
    };
    assert_eq!(got, Ok(()), "a Session answer approves");
    let frames = frames_of(&tx);
    let [frame] = frames.as_slice() else {
        panic!("expected one frame, got {frames:?}");
    };
    assert_eq!(frame.gate, "sandbox_shells");
    assert_eq!(frame.session_offer.as_deref(), Some("p"));

    let (mut tx2, mut rx2) = (Cursor::new(Vec::new()), empty_rx());
    let got = {
        let mut client = StreamClient::new(&mut tx2, &mut rx2);
        ask(Gate::SandboxShells, "p", &sessions, &mut client)
            .await
            .expect("the covered ask must not error")
    };
    assert_eq!(got, Ok(()));
    assert!(
        frames_of(&tx2).is_empty(),
        "the grant covers scope p again: {:?}",
        frames_of(&tx2)
    );

    let (mut tx3, mut rx3) = (Cursor::new(Vec::new()), one_reply(ApprovalAnswer::Deny));
    let got = {
        let mut client = StreamClient::new(&mut tx3, &mut rx3);
        ask(Gate::SandboxShells, "q", &sessions, &mut client)
            .await
            .expect("the q ask must not error")
    };
    assert_eq!(
        outcome_text(got.unwrap_err()),
        "Error: open_shell was denied by the user."
    );
    assert_eq!(frames_of(&tx3).len(), 1, "scope q sends a frame");
}

#[tokio::test]
async fn sandbox_runs_and_changes_are_never_granted() {
    let _home = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let sessions = store_with_session();

    for gate in [Gate::SandboxRuns, Gate::SandboxChanges] {
        let (mut tx, mut rx) = (Cursor::new(Vec::new()), one_reply(ApprovalAnswer::Session));
        let got = {
            let mut client = StreamClient::new(&mut tx, &mut rx);
            ask(gate, "p", &sessions, &mut client)
                .await
                .expect("the gate ask must not error")
        };
        assert_eq!(got, Ok(()), "{gate:?}: a Session answer approves");
        let frames = frames_of(&tx);
        let [frame] = frames.as_slice() else {
            panic!("{gate:?}: expected one frame, got {frames:?}");
        };
        assert_eq!(
            frame.session_offer, None,
            "{gate:?} is not grantable, so no offer"
        );

        let (mut tx2, mut rx2) = (Cursor::new(Vec::new()), one_reply(ApprovalAnswer::Deny));
        let got = {
            let mut client = StreamClient::new(&mut tx2, &mut rx2);
            ask(gate, "p", &sessions, &mut client)
                .await
                .expect("the repeat ask must not error")
        };
        assert_eq!(
            outcome_text(got.unwrap_err()),
            "Error: open_shell was denied by the user.",
            "{gate:?}: the same call is asked again"
        );
        assert_eq!(
            frames_of(&tx2).len(),
            1,
            "{gate:?}: the same call still sends a frame"
        );
    }
}

#[tokio::test]
async fn the_sandbox_panel_masks_lines_command_and_action() {
    crate::ai::filter::init_masking(&[]);
    let _home = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let sessions = store_with_session();

    let who = Asker {
        id: "c1",
        session_id: Some("sess"),
        human: true,
    };
    let (mut tx, mut rx) = (Cursor::new(Vec::new()), one_reply(ApprovalAnswer::Once));
    let got = {
        let mut client = StreamClient::new(&mut tx, &mut rx);
        ask_sandbox_gate(
            who,
            Gate::SandboxRuns,
            "run_sandbox",
            "p",
            "Run in sandbox",
            "p".to_string(),
            vec!["line password=hunter2 end".to_string()],
            Some("cmd password=hunter2 end"),
            Some("act password=hunter2 end"),
            &sessions,
            &mut client,
        )
        .await
        .expect("the gate ask must not error")
    };
    assert_eq!(got, Ok(()));
    let frames = frames_of(&tx);
    let [frame] = frames.as_slice() else {
        panic!("expected one frame, got {frames:?}");
    };
    let all: String = frame.lines.join("\n");
    assert!(
        !all.contains("hunter2"),
        "no frame line carries the secret: {all}"
    );
    assert!(
        frame.lines.iter().any(|l| l.starts_with("command: ")),
        "the command rides as a line: {:?}",
        frame.lines
    );
    assert!(
        frame.lines.iter().any(|l| l.starts_with("action: ")),
        "the action rides as a line: {:?}",
        frame.lines
    );
}

#[tokio::test]
async fn an_unattended_sandbox_gate_refuses() {
    let _home = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let sessions = SessionStore::default();

    let who = Asker {
        id: "c1",
        session_id: Some("sess"),
        human: false,
    };
    let (mut tx, mut rx) = (Cursor::new(Vec::new()), empty_rx());
    let got = {
        let mut client = StreamClient::new(&mut tx, &mut rx);
        ask_sandbox_gate(
            who,
            Gate::SandboxShells,
            "open_shell",
            "p",
            "Open sandbox shell",
            "p".to_string(),
            vec!["profile: p".to_string()],
            None,
            None,
            &sessions,
            &mut client,
        )
        .await
        .expect("the refusal must not error")
    };
    let text = outcome_text(got.unwrap_err());
    assert!(text.contains("/approvals"), "{text}");
    assert!(
        frames_of(&tx).is_empty(),
        "no human, no prompt: {:?}",
        frames_of(&tx)
    );
}

/// An approval whose id answers another prompt is a refusal, never an
/// approval (the point `ask_sandbox_shell`'s own test held before 05d1).
#[tokio::test]
async fn a_reply_for_another_id_refuses_the_sandbox_gate() {
    let _home = crate::test_home();
    let _guard = approvals_guard(all_ask());
    let sessions = store_with_session();

    let line = serde_json::to_string(&Request::ApprovalResponse {
        id: "c-other".to_string(),
        answer: ApprovalAnswer::Once,
    })
    .expect("ApprovalResponse serialises");
    let mut rx = tokio::io::BufReader::new(Cursor::new(format!("{line}\n").into_bytes()));
    let mut tx = Cursor::new(Vec::new());
    let got = {
        let mut client = StreamClient::new(&mut tx, &mut rx);
        ask(Gate::SandboxShells, "p", &sessions, &mut client)
            .await
            .expect("the gate ask must not error")
    };
    let text = outcome_text(got.expect_err("another prompt's approval must not approve"));
    assert!(text.contains("answered another prompt"), "{text}");
    assert_eq!(frames_of(&tx).len(), 1, "exactly one frame is sent");
}
