//! Tests for the approval gate's daemon helper. Every test that reaches
//! `log_event` holds `crate::test_home_guard()` once; the guard is not
//! reentrant, so it is taken at the top of the test body.

use super::{ApprovedBy, GateCall, GateOutcome, audit_fields, run_gate};
use crate::config::approvals::{ApprovalMode, ApprovalsConfig, GateSetting};
use crate::daemon::approval::budget::with_call_budget;
use crate::daemon::approval::gate::{Gate, GateRequest};
use crate::daemon::executor::client::{StreamClient, ToolClient};
use crate::daemon::session::{SessionEntry, SessionStore, with_sessions};
use crate::ipc::{ApprovalAnswer, Response};
use serde_json::json;
use std::io::Cursor;

fn cfg_with(gate: Gate, mode: ApprovalMode) -> ApprovalsConfig {
    let mut cfg = ApprovalsConfig::default();
    match gate {
        Gate::Commands => cfg.commands = GateSetting::new(mode),
        Gate::FileEdits => cfg.file_edits = GateSetting::new(mode),
        Gate::UserShell => cfg.user_shell = GateSetting::new(mode),
        Gate::Restart => cfg.restart = GateSetting::new(mode),
        _ => unreachable!("the tests use four gates"),
    }
    cfg
}

fn call(gate: Gate, scope: Option<&str>, command: Option<&str>, human: bool) -> GateCall {
    let mut request = match scope {
        Some(s) => GateRequest::scoped(gate, s),
        None => GateRequest::new(gate),
    };
    request.command = command.map(str::to_string);
    GateCall {
        id: "call-1".to_string(),
        tool: "edit_file".to_string(),
        session_id: Some("sess-1".to_string()),
        request,
        title: "edit a file".to_string(),
        where_label: scope.map(str::to_string),
        lines: vec!["edit /etc/hosts".to_string()],
        diff: None,
        subject: command.unwrap_or("/etc/hosts").to_string(),
        human,
    }
}

/// A client whose writer records every frame and whose reader serves one
/// scripted reply line (or EOF on an empty script).
struct Scripted {
    tx: Cursor<Vec<u8>>,
    rx: tokio::io::BufReader<Cursor<Vec<u8>>>,
}

impl Scripted {
    fn with_reply(line: &str) -> Self {
        Scripted {
            tx: Cursor::new(Vec::new()),
            rx: tokio::io::BufReader::new(Cursor::new(format!("{line}\n").into_bytes())),
        }
    }

    fn empty() -> Self {
        Scripted {
            tx: Cursor::new(Vec::new()),
            rx: tokio::io::BufReader::new(Cursor::new(Vec::new())),
        }
    }

    fn client(
        &mut self,
    ) -> StreamClient<'_, Cursor<Vec<u8>>, tokio::io::BufReader<Cursor<Vec<u8>>>> {
        StreamClient::new(&mut self.tx, &mut self.rx)
    }

    fn frames(&self) -> Vec<Response> {
        std::io::BufRead::split(self.tx.get_ref().clone().as_slice(), b'\n')
            .map_while(|r| r.ok())
            .filter(|l| !l.is_empty())
            .filter_map(|l| serde_json::from_slice(&l).ok())
            .collect()
    }
}

/// A `ToolClient` whose every send fails and whose reads see EOF.
struct BrokenClient;

impl ToolClient for BrokenClient {
    async fn send(&mut self, _response: Response) -> anyhow::Result<()> {
        Err(anyhow::anyhow!("broken pipe"))
    }

    async fn read_reply(&mut self, _line: &mut Vec<u8>) -> std::io::Result<usize> {
        Ok(0)
    }
}

/// The `ApprovalPrompt` frames the writer captured, for the "exactly one
/// frame with the call's id and gate" assertions.
fn prompts(frames: &[Response]) -> Vec<&crate::ipc::ApprovalPromptFrame> {
    frames
        .iter()
        .filter_map(|f| match f {
            Response::ApprovalPrompt(p) => Some(p),
            _ => None,
        })
        .collect()
}

/// The `ToolApproved` frames the writer captured, with their order.
fn approved_frames(frames: &[Response]) -> Vec<(&str, &str, Option<&str>, &Vec<String>)> {
    frames
        .iter()
        .filter_map(|f| match f {
            Response::ToolApproved {
                id,
                source,
                where_label,
                lines,
            } => Some((id.as_str(), source.as_str(), where_label.as_deref(), lines)),
            _ => None,
        })
        .collect()
}

/// The client got exactly one frame: the `ToolApproved` naming `source`,
/// with the id, where-label and lines `call` built.
fn assert_one_approved(scripted: &Scripted, source: &str) {
    let frames = scripted.frames();
    assert_eq!(frames.len(), 1, "{source}: exactly one frame: {frames:?}");
    assert_eq!(
        approved_frames(&frames),
        vec![(
            "call-1",
            source,
            Some("/etc/hosts"),
            &vec!["edit /etc/hosts".to_string()]
        )],
        "{source}"
    );
}

#[tokio::test]
async fn an_allow_names_its_source_to_the_client() {
    let (_home, _dir) = crate::test_home();
    let sessions = SessionStore::new();

    for (gate, mode, want_source) in [
        (Gate::FileEdits, ApprovalMode::Allow, "config"),
        (Gate::Commands, ApprovalMode::Safe, "safe"),
    ] {
        let cfg = cfg_with(gate, mode);
        let mut scripted = Scripted::empty();
        let out = run_gate(
            &cfg,
            &sessions,
            &call(gate, Some("/etc/hosts"), Some("echo hi"), true),
            &mut scripted.client(),
        )
        .await
        .expect("an allow returns");
        assert_eq!(
            out,
            GateOutcome::Approved(match want_source {
                "config" => ApprovedBy::Config,
                "safe" => ApprovedBy::Safe,
                _ => unreachable!(),
            })
        );
        assert_one_approved(&scripted, want_source);
    }

    // A session grant.
    let cfg = cfg_with(Gate::FileEdits, ApprovalMode::Ask);
    with_sessions(&sessions, |store| {
        store.insert("sess-1".to_string(), SessionEntry::new_interactive());
    });
    let reply = serde_json::to_string(&crate::ipc::Request::ApprovalResponse {
        id: "call-1".to_string(),
        answer: ApprovalAnswer::Session,
    })
    .expect("the reply serialises");
    let mut scripted = Scripted::with_reply(&reply);
    let out = run_gate(
        &cfg,
        &sessions,
        &call(Gate::FileEdits, Some("/etc/hosts"), None, true),
        &mut scripted.client(),
    )
    .await
    .expect("the prompted call returns");
    assert_eq!(out, GateOutcome::Approved(ApprovedBy::User));

    let mut scripted = Scripted::empty();
    let out = run_gate(
        &cfg,
        &sessions,
        &call(Gate::FileEdits, Some("/etc/hosts"), None, true),
        &mut scripted.client(),
    )
    .await
    .expect("the granted call returns");
    assert_eq!(out, GateOutcome::Approved(ApprovedBy::Session));
    assert_one_approved(&scripted, "session");

    // YOLO, on a fresh session so no grant covers the call.
    let yolo_sessions = SessionStore::new();
    let yolo = ApprovalsConfig {
        yolo: true,
        ..cfg_with(Gate::FileEdits, ApprovalMode::Ask)
    };
    let mut scripted = Scripted::empty();
    let out = run_gate(
        &yolo,
        &yolo_sessions,
        &call(Gate::FileEdits, Some("/etc/hosts"), None, true),
        &mut scripted.client(),
    )
    .await
    .expect("a yolo allow returns");
    assert_eq!(out, GateOutcome::Approved(ApprovedBy::Yolo));
    assert_one_approved(&scripted, "yolo");
}

#[tokio::test]
async fn a_deny_is_refused_without_a_frame() {
    let (_home, _dir) = crate::test_home();
    let cfg = cfg_with(Gate::FileEdits, ApprovalMode::Deny);
    let sessions = SessionStore::new();
    let mut scripted = Scripted::empty();
    let out = run_gate(
        &cfg,
        &sessions,
        &call(Gate::FileEdits, Some("/etc/hosts"), None, true),
        &mut scripted.client(),
    )
    .await
    .expect("a deny returns");
    let GateOutcome::Refused(text) = out else {
        panic!("a deny refuses, got {out:?}")
    };
    assert!(
        text.contains("file_edits") && text.contains("deny"),
        "{text}"
    );
    assert!(scripted.frames().is_empty(), "no frame is sent on a deny");
}

#[tokio::test]
async fn an_asked_call_sends_no_approved_frame() {
    let (_home, _dir) = crate::test_home();
    let cfg = cfg_with(Gate::FileEdits, ApprovalMode::Ask);
    let sessions = SessionStore::new();
    for (answer, want) in [
        (ApprovalAnswer::Once, ApprovedBy::User),
        (ApprovalAnswer::Session, ApprovedBy::User),
    ] {
        let reply = serde_json::to_string(&crate::ipc::Request::ApprovalResponse {
            id: "call-1".to_string(),
            answer: answer.clone(),
        })
        .expect("the reply serialises");
        let mut scripted = Scripted::with_reply(&reply);
        let out = run_gate(
            &cfg,
            &sessions,
            &call(Gate::FileEdits, Some("/etc/hosts"), None, true),
            &mut scripted.client(),
        )
        .await
        .expect("the answered call returns");
        assert_eq!(out, GateOutcome::Approved(want));
        let frames = scripted.frames();
        assert_eq!(frames.len(), 1, "the prompt is the only frame: {frames:?}");
        assert!(
            matches!(frames[0], Response::ApprovalPrompt(_)),
            "an asked call sends no ToolApproved: {frames:?}"
        );
    }
}

#[tokio::test]
async fn a_lost_approved_frame_does_not_stop_the_call() {
    let (_home, _dir) = crate::test_home();
    let cfg = cfg_with(Gate::FileEdits, ApprovalMode::Allow);
    let sessions = SessionStore::new();
    let out = run_gate(
        &cfg,
        &sessions,
        &call(Gate::FileEdits, Some("/etc/hosts"), None, true),
        &mut BrokenClient,
    )
    .await
    .expect("a failed frame send does not stop the call");
    assert_eq!(out, GateOutcome::Approved(ApprovedBy::Config));
}

#[tokio::test]
async fn no_human_turns_ask_into_a_refusal() {
    let (_home, _dir) = crate::test_home();
    let cfg = cfg_with(Gate::FileEdits, ApprovalMode::Ask);
    let sessions = SessionStore::new();
    let mut scripted = Scripted::empty();
    let out = run_gate(
        &cfg,
        &sessions,
        &call(Gate::FileEdits, Some("/etc/hosts"), None, false),
        &mut scripted.client(),
    )
    .await
    .expect("a no-human ask returns");
    let GateOutcome::Refused(text) = out else {
        panic!("a no-human ask refuses, got {out:?}")
    };
    assert!(
        text.contains("/approvals file_edits on"),
        "the refusal says how to allow it: {text}"
    );
    assert!(scripted.frames().is_empty(), "no frame without a human");

    let floor_cfg = cfg_with(Gate::Restart, ApprovalMode::Ask);
    let mut scripted = Scripted::empty();
    let out = run_gate(
        &floor_cfg,
        &sessions,
        &call(Gate::Restart, None, None, false),
        &mut scripted.client(),
    )
    .await
    .expect("a floor ask returns");
    let GateOutcome::Refused(text) = out else {
        panic!("a floor ask refuses, got {out:?}")
    };
    assert!(
        !text.contains("/approvals"),
        "a floor ask carries no allow hint: {text}"
    );
}

#[tokio::test]
async fn a_human_answer_decides() {
    let (_home, _dir) = crate::test_home();
    let cfg = cfg_with(Gate::FileEdits, ApprovalMode::Ask);
    let sessions = SessionStore::new();

    for (answer, expected) in [
        (json!({"kind": "once"}), "approved"),
        (json!({"kind": "deny"}), "refused"),
        (json!({"kind": "redirect", "text": "use ls"}), "redirect"),
        (json!({"kind": "once", "id_of": "other"}), "refused-other"),
    ] {
        let reply = serde_json::to_string(&crate::ipc::Request::ApprovalResponse {
            id: if answer.get("id_of").is_some() {
                "other".to_string()
            } else {
                "call-1".to_string()
            },
            answer: serde_json::from_value(answer.clone()).unwrap_or(ApprovalAnswer::Deny),
        })
        .expect("the reply serialises");
        let mut scripted = Scripted::with_reply(&reply);
        let out = run_gate(
            &cfg,
            &sessions,
            &call(Gate::FileEdits, Some("/etc/hosts"), None, true),
            &mut scripted.client(),
        )
        .await
        .expect("a prompted call returns");
        match (expected, out) {
            ("approved", GateOutcome::Approved(ApprovedBy::User)) => {}
            ("refused", GateOutcome::Refused(_)) => {}
            ("redirect", GateOutcome::Redirect(text)) => assert_eq!(text, "use ls"),
            ("refused-other", GateOutcome::Refused(text)) => assert!(
                text.contains("answered another prompt"),
                "the refusal reads cleanly: {text}"
            ),
            (want, got) => panic!("expected {want}, got {got:?}"),
        }
        let frames = scripted.frames();
        let got = prompts(&frames);
        assert_eq!(got.len(), 1, "exactly one prompt frame: {frames:?}");
        assert_eq!(got[0].id, "call-1");
        assert_eq!(got[0].gate, "file_edits");
    }

    let mut scripted = Scripted::empty();
    let err = run_gate(
        &cfg,
        &sessions,
        &call(Gate::FileEdits, Some("/etc/hosts"), None, true),
        &mut scripted.client(),
    )
    .await
    .expect_err("an empty reader is an Err");
    assert!(
        err.to_string().to_lowercase().contains("closed"),
        "EOF names the closed client: {err:#}"
    );
}

#[tokio::test]
async fn a_session_answer_records_a_grant() {
    let (_home, _dir) = crate::test_home();
    let cfg = cfg_with(Gate::FileEdits, ApprovalMode::Ask);
    let sessions = SessionStore::new();
    with_sessions(&sessions, |store| {
        store.insert("sess-1".to_string(), SessionEntry::new_interactive());
    });

    let reply = serde_json::to_string(&crate::ipc::Request::ApprovalResponse {
        id: "call-1".to_string(),
        answer: ApprovalAnswer::Session,
    })
    .expect("the reply serialises");
    let mut scripted = Scripted::with_reply(&reply);
    let out = run_gate(
        &cfg,
        &sessions,
        &call(Gate::FileEdits, Some("/etc/hosts"), None, true),
        &mut scripted.client(),
    )
    .await
    .expect("the prompted call returns");
    assert_eq!(out, GateOutcome::Approved(ApprovedBy::User));

    // The same scope is now granted: allowed, named by a ToolApproved.
    let mut scripted = Scripted::empty();
    let out = run_gate(
        &cfg,
        &sessions,
        &call(Gate::FileEdits, Some("/etc/hosts"), None, true),
        &mut scripted.client(),
    )
    .await
    .expect("the granted call returns");
    assert_eq!(out, GateOutcome::Approved(ApprovedBy::Session));
    let frames = scripted.frames();
    let approved = approved_frames(&frames);
    assert_eq!(approved.len(), 1);
    assert_eq!(approved[0].1, "session");

    // A different scope still prompts.
    let mut scripted = Scripted::with_reply(&reply);
    let out = run_gate(
        &cfg,
        &sessions,
        &call(Gate::FileEdits, Some("/etc/passwd"), None, true),
        &mut scripted.client(),
    )
    .await
    .expect("the ungranted scope prompts");
    assert_eq!(out, GateOutcome::Approved(ApprovedBy::User));

    // A `user_shell` request offers no grant, so a `Session` answer records
    // nothing: the next one prompts again.
    let shell_cfg = cfg_with(Gate::UserShell, ApprovalMode::Ask);
    let mut scripted = Scripted::with_reply(&reply);
    let out = run_gate(
        &shell_cfg,
        &sessions,
        &call(Gate::UserShell, Some("s0"), None, true),
        &mut scripted.client(),
    )
    .await
    .expect("the user-shell call returns");
    assert_eq!(out, GateOutcome::Approved(ApprovedBy::User));
    let mut scripted = Scripted::with_reply(&reply);
    let out = run_gate(
        &shell_cfg,
        &sessions,
        &call(Gate::UserShell, Some("s0"), None, true),
        &mut scripted.client(),
    )
    .await
    .expect("the second user-shell call prompts again");
    assert_eq!(out, GateOutcome::Approved(ApprovedBy::User));
    assert_eq!(prompts(&scripted.frames()).len(), 1);
}

#[tokio::test]
async fn the_session_offer_follows_the_gate() {
    let (_home, _dir) = crate::test_home();
    let sessions = SessionStore::new();
    let reply = serde_json::to_string(&crate::ipc::Request::ApprovalResponse {
        id: "call-1".to_string(),
        answer: ApprovalAnswer::Deny,
    })
    .expect("the reply serialises");

    let mut scripted = Scripted::with_reply(&reply);
    let _ = run_gate(
        &cfg_with(Gate::FileEdits, ApprovalMode::Ask),
        &sessions,
        &call(Gate::FileEdits, Some("/etc/hosts"), None, true),
        &mut scripted.client(),
    )
    .await;
    let frames = scripted.frames();
    let prompt = &prompts(&frames)[0];
    assert_eq!(prompt.session_offer.as_deref(), Some("/etc/hosts"));

    let mut scripted = Scripted::with_reply(&reply);
    let _ = run_gate(
        &cfg_with(Gate::Commands, ApprovalMode::Ask),
        &sessions,
        &call(Gate::Commands, None, None, true),
        &mut scripted.client(),
    )
    .await;
    let frames = scripted.frames();
    let prompt = &prompts(&frames)[0];
    assert_eq!(prompt.session_offer.as_deref(), Some("this session"));

    let mut scripted = Scripted::with_reply(&reply);
    let _ = run_gate(
        &cfg_with(Gate::UserShell, ApprovalMode::Ask),
        &sessions,
        &call(Gate::UserShell, Some("s0"), None, true),
        &mut scripted.client(),
    )
    .await;
    let frames = scripted.frames();
    let prompt = &prompts(&frames)[0];
    assert_eq!(prompt.session_offer, None);

    let mut scripted = Scripted::with_reply(&reply);
    let _ = run_gate(
        &cfg_with(Gate::Restart, ApprovalMode::Ask),
        &sessions,
        &call(Gate::Restart, None, None, true),
        &mut scripted.client(),
    )
    .await;
    let frames = scripted.frames();
    let prompt = &prompts(&frames)[0];
    assert_eq!(prompt.session_offer, None);
    assert!(prompt.floor, "a restart prompt is the floor");

    let mut scripted = Scripted::with_reply(&reply);
    let _ = run_gate(
        &cfg_with(Gate::Commands, ApprovalMode::Safe),
        &sessions,
        &call(Gate::Commands, None, Some("rm -rf x"), true),
        &mut scripted.client(),
    )
    .await;
    let frames = scripted.frames();
    let prompt = &prompts(&frames)[0];
    let not_safe = prompt
        .not_safe
        .as_deref()
        .expect("a safe gate's ask names why");
    assert!(not_safe.contains("rm"), "{not_safe}");
}

#[test]
fn audit_fields_are_one_masked_line() {
    let secret = GateCall {
        subject: "pull https://user:pass@host/path\nsecond line".to_string(),
        ..call(Gate::FileEdits, Some("/etc/hosts"), None, true)
    };
    let fields = audit_fields(&secret, "allow", "config");
    let subject = fields["subject"].as_str().expect("subject is a string");
    assert!(!subject.contains('\n'), "one line only: {subject}");
    assert!(
        subject.len() <= 200 + 40,
        "cut to 200 before masking: {subject}"
    );
    assert!(
        !subject.contains("pass"),
        "the credential is masked: {subject}"
    );
    assert_eq!(fields["gate"], "file_edits");
    assert_eq!(fields["tool"], "edit_file");
    assert_eq!(fields["session"], "sess-1");
    assert_eq!(fields["decision"], "allow");
    assert_eq!(fields["source"], "config");

    let long = "x".repeat(400);
    let long_call = GateCall {
        subject: format!("{long}\ntail"),
        ..call(Gate::FileEdits, Some("/etc/hosts"), None, true)
    };
    let fields = audit_fields(&long_call, "deny", "no_human");
    let subject = fields["subject"].as_str().expect("subject is a string");
    assert!(
        subject.chars().count() <= 260,
        "the first line is cut to 200: {}",
        subject.chars().count()
    );
    assert_eq!(fields["decision"], "deny");
    assert_eq!(fields["source"], "no_human");
}

/// An [A] answer to a whole-gate request grants the whole gate: a later
/// whole-gate request and any scoped one on that gate are covered.
#[tokio::test]
async fn a_whole_gate_session_answer_covers_the_gate() {
    let (_home, _dir) = crate::test_home();
    let cfg = cfg_with(Gate::Commands, ApprovalMode::Ask);
    let sessions = SessionStore::new();
    with_sessions(&sessions, |store| {
        store.insert("sess-1".to_string(), SessionEntry::new_interactive());
    });

    let reply = serde_json::to_string(&crate::ipc::Request::ApprovalResponse {
        id: "call-1".to_string(),
        answer: ApprovalAnswer::Session,
    })
    .expect("the reply serialises");
    let mut scripted = Scripted::with_reply(&reply);
    let out = run_gate(
        &cfg,
        &sessions,
        &call(Gate::Commands, None, None, true),
        &mut scripted.client(),
    )
    .await
    .expect("the prompted call returns");
    assert_eq!(out, GateOutcome::Approved(ApprovedBy::User));

    for scope in [None, Some("web-1")] {
        let mut scripted = Scripted::empty();
        let out = run_gate(
            &cfg,
            &sessions,
            &call(Gate::Commands, scope, None, true),
            &mut scripted.client(),
        )
        .await
        .expect("the granted call returns");
        assert_eq!(
            out,
            GateOutcome::Approved(ApprovedBy::Session),
            "the whole-gate grant covers {scope:?}"
        );
        let frames = scripted.frames();
        let approved = approved_frames(&frames);
        assert_eq!(approved.len(), 1, "one ToolApproved: {frames:?}");
        assert_eq!(approved[0].1, "session");
    }
}

fn once_reply() -> String {
    serde_json::to_string(&crate::ipc::Request::ApprovalResponse {
        id: "call-1".to_string(),
        answer: ApprovalAnswer::Once,
    })
    .expect("the reply serialises")
}

#[tokio::test]
async fn an_allowed_call_is_noted_as_auto_approved() {
    let (_home, _dir) = crate::test_home();
    let sessions = SessionStore::new();
    let gated = call(Gate::FileEdits, Some("/etc/hosts"), None, false);

    // The config allows it: approved without a person, and noted.
    let allow = cfg_with(Gate::FileEdits, ApprovalMode::Allow);
    let mut scripted = Scripted::empty();
    let (out, noted) = with_call_budget(
        false,
        run_gate(&allow, &sessions, &gated, &mut scripted.client()),
    )
    .await;
    assert_eq!(
        out.expect("an allowed call returns"),
        GateOutcome::Approved(ApprovedBy::Config)
    );
    assert!(noted, "an approval without a person is noted");

    // A person's answer is never noted.
    let ask = cfg_with(Gate::FileEdits, ApprovalMode::Ask);
    let mut scripted = Scripted::with_reply(&once_reply());
    let asked = call(Gate::FileEdits, Some("/etc/hosts"), None, true);
    let (out, noted) = with_call_budget(
        false,
        run_gate(&ask, &sessions, &asked, &mut scripted.client()),
    )
    .await;
    assert_eq!(
        out.expect("a prompted call returns"),
        GateOutcome::Approved(ApprovedBy::User)
    );
    assert!(!noted, "a person's answer keeps the budget exemption");

    // Outside any scope the gate still approves.
    let mut scripted = Scripted::empty();
    let out = run_gate(&allow, &sessions, &gated, &mut scripted.client())
        .await
        .expect("an allowed call returns");
    assert_eq!(out, GateOutcome::Approved(ApprovedBy::Config));
}

#[tokio::test]
async fn a_spent_budget_withholds_auto_approval() {
    let (_home, _dir) = crate::test_home();
    let sessions = SessionStore::new();
    let allow = cfg_with(Gate::FileEdits, ApprovalMode::Allow);
    let yolo = ApprovalsConfig {
        yolo: true,
        ..cfg_with(Gate::FileEdits, ApprovalMode::Ask)
    };
    for cfg in [allow, yolo] {
        // Nobody to answer: refused, naming the budget, with no frame.
        let mut scripted = Scripted::empty();
        let unattended = call(Gate::FileEdits, Some("/etc/hosts"), None, false);
        let (out, noted) = with_call_budget(
            true,
            run_gate(&cfg, &sessions, &unattended, &mut scripted.client()),
        )
        .await;
        match out.expect("a refused call returns") {
            GateOutcome::Refused(text) => assert!(
                text.contains("budget"),
                "the refusal names the spent budget: {text}"
            ),
            other => panic!("a spent budget refuses an unattended call, got {other:?}"),
        }
        assert!(!noted, "a refusal is not an auto-approval");
        assert!(
            prompts(&scripted.frames()).is_empty(),
            "no frame for an unattended call"
        );

        // A person there: asked once, and their answer runs it.
        let mut scripted = Scripted::with_reply(&once_reply());
        let attended = call(Gate::FileEdits, Some("/etc/hosts"), None, true);
        let (out, noted) = with_call_budget(
            true,
            run_gate(&cfg, &sessions, &attended, &mut scripted.client()),
        )
        .await;
        assert_eq!(
            out.expect("a prompted call returns"),
            GateOutcome::Approved(ApprovedBy::User)
        );
        assert!(!noted, "a person's answer is never noted");
        assert_eq!(
            prompts(&scripted.frames()).len(),
            1,
            "a spent budget asks the person"
        );
    }
}

#[test]
fn no_human_without_a_session_names_only_the_config() {
    let mut one_shot = call(Gate::FileEdits, Some("/etc/hosts"), None, false);
    one_shot.session_id = None;
    let text = super::no_human_text(&one_shot, false);
    assert!(
        text.contains("[approvals] file_edits = \"allow\""),
        "the one-shot refusal names the config setting: {text}"
    );
    assert!(
        !text.contains("/approvals"),
        "a one-shot has no chat to grant in: {text}"
    );
}

#[test]
fn no_human_in_a_session_names_the_chat_override() {
    let chat = call(Gate::FileEdits, Some("/etc/hosts"), None, false);
    let text = super::no_human_text(&chat, false);
    assert!(
        text.contains("/approvals file_edits on"),
        "a chat refusal names the chat override: {text}"
    );
    assert!(
        text.contains("[approvals] file_edits = \"allow\""),
        "the chat refusal keeps the config setting: {text}"
    );
}

/// The escape prompt offers `this session`; the other floor prompts offer
/// nothing. Pure `session_offer` cases, driven through the same helper the
/// prompt path calls.
#[test]
fn the_escape_prompt_offers_this_session() {
    let escape = call(Gate::SandboxEscape, None, None, true);
    assert_eq!(
        super::session_offer(&escape, true),
        Some("this session".to_string()),
        "a floor escape ask offers the session grant"
    );

    for gate in [Gate::NewHosts, Gate::Restart] {
        let floor_call = call(gate, None, None, true);
        assert_eq!(
            super::session_offer(&floor_call, true),
            None,
            "{} still offers nothing",
            gate.key()
        );
    }

    let scoped_escape = call(Gate::SandboxEscape, Some("sbx-1"), None, true);
    assert_eq!(
        super::session_offer(&scoped_escape, true),
        Some("sbx-1".to_string()),
        "a scoped escape ask offers its scope"
    );
}
