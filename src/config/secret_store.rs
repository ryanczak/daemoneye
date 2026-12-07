//! The secrets-file store shared by the daemon's `set_config_secret` and
//! the CLI's `config set-secret` (M46 10c): the file name a key is stored
//! under, the is-a-secret check, the trailing-line-ending trim, the atomic
//! 0600 write (and its undo), the literal a config text holds for a key,
//! and the reference it holds instead.

use crate::config::explain::key_segments;
use crate::config::schema::secret_paths;
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// The file name a key's secret is stored under: the key with every
/// character outside `[A-Za-z0-9._-]` replaced by `_`. `None` for a name
/// that would not be a plain file in the directory (empty, `.`, `..`).
pub fn secret_file_name(key: &str) -> Option<String> {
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
pub fn is_secret_key(key: &str) -> bool {
    let Ok(segments) = key_segments(key) else {
        return false;
    };
    if segments.iter().any(|(_, index)| index.is_some()) {
        return false;
    }
    secret_paths().iter().any(|pattern| {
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
pub fn typed_value(bytes: Zeroizing<Vec<u8>>) -> Option<Zeroizing<Vec<u8>>> {
    let mut end = bytes.len();
    while end > 0 && matches!(bytes[end - 1], b'\n' | b'\r') {
        end -= 1;
    }
    (end > 0).then(|| Zeroizing::new(bytes[..end].to_vec()))
}

/// Write `value` to `dir/name` atomically: the directory `0700`, a temp
/// file `0600`, synced, then renamed. Errors name the path, never the value.
pub fn write_secret_file(dir: &Path, name: &str, value: &[u8]) -> Result<PathBuf, String> {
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

/// The literal string `key` holds in `text`, or `None` when the key is
/// unset, holds `{ env }` / `{ file }`, or is not a string. The value is
/// zeroized on drop.
pub fn read_literal(text: &str, key: &str) -> Option<Zeroizing<String>> {
    let segments = key_segments(key).ok()?;
    if segments.iter().any(|(_, index)| index.is_some()) {
        return None;
    }
    let table: toml::Table = toml::from_str(text).ok()?;
    let mut node = &table;
    for (name, _) in &segments[..segments.len() - 1] {
        node = node.get(name)?.as_table()?;
    }
    let last = &segments[segments.len() - 1].0;
    node.get(last)?
        .as_str()
        .map(|v| Zeroizing::new(v.to_string()))
}

/// What `key` holds when it is a `{ env = … }` / `{ file = … }`
/// reference: a sentence naming the variable or path, never a value.
pub fn holds_reference(text: &str, key: &str) -> Option<String> {
    let segments = key_segments(key).ok()?;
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

/// A secret file just written by [`store_secret_file`], with what it held
/// before, so a refusal after the write can put the directory back.
pub struct StoredSecret {
    /// The file written.
    pub path: PathBuf,
    previous: Option<Zeroizing<Vec<u8>>>,
}

impl StoredSecret {
    /// Undo the write: restore the file's previous bytes, or remove a file
    /// that did not exist before. Best effort; errors name no value.
    pub fn undo(self) {
        match &self.previous {
            Some(bytes) => {
                if let (Some(dir), Some(name)) = (self.path.parent(), self.path.file_name()) {
                    let _ = write_secret_file(dir, &name.to_string_lossy(), bytes);
                }
            }
            None => {
                let _ = std::fs::remove_file(&self.path);
            }
        }
    }
}

/// [`write_secret_file`], remembering the file's previous bytes (held
/// zeroized) so [`StoredSecret::undo`] can restore them. A previous file
/// that cannot be read refuses the write: overwriting it could not be
/// undone.
pub fn store_secret_file(dir: &Path, name: &str, value: &[u8]) -> Result<StoredSecret, String> {
    let target = dir.join(name);
    let previous = match std::fs::read(&target) {
        Ok(bytes) => Some(Zeroizing::new(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("Error: reading {}: {e}", target.display())),
    };
    let path = write_secret_file(dir, name, value)?;
    Ok(StoredSecret { path, previous })
}

#[cfg(test)]
#[path = "secret_store_tests.rs"]
mod tests;
