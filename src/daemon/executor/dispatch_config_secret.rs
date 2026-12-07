//! `set_config_secret` (M46 08d): a secret set from chat never passes
//! through the model. The value is asked with `CredentialPrompt` (echo off,
//! the reply goes to the daemon), written to `etc/secrets/<name>` (`0600`,
//! the directory `0700`), and the key is pointed at that file through the
//! edit core. The model sees only the reference. With `move_literal: true`
//! the value comes from the literal the config already holds, so nothing
//! is asked or typed. A child module of `dispatch_config.rs`.

use super::super::shell_exec::credential_round_trip;
use super::*;
use crate::config::secret_store::{
    is_secret_key, read_literal, secret_file_name, typed_value, write_secret_file,
};
use crate::shell::PromptReply;
use zeroize::Zeroizing;

/// `set_config_secret`: refuse a ghost and a key that is no secret; plan
/// the `{ file = … }` reference (a refusal asks nothing); ask for the edit
/// unless the key already names the file (a rotation); then take the value
/// — asked through `CredentialPrompt`, or moved from the config's own
/// literal with `move_literal` — write the file, then the config; reload.
pub(super) async fn set_config_secret<C>(
    id: &str,
    key: &str,
    move_literal: bool,
    is_ghost: bool,
    session_id: Option<&str>,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::super::client::ToolClient,
{
    let result = |text: String| Ok(ToolCallOutcome::Result(text));
    if is_ghost {
        return result(GHOST_REFUSAL.to_string());
    }
    if !is_secret_key(key) {
        return result(format!("Error: {key} is not a secret — use set_config."));
    }
    let Some(name) = secret_file_name(key) else {
        return result(format!("Error: {key} cannot name a secret file."));
    };
    let reference = format!("~/.daemoneye/etc/secrets/{name}");
    let (path, current) = match read_current() {
        Ok(read) => read,
        Err(text) => return result(text),
    };
    let edit = Edit::Set {
        key: key.to_string(),
        value: format!("{{ file = {reference:?} }}"),
    };
    let pending =
        crate::config::edit::plan_edit_with_pending_secret_file(&path, &current, &edit, &reference);
    let plan = match pending {
        Ok(plan) => plan,
        Err(e) => return result(refusal_text(e)),
    };
    if move_literal && let None = read_literal(&current, key) {
        let holds = holds_reference(&current, key)
            .unwrap_or_else(|| "it is not set, or is not a string".to_string());
        return result(format!(
            "move_literal: {key} holds no literal ({holds}) — nothing to move"
        ));
    }
    let rotation = plan.diff.is_empty();
    if !rotation && let Some(outcome) = ask_edit(id, &path, &current, &plan, client).await? {
        return Ok(outcome);
    }

    let value = if move_literal {
        move_literal_value(key, &current)
    } else {
        asked_value(id, key, &reference, client).await
    };
    let Some(value) = value else {
        return result("cancelled — nothing was written".to_string());
    };

    let dir = crate::config::secrets_dir();
    let existed = dir.join(&name).exists();
    let stored = match write_secret_file(&dir, &name, value.as_bytes()) {
        Ok(stored) => stored,
        Err(text) => return result(text),
    };
    drop(value);
    let undo = || {
        if !existed {
            let _ = std::fs::remove_file(&stored);
        }
    };
    // The file exists now: the strict check sees every other error.
    let plan = match plan_or_refusal(&path, &current, &edit) {
        Ok(plan) => plan,
        Err(text) => {
            undo();
            return result(text);
        }
    };
    if !rotation && let Err(e) = write_config_atomically(&path, &current, &plan.candidate) {
        undo();
        return result(format!("Error: {e:#} — config.toml is unchanged."));
    }
    crate::daemon::utils::log_event(
        "config_secret_set",
        serde_json::json!({
            "session": session_id.unwrap_or("-"),
            "key": key,
            "moved": move_literal,
        }),
    );
    result(applied_text(
        &format!("Stored the secret for {key} in {reference}."),
        &plan,
    ))
}

/// The literal `key` holds in `current`, or `None` when the key is unset,
/// holds a reference, or is not a string. (The refusal for `move_literal`
/// is decided in `set_config_secret`, before any prompt.)
fn move_literal_value(key: &str, current: &str) -> Option<Zeroizing<String>> {
    read_literal(current, key)
}

/// What the key holds when it is a `{ env = … }` / `{ file = … }`
/// reference: a sentence naming the variable or path, never a value.
fn holds_reference(text: &str, key: &str) -> Option<String> {
    let segments = crate::config::explain::key_segments(key).ok()?;
    let table: toml::Table = toml::from_str(text).ok()?;
    let mut node = &table;
    for (name, _) in &segments[..segments.len() - 1] {
        node = node.get(name)?.as_table()?;
    }
    match node.get(&segments[segments.len() - 1].0)? {
        toml::Value::Table(map) if map.len() == 1 && map.contains_key("env") => {
            let name = map.get("env")?.as_str()?;
            Some(format!("it holds the environment variable {name}"))
        }
        toml::Value::Table(map) if map.len() == 1 && map.contains_key("file") => {
            let path = map.get("file")?.as_str()?;
            Some(format!("it holds the file {path}"))
        }
        _ => None,
    }
}

/// The value typed into the hidden prompt, trailing line endings trimmed.
/// `None` when the user cancelled or sent nothing.
async fn asked_value<C>(
    id: &str,
    key: &str,
    reference: &str,
    client: &mut C,
) -> Option<Zeroizing<String>>
where
    C: super::super::client::ToolClient,
{
    let prompt = format!(
        "Enter the value for {key}. It is stored in {reference} and is never shown to the AI."
    );
    let bytes = match credential_round_trip(id, client, prompt).await {
        PromptReply::Send(bytes) => typed_value(bytes),
        PromptReply::Wait | PromptReply::GiveUp(_) => None,
    };
    bytes.map(|b| Zeroizing::new(String::from_utf8_lossy(&b).into_owned()))
}
