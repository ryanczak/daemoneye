use super::*;
use crate::ipc::{Request, Response};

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
    let answer = if approved {
        crate::ipc::ApprovalAnswer::Once
    } else {
        crate::ipc::ApprovalAnswer::Deny
    };
    let line = serde_json::to_string(&Request::ApprovalResponse {
        id: id.to_string(),
        answer,
    })
    .expect("reply serialises");
    format!("{line}\n").into_bytes()
}

fn frames(out: &[u8]) -> Vec<Response> {
    String::from_utf8_lossy(out)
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
        .collect()
}

/// Run one config call with `reply_line` waiting on the client; the result
/// text and every frame sent. `human` is the turn's no-human signal.
async fn run_human(
    call: ConfigCall,
    is_ghost: bool,
    human: bool,
    reply_line: Vec<u8>,
) -> (String, Vec<Response>) {
    let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(reply_line));
    let mut out = Vec::new();
    let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
    let runs = crate::daemon::run::RunRegistry::default();
    let sessions = crate::daemon::session::SessionStore::new();
    let outcome = dispatch(
        &call,
        "c1",
        &mut client,
        is_ghost,
        None,
        &runs,
        &sessions,
        human,
    )
    .await
    .expect("dispatch returns Ok");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result, got {outcome:?}");
    };
    (text, frames(&out))
}

async fn run(call: ConfigCall, is_ghost: bool, reply_line: Vec<u8>) -> (String, Vec<Response>) {
    run_human(call, is_ghost, true, reply_line).await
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
    assert!(text.contains("running value"), "{text}");
    assert!(text.contains("\"<secret>\""), "{text}");
    assert!(!text.contains(LITERAL), "{text}");
    let port = explain_config_key("webhook.port");
    assert!(port.contains("webhook.port = 9500  # file"), "{port}");
}

#[test]
fn explain_names_the_file_value_of_a_key_waiting_for_a_restart() {
    let base = "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude-sonnet-4-6\"\n";
    let config = |text: &str| {
        crate::config::check_config_text(std::path::Path::new("config.toml"), text)
            .config
            .expect("the fixture config has no error")
    };
    let running = config(&format!("{base}[webhook]\ndedup_window = \"10m\"\n"));
    let file_text = format!("{base}[webhook]\ndedup_window = \"60s\"\n");
    let file = config(&file_text);
    let pending = vec!["webhook.dedup_window".to_string()];

    let text = value_text(
        "webhook.dedup_window",
        &running,
        Some(&file),
        &file_text,
        &pending,
    );
    let (running_part, file_part) = text
        .split_once("in config.toml")
        .unwrap_or_else(|| panic!("no config.toml section: {text}"));
    assert!(running_part.contains("10m"), "{text}");
    assert!(
        file_part.contains("1m") || file_part.contains("60s"),
        "{text}"
    );
    assert!(text.contains("restart_daemon"), "{text}");

    let settled = value_text("webhook.dedup_window", &running, None, &file_text, &[]);
    assert!(settled.contains("10m"), "{settled}");
    assert!(!settled.contains("waiting"), "{settled}");
    assert!(!settled.contains("restart_daemon"), "{settled}");
}

#[tokio::test]
async fn an_approved_set_prompts_once_always_asked_then_writes() {
    let (_g, _d, path) = home_with_config();
    let (text, frames) = run(set("webhook.port", "9501"), false, reply("c1", true)).await;
    assert_eq!(frames.len(), 1, "{frames:?}");
    let Response::ApprovalPrompt(frame) = &frames[0] else {
        panic!("expected an ApprovalPrompt, got {:?}", frames[0]);
    };
    assert_eq!(frame.gate, "config");
    assert_eq!(
        frame.session_offer, None,
        "the config gate is not grantable"
    );
    let effect = frame
        .lines
        .iter()
        .find(|l| l.starts_with("takes effect: "))
        .expect("a takes-effect line");
    assert!(
        effect.ends_with("restart (at the next daemon start)"),
        "{effect}"
    );
    let diff = frame.diff.as_deref().expect("a diff");
    assert!(!diff.contains(LITERAL), "the panel leaks: {diff}");
    assert!(diff.contains("9501"), "{diff}");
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
        move_literal: false,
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
    assert!(
        matches!(frames[0], Response::ApprovalPrompt(ref f) if f.gate == "config"),
        "expected an ApprovalPrompt first, got {:?}",
        frames[0]
    );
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
    use crate::config::secret_store::secret_file_name;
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

#[tokio::test]
async fn move_literal_moves_the_value_without_a_prompt() {
    let (_g, dir, path) = home_with_config();
    let mut call = secret("models.default.api_key");
    let ConfigCall::SetConfigSecret { move_literal, .. } = &mut call else {
        unreachable!()
    };
    *move_literal = true;
    let (text, frames) = run(call, false, reply("c1", true)).await;
    assert!(
        !text.contains(LITERAL),
        "the result leaks the value: {text}"
    );
    let wire = serde_json::to_string(&frames).expect("frames serialise");
    assert!(!wire.contains(LITERAL), "a frame leaks the value");
    assert_eq!(frames.len(), 1, "one edit panel, no credential prompt");
    assert!(
        matches!(frames[0], Response::ApprovalPrompt(ref f) if f.gate == "config"),
        "expected an ApprovalPrompt, got {:?}",
        frames[0]
    );
    let secrets = dir.path().join(".daemoneye/etc/secrets");
    let stored = secrets.join("models.default.api_key");
    assert_eq!(
        std::fs::read(&stored).expect("secret file"),
        LITERAL.as_bytes(),
        "the file holds exactly the literal"
    );
    let file = std::fs::read_to_string(&path).expect("config");
    assert!(
        file.contains("file = \"~/.daemoneye/etc/secrets/models.default.api_key\""),
        "{file}"
    );
    assert!(
        !file.contains(LITERAL),
        "the literal is gone from the config"
    );
}

#[tokio::test]
async fn move_literal_refuses_a_key_with_no_literal() {
    let (_g, _dir, path) = home_with_config();
    std::fs::write(
        &path,
        "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude\"\n\
         api_key = { env = \"MY_KEY\" }\n",
    )
    .expect("write config");
    let before = std::fs::read(&path).expect("config");
    let mut call = secret("models.default.api_key");
    let ConfigCall::SetConfigSecret { move_literal, .. } = &mut call else {
        unreachable!()
    };
    *move_literal = true;
    let (text, frames) = run(call, false, Vec::new()).await;
    assert!(frames.is_empty(), "no prompt is sent: {frames:?}");
    assert!(text.contains("no literal"), "{text}");
    assert!(text.contains("MY_KEY"), "{text}");
    assert_eq!(std::fs::read(&path).expect("config"), before);
}

// ── restart_daemon (08f1) ────────────────────────────────────────────────────

fn restart_reply(id: &str, approved: bool) -> Vec<u8> {
    let answer = if approved {
        crate::ipc::ApprovalAnswer::Once
    } else {
        crate::ipc::ApprovalAnswer::Deny
    };
    let line = serde_json::to_string(&Request::ApprovalResponse {
        id: id.to_string(),
        answer,
    })
    .expect("reply serialises");
    format!("{line}\n").into_bytes()
}

/// One `restart_daemon` call (call id `c1`) through `dispatch`, against the
/// caller's registry and session store, for session `sess-08f1`.
async fn run_restart(
    cancel_running: bool,
    is_ghost: bool,
    reply_line: Vec<u8>,
    runs: &crate::daemon::run::RunRegistry,
    sessions: &crate::daemon::session::SessionStore,
) -> (String, Vec<Response>) {
    let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(reply_line));
    let mut out = Vec::new();
    let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
    let outcome = dispatch(
        &ConfigCall::RestartDaemon { cancel_running },
        "c1",
        &mut client,
        is_ghost,
        Some("sess-08f1"),
        runs,
        sessions,
        true,
    )
    .await
    .expect("dispatch returns Ok");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result, got {outcome:?}");
    };
    (text, frames(&out))
}

/// A session store holding the interactive session `sess-08f1`.
fn store_with_session() -> crate::daemon::session::SessionStore {
    let sessions = crate::daemon::session::SessionStore::new();
    crate::daemon::session::with_sessions(&sessions, |store| {
        store.insert(
            "sess-08f1".to_string(),
            crate::daemon::session::SessionEntry::new_interactive(),
        );
    });
    sessions
}

fn intent(sessions: &crate::daemon::session::SessionStore) -> Option<bool> {
    crate::daemon::session::with_sessions(sessions, |store| {
        store.get("sess-08f1").and_then(|e| e.pending_restart)
    })
}

/// A ghost run in flight on `runs`; dropping the guards ends it.
fn ghost_run_in_flight(
    runs: &crate::daemon::run::RunRegistry,
) -> (
    String,
    crate::daemon::run::RunCancelGuard,
    crate::daemon::run::ActiveRunGuard,
) {
    let run_id = crate::daemon::run::cancel::test_support::fresh_run_id();
    let (cancel_guard, _signal) = runs.register_run(&run_id);
    let active_guard = runs.register_active(&format!("ghost-{run_id}"), &run_id);
    (run_id.to_string(), cancel_guard, active_guard)
}

#[tokio::test]
async fn a_ghost_is_refused_with_no_restart_prompt() {
    let (_g, _home) = crate::test_home();
    let runs = crate::daemon::run::RunRegistry::default();
    let sessions = store_with_session();
    let (text, frames) =
        run_restart(false, true, restart_reply("c1", true), &runs, &sessions).await;
    assert!(frames.is_empty(), "no prompt frame is sent: {frames:?}");
    assert_eq!(text, GHOST_REFUSAL);
    assert_eq!(intent(&sessions), None);
}

#[tokio::test]
async fn a_config_with_an_error_is_refused_and_names_it() {
    let (_g, _home) = crate::test_home();
    std::fs::write(
        crate::config::etc_dir().join("config.toml"),
        "bogus_key_08f1 = 1\n",
    )
    .expect("write config.toml");
    let runs = crate::daemon::run::RunRegistry::default();
    let sessions = store_with_session();
    let (text, frames) =
        run_restart(false, false, restart_reply("c1", true), &runs, &sessions).await;
    assert!(frames.is_empty(), "no prompt frame is sent: {frames:?}");
    assert!(
        text.contains("restart refused") && text.contains("bogus_key_08f1"),
        "the refusal names the error: {text}"
    );
    assert_eq!(intent(&sessions), None);
}

#[tokio::test]
async fn a_ghost_run_in_flight_is_refused_and_names_it() {
    let (_g, _home) = crate::test_home();
    let runs = crate::daemon::run::RunRegistry::default();
    let sessions = store_with_session();
    let (run_id, _cancel, _active) = ghost_run_in_flight(&runs);
    let (text, frames) =
        run_restart(false, false, restart_reply("c1", true), &runs, &sessions).await;
    assert!(frames.is_empty(), "no prompt frame is sent: {frames:?}");
    assert!(
        text.contains(&run_id) && text.contains("cancel_running: true"),
        "the refusal names the run and the way out: {text}"
    );
    assert_eq!(runs.in_flight().len(), 1, "the refusal cancels nothing");
    assert_eq!(intent(&sessions), None);
}

#[tokio::test]
async fn cancel_running_names_the_ghost_run_in_cancel_runs() {
    let (_g, _home) = crate::test_home();
    let runs = crate::daemon::run::RunRegistry::default();
    let sessions = store_with_session();
    let (run_id, _cancel, _active) = ghost_run_in_flight(&runs);
    let (_text, frames) =
        run_restart(true, false, restart_reply("c1", false), &runs, &sessions).await;
    let [Response::ApprovalPrompt(frame)] = frames.as_slice() else {
        panic!("expected one ApprovalPrompt, got {frames:?}");
    };
    assert_eq!(frame.id, "c1", "the prompt carries the call id");
    assert_eq!(frame.gate, "restart");
    assert!(frame.floor, "restart is a floor gate");
    assert_eq!(frame.session_offer, None);
    let cancels: Vec<&String> = frame
        .lines
        .iter()
        .filter(|l| l.starts_with("cancels ghost run: "))
        .collect();
    assert_eq!(cancels.len(), 1, "{:?}", frame.lines);
    assert!(
        cancels[0].contains(&run_id),
        "the panel names the ghost run: {:?}",
        frame.lines
    );
}

#[tokio::test]
async fn a_denial_records_no_intent() {
    let (_g, _home) = crate::test_home();
    let runs = crate::daemon::run::RunRegistry::default();
    let sessions = store_with_session();
    let (text, frames) =
        run_restart(false, false, restart_reply("c1", false), &runs, &sessions).await;
    assert!(
        matches!(frames.as_slice(), [Response::ApprovalPrompt(_)]),
        "the user is asked: {frames:?}"
    );
    assert!(
        text.contains("Error: restart_daemon was denied by the user."),
        "{text}"
    );
    assert_eq!(intent(&sessions), None, "a denial records no intent");
}

#[tokio::test]
async fn a_reply_for_another_prompt_is_a_denial() {
    let (_g, _home) = crate::test_home();
    let runs = crate::daemon::run::RunRegistry::default();
    let sessions = store_with_session();
    let (text, _frames) =
        run_restart(false, false, restart_reply("other", true), &runs, &sessions).await;
    assert!(text.contains("answered another prompt"), "{text}");
    assert_eq!(intent(&sessions), None);
}

#[tokio::test]
async fn an_approval_records_the_intent_and_names_the_waiting_keys() {
    let (_g, _home) = crate::test_home();
    let sessions = store_with_session();
    let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(restart_reply("c1", true)));
    let mut out = Vec::new();
    let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
    let outcome = super::restart::ask_and_record(
        "c1",
        vec!["sandbox.enabled".to_string()],
        Vec::new(),
        true,
        Some("sess-08f1"),
        &sessions,
        true,
        &mut client,
    )
    .await
    .expect("ask_and_record returns Ok");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result, got {outcome:?}");
    };
    let frames = frames(&out);
    let [Response::ApprovalPrompt(frame)] = frames.as_slice() else {
        panic!("expected one ApprovalPrompt, got {frames:?}");
    };
    assert_eq!(frame.gate, "restart");
    assert!(frame.floor);
    assert_eq!(frame.session_offer, None);
    assert!(
        frame
            .lines
            .iter()
            .any(|l| l == "waiting for a restart: sandbox.enabled"),
        "{:?}",
        frame.lines
    );
    assert!(
        text.contains("sandbox.enabled") && text.contains("after this answer"),
        "the result names the waiting key and when the restart begins: {text}"
    );
    assert_eq!(
        intent(&sessions),
        Some(true),
        "the approval records the intent with its cancel_running"
    );
}

#[tokio::test]
async fn an_approval_through_dispatch_with_nothing_waiting_says_so() {
    let (_g, _home) = crate::test_home();
    let runs = crate::daemon::run::RunRegistry::default();
    let sessions = store_with_session();
    let (text, _frames) =
        run_restart(false, false, restart_reply("c1", true), &runs, &sessions).await;
    assert!(
        text.contains("no config keys are waiting"),
        "uninstalled, no keys wait: {text}"
    );
    assert_eq!(intent(&sessions), Some(false));
}

// ── The restart gate (M51 05d2)

/// An unattended `restart_daemon` is refused by the floor gate: no frame is
/// sent and no intent is recorded. Driven through `execute_tool_call` with
/// `human: false`, so the route arm's `ctx.human` pass-through is what the
/// test pins.
#[tokio::test]
async fn the_restart_route_carries_the_turns_human() {
    let (_g, _home) = crate::test_home();
    let _approvals = crate::daemon::executor::command_gate::approvals_guard(
        crate::config::approvals::ApprovalsConfig::default(),
    );
    let runs = crate::daemon::run::RunRegistry::default();
    let sessions = store_with_session();
    let mut writer = Vec::new();
    let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
    let outcome = {
        let mut client =
            crate::daemon::executor::client::StreamClient::new(&mut writer, &mut reader);
        crate::daemon::executor::execute_tool_call(
            &crate::ai::types::PendingCall {
                id: "rh-restart".to_string(),
                thought_signature: None,
                kind: crate::ai::types::CallKind::Config(crate::ai::ConfigCall::RestartDaemon {
                    cancel_running: false,
                }),
            },
            &mut client,
            crate::daemon::executor::SessionCtx {
                session_id: Some("sess-08f1"),
                sessions: &sessions,
                shells: &crate::shell::ShellRegistry::default(),
                bus: crate::bus::global(),
                sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState::default(),
                mcp: &crate::mcp::McpSupervisor::new(),
                cancel: None,
                runs: &runs,
                human: false,
            },
            &std::sync::Arc::new(crate::scheduler::ScheduleStore::new_empty()),
        )
        .await
        .expect("the route must not error")
    };
    let text = match outcome {
        ToolCallOutcome::Result(text) => text,
        other => panic!("expected a refusal, got {other:?}"),
    };
    assert!(
        text.contains("gate is always asked and nobody is there"),
        "an unattended restart gets the floor refusal: {text}"
    );
    assert!(
        !text.contains("/approvals"),
        "a floor gate's refusal offers no /approvals hint: {text}"
    );
    assert!(
        String::from_utf8_lossy(&writer)
            .lines()
            .filter(|l| serde_json::from_str::<Response>(l)
                .map(|r| matches!(r, Response::ApprovalPrompt(_)))
                .unwrap_or(false))
            .count()
            == 0,
        "no ApprovalPrompt reaches an unattended turn: {:?}",
        String::from_utf8_lossy(&writer)
    );
    assert_eq!(intent(&sessions), None, "a refusal records no intent");
}

/// A restart asks the restart gate: one frame with `floor: true`, no
/// session offer and a `waiting for a restart:` line when keys wait.
/// `Once` records the intent; `Deny` records none.
#[tokio::test]
async fn a_restart_asks_the_restart_gate() {
    let (_g, _home) = crate::test_home();
    let _approvals = crate::daemon::executor::command_gate::approvals_guard(
        crate::config::approvals::ApprovalsConfig::default(),
    );
    let runs = crate::daemon::run::RunRegistry::default();
    let sessions = store_with_session();
    let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(restart_reply("c1", true)));
    let mut out = Vec::new();
    let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
    let outcome = super::restart::ask_and_record(
        "c1",
        vec!["sandbox.enabled".to_string()],
        Vec::new(),
        false,
        Some("sess-08f1"),
        &sessions,
        true,
        &mut client,
    )
    .await
    .expect("ask_and_record returns Ok");
    let ToolCallOutcome::Result(text) = outcome else {
        panic!("expected a Result, got {outcome:?}");
    };
    let frames = frames(&out);
    let [Response::ApprovalPrompt(frame)] = frames.as_slice() else {
        panic!("expected one ApprovalPrompt, got {frames:?}");
    };
    assert_eq!(frame.gate, "restart");
    assert_eq!(frame.tool, "restart_daemon");
    assert_eq!(frame.title, "Restart daemon");
    assert_eq!(frame.where_label.as_deref(), Some("daemon"));
    assert!(frame.floor, "restart is a floor gate");
    assert_eq!(frame.session_offer, None);
    assert!(
        frame
            .lines
            .iter()
            .any(|l| l == "waiting for a restart: sandbox.enabled"),
        "the panel names the waiting key: {:?}",
        frame.lines
    );
    assert!(
        text.contains("sandbox.enabled") && text.contains("after this answer"),
        "the result names the waiting key and when the restart begins: {text}"
    );
    assert_eq!(intent(&sessions), Some(false), "Once records the intent");

    let sessions = store_with_session();
    let (text, _frames) =
        run_restart(false, false, restart_reply("c1", false), &runs, &sessions).await;
    assert!(
        text.contains("Error: restart_daemon was denied by the user."),
        "{text}"
    );
    assert_eq!(intent(&sessions), None, "Deny records no intent");
}

/// YOLO never approves a floor gate: the restart still sends its frame.
#[tokio::test]
async fn yolo_never_approves_a_restart() {
    let (_g, _home) = crate::test_home();
    let _approvals = crate::daemon::executor::command_gate::approvals_guard(
        crate::config::approvals::ApprovalsConfig {
            yolo: true,
            ..crate::config::approvals::ApprovalsConfig::default()
        },
    );
    let runs = crate::daemon::run::RunRegistry::default();
    let sessions = store_with_session();
    let (_text, frames) =
        run_restart(false, false, restart_reply("c1", true), &runs, &sessions).await;
    assert!(
        matches!(frames.as_slice(), [Response::ApprovalPrompt(frame)] if frame.gate == "restart"),
        "YOLO still asks the restart gate: {frames:?}"
    );
}

// ── M51 05e2: the config writers through the one gate ───────────────────────

fn gate_call_config() -> crate::config::approvals::ApprovalsConfig {
    crate::config::approvals::ApprovalsConfig::default()
}

fn gate_call_allow() -> crate::config::approvals::ApprovalsConfig {
    crate::config::approvals::ApprovalsConfig {
        config: crate::config::approvals::GateSetting::new(
            crate::config::approvals::ApprovalMode::Allow,
        ),
        ..crate::config::approvals::ApprovalsConfig::default()
    }
}

fn gate_call_allow_yolo() -> crate::config::approvals::ApprovalsConfig {
    crate::config::approvals::ApprovalsConfig {
        yolo: true,
        ..gate_call_allow()
    }
}

fn unset(key: &str) -> ConfigCall {
    ConfigCall::UnsetConfig {
        key: key.to_string(),
    }
}

#[tokio::test]
async fn the_config_writers_ask_the_config_gate() {
    let (_g, _d, path) = home_with_config();
    let _approvals = crate::daemon::executor::command_gate::approvals_guard(gate_call_config());

    // set_config: one frame, gate config, tool set_config, no offer, a
    // takes-effect line and a diff holding the new value; Deny writes
    // nothing.
    let before = std::fs::read(&path).expect("config");
    let (text, frames) = run(set("webhook.port", "9600"), false, reply("c1", false)).await;
    let [Response::ApprovalPrompt(frame)] = frames.as_slice() else {
        panic!("expected one ApprovalPrompt, got {frames:?}");
    };
    assert_eq!(frame.gate, "config");
    assert_eq!(frame.tool, "set_config");
    assert!(!frame.floor, "webhook.port is not under approvals");
    assert_eq!(
        frame.session_offer, None,
        "the config gate is not grantable"
    );
    assert!(
        frame.lines.iter().any(|l| l.starts_with("takes effect: ")),
        "{:?}",
        frame.lines
    );
    let diff = frame.diff.as_deref().expect("a diff");
    let diff_line = diff
        .lines()
        .find(|l| l.starts_with('+') && !l.starts_with("+++"))
        .expect("a + line");
    assert!(diff_line.contains("9600"), "{diff}");
    assert!(
        text.contains("Error: set_config was denied by the user."),
        "{text}"
    );
    assert_eq!(std::fs::read(&path).expect("config"), before);

    // unset_config: one frame naming its tool.
    let (text, frames) = run(unset("webhook.port"), false, reply("c1", false)).await;
    let [Response::ApprovalPrompt(frame)] = frames.as_slice() else {
        panic!("expected one ApprovalPrompt, got {frames:?}");
    };
    assert_eq!(frame.gate, "config");
    assert_eq!(frame.tool, "unset_config");
    assert!(
        text.contains("Error: unset_config was denied by the user."),
        "{text}"
    );
    assert_eq!(std::fs::read(&path).expect("config"), before);

    // set_config_secret: one frame naming its tool; a Deny is followed by
    // no CredentialPrompt, writes no secret file and leaves the config.
    let (text, frames) = run(secret("models.default.api_key"), false, reply("c1", false)).await;
    let [Response::ApprovalPrompt(frame)] = frames.as_slice() else {
        panic!("expected one ApprovalPrompt, got {frames:?}");
    };
    assert_eq!(frame.gate, "config");
    assert_eq!(frame.tool, "set_config_secret");
    assert!(
        text.contains("Error: set_config_secret was denied by the user."),
        "{text}"
    );
    assert_eq!(std::fs::read(&path).expect("config"), before);
    let secrets = std::env::var("HOME")
        .expect("HOME")
        .to_string()
        .parse::<std::path::PathBuf>()
        .expect("path")
        .join(".daemoneye/etc/secrets");
    assert!(!secrets.join("models.default.api_key").exists());
}

#[tokio::test]
async fn an_approvals_key_is_on_the_floor() {
    let (_g, _d, path) = home_with_config();
    let _approvals = crate::daemon::executor::command_gate::approvals_guard(gate_call_allow_yolo());
    let before = std::fs::read(&path).expect("config");

    // A plain approvals key: floor frame despite `allow` and YOLO.
    let (text, frames) = run(set("approvals.yolo", "false"), false, reply("c1", false)).await;
    let [Response::ApprovalPrompt(frame)] = frames.as_slice() else {
        panic!("expected one ApprovalPrompt, got {frames:?}");
    };
    assert_eq!(frame.gate, "config");
    assert_eq!(frame.tool, "set_config");
    assert!(frame.floor, "an approvals key is on the floor");
    assert_eq!(frame.session_offer, None);
    assert!(text.contains("denied") || text.contains("nobody"), "{text}");
    assert_eq!(std::fs::read(&path).expect("config"), before);

    // The quoted spelling parses to the same key path: still floor.
    let (_text, frames) = run(
        set("\"approvals\".yolo", "false"),
        false,
        reply("c1", false),
    )
    .await;
    let [Response::ApprovalPrompt(frame)] = frames.as_slice() else {
        panic!("expected one ApprovalPrompt, got {frames:?}");
    };
    assert!(frame.floor, "the quoted key is on the floor too: {frame:?}");
    assert_eq!(std::fs::read(&path).expect("config"), before);

    // A non-approvals key under `allow` is written with no frame.
    let (text, frames) = run(set("webhook.port", "9600"), false, Vec::new()).await;
    assert!(frames.is_empty(), "no frame under allow: {frames:?}");
    assert!(text.contains("Set webhook.port."), "{text}");
    assert!(
        std::fs::read_to_string(&path)
            .expect("config")
            .contains("port = 9600"),
        "the value is written"
    );
}

#[tokio::test]
async fn an_unattended_config_writer_refuses() {
    let (_g, _d, path) = home_with_config();
    let _approvals = crate::daemon::executor::command_gate::approvals_guard(gate_call_config());
    let before = std::fs::read(&path).expect("config");

    for call in [set("webhook.port", "9600"), unset("webhook.port")] {
        let (text, frames) = run_human(call, false, false, Vec::new()).await;
        assert!(frames.is_empty(), "no frame to nobody: {frames:?}");
        assert!(
            text.contains("[approvals] config = \"allow\""),
            "the refusal names the config setting: {text}"
        );
        assert_eq!(std::fs::read(&path).expect("config"), before);
    }

    let (text, frames) =
        run_human(secret("models.default.api_key"), false, false, Vec::new()).await;
    assert!(
        frames.is_empty(),
        "no frame and no CredentialPrompt: {frames:?}"
    );
    assert!(text.contains("[approvals] config = \"allow\""), "{text}");
    assert_eq!(std::fs::read(&path).expect("config"), before);
    let secrets = std::env::var("HOME")
        .expect("HOME")
        .to_string()
        .parse::<std::path::PathBuf>()
        .expect("path")
        .join(".daemoneye/etc/secrets");
    assert!(!secrets.join("models.default.api_key").exists());

    // The floor: the always-asked refusal, with no /approvals hint.
    let (text, frames) = run_human(set("approvals.yolo", "true"), false, false, Vec::new()).await;
    assert!(frames.is_empty(), "{frames:?}");
    assert!(
        text.contains("gate is always asked and nobody is there"),
        "{text}"
    );
    assert!(
        !text.contains("/approvals"),
        "no allow hint on the floor: {text}"
    );
    assert_eq!(std::fs::read(&path).expect("config"), before);
}

#[tokio::test]
async fn the_config_route_carries_the_turns_human() {
    let (_g, _d, path) = home_with_config();
    let _approvals = crate::daemon::executor::command_gate::approvals_guard(gate_call_config());
    let before = std::fs::read(&path).expect("config");
    let runs = crate::daemon::run::RunRegistry::default();
    let sessions = store_with_session();
    let mut writer = Vec::new();
    let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
    let outcome = {
        let mut client =
            crate::daemon::executor::client::StreamClient::new(&mut writer, &mut reader);
        crate::daemon::executor::execute_tool_call(
            &crate::ai::types::PendingCall {
                id: "rh-config".to_string(),
                thought_signature: None,
                kind: crate::ai::types::CallKind::Config(set("webhook.port", "9600")),
            },
            &mut client,
            crate::daemon::executor::SessionCtx {
                session_id: Some("sess-08f1"),
                sessions: &sessions,
                shells: &crate::shell::ShellRegistry::default(),
                bus: crate::bus::global(),
                sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState::default(),
                mcp: &crate::mcp::McpSupervisor::new(),
                cancel: None,
                runs: &runs,
                human: false,
            },
            &std::sync::Arc::new(crate::scheduler::ScheduleStore::new_empty()),
        )
        .await
        .expect("the route must not error")
    };
    let text = match outcome {
        ToolCallOutcome::Result(text) => text,
        other => panic!("expected a refusal, got {other:?}"),
    };
    assert!(
        text.contains("/approvals"),
        "the refusal hints the allow: {text}"
    );
    assert!(
        !String::from_utf8_lossy(&writer).contains("ApprovalPrompt"),
        "no ApprovalPrompt reaches an unattended turn: {:?}",
        String::from_utf8_lossy(&writer)
    );
    assert_eq!(std::fs::read(&path).expect("config"), before);
}
