use super::*;
use crate::ipc::{ApprovalAnswer, Request, Response};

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

fn sessions() -> crate::daemon::session::SessionStore {
    crate::daemon::session::SessionStore::new()
}

fn reply(id: &str, answer: ApprovalAnswer) -> Vec<u8> {
    let line = serde_json::to_string(&Request::ApprovalResponse {
        id: id.to_string(),
        answer,
    })
    .unwrap_or_default();
    format!("{line}\n").into_bytes()
}

fn frames(out: &[u8]) -> Vec<Response> {
    String::from_utf8_lossy(out)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn approval_frames(sent: &[Response]) -> Vec<crate::ipc::ApprovalPromptFrame> {
    sent.iter()
        .filter_map(|f| match f {
            Response::ApprovalPrompt(frame) => Some(frame.clone()),
            _ => None,
        })
        .collect()
}

async fn run_write(name: &str, content: &str, reply_line: Vec<u8>) -> (String, Vec<Response>) {
    let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(reply_line));
    let mut out = Vec::new();
    let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
    let outcome = write_role(
        "w1",
        name,
        content,
        &ctx(false),
        &sessions(),
        true,
        &mut client,
    )
    .await
    .expect("write_role returns Ok");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result, got {outcome:?}");
    };
    (text, frames(&out))
}

async fn run_delete(name: &str, reply_line: Vec<u8>) -> (String, Vec<Response>) {
    let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(reply_line));
    let mut out = Vec::new();
    let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
    let outcome = delete_role("d1", name, &ctx(false), &sessions(), true, &mut client)
        .await
        .expect("delete_role returns Ok");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result, got {outcome:?}");
    };
    (text, frames(&out))
}

/// The `prompts` gate, asked by every test that expects a frame.
fn prompts_ask() -> crate::config::approvals::ApprovalsConfig {
    crate::config::approvals::ApprovalsConfig {
        prompts: crate::config::approvals::GateSetting::new(
            crate::config::approvals::ApprovalMode::Ask,
        ),
        ..crate::config::approvals::ApprovalsConfig::default()
    }
}

/// A config.toml naming `role` as `[ai] role`, written into the test HOME.
fn with_ai_role(role: &str) {
    let home = std::env::var("HOME").unwrap_or_default();
    let etc = std::path::Path::new(&home).join(".daemoneye/etc");
    std::fs::create_dir_all(&etc).unwrap();
    std::fs::write(
        etc.join("config.toml"),
        format!("[ai]\nrole = \"{role}\"\n\n[models.default]\nprovider = \"anthropic\"\nmodel = \"claude\"\n"),
    )
    .unwrap();
}

#[tokio::test]
async fn write_role_creates_a_role_after_the_prompts_gate() {
    let (_home, _dir) = crate::test_home();
    let _approvals = crate::daemon::executor::command_gate::approvals_guard(prompts_ask());

    // An approved call writes the file with the given text.
    let (text, sent) = run_write(
        "oncall",
        "You are the on-call engineer.\n",
        reply("w1", ApprovalAnswer::Once),
    )
    .await;
    assert!(text.contains("written"), "got: {text}");
    assert!(text.contains("next turn"), "got: {text}");
    match approval_frames(&sent).as_slice() {
        [frame] => {
            assert_eq!(frame.tool, "write_role");
            assert_eq!(frame.gate, "prompts");
            assert_eq!(frame.title, "Write role");
            assert_eq!(
                frame.session_offer, None,
                "a role write is never session-approved"
            );
            let diff = frame.diff.as_deref().expect("the panel shows the diff");
            assert!(
                diff.lines()
                    .any(|l| l.starts_with('+') && l.contains("on-call")),
                "the panel shows the new text: {diff}"
            );
        }
        other => panic!("expected one ApprovalPrompt, got {other:?}"),
    }
    let path = crate::config::prompts_dir().join("oncall.md");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "You are the on-call engineer.\n"
    );

    // A refused call writes nothing.
    let (text, sent) = run_write("refused", "nope\n", reply("w1", ApprovalAnswer::Deny)).await;
    assert!(text.contains("denied"), "got: {text}");
    assert_eq!(approval_frames(&sent).len(), 1, "one prompt: {sent:?}");
    assert!(!crate::config::prompts_dir().join("refused.md").exists());
}

#[tokio::test]
async fn write_role_refuses_a_bad_name_with_no_prompt() {
    let (_home, _dir) = crate::test_home();
    for bad in ["../x", "a/b", "x.md", ".hidden", "Sre", ""] {
        let (text, sent) = run_write(bad, "text\n", reply("w1", ApprovalAnswer::Once)).await;
        assert!(text.contains("not written"), "'{bad}' is refused: {text}");
        assert!(
            approval_frames(&sent).is_empty(),
            "'{bad}' sends no approval frame: {sent:?}"
        );
        assert!(
            !crate::config::prompts_dir()
                .join(format!("{bad}.md"))
                .exists(),
            "'{bad}' writes nothing"
        );
    }
}

#[tokio::test]
async fn write_role_is_refused_to_a_ghost() {
    let (_home, _dir) = crate::test_home();
    let mut client = crate::daemon::executor::client::NoClient;
    let outcome = write_role(
        "w1",
        "ghostrole",
        "text\n",
        &ctx(true),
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
    assert!(!crate::config::prompts_dir().join("ghostrole.md").exists());
}

#[tokio::test]
async fn list_roles_marks_built_in_custom_and_configured() {
    let (_home, _dir) = crate::test_home();
    std::fs::create_dir_all(crate::config::prompts_dir()).unwrap();
    let sre = crate::config::prompts_dir().join("sre.md");
    std::fs::write(&sre, "an edited sre role\n").unwrap();
    std::fs::write(
        crate::config::prompts_dir().join("mine.md"),
        "my own role\n",
    )
    .unwrap();
    with_ai_role("mine");
    let outcome = list_roles(false).await.expect("list_roles returns Ok");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result, got {outcome:?}");
    };
    let sre_line = text.lines().find(|l| l.starts_with("sre ")).unwrap();
    assert!(sre_line.contains("built-in"), "got: {sre_line}");
    assert!(sre_line.contains("modified"), "got: {sre_line}");
    let mine_line = text.lines().find(|l| l.starts_with("mine ")).unwrap();
    assert!(mine_line.contains("custom"), "got: {mine_line}");
    assert!(mine_line.contains("(configured)"), "got: {mine_line}");
    assert!(
        !mine_line.contains("shipped") && !mine_line.contains("modified"),
        "a custom role has no shipped state: {mine_line}"
    );
    let daemoneye_line = text.lines().find(|l| l.starts_with("daemoneye ")).unwrap();
    assert!(daemoneye_line.contains("shipped"), "got: {daemoneye_line}");
    assert!(
        !sre_line.contains("(configured)") && !daemoneye_line.contains("(configured)"),
        "only the configured role is marked: {text}"
    );
    assert!(text.contains("read_file"), "got: {text}");
    assert!(text.contains("set_config ai.role"), "got: {text}");
    assert!(text.contains("/prompt"), "got: {text}");
}

#[tokio::test]
async fn list_roles_is_refused_to_a_ghost() {
    let (_home, _dir) = crate::test_home();
    let outcome = list_roles(true).await.expect("list_roles returns Ok");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result, got {outcome:?}");
    };
    assert!(text.starts_with("Error:"), "a ghost is refused: {text}");
    assert!(!text.contains("built-in"), "no role is listed: {text}");
}

#[tokio::test]
async fn delete_role_removes_a_custom_role() {
    let (_home, _dir) = crate::test_home();
    let _approvals = crate::daemon::executor::command_gate::approvals_guard(prompts_ask());
    std::fs::create_dir_all(crate::config::prompts_dir()).unwrap();
    let path = crate::config::prompts_dir().join("mine.md");
    std::fs::write(&path, "my own role\n").unwrap();

    let (text, sent) = run_delete("mine", reply("d1", ApprovalAnswer::Once)).await;
    assert!(text.contains("deleted"), "got: {text}");
    match approval_frames(&sent).as_slice() {
        [frame] => {
            assert_eq!(frame.tool, "delete_role");
            assert_eq!(frame.gate, "prompts");
            let diff = frame.diff.as_deref().expect("the panel shows the diff");
            assert!(
                diff.lines()
                    .any(|l| l.starts_with('-') && l.contains("my own role")),
                "the panel shows the text going: {diff}"
            );
        }
        other => panic!("expected one ApprovalPrompt, got {other:?}"),
    }
    assert!(!path.exists(), "the file is gone");

    // A custom role the config names is refused with no prompt.
    let _approvals = crate::daemon::executor::command_gate::approvals_guard(prompts_ask());
    std::fs::write(
        crate::config::prompts_dir().join("other.md"),
        "configured\n",
    )
    .unwrap();
    with_ai_role("other");
    let (text, sent) = run_delete("other", Vec::new()).await;
    assert!(text.contains("not deleted"), "got: {text}");
    assert!(
        text.contains("configured"),
        "the refusal names the config: {text}"
    );
    assert!(sent.is_empty(), "no prompt: {sent:?}");
    assert!(
        crate::config::prompts_dir().join("other.md").exists(),
        "the configured role's file stays"
    );
}

#[tokio::test]
async fn delete_role_restores_a_modified_built_in() {
    let (_home, _dir) = crate::test_home();
    let _approvals = crate::daemon::executor::command_gate::approvals_guard(prompts_ask());
    let shipped = crate::config::builtin_role_of("sre").unwrap_or_default();
    let path = crate::config::prompts_dir().join("sre.md");
    std::fs::create_dir_all(crate::config::prompts_dir()).unwrap();
    std::fs::write(&path, "an edited sre role\n").unwrap();

    let (text, sent) = run_delete("sre", reply("d1", ApprovalAnswer::Once)).await;
    assert!(text.contains("built-in"), "got: {text}");
    assert!(text.contains("restored"), "got: {text}");
    match approval_frames(&sent).as_slice() {
        [frame] => {
            assert_eq!(frame.tool, "delete_role");
            assert_eq!(frame.gate, "prompts");
            let diff = frame.diff.as_deref().expect("the panel shows the diff");
            assert!(
                diff.lines()
                    .any(|l| l.starts_with('-') && l.contains("edited")),
                "the panel shows the modified text going: {diff}"
            );
            assert!(
                diff.lines().any(|l| l.starts_with('+')),
                "the panel shows the shipped text coming: {diff}"
            );
        }
        other => panic!("expected one ApprovalPrompt, got {other:?}"),
    }
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        shipped,
        "the file holds the shipped text after the approved call"
    );
    assert!(
        path.with_file_name(".sre.md.seed").exists(),
        "the seed record was renewed"
    );

    // A second call answers with no prompt: the file already holds the
    // shipped text.
    let (text, sent) = run_delete("sre", Vec::new()).await;
    assert!(text.contains("shipped text"), "got: {text}");
    assert!(sent.is_empty(), "no prompt: {sent:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), shipped);
}

#[tokio::test]
async fn delete_role_refuses_an_unknown_name_with_the_role_list() {
    let (_home, _dir) = crate::test_home();
    let (text, sent) = run_delete("nosuchrole", Vec::new()).await;
    assert!(text.contains("no such role"), "got: {text}");
    assert!(
        text.contains("daemoneye"),
        "the list names the built-ins: {text}"
    );
    assert!(sent.is_empty(), "no prompt: {sent:?}");
}

#[tokio::test]
async fn write_role_refuses_empty_and_oversized_content() {
    let (_home, _dir) = crate::test_home();
    let (text, sent) = run_write("blank", "   \n  ", reply("w1", ApprovalAnswer::Once)).await;
    assert!(text.contains("not written"), "got: {text}");
    assert!(approval_frames(&sent).is_empty(), "no prompt: {sent:?}");

    let big = "x".repeat(16 * 1024 + 1);
    let (text, sent) = run_write("big", &big, reply("w1", ApprovalAnswer::Once)).await;
    assert!(text.contains("not written"), "got: {text}");
    assert!(text.contains("16384"), "got: {text}");
    assert!(approval_frames(&sent).is_empty(), "no prompt: {sent:?}");
}

#[tokio::test]
async fn write_role_reports_nothing_changed_for_identical_content() {
    let (_home, _dir) = crate::test_home();
    std::fs::create_dir_all(crate::config::prompts_dir()).unwrap();
    let path = crate::config::prompts_dir().join("same.md");
    std::fs::write(&path, "already here\n").unwrap();
    let (text, sent) = run_write("same", "already here\n", reply("w1", ApprovalAnswer::Once)).await;
    assert!(text.contains("Nothing changed"), "got: {text}");
    assert!(sent.is_empty(), "no prompt: {sent:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "already here\n");
}

#[test]
fn check_role_name_takes_and_refuses_the_shapes_the_spec_names() {
    assert!(check_role_name("oncall").is_ok());
    assert!(check_role_name("on-call-2").is_ok());
    assert!(check_role_name("on_call").is_ok());
    for bad in ["../x", "a/b", "x.md", ".hidden", "Sre", "", "-lead", "a b"] {
        assert!(check_role_name(bad).is_err(), "'{bad}' must be refused");
    }
    let long = "a".repeat(65);
    assert!(check_role_name(&long).is_err(), "65 characters are refused");
    let ok = "a".repeat(64);
    assert!(check_role_name(&ok).is_ok(), "64 characters pass");
}
