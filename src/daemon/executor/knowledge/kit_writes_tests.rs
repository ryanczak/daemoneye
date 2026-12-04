use super::*;
use crate::ipc::Request;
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

/// The reply line the client reads: an `EditFileResponse` for `id`.
fn reply(id: &str, approved: bool) -> Vec<u8> {
    let line = serde_json::to_string(&Request::EditFileResponse {
        id: id.to_string(),
        approved,
        user_message: None,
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
    let outcome = write_kit("k1", name, KIT, &ctx(false), run, kits, &mut client)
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
    let (text, sent) = run_write(tmp.path(), "mine", &run, reply("k1", true)).await;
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
    let (text, sent) = run_write(tmp.path(), "mine", &run, reply("k1", true)).await;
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
    let (text, sent) = run_write(tmp.path(), "reqkit", &run, reply("k1", true)).await;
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
    let (text, sent) = run_write(tmp.path(), "mine", &run, reply("k1", true)).await;
    assert!(text.contains("validated by sbx"), "got: {text}");
    match sent.as_slice() {
        [
            Response::EditFilePrompt {
                id,
                operation,
                always_asked,
                existing_content,
                new_content,
                path,
                ..
            },
        ] => {
            assert_eq!(id, "k1");
            assert_eq!(operation, "create");
            assert!(*always_asked, "a kit write is never session-approved");
            assert_eq!(existing_content, &None);
            assert_eq!(new_content.as_deref(), Some(KIT));
            assert!(path.ends_with("mine/kit.yaml"), "got: {path}");
        }
        other => panic!("expected one EditFilePrompt, got {other:?}"),
    }
    let validated = calls.lock().unwrap()[0].clone();
    assert_eq!(&validated[..2], ["kit", "validate"], "{validated:?}");
    assert!(
        validated[2].ends_with("/mine"),
        "the staged kit is named for the kit: {validated:?}"
    );
    assert_eq!(store::read_kit(tmp.path(), "mine").unwrap(), KIT);

    // A second write of an existing kit is an edit of its current content.
    let (_text, sent) = run_write(tmp.path(), "mine", &run, reply("k1", true)).await;
    match sent.as_slice() {
        [
            Response::EditFilePrompt {
                operation,
                existing_content,
                ..
            },
        ] => {
            assert_eq!(operation, "edit");
            assert_eq!(existing_content.as_deref(), Some(KIT));
        }
        other => panic!("expected one EditFilePrompt, got {other:?}"),
    }
}

#[tokio::test]
async fn write_kit_denied_writes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (run, _calls) = runner(answer(Some(0), VALID));
    let (text, sent) = run_write(tmp.path(), "mine", &run, reply("k1", false)).await;
    assert!(text.contains("denied"), "got: {text}");
    assert_eq!(sent.len(), 1, "the prompt was sent: {sent:?}");
    assert!(!tmp.path().join("mine").exists(), "nothing was written");
}

#[tokio::test]
async fn write_kit_refuses_daemoneye_before_any_sbx_call() {
    let tmp = tempfile::tempdir().unwrap();
    let (run, calls) = runner(answer(Some(0), VALID));
    let (text, sent) = run_write(tmp.path(), "daemoneye", &run, reply("k1", true)).await;
    assert!(text.contains("daemon-owned"), "got: {text}");
    assert!(sent.is_empty(), "no prompt: {sent:?}");
    assert!(calls.lock().unwrap().is_empty(), "sbx was never called");
}

#[tokio::test]
async fn write_kit_refuses_a_ghost() {
    let tmp = tempfile::tempdir().unwrap();
    let (run, calls) = runner(answer(Some(0), VALID));
    let mut client = crate::daemon::executor::client::NoClient;
    let outcome = write_kit("k1", "mine", KIT, &ctx(true), &run, tmp.path(), &mut client)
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

    let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(reply("d1", true)));
    let mut out = Vec::new();
    let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
    let outcome = delete_kit("d1", "mine", &ctx(false), tmp.path(), &mut client)
        .await
        .expect("Ok");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result, got {outcome:?}");
    };
    assert!(text.contains("deleted; removed kit.yaml"), "got: {text}");
    match frames(&out).as_slice() {
        [
            Response::EditFilePrompt {
                operation,
                always_asked,
                existing_content,
                ..
            },
        ] => {
            assert_eq!(operation, "delete");
            assert!(*always_asked);
            assert_eq!(existing_content.as_deref(), Some(KIT));
        }
        other => panic!("expected one EditFilePrompt, got {other:?}"),
    }
    assert!(!tmp.path().join("mine").exists());

    // A missing kit is reported without a prompt.
    let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
    let mut out = Vec::new();
    let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
    let outcome = delete_kit("d2", "mine", &ctx(false), tmp.path(), &mut client)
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
