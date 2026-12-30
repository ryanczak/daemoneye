use super::*;
use crate::ipc::{ApprovalAnswer, Request, Response};
use crate::shell::VmRun;
use futures_util::FutureExt;
use std::sync::{Arc, Mutex};

const SCHEMA_ERROR: &str =
    include_str!("../../../../tests/fixtures/sbx/v0.55.0/kit-validate-schema-error.json");
const REQUIRED_ARG: &str =
    include_str!("../../../../tests/fixtures/sbx/v0.55.0/kit-validate-required-arg.json");
const VALID: &str = include_str!("../../../../tests/fixtures/sbx/v0.55.0/kit-validate-valid.json");
const KIT: &str = "# syntax=docker/sandbox-kit:3\nschemaVersion: \"3\"\nkind: mixin\n";

type Calls = Arc<Mutex<Vec<Vec<String>>>>;

/// A runner that answers every call with `answer` and records each argv.
fn runner(answer: VmRun) -> (SbxRunner, Calls) {
    let calls: Calls = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&calls);
    let run: SbxRunner = Arc::new(move |argv: Vec<String>| {
        seen.lock().unwrap().push(argv);
        let answer = answer.clone();
        async move { answer }.boxed()
    });
    (run, calls)
}

fn answer(code: Option<i32>, stdout: &str) -> VmRun {
    VmRun {
        code,
        stdout: stdout.to_string(),
        stderr: String::new(),
    }
}

fn ctx(is_ghost: bool) -> ArtifactCtx<'static> {
    let store: &'static crate::daemon::session::SessionStore =
        Box::leak(Box::new(crate::daemon::session::SessionStore::new()));
    ArtifactCtx {
        session_id: None,
        sessions: store,
        saved_name: None,
        turn_count: 0,
        is_ghost,
        namespaces: &["global"],
    }
}

/// The store the writers ask through; a fresh store per call site.
fn sessions() -> crate::daemon::session::SessionStore {
    crate::daemon::session::SessionStore::new()
}

/// The reply line the client reads: an `ApprovalResponse` for `id`.
fn reply(id: &str, answer: ApprovalAnswer) -> Vec<u8> {
    let line = serde_json::to_string(&Request::ApprovalResponse {
        id: id.to_string(),
        answer,
    })
    .expect("reply serialises");
    format!("{line}\n").into_bytes()
}

/// Every frame the tool sent, parsed.
fn frames(out: &[u8]) -> Vec<Response> {
    String::from_utf8_lossy(out)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("a Response frame"))
        .collect()
}

async fn run_write(
    kits: &Path,
    name: &str,
    run: &SbxRunner,
    reply_line: Vec<u8>,
) -> (String, Vec<Response>) {
    let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(reply_line));
    let mut out = Vec::new();
    let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
    let outcome = write_kit(
        "k1",
        name,
        KIT,
        &ctx(false),
        run,
        kits,
        &sessions(),
        true,
        &mut client,
    )
    .await
    .expect("write_kit returns Ok");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result, got {outcome:?}");
    };
    (text, frames(&out))
}

#[tokio::test]
async fn write_kit_refuses_an_invalid_kit_without_prompting() {
    // A temporary HOME, so a regression that writes reaches the assertions.
    let (_home, _dir) = crate::test_home();
    let tmp = tempfile::tempdir().unwrap();
    let (run, calls) = runner(answer(Some(1), SCHEMA_ERROR));
    let (text, sent) = run_write(tmp.path(), "mine", &run, reply("k1", ApprovalAnswer::Once)).await;
    assert!(
        text.contains("not written: sbx refused it: line 4: field dispalyName"),
        "got: {text}"
    );
    assert!(sent.is_empty(), "no prompt for an invalid kit: {sent:?}");
    assert_eq!(calls.lock().unwrap().len(), 1, "one validate call");
    assert!(!tmp.path().join("mine").exists(), "nothing was written");
    assert!(
        std::fs::read_dir(tmp.path()).unwrap().next().is_none(),
        "the staging dir is removed"
    );
}

#[tokio::test]
async fn write_kit_refuses_when_sbx_cannot_check() {
    let tmp = tempfile::tempdir().unwrap();
    let (run, _calls) = runner(VmRun {
        code: None,
        stdout: String::new(),
        stderr: "sbx did not answer within 10 s".to_string(),
    });
    let (text, sent) = run_write(tmp.path(), "mine", &run, reply("k1", ApprovalAnswer::Once)).await;
    assert!(text.contains("could not be validated"), "got: {text}");
    assert!(text.contains("sbx daemon start --detach"), "got: {text}");
    assert!(sent.is_empty(), "no prompt: {sent:?}");
    assert!(!tmp.path().join("mine").exists(), "nothing was written");
}

#[tokio::test]
async fn write_kit_accepts_a_kit_that_needs_an_arg() {
    let (_home, _dir) = crate::test_home();
    let tmp = tempfile::tempdir().unwrap();
    let (run, _calls) = runner(answer(Some(1), REQUIRED_ARG));
    let (text, sent) = run_write(
        tmp.path(),
        "reqkit",
        &run,
        reply("k1", ApprovalAnswer::Once),
    )
    .await;
    assert!(text.contains("written"), "got: {text}");
    assert!(
        text.contains("a profile using this kit must set kit_args.reqkit.token_dir"),
        "got: {text}"
    );
    assert_eq!(sent.len(), 1, "one prompt: {sent:?}");
    assert_eq!(store::read_kit(tmp.path(), "reqkit").unwrap(), KIT);
}

#[tokio::test]
async fn write_kit_prompts_always_asked_and_writes_on_approval() {
    let (_home, _dir) = crate::test_home();
    let tmp = tempfile::tempdir().unwrap();
    let (run, calls) = runner(answer(Some(0), VALID));
    let (text, sent) = run_write(tmp.path(), "mine", &run, reply("k1", ApprovalAnswer::Once)).await;
    assert!(text.contains("validated by sbx"), "got: {text}");
    match sent.as_slice() {
        [Response::ApprovalPrompt(frame)] => {
            assert_eq!(frame.id, "k1");
            assert_eq!(frame.tool, "write_kit");
            assert_eq!(frame.gate, "kits");
            assert_eq!(
                frame.session_offer, None,
                "a kit write is never session-approved"
            );
            let diff = frame.diff.as_deref().expect("the panel shows the diff");
            assert!(
                diff.lines()
                    .any(|l| l.starts_with('+') && l.contains("schemaVersion")),
                "the panel shows the kit's content: {diff}"
            );
            assert!(
                !diff
                    .lines()
                    .any(|l| l.starts_with('-') && l.contains("schemaVersion")),
                "a create has no existing content: {diff}"
            );
            assert!(
                frame
                    .where_label
                    .as_deref()
                    .is_some_and(|p| p.ends_with("mine/kit.yaml")),
                "got: {:?}",
                frame.where_label
            );
        }
        other => panic!("expected one ApprovalPrompt, got {other:?}"),
    }
    let validated = calls.lock().unwrap()[0].clone();
    assert_eq!(&validated[..2], ["kit", "validate"], "{validated:?}");
    assert!(
        validated[2].ends_with("/mine"),
        "the staged kit is named for the kit: {validated:?}"
    );
    assert_eq!(store::read_kit(tmp.path(), "mine").unwrap(), KIT);

    // A second write of an existing kit is asked again; identical content
    // carries no diff, as the file-edit panel did.
    let (_text, sent) =
        run_write(tmp.path(), "mine", &run, reply("k1", ApprovalAnswer::Once)).await;
    match sent.as_slice() {
        [Response::ApprovalPrompt(frame)] => {
            assert_eq!(frame.tool, "write_kit");
            assert_eq!(frame.gate, "kits");
            assert_eq!(frame.diff, None, "identical content shows no diff");
        }
        other => panic!("expected one ApprovalPrompt, got {other:?}"),
    }
}

#[tokio::test]
async fn write_kit_denied_writes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (run, _calls) = runner(answer(Some(0), VALID));
    let (text, sent) = run_write(tmp.path(), "mine", &run, reply("k1", ApprovalAnswer::Deny)).await;
    assert!(text.contains("denied"), "got: {text}");
    assert_eq!(sent.len(), 1, "the prompt was sent: {sent:?}");
    assert!(!tmp.path().join("mine").exists(), "nothing was written");
}

#[tokio::test]
async fn write_kit_refuses_daemoneye_before_any_sbx_call() {
    let tmp = tempfile::tempdir().unwrap();
    let (run, calls) = runner(answer(Some(0), VALID));
    let (text, sent) = run_write(
        tmp.path(),
        "daemoneye",
        &run,
        reply("k1", ApprovalAnswer::Once),
    )
    .await;
    assert!(text.contains("daemon-owned"), "got: {text}");
    assert!(sent.is_empty(), "no prompt: {sent:?}");
    assert!(calls.lock().unwrap().is_empty(), "sbx was never called");
}

#[tokio::test]
async fn write_kit_refuses_a_ghost() {
    let tmp = tempfile::tempdir().unwrap();
    let (run, calls) = runner(answer(Some(0), VALID));
    let mut client = crate::daemon::executor::client::NoClient;
    let outcome = write_kit(
        "k1",
        "mine",
        KIT,
        &ctx(true),
        &run,
        tmp.path(),
        &sessions(),
        true,
        &mut client,
    )
    .await
    .expect("Ok");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result, got {outcome:?}");
    };
    assert!(text.contains("Ghost Shell"), "got: {text}");
    assert!(calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn delete_kit_prompts_then_removes() {
    let (_home, _dir) = crate::test_home();
    let tmp = tempfile::tempdir().unwrap();
    store::write_kit_yaml(tmp.path(), "mine", KIT).unwrap();

    let mut reader =
        tokio::io::BufReader::new(std::io::Cursor::new(reply("d1", ApprovalAnswer::Once)));
    let mut out = Vec::new();
    let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
    let outcome = delete_kit(
        "d1",
        "mine",
        &ctx(false),
        tmp.path(),
        &sessions(),
        true,
        &mut client,
    )
    .await
    .expect("Ok");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result, got {outcome:?}");
    };
    assert!(text.contains("deleted; removed kit.yaml"), "got: {text}");
    match frames(&out).as_slice() {
        [Response::ApprovalPrompt(frame)] => {
            assert_eq!(frame.tool, "delete_kit");
            assert_eq!(frame.gate, "kits");
            assert_eq!(frame.session_offer, None);
            let diff = frame.diff.as_deref().expect("the panel shows the diff");
            assert!(
                diff.lines()
                    .any(|l| l.starts_with('-') && l.contains("schemaVersion")),
                "the panel shows the kit's content: {diff}"
            );
            assert!(
                !diff
                    .lines()
                    .any(|l| l.starts_with('+') && l.contains("schemaVersion")),
                "a delete carries only the existing content: {diff}"
            );
        }
        other => panic!("expected one ApprovalPrompt, got {other:?}"),
    }
    assert!(!tmp.path().join("mine").exists());

    // A missing kit is reported without a prompt.
    let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
    let mut out = Vec::new();
    let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
    let outcome = delete_kit(
        "d2",
        "mine",
        &ctx(false),
        tmp.path(),
        &sessions(),
        true,
        &mut client,
    )
    .await
    .expect("Ok");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result, got {outcome:?}");
    };
    assert!(
        text.contains("not deleted") && text.contains("not found"),
        "got: {text}"
    );
    assert!(out.is_empty(), "no prompt for a missing kit");
}

// the one gate (M51 05e1) -----------------------------------------------------

/// The `[approvals]` the gate tests run under: `kits = "ask"`.
fn kits_ask() -> crate::config::approvals::ApprovalsConfig {
    crate::config::approvals::ApprovalsConfig {
        kits: crate::config::approvals::GateSetting::new(
            crate::config::approvals::ApprovalMode::Ask,
        ),
        ..crate::config::approvals::ApprovalsConfig::default()
    }
}

/// Run `write_kit` (when `write`) or `delete_kit` for "mine" in `kits`,
/// with `human` and `reply_line` as the answer. Returns the result text and
/// every frame sent.
async fn run_kit(
    write: bool,
    kits: &Path,
    run: &SbxRunner,
    human: bool,
    reply_line: Vec<u8>,
) -> (String, Vec<Response>) {
    let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(reply_line));
    let mut out = Vec::new();
    let outcome = {
        let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
        if write {
            write_kit(
                "g1",
                "mine",
                KIT,
                &ctx(false),
                run,
                kits,
                &sessions(),
                human,
                &mut client,
            )
            .await
        } else {
            delete_kit(
                "g1",
                "mine",
                &ctx(false),
                kits,
                &sessions(),
                human,
                &mut client,
            )
            .await
        }
        .expect("the writer returns Ok")
    };
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result, got {outcome:?}");
    };
    (text, frames(&out))
}

/// The `ApprovalPrompt` frames among `sent`.
fn approval_frames(sent: &[Response]) -> Vec<crate::ipc::ApprovalPromptFrame> {
    sent.iter()
        .filter_map(|f| match f {
            Response::ApprovalPrompt(frame) => Some(frame.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn the_kit_writers_ask_the_kits_gate() {
    let (_home, _dir) = crate::test_home();
    let _approvals = crate::daemon::executor::command_gate::approvals_guard(kits_ask());
    let tmp = tempfile::tempdir().unwrap();
    let (run, _calls) = runner(answer(Some(0), VALID));

    // write_kit: one frame on the kits gate; a Deny writes nothing.
    let (text, sent) = run_kit(
        true,
        tmp.path(),
        &run,
        true,
        reply("g1", ApprovalAnswer::Deny),
    )
    .await;
    let [frame] = &approval_frames(&sent)[..] else {
        panic!("expected one ApprovalPrompt, got {sent:?}");
    };
    assert_eq!(frame.gate, "kits");
    assert_eq!(frame.tool, "write_kit");
    assert_eq!(frame.session_offer, None, "never session-approved");
    let diff = frame.diff.as_deref().expect("the panel shows the diff");
    assert!(
        diff.lines()
            .any(|l| l.starts_with('+') && l.contains("kind: mixin")),
        "the panel names the kit's content: {diff}"
    );
    assert!(
        text.contains("write_kit was denied by the user"),
        "got: {text}"
    );
    assert!(!tmp.path().join("mine").exists(), "a Deny writes nothing");

    // delete_kit: one frame on the kits gate; a Deny deletes nothing.
    store::write_kit_yaml(tmp.path(), "mine", KIT).unwrap();
    let (text, sent) = run_kit(
        false,
        tmp.path(),
        &run,
        true,
        reply("g1", ApprovalAnswer::Deny),
    )
    .await;
    let [frame] = &approval_frames(&sent)[..] else {
        panic!("expected one ApprovalPrompt, got {sent:?}");
    };
    assert_eq!(frame.gate, "kits");
    assert_eq!(frame.tool, "delete_kit");
    assert_eq!(frame.session_offer, None, "never session-approved");
    let diff = frame.diff.as_deref().expect("the panel shows the diff");
    assert!(
        diff.lines()
            .any(|l| l.starts_with('-') && l.contains("kind: mixin")),
        "the panel names the kit's content: {diff}"
    );
    assert!(
        text.contains("delete_kit was denied by the user"),
        "got: {text}"
    );
    assert_eq!(
        store::read_kit(tmp.path(), "mine").unwrap(),
        KIT,
        "a Deny deletes nothing"
    );
}

#[tokio::test]
async fn an_unattended_kit_writer_refuses() {
    let (_home, _dir) = crate::test_home();
    let _approvals = crate::daemon::executor::command_gate::approvals_guard(kits_ask());
    let tmp = tempfile::tempdir().unwrap();
    let (run, _calls) = runner(answer(Some(0), VALID));

    let (text, sent) = run_kit(true, tmp.path(), &run, false, Vec::new()).await;
    assert!(
        text.contains("[approvals] kits = \"allow\""),
        "write_kit names the config setting: {text}"
    );
    assert!(approval_frames(&sent).is_empty(), "no frame: {sent:?}");
    assert!(!tmp.path().join("mine").exists(), "nothing was written");

    store::write_kit_yaml(tmp.path(), "mine", KIT).unwrap();
    let (text, sent) = run_kit(false, tmp.path(), &run, false, Vec::new()).await;
    assert!(
        text.contains("[approvals] kits = \"allow\""),
        "delete_kit names the config setting: {text}"
    );
    assert!(approval_frames(&sent).is_empty(), "no frame: {sent:?}");
    assert_eq!(
        store::read_kit(tmp.path(), "mine").unwrap(),
        KIT,
        "the kit is unchanged"
    );
}

#[tokio::test]
async fn the_kit_delete_route_carries_the_turns_human() {
    let (_home, _dir) = crate::test_home();
    let _approvals = crate::daemon::executor::command_gate::approvals_guard(kits_ask());
    let kits = crate::config::kits_dir();
    store::write_kit_yaml(&kits, "mine", KIT).unwrap();
    let sessions = sessions();
    let mut out = Vec::new();
    let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
    let outcome = {
        let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
        crate::daemon::executor::execute_tool_call(
            &crate::ai::types::PendingCall {
                id: "rk-1".to_string(),
                thought_signature: None,
                kind: crate::ai::types::CallKind::Artifact(
                    crate::ai::types::ArtifactCall::DeleteKit {
                        name: "mine".to_string(),
                    },
                ),
            },
            &mut client,
            crate::daemon::executor::SessionCtx {
                session_id: Some("sess-a"),
                sessions: &sessions,
                shells: &crate::shell::ShellRegistry::default(),
                bus: crate::bus::global(),
                sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState::default(),
                mcp: &crate::mcp::McpSupervisor::new(),
                cancel: None,
                daemon: None,
                runs: &crate::daemon::run::RunRegistry::default(),
                human: false,
            },
            &std::sync::Arc::new(crate::scheduler::ScheduleStore::new_empty()),
        )
        .await
        .expect("the route must not error")
    };
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a refusal, got {outcome:?}");
    };
    assert!(text.contains("/approvals"), "{text}");
    let sent = frames(&out);
    assert!(
        approval_frames(&sent).is_empty(),
        "no ApprovalPrompt is sent: {sent:?}"
    );
    assert!(
        kits.join("mine").exists(),
        "the kit's directory still exists"
    );
}
