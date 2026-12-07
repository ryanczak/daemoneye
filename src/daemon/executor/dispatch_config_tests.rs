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

// ── M46 08d: set_config_secret ──

const TYPED: &str = "sk-typed-into-the-hidden-prompt-08d";

fn credential(id: &str, value: &str) -> Vec<u8> {
    let line = serde_json::to_string(&Request::CredentialResponse {
        id: id.to_string(),
        credential: value.into(),
    })
    .expect("credential serialises");
    format!("{line}\n").into_bytes()
}

fn secret(key: &str) -> ConfigCall {
    ConfigCall::SetConfigSecret {
        key: key.to_string(),
    }
}

fn mode(path: &std::path::Path) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777
}

/// No frame, the result and no file on disk carries the typed value
/// (asserted by absence, never printed).
fn assert_value_absent(text: &str, frames: &[Response]) {
    assert!(!text.contains(TYPED), "the result leaks the value");
    let wire = serde_json::to_string(frames).expect("frames serialise");
    assert!(!wire.contains(TYPED), "a frame leaks the value");
}

#[tokio::test]
async fn set_config_secret_asks_the_edit_then_the_value_and_stores_it() {
    let (_g, dir, path) = home_with_config();
    let mut reply_lines = reply("c1", true);
    reply_lines.extend(credential("c1", TYPED));
    let (text, frames) = run(secret("models.default.api_key"), false, reply_lines).await;
    assert_value_absent(&text, &frames);
    assert_eq!(frames.len(), 2, "one edit panel, one credential prompt");
    assert!(matches!(
        frames[0],
        Response::EditFilePrompt {
            always_asked: true,
            ..
        }
    ));
    let Response::CredentialPrompt { prompt, .. } = &frames[1] else {
        panic!("expected a CredentialPrompt second");
    };
    assert!(prompt.contains("models.default.api_key"), "{prompt}");
    assert!(prompt.contains("never shown to the AI"), "{prompt}");
    let secrets = dir.path().join(".daemoneye/etc/secrets");
    let stored = secrets.join("models.default.api_key");
    assert!(
        std::fs::read(&stored).expect("secret file") == TYPED.as_bytes(),
        "the file holds exactly the typed value"
    );
    assert_eq!(mode(&stored), 0o600);
    assert_eq!(mode(&secrets), 0o700);
    let file = std::fs::read_to_string(&path).expect("config");
    assert!(
        file.contains("file = \"~/.daemoneye/etc/secrets/models.default.api_key\""),
        "{file}"
    );
    assert!(!file.contains(LITERAL), "the old literal is replaced");
    assert!(
        text.starts_with(
            "Stored the secret for models.default.api_key in \
             ~/.daemoneye/etc/secrets/models.default.api_key."
        ),
        "{text}"
    );
    assert!(text.contains("takes effect:"), "{text}");
}

#[tokio::test]
async fn set_config_secret_refuses_a_key_that_is_no_secret_and_a_ghost() {
    let (_g, dir, path) = home_with_config();
    let before = std::fs::read(&path).expect("config");
    let (text, frames) = run(secret("webhook.port"), false, Vec::new()).await;
    assert!(frames.is_empty(), "{frames:?}");
    assert_eq!(
        text,
        "Error: webhook.port is not a secret — use set_config."
    );
    let (text, frames) = run(secret("models.default.api_key"), true, Vec::new()).await;
    assert!(frames.is_empty(), "{frames:?}");
    assert!(text.contains("Ghost Shell cannot change"), "{text}");
    assert_eq!(std::fs::read(&path).expect("config"), before);
    assert!(!dir.path().join(".daemoneye/etc/secrets").exists());
}

#[tokio::test]
async fn a_denied_secret_edit_asks_for_no_value_and_writes_nothing() {
    let (_g, dir, path) = home_with_config();
    let before = std::fs::read(&path).expect("config");
    let (text, frames) = run(secret("models.default.api_key"), false, reply("c1", false)).await;
    assert_eq!(frames.len(), 1, "only the edit panel: {frames:?}");
    assert!(text.contains("denied"), "{text}");
    assert_eq!(std::fs::read(&path).expect("config"), before);
    assert!(!dir.path().join(".daemoneye/etc/secrets").exists());
}

#[tokio::test]
async fn an_empty_value_cancels_and_writes_nothing() {
    let (_g, dir, path) = home_with_config();
    let before = std::fs::read(&path).expect("config");
    let mut reply_lines = reply("c1", true);
    reply_lines.extend(credential("c1", ""));
    let (text, frames) = run(secret("models.default.api_key"), false, reply_lines).await;
    assert_eq!(frames.len(), 2, "{frames:?}");
    assert_eq!(text, "cancelled — nothing was written");
    assert_eq!(std::fs::read(&path).expect("config"), before);
    assert!(
        !dir.path()
            .join(".daemoneye/etc/secrets/models.default.api_key")
            .exists()
    );
}

#[tokio::test]
async fn a_key_already_naming_its_file_rotates_without_an_edit_panel() {
    let (_g, dir, path) = home_with_config();
    let secrets = dir.path().join(".daemoneye/etc/secrets");
    std::fs::create_dir_all(&secrets).unwrap();
    std::fs::write(secrets.join("models.default.api_key"), "old-value").unwrap();
    std::fs::write(
        &path,
        "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude\"\n\
         api_key = { file = \"~/.daemoneye/etc/secrets/models.default.api_key\" }\n",
    )
    .unwrap();
    let before = std::fs::read(&path).expect("config");
    let (text, frames) = run(
        secret("models.default.api_key"),
        false,
        credential("c1", TYPED),
    )
    .await;
    assert_value_absent(&text, &frames);
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert!(matches!(frames[0], Response::CredentialPrompt { .. }));
    assert!(
        std::fs::read(secrets.join("models.default.api_key")).unwrap() == TYPED.as_bytes(),
        "the file holds the new value"
    );
    assert_eq!(std::fs::read(&path).expect("config"), before);
}

#[test]
fn a_secret_file_name_never_leaves_the_directory() {
    use super::secret::secret_file_name;
    assert_eq!(
        secret_file_name("mcp.servers.gh.http.headers.Authorization").as_deref(),
        Some("mcp.servers.gh.http.headers.Authorization")
    );
    for key in [
        "mcp.servers.gh.http.headers.\"../../x\"",
        "mcp.servers.gh.http.headers.\"a/b\"",
        "/etc/passwd",
    ] {
        let name = secret_file_name(key).expect("a name");
        assert!(!name.contains('/'), "{name}");
        let joined = std::path::Path::new("/s").join(&name);
        assert_eq!(joined.parent(), Some(std::path::Path::new("/s")), "{name}");
    }
    assert_eq!(secret_file_name(""), None);
    assert_eq!(secret_file_name(".."), None);
    assert_eq!(secret_file_name("."), None);
}
