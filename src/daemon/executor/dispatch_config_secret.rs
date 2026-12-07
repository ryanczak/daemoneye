//! `set_config_secret` (M46 08d): a secret set from chat never passes
//! through the model. The value is asked with `CredentialPrompt` (echo off,
//! the reply goes to the daemon), written to `etc/secrets/<name>` (`0600`,
//! the directory `0700`), and the key is pointed at that file through the
//! edit core. The model sees only the reference. A child module of
//! `dispatch_config.rs`.

use super::super::shell_exec::credential_round_trip;
use super::*;
use crate::shell::PromptReply;
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// The file name a key's secret is stored under: the key with every
/// character outside `[A-Za-z0-9._-]` replaced by `_`. `None` for a name
/// that would not be a plain file in the directory (empty, `.`, `..`).
pub(super) fn secret_file_name(key: &str) -> Option<String> {
    let name: String = key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    (!name.is_empty() && name != "." && name != "..").then_some(name)
}

/// Whether `key` names a secret: it matches a `secret_paths()` pattern,
/// `*` matching any one segment.
fn is_secret_key(key: &str) -> bool {
    let Ok(segments) = crate::config::explain::key_segments(key) else {
        return false;
    };
    if segments.iter().any(|(_, index)| index.is_some()) {
        return false;
    }
    crate::config::schema::secret_paths().iter().any(|pattern| {
        let parts: Vec<&str> = pattern.split('.').collect();
        parts.len() == segments.len()
            && parts
                .iter()
                .zip(&segments)
                .all(|(p, (name, _))| *p == "*" || p == name)
    })
}

/// The value with any trailing line ending removed; `None` when nothing
/// is left (the user pressed Enter).
fn typed_value(bytes: Zeroizing<Vec<u8>>) -> Option<Zeroizing<Vec<u8>>> {
    let mut end = bytes.len();
    while end > 0 && matches!(bytes[end - 1], b'\n' | b'\r') {
        end -= 1;
    }
    (end > 0).then(|| Zeroizing::new(bytes[..end].to_vec()))
}

/// Write `value` to `dir/name` atomically: the directory `0700`, a temp
/// file `0600`, synced, then renamed. Errors name the path, never the value.
fn write_secret_file(dir: &Path, name: &str, value: &[u8]) -> Result<PathBuf, String> {
    let fail = |what: &str, path: &Path, e: std::io::Error| {
        format!("Error: {what} {}: {e}", path.display())
    };
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| fail("creating", dir, e))?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| fail("securing", dir, e))?;
    let target = dir.join(name);
    let tmp = dir.join(format!(".{name}.de_tmp"));
    let written = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        file.write_all(value)?;
        file.sync_all()?;
        std::fs::rename(&tmp, &target)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(fail("writing", &target, e));
    }
    Ok(target)
}

/// `set_config_secret`: refuse a ghost and a key that is no secret; plan
/// the `{ file = … }` reference (a refusal asks nothing); ask for the edit
/// unless the key already names the file (a rotation); ask for the value;
/// write the file, then the config; reload.
pub(super) async fn set_config_secret<C>(
    id: &str,
    key: &str,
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
    let rotation = plan.diff.is_empty();
    if !rotation && let Some(outcome) = ask_edit(id, &path, &current, &plan, client).await? {
        return Ok(outcome);
    }

    let prompt = format!(
        "Enter the value for {key}. It is stored in {reference} and is never shown to the AI."
    );
    let value = match credential_round_trip(id, client, prompt).await {
        PromptReply::Send(bytes) => typed_value(bytes),
        PromptReply::Wait | PromptReply::GiveUp(_) => None,
    };
    let Some(value) = value else {
        return result("cancelled — nothing was written".to_string());
    };

    let dir = crate::config::secrets_dir();
    let existed = dir.join(&name).exists();
    let stored = match write_secret_file(&dir, &name, &value) {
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
        serde_json::json!({ "session": session_id.unwrap_or("-"), "key": key }),
    );
    result(applied_text(
        &format!("Stored the secret for {key} in {reference}."),
        &plan,
    ))
}
