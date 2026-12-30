use std::path::Path;
use std::sync::{LockResult, MutexGuard, RwLockReadGuard, RwLockWriteGuard};

thread_local! {
    /// Depth of the current thread's `with_sessions` nesting. Only ever 0 or 1
    /// in correct code.
    pub(crate) static SESSIONS_LOCK_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// RAII depth counter for `with_sessions`. Decrements on drop, so the count is
/// correct even when the closure panics — otherwise one panicking test would
/// poison the counter for every later test on the same thread.
pub(crate) struct SessionsLockDepth;

impl SessionsLockDepth {
    pub(crate) fn enter() -> Self {
        SESSIONS_LOCK_DEPTH.with(|d| {
            assert_eq!(
                d.get(),
                0,
                "re-entrant SessionStore lock: with_sessions() called while this \
                 thread already holds the store. std::sync::Mutex is not reentrant \
                 — this would deadlock the whole daemon. Collect what you need \
                 inside the outer closure and use it after it returns. See \
                 docs/design/daemon-stalls.md § 1.5c."
            );
            d.set(1);
        });
        Self
    }
}

impl Drop for SessionsLockDepth {
    fn drop(&mut self) {
        SESSIONS_LOCK_DEPTH.with(|d| d.set(0));
    }
}

/// True when this thread is inside a `with_sessions` closure — i.e. holds the
/// `SessionStore` lock. `Bus::publish` refuses to run in that state.
pub(crate) fn sessions_lock_held() -> bool {
    SESSIONS_LOCK_DEPTH.with(std::cell::Cell::get) > 0
}

/// The effective UID of this process. POSIX guarantees `geteuid` always
/// succeeds; this is the crate's single `geteuid` call site.
pub fn effective_uid() -> u32 {
    // SAFETY: `geteuid` takes no arguments, touches no memory, and always
    // succeeds per POSIX.
    unsafe { libc::geteuid() }
}

/// Extension trait for `LockResult` that logs an error when recovering from a
/// poisoned mutex/rwlock instead of silently swallowing the poison event.
pub trait UnpoisonExt<T> {
    fn unwrap_or_log(self) -> T;
}

impl<'a, T> UnpoisonExt<MutexGuard<'a, T>> for LockResult<MutexGuard<'a, T>> {
    fn unwrap_or_log(self) -> MutexGuard<'a, T> {
        self.unwrap_or_else(|e| {
            log::error!("Recovering from poisoned Mutex lock");
            e.into_inner()
        })
    }
}

impl<'a, T> UnpoisonExt<RwLockReadGuard<'a, T>> for LockResult<RwLockReadGuard<'a, T>> {
    fn unwrap_or_log(self) -> RwLockReadGuard<'a, T> {
        self.unwrap_or_else(|e| {
            log::error!("Recovering from poisoned RwLock (read) lock");
            e.into_inner()
        })
    }
}

impl<'a, T> UnpoisonExt<RwLockWriteGuard<'a, T>> for LockResult<RwLockWriteGuard<'a, T>> {
    fn unwrap_or_log(self) -> RwLockWriteGuard<'a, T> {
        self.unwrap_or_else(|e| {
            log::error!("Recovering from poisoned RwLock (write) lock");
            e.into_inner()
        })
    }
}

/// Truncate to the largest char boundary at or below `max_bytes`, so a
/// multibyte character straddling the cut can never panic a slice.
pub(crate) fn truncate_chars(s: &str, max_bytes: usize) -> &str {
    &s[..s.floor_char_boundary(max_bytes)]
}

/// Validate a name that is joined into a path under the config directory
/// (memory namespace, session id, prompt name, saved-session name).
/// Valid: non-empty, at most 128 bytes, every byte ASCII `A-Z`, `a-z`, `0-9`, `-` or `_`.
pub fn validate_path_name(kind: &str, name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err(format!("{kind} cannot be empty"));
    }
    if name.len() > 128 {
        return Err(format!(
            "{kind} is too long ({} bytes, maximum is 128)",
            name.len()
        ));
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(format!(
            "{kind} contains characters outside the allowed set A-Z, a-z, 0-9, '-' and '_'"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn char_boundary_webhook_fingerprint() {
        // B3: "abcdefgü" is 9 bytes; the old `[..len().min(8)]` byte slice cut
        // at byte 8 — the middle of 'ü' — and panicked. The char-safe cut at 8
        // returns the largest char boundary at or below 8: "abcdefg" (7 bytes).
        let fp = "abcdefgü";
        assert_eq!(fp.len(), 9);
        let cut = truncate_chars(fp, 8);
        assert_eq!(
            cut, "abcdefg",
            "cut lands on the char boundary at or below 8"
        );
        assert!(cut.len() <= 8);
        assert!(fp.starts_with(cut));

        // 15 ASCII bytes followed by 'ü' (2 bytes): the old `[..16]` panicked;
        // the char-safe cut returns the 15 ASCII bytes.
        let fp = format!("{}ü", "a".repeat(15));
        assert_eq!(fp.len(), 17);
        let cut = truncate_chars(&fp, 16);
        assert_eq!(cut, "a".repeat(15), "cut lands before the straddling 'ü'");
        assert!(cut.len() <= 16);
        assert!(fp.starts_with(cut));

        // ASCII unchanged byte for byte.
        let ascii = "0123456789abcdefghij";
        assert_eq!(truncate_chars(ascii, 16), &ascii[..16]);
    }

    #[test]
    fn char_boundary_frame_preview() {
        // B16: 119 ASCII bytes followed by 'é' and more text; the old
        // `[..len().min(120)]` panicked when the multibyte char straddled
        // byte 120. The char-safe cut returns the 119 ASCII bytes.
        let frame = format!("{}é{}", "x".repeat(119), "y".repeat(20));
        assert_eq!(frame.len(), 141);
        let cut = truncate_chars(&frame, 120);
        assert_eq!(cut, "x".repeat(119), "cut lands before the straddling 'é'");
        assert!(cut.len() <= 120);
        assert!(frame.starts_with(cut));
    }
}

#[cfg(test)]
mod path_name_tests {
    use super::validate_path_name;

    #[test]
    fn path_name_validator_accepts_and_refuses() {
        for ok in [
            "global",
            "sre",
            "266f80f28f5db7e6",
            "3f2a9c1e-7b4d-4e8a-9f00-12ab34cd56ef",
            "my_prompt",
            "a".repeat(128).as_str(),
        ] {
            assert!(
                validate_path_name("memory namespace", ok).is_ok(),
                "expected '{ok}' to be accepted"
            );
        }
        for bad in [
            "",
            "..",
            ".",
            "../x",
            "a/b",
            "a.b",
            "a b",
            "a\0b",
            "é",
            &"a".repeat(129),
        ] {
            assert!(
                validate_path_name("memory namespace", bad).is_err(),
                "expected '{bad}' to be refused"
            );
        }
    }
}

#[cfg(test)]
mod effective_uid_tests {
    use super::effective_uid;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn effective_uid_owns_the_files_it_creates() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("uid-probe");
        std::fs::write(&path, b"x").unwrap();
        let meta = std::fs::metadata(&path).unwrap();
        assert_eq!(
            meta.uid(),
            effective_uid(),
            "a file this process creates is owned by the effective UID"
        );
    }
}

/// Show `ch` as visible text: control and format characters become their
/// Rust-style escape form, so a reader sees the byte that would otherwise act
/// invisibly on the terminal. `ch` of width 0 (zero-width format characters)
/// is shown so it is not silently dropped.
pub(crate) fn visible_control(ch: char) -> Option<String> {
    let is_control = ch.is_control() || ('\u{80}'..='\u{9f}').contains(&ch);
    let is_format = matches!(ch,
        '\u{200b}'..='\u{200f}'
        | '\u{202a}'..='\u{202e}'
        | '\u{2066}'..='\u{2069}'
        | '\u{feff}'
    );
    if !is_control && !is_format {
        return None;
    }
    Some(match ch {
        '\t' => "\\t".to_string(),
        '\r' => "\\r".to_string(),
        '\0' => "\\0".to_string(),
        '\u{1b}' => "\\x1b".to_string(),
        '\u{7f}' => "\\x7f".to_string(),
        '\u{9b}' => "\\u{9b}".to_string(),
        '\u{85}' => "\\u{85}".to_string(),
        '\u{feff}' => "\\u{feff}".to_string(),
        _ => {
            let mut out = String::new();
            for b in ch.escape_default() {
                out.push(b);
            }
            out
        }
    })
}

/// Map every control or invisible-format character except `\n` through
/// [`visible_control`], so text printed with `println!` (`top --once`) can
/// never carry a raw escape byte to the terminal. Plain text, spaces and
/// `\n` are unchanged. Pure.
pub fn escape_controls(text: &str) -> String {
    text.chars()
        .map(|ch| {
            if ch == '\n' {
                ch.to_string()
            } else {
                visible_control(ch).unwrap_or_else(|| ch.to_string())
            }
        })
        .collect()
}

/// [`escape_controls`] for text that must stay on one line: a line break is
/// made visible too.
pub(crate) fn escape_line(text: &str) -> String {
    text.chars()
        .map(|ch| visible_control(ch).unwrap_or_else(|| ch.to_string()))
        .collect()
}

/// Why [`read_inside`] gives nothing.
#[derive(Debug)]
pub(crate) enum Unreadable {
    Io(std::io::Error),
    Outside,
    NotRegular,
    TooBig,
}

/// The bytes of `path`, once its links are followed: a regular file below
/// `root`, a canonical path, of at most `cap` bytes. No link leads out, and no
/// pipe or endless file holds the reader up.
pub(crate) fn read_inside(root: &Path, path: &Path, cap: u64) -> Result<Vec<u8>, Unreadable> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let real = std::fs::canonicalize(path).map_err(Unreadable::Io)?;
    if !real.starts_with(root) {
        return Err(Unreadable::Outside);
    }
    if !std::fs::metadata(&real).map_err(Unreadable::Io)?.is_file() {
        return Err(Unreadable::NotRegular);
    }
    // Something else can have taken its place since.
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(&real)
        .map_err(Unreadable::Io)?;
    if !file.metadata().map_err(Unreadable::Io)?.is_file() {
        return Err(Unreadable::NotRegular);
    }
    let mut bytes = Vec::new();
    file.take(cap + 1)
        .read_to_end(&mut bytes)
        .map_err(Unreadable::Io)?;
    if bytes.len() as u64 > cap {
        return Err(Unreadable::TooBig);
    }
    Ok(bytes)
}

/// Convert a JSON event line to a human-readable key=value string.
pub(crate) fn json_to_readable(line: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(line)
        && let Some(obj) = v.as_object()
    {
        return obj
            .iter()
            .map(|(k, v)| {
                let val = match v {
                    serde_json::Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                format!("{}={}", k, val)
            })
            .collect::<Vec<_>>()
            .join(" ");
    }
    line.to_string()
}

/// True when `command` resolves on `PATH` (or is executable as given).
/// Shared by doctor's readiness checks and the skills readiness probe.
pub fn on_path(command: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;

    let path = match std::env::var_os("PATH") {
        Some(p) => p,
        None => return false,
    };
    std::env::split_paths(&path)
        .map(|dir| dir.join(command))
        .any(|candidate| {
            #[cfg(unix)]
            let executable = candidate
                .metadata()
                .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false);
            #[cfg(not(unix))]
            let executable = candidate.is_file();
            executable
        })
}
