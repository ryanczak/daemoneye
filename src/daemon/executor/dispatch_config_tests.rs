use super::*;
use crate::ipc::Request;

const LITERAL: &str = "sk-ant-literal-08c1-XYZ";

/// A test `HOME` whose config holds a literal secret. The guard is held for
/// the whole test.
fn home_with_config() -> (crate::TestHomeGuard, tempfile::TempDir, std::path::PathBuf) {
    let (guard, dir) = crate::test_home();
    let path = dir.path().join(".daemoneye/etc/config.toml");
    std::fs::write(
        &path,
        format!(
            "# my config\n[models.default]\nprovider = \"anthropic\"\nmodel = \"claude\"\n\
             api_key = \"{LITERAL}\"\n\n[webhook]\nport = 9500\n"
        ),
    )
    .expect("write config");
    (guard, dir, path)
}

fn reply(id: &str, approved: bool) -> Vec<u8> {
    let line = serde_json::to_string(&Request::EditFileResponse {
        id: id.to_string(),
        approved,
        user_message: None,
    })
    .expect("reply serialises");
    format!("{line}\n").into_bytes()
}

fn frames(out: &[u8]) -> Vec<Response> {
    String::from_utf8_lossy(out)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("a Response frame"))
        .collect()
}

/// Run one config call with `reply_line` waiting on the client; the result
/// text and every frame sent.
async fn run(call: ConfigCall, is_ghost: bool, reply_line: Vec<u8>) -> (String, Vec<Response>) {
    let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(reply_line));
    let mut out = Vec::new();
    let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
    let outcome = dispatch(&call, "c1", &mut client, is_ghost, None)
        .await
        .expect("dispatch returns Ok");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result, got {outcome:?}");
    };
    (text, frames(&out))
}

fn set(key: &str, value: &str) -> ConfigCall {
    ConfigCall::SetConfig {
        key: key.to_string(),
        value: value.to_string(),
    }
}

#[test]
fn find_ranks_webhook_port_first() {
    let text = find_config_keys("webhook port");
    let first = text.lines().next().expect("a line");
    assert!(first.starts_with("webhook.port — "), "{text}");
    assert!(text.lines().count() <= FIND_LIMIT, "{text}");
}

#[test]
fn find_with_no_match_says_so() {
    let text = find_config_keys("zzqxv wibblefrotz");
    assert!(text.starts_with("no config key matches"), "{text}");
}

#[test]
fn explain_an_unknown_key_returns_explains_error() {
    let (_g, _d, _p) = home_with_config();
    let text = explain_config_key("webhook.prot");
    assert!(text.starts_with("Error:"), "{text}");
    assert!(text.contains("port"), "{text}");
}

#[test]
fn explain_masks_a_literal_secret_and_shows_the_value() {
    let (_g, _d, _p) = home_with_config();
    let text = explain_config_key("models.default.api_key");
    assert!(text.contains("current value:"), "{text}");
    assert!(text.contains("\"<secret>\""), "{text}");
    assert!(!text.contains(LITERAL), "{text}");
    let port = explain_config_key("webhook.port");
    assert!(port.contains("webhook.port = 9500  # file"), "{port}");
}

#[tokio::test]
async fn an_approved_set_prompts_once_always_asked_then_writes() {
    let (_g, _d, path) = home_with_config();
    let (text, frames) = run(set("webhook.port", "9501"), false, reply("c1", true)).await;
    assert_eq!(frames.len(), 1, "{frames:?}");
    let Response::EditFilePrompt {
        always_asked,
        existing_content,
        new_content,
        takes_effect,
        ..
    } = &frames[0]
    else {
        panic!("expected an EditFilePrompt, got {:?}", frames[0]);
    };
    assert!(*always_asked);
    assert_eq!(
        takes_effect.as_deref(),
        Some("restart"),
        "webhook.port is a restart-class key"
    );
    for content in [existing_content, new_content] {
        let content = content.as_deref().expect("content");
        assert!(!content.contains(LITERAL), "the panel leaks: {content}");
    }
    assert!(text.contains("Set webhook.port."), "{text}");
    assert!(text.contains("takes effect: restart"), "{text}");
    let file = std::fs::read_to_string(&path).expect("config");
    assert!(file.contains("port = 9501"), "{file}");
    assert!(file.starts_with("# my config"), "{file}");
}

#[tokio::test]
async fn a_denied_set_leaves_the_file_byte_identical() {
    let (_g, _d, path) = home_with_config();
    let before = std::fs::read(&path).expect("config");
    let (text, frames) = run(set("webhook.port", "9501"), false, reply("c1", false)).await;
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert!(text.contains("denied"), "{text}");
    assert_eq!(std::fs::read(&path).expect("config"), before);
}

#[tokio::test]
async fn an_invalid_value_or_unknown_key_sends_no_prompt() {
    let (_g, _d, path) = home_with_config();
    let before = std::fs::read(&path).expect("config");
    for call in [set("webhook.port", "notaport"), set("webhook.prot", "1")] {
        let (text, frames) = run(call, false, Vec::new()).await;
        assert!(frames.is_empty(), "{frames:?}");
        assert!(text.starts_with("Error:"), "{text}");
        assert!(text.contains("config.toml is unchanged"), "{text}");
    }
    assert_eq!(std::fs::read(&path).expect("config"), before);
}

#[tokio::test]
async fn a_literal_secret_is_refused_unechoed_and_an_env_source_passes() {
    let (_g, _d, path) = home_with_config();
    let typed = "sk-typed-into-chat-08c1";
    let (text, frames) = run(set("models.default.api_key", typed), false, Vec::new()).await;
    assert!(frames.is_empty(), "{frames:?}");
    assert!(text.starts_with("Error:"), "{text}");
    assert!(!text.contains(typed), "{text}");
    assert!(!std::fs::read_to_string(&path).unwrap().contains(typed));
    let (text, frames) = run(
        set("models.default.api_key", "{ env = \"ANTHROPIC_API_KEY\" }"),
        false,
        reply("c1", true),
    )
    .await;
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert!(text.contains("Set models.default.api_key."), "{text}");
    let file = std::fs::read_to_string(&path).unwrap();
    assert!(file.contains("ANTHROPIC_API_KEY"), "{file}");
    assert!(!file.contains(LITERAL), "{file}");
}

#[tokio::test]
async fn a_ghost_is_refused_before_any_prompt() {
    let (_g, _d, path) = home_with_config();
    let before = std::fs::read(&path).expect("config");
    let (text, frames) = run(set("webhook.port", "9501"), true, Vec::new()).await;
    assert!(frames.is_empty(), "{frames:?}");
    assert!(text.contains("Ghost Shell cannot change"), "{text}");
    let (text, _) = run(
        ConfigCall::UnsetConfig {
            key: "webhook.port".to_string(),
        },
        true,
        Vec::new(),
    )
    .await;
    assert!(text.contains("Ghost Shell cannot change"), "{text}");
    assert_eq!(std::fs::read(&path).expect("config"), before);
}

#[tokio::test]
async fn unset_removes_a_key_and_a_no_op_set_says_nothing_changed() {
    let (_g, _d, path) = home_with_config();
    let (text, frames) = run(set("webhook.port", "9500"), false, Vec::new()).await;
    assert!(frames.is_empty(), "{frames:?}");
    assert_eq!(text, "nothing changed");
    let (text, frames) = run(
        ConfigCall::UnsetConfig {
            key: "webhook.port".to_string(),
        },
        false,
        reply("c1", true),
    )
    .await;
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert!(text.contains("Unset webhook.port."), "{text}");
    assert!(
        !std::fs::read_to_string(&path)
            .unwrap()
            .contains("port = 9500")
    );
}
