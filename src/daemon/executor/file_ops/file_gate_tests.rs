//! Tests for the file gate: one `edit_file` operation asks through the one
//! gate, the scope keys a path grant, and the counters move.

use super::{ask_file_gate, create_diff, edit_diff, file_op_panel};
use crate::config::approvals::{ApprovalMode, ApprovalsConfig, GateSetting};
use crate::daemon::executor::client::StreamClient;
use crate::daemon::executor::command_gate::approvals_guard;
use crate::daemon::session::{SessionEntry, SessionStore, with_sessions};
use crate::host::HostId;
use crate::ipc::{ApprovalAnswer, Request, Response};

fn cfg(mode: ApprovalMode) -> ApprovalsConfig {
    ApprovalsConfig {
        file_edits: GateSetting::new(mode),
        ..ApprovalsConfig::default()
    }
}

/// One scripted reply line: the client reads exactly this, once.
fn approval_reply_bytes(id: &str, answer: &ApprovalAnswer) -> Vec<u8> {
    let mut line = serde_json::to_string(&Request::ApprovalResponse {
        id: id.to_string(),
        answer: answer.clone(),
    })
    .expect("ApprovalResponse serialises");
    line.push('\n');
    line.into_bytes()
}

struct Run {
    outcome: Result<Result<(), crate::daemon::executor::ToolCallOutcome>, anyhow::Error>,
    frames: Vec<Response>,
}

/// Drive `ask_file_gate` for one edit of `path`, with one scripted reply
/// (`None` = EOF at the prompt) and the turn's human signal. Collects every
/// frame the helper wrote.
async fn drive(
    sessions: &SessionStore,
    host: &HostId,
    sudo: bool,
    path: &str,
    reply: Option<&ApprovalAnswer>,
    human: bool,
) -> Run {
    let mut rx = match reply {
        Some(answer) => std::io::Cursor::new(approval_reply_bytes("t-1", answer)),
        None => std::io::Cursor::new(Vec::new()),
    };
    let mut tx = std::io::Cursor::new(Vec::new());
    let mut client = StreamClient::new(&mut tx, &mut rx);
    let panel = file_op_panel(
        "Edit file",
        path,
        None,
        sudo,
        edit_diff(path, "old-line\n", "new-line\n"),
    );
    let outcome = ask_file_gate(
        "t-1",
        Some("sess"),
        host,
        sudo,
        panel,
        sessions,
        human,
        &mut client,
    )
    .await;
    let frames: Vec<Response> = String::from_utf8_lossy(tx.get_ref())
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("every frame is a Response"))
        .collect();
    Run { outcome, frames }
}

/// Drive a copy of `src` → `dst`, whose scope is the destination.
async fn drive_copy(
    sessions: &SessionStore,
    host: &HostId,
    src: &str,
    dst: &str,
    reply: Option<&ApprovalAnswer>,
) -> Run {
    let mut rx = match reply {
        Some(answer) => std::io::Cursor::new(approval_reply_bytes("t-1", answer)),
        None => std::io::Cursor::new(Vec::new()),
    };
    let mut tx = std::io::Cursor::new(Vec::new());
    let mut client = StreamClient::new(&mut tx, &mut rx);
    let panel = file_op_panel("Copy file", dst, Some((src, dst)), false, None);
    let outcome = ask_file_gate(
        "t-1",
        Some("sess"),
        host,
        false,
        panel,
        sessions,
        true,
        &mut client,
    )
    .await;
    let frames: Vec<Response> = String::from_utf8_lossy(tx.get_ref())
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("every frame is a Response"))
        .collect();
    Run { outcome, frames }
}

fn prompt_frames(frames: &[Response]) -> Vec<&crate::ipc::ApprovalPromptFrame> {
    frames
        .iter()
        .filter_map(|f| match f {
            Response::ApprovalPrompt(frame) => Some(frame),
            _ => None,
        })
        .collect()
}

/// A store holding the interactive session `sess`.
fn one_session() -> SessionStore {
    let sessions = SessionStore::new();
    with_sessions(&sessions, |store| {
        store.insert("sess".to_string(), SessionEntry::new_interactive());
    });
    sessions
}

#[tokio::test]
async fn a_file_edit_goes_through_the_file_edits_gate() {
    let (_guard, _home) = crate::test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let run = drive(
        &one_session(),
        &HostId::Local,
        false,
        "/tmp/a.txt",
        Some(&ApprovalAnswer::Once),
        true,
    )
    .await;
    run.outcome
        .expect("the gate call must not error")
        .expect("a Once answer approves");
    let prompts = prompt_frames(&run.frames);
    assert_eq!(prompts.len(), 1, "exactly one prompt: {:?}", run.frames);
    assert_eq!(prompts[0].gate, "file_edits", "the file_edits gate asks");
    assert_eq!(prompts[0].title, "Edit file");
    assert_eq!(prompts[0].where_label.as_deref(), Some("/tmp/a.txt"));
    assert_eq!(
        prompts[0].session_offer.as_deref(),
        Some("/tmp/a.txt"),
        "the [A] offer is the path"
    );
    let diff = prompts[0].diff.as_deref().expect("an edit carries a diff");
    assert!(
        diff.lines()
            .any(|l| l.starts_with('-') && l.contains("old-line")),
        "the diff shows the old text: {diff:?}"
    );
    assert!(
        diff.lines()
            .any(|l| l.starts_with('+') && l.contains("new-line")),
        "the diff shows the new text: {diff:?}"
    );
}

#[tokio::test]
async fn a_sudo_edit_goes_through_sudo_file_edits() {
    let (_guard, _home) = crate::test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let run = drive(
        &one_session(),
        &HostId::Local,
        true,
        "/tmp/a.txt",
        Some(&ApprovalAnswer::Once),
        true,
    )
    .await;
    run.outcome
        .expect("the gate call must not error")
        .expect("a Once answer approves");
    let prompts = prompt_frames(&run.frames);
    assert_eq!(prompts.len(), 1, "exactly one prompt: {:?}", run.frames);
    assert_eq!(
        prompts[0].gate, "sudo_file_edits",
        "a sudo edit goes through sudo_file_edits"
    );
    assert_eq!(
        prompts[0].session_offer, None,
        "sudo_file_edits offers no grant"
    );
    assert!(
        prompts[0]
            .lines
            .iter()
            .any(|l| l.contains("as root via sudo")),
        "the panel names the sudo fact: {:?}",
        prompts[0].lines
    );
}

#[tokio::test]
async fn a_path_grant_covers_only_its_path() {
    let (_guard, _home) = crate::test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let sessions = one_session();

    // The first edit prompts; the Session answer earns the /tmp/a grant
    // through the gate itself.
    let run = drive(
        &sessions,
        &HostId::Local,
        false,
        "/tmp/a",
        Some(&ApprovalAnswer::Session),
        true,
    )
    .await;
    run.outcome
        .expect("the gate call must not error")
        .expect("the Session answer approves");
    assert_eq!(
        prompt_frames(&run.frames).len(),
        1,
        "the first edit prompts"
    );

    // The next edit to /tmp/a is covered: no frame.
    let run = drive(&sessions, &HostId::Local, false, "/tmp/a", None, true).await;
    run.outcome
        .expect("the gate call must not error")
        .expect("the grant covers /tmp/a");
    assert!(
        prompt_frames(&run.frames).is_empty(),
        "the /tmp/a grant covers /tmp/a with no prompt: {:?}",
        run.frames
    );

    // An edit to /tmp/b is not covered: it prompts.
    let run = drive(&sessions, &HostId::Local, false, "/tmp/b", None, true).await;
    assert_eq!(
        prompt_frames(&run.frames).len(),
        1,
        "/tmp/b prompts: the grant does not cover it: {:?}",
        run.frames
    );

    // So does /tmp/a on a named host: the grant is keyed to the bare path.
    let run = drive(
        &sessions,
        &HostId::Named("web-1".to_string()),
        false,
        "/tmp/a",
        None,
        true,
    )
    .await;
    assert_eq!(
        prompt_frames(&run.frames).len(),
        1,
        "web-1:/tmp/a prompts: the grant does not cross hosts: {:?}",
        run.frames
    );
    let prompts = prompt_frames(&run.frames);
    assert_eq!(
        prompts[0].session_offer.as_deref(),
        Some("web-1:/tmp/a"),
        "the offer names host:path"
    );
    assert_eq!(
        prompts[0].where_label.as_deref(),
        Some("web-1:/tmp/a"),
        "the where-label names host:path"
    );
}

#[tokio::test]
async fn a_copy_is_gated_on_its_destination() {
    let (_guard, _home) = crate::test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let run = drive_copy(
        &one_session(),
        &HostId::Local,
        "/tmp/src",
        "/tmp/dst",
        Some(&ApprovalAnswer::Once),
    )
    .await;
    run.outcome
        .expect("the gate call must not error")
        .expect("a Once answer approves");
    let prompts = prompt_frames(&run.frames);
    assert_eq!(prompts.len(), 1, "exactly one prompt: {:?}", run.frames);
    assert_eq!(prompts[0].title, "Copy file");
    assert_eq!(
        prompts[0].session_offer.as_deref(),
        Some("/tmp/dst"),
        "a copy's offer is the destination, not the source"
    );
    assert_eq!(prompts[0].where_label.as_deref(), Some("/tmp/dst"));
    assert!(
        prompts[0].diff.is_none(),
        "a copy carries no diff: {:?}",
        prompts[0].diff
    );
    assert!(
        prompts[0]
            .lines
            .iter()
            .any(|l| l.contains("/tmp/src → /tmp/dst")),
        "the panel shows the transfer: {:?}",
        prompts[0].lines
    );
}

/// The gate's outcome bumps the file-edit counters as the old path did. The
/// counters are process-global and other tests run beside this one, so each
/// assertion is a rise of at least one.
#[tokio::test]
async fn file_edits_allow_and_deny_skip_the_prompt() {
    use crate::daemon::stats::{get_file_edits_approved, get_file_edits_denied};
    let (_guard, _home) = crate::test_home();

    let before = get_file_edits_approved();
    {
        let _guard = approvals_guard(cfg(ApprovalMode::Allow));
        let run = drive(&one_session(), &HostId::Local, false, "/tmp/a", None, true).await;
        run.outcome
            .expect("the gate call must not error")
            .expect("allow approves");
        assert!(
            prompt_frames(&run.frames).is_empty(),
            "an allow never opens a panel: {:?}",
            run.frames
        );
    }
    assert!(
        get_file_edits_approved() > before,
        "an allow raises file_edits_approved"
    );

    let before = get_file_edits_denied();
    {
        let _guard = approvals_guard(cfg(ApprovalMode::Deny));
        let run = drive(&one_session(), &HostId::Local, false, "/tmp/a", None, true).await;
        let outcome = run.outcome.expect("the gate call must not error");
        let Err(crate::daemon::executor::ToolCallOutcome::Result(text)) = outcome else {
            panic!("deny is a Result refusal");
        };
        assert!(
            text.contains("file_edits"),
            "the refusal names the gate: {text}"
        );
        assert!(
            prompt_frames(&run.frames).is_empty(),
            "a deny never opens a panel: {:?}",
            run.frames
        );
    }
    assert!(
        get_file_edits_denied() > before,
        "a deny raises file_edits_denied"
    );
}

#[tokio::test]
async fn an_unattended_file_edit_refuses() {
    let (_guard, _home) = crate::test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let run = drive(&one_session(), &HostId::Local, false, "/tmp/a", None, false).await;
    let outcome = run.outcome.expect("the gate call must not error");
    let Err(crate::daemon::executor::ToolCallOutcome::Result(text)) = outcome else {
        panic!("an unattended ask is refused");
    };
    assert!(
        text.contains("/approvals file_edits on"),
        "the refusal names how to allow the gate: {text}"
    );
    assert!(
        prompt_frames(&run.frames).is_empty(),
        "no human, no panel: {:?}",
        run.frames
    );
}

/// A create's diff is the empty text → the content.
#[test]
fn a_create_diff_shows_the_new_content() {
    let diff = create_diff("/tmp/new.txt", "hello\n").expect("a create carries a diff");
    assert!(
        diff.lines()
            .any(|l| l.starts_with('+') && l.contains("hello")),
        "the diff shows the content: {diff:?}"
    );
    assert!(
        create_diff("/tmp/new.txt", "").is_none(),
        "an empty content has no diff"
    );
}

/// A redirect — the user typed a corrective message instead of answering —
/// is a denied edit as far as the counters go: denied +1, and the outcome
/// is the `UserMessage` the caller injects as a new turn.
#[tokio::test]
async fn a_redirect_counts_as_a_denied_file_edit() {
    let (_guard, _home) = crate::test_home();
    let _guard = approvals_guard(cfg(ApprovalMode::Ask));
    let before = crate::daemon::stats::get_file_edits_denied();
    let redirect = ApprovalAnswer::Redirect {
        text: "edit the other file instead".to_string(),
    };
    let run = drive(
        &one_session(),
        &HostId::Local,
        false,
        "/tmp/a",
        Some(&redirect),
        true,
    )
    .await;
    let outcome = run.outcome.expect("the gate call must not error");
    let Err(crate::daemon::executor::ToolCallOutcome::UserMessage(text)) = outcome else {
        panic!("a redirect is a UserMessage outcome");
    };
    assert_eq!(text, "edit the other file instead");
    assert!(
        crate::daemon::stats::get_file_edits_denied() > before,
        "a redirect raises file_edits_denied"
    );
}
