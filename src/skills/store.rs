//! The skills store: the scan of `~/.daemoneye/skills/` (design § 3). One
//! entry per immediate subdirectory holding `SKILL.md` (or `skill.md`),
//! sorted by directory name, with its parsed skill, diagnostics, lock status
//! and content hash. The identity of a skill is its directory name.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::load::parse_skill;
pub use super::lock::LockStatus;
use super::lock::{LockEntry, read_lock};
use super::parse::Strictness;
use super::readout::Skill;
use crate::config::diagnostic::Diagnostic;

/// A `SKILL.md` over 1 MiB is not read: the skill is invalid with an `Error`.
const MAX_SKILL_MD_BYTES: u64 = 1024 * 1024;

/// One scanned skill directory.
#[derive(Debug, Clone)]
pub struct Entry {
    /// The directory name — the skill's identity.
    pub name: String,
    /// The skill directory's path.
    pub path: PathBuf,
    /// The parsed skill, when the `SKILL.md` was readable and parseable.
    pub skill: Option<Skill>,
    /// The diagnostics from the parse, plus this scan's own.
    pub diagnostics: Vec<Diagnostic>,
    /// The status derived from the lock file and the content hash.
    pub status: LockStatus,
    /// The lock entry, when there is one.
    pub lock_entry: Option<LockEntry>,
}

impl Entry {
    /// `valid` when the skill parsed. A directory with no readable
    /// `SKILL.md`, or with any `Error` diagnostic, is invalid.
    pub fn is_valid(&self) -> bool {
        self.skill.is_some()
            && !self
                .diagnostics
                .iter()
                .any(|d| d.severity == crate::config::diagnostic::Severity::Error)
    }

    /// The word `skill list` prints: `valid` or `invalid`.
    pub fn valid_word(&self) -> &'static str {
        if self.is_valid() { "valid" } else { "invalid" }
    }
}

/// The whole scan: entries sorted by directory name, plus the lock file's
/// diagnostics and the lock entries for directories that no longer exist.
pub struct Scan {
    /// The scanned entries, sorted by directory name.
    pub entries: Vec<Entry>,
    /// Diagnostics from the lock file itself.
    pub lock_diagnostics: Vec<Diagnostic>,
    /// Lock entries whose directory is gone: listed, with no skill.
    pub missing: Vec<(String, LockEntry)>,
}

impl Scan {
    /// The entry named `name` (the directory name), if the scan found one.
    pub fn entry(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name == name)
    }
}

/// The full scan of a skills root. Tests pass a temp dir; production passes
/// `skills_dir()`. Never creates the directory — a missing root scans empty.
pub fn scan(skills_dir: &Path) -> Scan {
    let (lock, mut lock_diagnostics) = read_lock(skills_dir);

    let mut names: Vec<String> = Vec::new();
    let entries = match fs::read_dir(skills_dir) {
        Ok(read) => {
            for raw in read.flatten() {
                let file_name = raw.file_name().to_string_lossy().into_owned();
                if file_name.starts_with('.') {
                    continue;
                }
                let path = raw.path();
                if path_is_symlink(&path) {
                    // A symlinked directory is not trusted: warn and skip.
                    lock_diagnostics.push(Diagnostic::new(
                        crate::config::diagnostic::Severity::Warning,
                        crate::config::diagnostic::KeyPath::new().key(&file_name),
                        &file_name,
                        format!(
                            "{} is a symlinked directory; it is not scanned",
                            path.display()
                        ),
                    ));
                    continue;
                }
                let is_dir = raw.file_type().map(|t| t.is_dir()).unwrap_or(false);
                if !is_dir {
                    continue;
                }
                names.push(file_name);
            }
            names.sort();
            let mut entries: Vec<Entry> = names
                .iter()
                .filter_map(|name| scan_entry(skills_dir, name, &lock.skills))
                .collect();
            add_duplicate_warnings(&mut entries);
            entries
        }
        Err(_) => Vec::new(),
    };

    let missing = lock
        .skills
        .iter()
        .filter(|(name, _)| !entries.iter().any(|e| e.name == **name))
        .map(|(name, entry)| (name.clone(), entry.clone()))
        .collect();

    Scan {
        entries,
        lock_diagnostics,
        missing,
    }
}

fn path_is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

/// Scan one named subdirectory of `skills_dir`.
fn scan_entry(skills_dir: &Path, name: &str, lock: &BTreeMap<String, LockEntry>) -> Option<Entry> {
    let path = skills_dir.join(name);
    let file = if path.join("SKILL.md").is_file() {
        path.join("SKILL.md")
    } else if path.join("skill.md").is_file() {
        path.join("skill.md")
    } else {
        // A directory with no SKILL.md: listed as invalid with an Error.
        return Some(Entry {
            name: name.to_string(),
            path,
            skill: None,
            diagnostics: vec![Diagnostic::new(
                crate::config::diagnostic::Severity::Error,
                crate::config::diagnostic::KeyPath::new(),
                &format!("{name}/SKILL.md"),
                "the directory holds no SKILL.md (or skill.md)".to_string(),
            )],
            status: LockStatus::Untracked,
            lock_entry: None,
        });
    };

    let mut diagnostics = Vec::new();
    let metadata = match fs::metadata(&file) {
        Ok(m) => m,
        Err(e) => {
            return Some(Entry {
                name: name.to_string(),
                path,
                skill: None,
                diagnostics: vec![Diagnostic::new(
                    crate::config::diagnostic::Severity::Error,
                    crate::config::diagnostic::KeyPath::new(),
                    &format!("{name}/SKILL.md"),
                    format!("the skill file could not be read: {e}"),
                )],
                status: LockStatus::Untracked,
                lock_entry: None,
            });
        }
    };
    if metadata.len() > MAX_SKILL_MD_BYTES {
        return Some(Entry {
            name: name.to_string(),
            path,
            skill: None,
            diagnostics: vec![Diagnostic::new(
                crate::config::diagnostic::Severity::Error,
                crate::config::diagnostic::KeyPath::new(),
                &format!("{name}/SKILL.md"),
                format!(
                    "SKILL.md is {} bytes; over the 1 MiB cap it is not read",
                    metadata.len()
                ),
            )],
            status: LockStatus::Untracked,
            lock_entry: None,
        });
    }

    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) => {
            return Some(Entry {
                name: name.to_string(),
                path,
                skill: None,
                diagnostics: vec![Diagnostic::new(
                    crate::config::diagnostic::Severity::Error,
                    crate::config::diagnostic::KeyPath::new(),
                    &format!("{name}/SKILL.md"),
                    format!("SKILL.md is not valid UTF-8: {e}"),
                )],
                status: LockStatus::Untracked,
                lock_entry: None,
            });
        }
    };

    let (skill, parse_diagnostics) = parse_skill(name, &text, Strictness::Load);
    diagnostics.extend(parse_diagnostics);

    let hash = content_hash(&path);
    let (status, lock_entry) = match lock.get(name) {
        Some(entry) => {
            let status = if entry.content_hash == hash {
                LockStatus::Tracked
            } else {
                LockStatus::Modified
            };
            (status, Some(entry.clone()))
        }
        None => (LockStatus::Untracked, None),
    };

    Some(Entry {
        name: name.to_string(),
        path,
        skill,
        diagnostics,
        status,
        lock_entry,
    })
}

/// Two valid skills with the same frontmatter `name`: the later directory (in
/// sorted order) gets a `Warning` naming the earlier one.
fn add_duplicate_warnings(entries: &mut [Entry]) {
    let mut first_by_name: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    for entry in entries.iter() {
        if let Some(skill) = &entry.skill {
            first_by_name
                .entry(skill.name.clone())
                .or_insert_with(|| entry.name.clone());
        }
    }
    for entry in entries.iter_mut() {
        let Some(skill) = entry.skill.clone() else {
            continue;
        };
        match first_by_name.get(&skill.name) {
            Some(earlier) if earlier != &entry.name => {
                entry.diagnostics.push(Diagnostic::new(
                    crate::config::diagnostic::Severity::Warning,
                    crate::config::diagnostic::KeyPath::new().key("name"),
                    &format!("{}/SKILL.md", entry.name),
                    format!(
                        "the name {0:?} is already used by the skill directory {1:?}; this directory is shadowed",
                        skill.name, earlier
                    ),
                ));
            }
            _ => {}
        }
    }
}

/// The skill's content hash: `sha256:<hex>` over every file under the
/// directory, sorted by their `/`-joined relative path — for each, the path
/// bytes, a NUL, the file's bytes, then a NUL. A symlink inside the
/// directory is not followed: its target path is fed in place of its bytes.
pub fn content_hash(dir: &Path) -> String {
    let mut files = Vec::new();
    collect_files(dir, dir, &mut files);
    files.sort();
    let mut hasher = Sha256::new();
    for rel in files {
        let full = dir.join(&rel);
        hasher.update(rel.as_bytes());
        hasher.update([0u8]);
        if fs::symlink_metadata(&full)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
        {
            let target = fs::read_link(&full).unwrap_or_else(|_| PathBuf::new());
            hasher.update(target.to_string_lossy().as_bytes());
        } else if let Ok(bytes) = fs::read(&full) {
            hasher.update(&bytes);
        }
        hasher.update([0u8]);
    }
    let digest = hasher.finalize();
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("sha256:{hex}")
}

/// Every file under `root`, as `/`-joined paths relative to `root`. A
/// symlinked entry is collected but never descended into.
fn collect_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    for raw in read.flatten() {
        let rel = match raw.path().strip_prefix(root) {
            Ok(rel) => rel.to_string_lossy().into_owned(),
            Err(_) => continue,
        };
        let is_symlink = raw.file_type().map(|t| t.is_symlink()).unwrap_or(false);
        if is_symlink {
            out.push(rel);
            continue;
        }
        if raw.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            collect_files(root, &raw.path(), out);
        } else {
            out.push(rel);
        }
    }
}
