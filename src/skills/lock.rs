//! The skills lock file: `~/.daemoneye/skills/.lock.json` (design § 3). It
//! records, per skill directory, where the skill came from and the content
//! hash it was installed with, so the scan can tell `tracked` from
//! `modified`. Reads never rewrite; the one read-modify-write holds an
//! exclusive `flock` across read + change + atomic rename (mode `0600`).

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::diagnostic::{Diagnostic, KeyPath, Severity};

/// Where a skill came from, and the string the user gave for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockSource {
    pub kind: LockSourceKind,
    pub spec: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LockSourceKind {
    Git,
    Local,
    Archive,
    Url,
    Authored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[derive(Default)]
pub enum Origin {
    #[default]
    Installed,
    Authored,
}

/// One skill's lock entry. Every optional field has a serde default, so a
/// hand-edited lock with only the required fields still parses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockEntry {
    #[serde(default)]
    pub source: Option<LockSource>,
    #[serde(default)]
    pub commit: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    pub content_hash: String,
    pub installed_at: String,
    #[serde(default)]
    pub origin: Origin,
    #[serde(default)]
    pub audit_warnings: Vec<String>,
}

/// The on-disk document: `{"version": 1, "skills": {"<dir>": entry}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockFile {
    pub version: u32,
    #[serde(default)]
    pub skills: BTreeMap<String, LockEntry>,
}

impl LockFile {
    /// The empty, version-1 document a missing lock file reads as.
    pub fn new() -> Self {
        LockFile {
            version: 1,
            skills: BTreeMap::new(),
        }
    }
}

impl Default for LockFile {
    fn default() -> Self {
        Self::new()
    }
}

/// Why a skill directory is not `tracked`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockStatus {
    /// A lock entry exists and the hash matches.
    Tracked,
    /// A lock entry exists and the hash differs.
    Modified,
    /// No lock entry.
    Untracked,
    /// A lock entry exists with no directory.
    Missing,
}

impl LockStatus {
    /// The word `skill list` and `skill info` print.
    pub fn render(self) -> &'static str {
        match self {
            LockStatus::Tracked => "tracked",
            LockStatus::Modified => "modified",
            LockStatus::Untracked => "untracked",
            LockStatus::Missing => "missing",
        }
    }
}

/// The lock update error: the lock could not be read as version 1, or the
/// rewritten file could not be written.
#[derive(Debug, Clone)]
pub struct LockError(pub String);

impl std::fmt::Display for LockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LockError {}

/// Read `.lock.json` under `skills_dir`. A missing file reads as empty with
/// no diagnostics; an unreadable or unparseable file, or one with a `version`
/// other than 1, is one `Error` diagnostic and empty entries. Never writes.
pub fn read_lock(skills_dir: &Path) -> (LockFile, Vec<Diagnostic>) {
    let path = skills_dir.join(".lock.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (LockFile::new(), Vec::new());
        }
        Err(e) => {
            return (
                LockFile::new(),
                vec![Diagnostic::new(
                    Severity::Error,
                    KeyPath::new(),
                    ".lock.json",
                    format!("the lock file could not be read: {e}"),
                )],
            );
        }
    };
    match serde_json::from_str::<LockFile>(&text) {
        Ok(file) if file.version == 1 => (file, Vec::new()),
        Ok(file) => (
            LockFile::new(),
            vec![Diagnostic::new(
                Severity::Error,
                KeyPath::new(),
                ".lock.json",
                format!(
                    "the lock file's version is {}, not 1; it is not rewritten — remove it to start fresh",
                    file.version
                ),
            )],
        ),
        Err(e) => (
            LockFile::new(),
            vec![Diagnostic::new(
                Severity::Error,
                KeyPath::new(),
                ".lock.json",
                format!("the lock file is not valid JSON for version 1: {e}"),
            )],
        ),
    }
}

/// The one read-modify-write. Takes an exclusive `flock` on
/// `skills/.lock.json.lck`, reads the lock (an unreadable lock fails the
/// change), applies the caller's change, and writes atomically — a temp file
/// in the same directory, renamed over the lock — mode `0600`. The lock is
/// held across all of it. Phase 04 is the first production caller; until
/// then only its tests call it.
pub fn lock_update<T, E>(
    skills_dir: &Path,
    change: impl FnOnce(&mut LockFile) -> Result<T, E>,
) -> Result<(T, Vec<Diagnostic>), LockUpdateError<E>>
where
    E: From<LockError>,
{
    let dir = skills_dir.to_path_buf();
    let guard = LockGuard::acquire(&dir).map_err(LockUpdateError::LockIo)?;
    guard.with(change)
}

/// How `lock_update` can fail before or around the caller's change.
#[derive(Debug)]
pub enum LockUpdateError<E> {
    /// The `.lck` sidecar could not be opened or locked.
    LockIo(std::io::Error),
    /// The lock on disk is unreadable or not version 1.
    Unreadable(LockError),
    /// The caller's change refused.
    Change(E),
}

impl<E: std::fmt::Display> std::fmt::Display for LockUpdateError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LockUpdateError::LockIo(e) => write!(f, "the skills lock could not be taken: {e}"),
            LockUpdateError::Unreadable(e) => write!(f, "{e}"),
            LockUpdateError::Change(e) => write!(f, "{e}"),
        }
    }
}

/// The held lock file; the kernel releases the `flock` on drop.
struct LockGuard {
    _file: File,
    dir: PathBuf,
}

impl LockGuard {
    fn acquire(skills_dir: &Path) -> std::io::Result<Self> {
        let path = skills_dir.join(".lock.json.lck");
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)?;
        file.lock()?;
        Ok(LockGuard {
            _file: file,
            dir: skills_dir.to_path_buf(),
        })
    }

    /// Read, change, atomically rewrite. The caller's error aborts with
    /// nothing written; an unreadable lock aborts the same way.
    fn with<T, E>(
        self,
        change: impl FnOnce(&mut LockFile) -> Result<T, E>,
    ) -> Result<(T, Vec<Diagnostic>), LockUpdateError<E>>
    where
        E: From<LockError>,
    {
        let (mut file, diagnostics) = read_lock(&self.dir);
        if let Some(d) = diagnostics.first() {
            return Err(LockUpdateError::Unreadable(LockError(d.message.clone())));
        }
        let result = match change(&mut file) {
            Ok(result) => result,
            Err(e) => return Err(LockUpdateError::Change(e)),
        };
        match write_atomically(&self.dir, &file) {
            Ok(()) => Ok((result, diagnostics)),
            Err(e) => Err(LockUpdateError::Unreadable(LockError(format!(
                "the lock file could not be written: {e}"
            )))),
        }
    }
}

/// Write `file` to `skills_dir/.lock.json` atomically: a temp file in the
/// same directory, mode `0600`, renamed over the lock. Any failure after
/// the temp file was created removes it, so a failed write never leaves
/// `.lock.json.tmp` behind. The `skills/` directory is fsynced after the
/// rename, so a crash cannot lose the directory entry.
fn write_atomically(skills_dir: &Path, file: &LockFile) -> std::io::Result<()> {
    let path = skills_dir.join(".lock.json");
    let temp = skills_dir.join(".lock.json.tmp");
    let json = serde_json::to_string_pretty(file).map_err(std::io::Error::other)?;
    let write = || -> std::io::Result<()> {
        {
            let mut f = File::create(&temp)?;
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600))?;
            f.write_all(json.as_bytes())?;
            f.write_all(b"\n")?;
            f.sync_all()?;
        }
        std::fs::rename(&temp, &path)
    };
    match write() {
        Ok(()) => {
            sync_dir(skills_dir);
            Ok(())
        }
        Err(e) => {
            if std::fs::symlink_metadata(&temp).is_ok() {
                let _ = std::fs::remove_file(&temp);
            }
            Err(e)
        }
    }
}

fn sync_dir(dir: &Path) {
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

#[cfg(test)]
pub(crate) fn write_atomically_for_tests(
    skills_dir: &Path,
    file: &LockFile,
) -> std::io::Result<()> {
    write_atomically(skills_dir, file)
}
