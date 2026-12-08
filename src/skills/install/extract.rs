//! Archive extraction into the quarantine: zip (and `.skill`, which is a
//! zip) and gzip-compressed tar. The entries are iterated here — neither
//! crate's own whole-archive helper is ever called — so every entry is
//! judged by its **raw** name:
//!
//! - an absolute name, a `\`, or a `..` component refuses the whole
//!   archive, as do an encrypted entry, a duplicate path, an unsupported
//!   tar entry type, a corrupt archive and a cap overrun;
//! - symlinks, hard links, devices and FIFOs are recorded as offenders
//!   (as `fetch_local` records them) and never written;
//! - regular files are written `create_new`, their mode masked to
//!   `0o777` with owner read and write added; directories are `0o755`.
//!
//! The caps count what is actually written: each entry is read through a
//! `take(remaining + 1)` limit, so a header that lies about its size
//! cannot get past the byte cap. On a refusal the partial tree is left
//! for the caller's `QuarantineDir` to drop; nothing is written outside
//! `to`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use super::{FetchOutcome, MAX_FILES, MAX_TOTAL_BYTES, Outcome, Refusal};

/// The archive formats a skill may come in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    /// `.zip` and `.skill`.
    Zip,
    /// `.tar.gz` and `.tgz`.
    TarGz,
}

impl ArchiveKind {
    /// The kind a file name's suffix names, ignoring case; `None` for any
    /// other name.
    pub fn from_name(name: &str) -> Option<ArchiveKind> {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".zip") || lower.ends_with(".skill") {
            Some(ArchiveKind::Zip)
        } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            Some(ArchiveKind::TarGz)
        } else {
            None
        }
    }

    fn word(self) -> &'static str {
        match self {
            ArchiveKind::Zip => "zip",
            ArchiveKind::TarGz => "tar.gz",
        }
    }
}

/// The limits on what one archive may write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    pub files: usize,
    pub bytes: u64,
}

impl Caps {
    /// The production caps: the same as a local copy's.
    pub const DEFAULT: Caps = Caps {
        files: MAX_FILES,
        bytes: MAX_TOTAL_BYTES,
    };
}

/// Extract `archive` into the existing directory `to`.
pub fn extract_archive(
    archive: &Path,
    kind: ArchiveKind,
    to: &Path,
    caps: Caps,
) -> Outcome<FetchOutcome> {
    let file = fs::File::open(archive).map_err(|e| {
        Refusal(format!(
            "the archive {} could not be read: {e}",
            archive.display()
        ))
    })?;
    let mut sink = Sink::new(to, caps);
    match kind {
        ArchiveKind::Zip => extract_zip(file, &mut sink)?,
        ArchiveKind::TarGz => extract_tar_gz(file, &mut sink)?,
    }
    sink.outcome.offenders.sort();
    Ok(sink.outcome)
}

fn unreadable(kind: ArchiveKind, e: impl std::fmt::Display) -> Refusal {
    Refusal(format!(
        "the {} archive could not be read: {e}",
        kind.word()
    ))
}

fn extract_zip(file: fs::File, sink: &mut Sink) -> Outcome<()> {
    let mut archive = zip::ZipArchive::new(io::BufReader::new(file))
        .map_err(|e| unreadable(ArchiveKind::Zip, e))?;
    if archive.len() > sink.caps.files {
        return Err(Refusal(format!(
            "the archive holds {} entries, over the cap of {} files",
            archive.len(),
            sink.caps.files
        )));
    }
    for index in 0..archive.len() {
        let mut entry = match archive.by_index(index) {
            Ok(entry) => entry,
            Err(zip::result::ZipError::UnsupportedArchive(message))
                if message.to_ascii_lowercase().contains("password") =>
            {
                return Err(Refusal(format!(
                    "the archive holds an encrypted (password-protected) entry; it is refused: {message}"
                )));
            }
            Err(e) => return Err(unreadable(ArchiveKind::Zip, e)),
        };
        let name = entry
            .name()
            .map_err(|e| unreadable(ArchiveKind::Zip, e))?
            .into_owned();
        if entry.encrypted() {
            return Err(Refusal(format!(
                "the archive entry {name:?} is encrypted (password-protected); the archive is refused"
            )));
        }
        let rel = checked_rel(&name)?;
        if entry.is_symlink() {
            sink.offender(&rel);
        } else if entry.is_dir() {
            sink.dir(&rel)?;
        } else if entry.is_file() {
            let mode = entry.unix_mode().unwrap_or(0o644);
            if mode & 0o170000 != 0 && mode & 0o170000 != 0o100000 {
                // A unix file type other than a regular file: a device
                // or FIFO stored as a zip entry.
                sink.offender(&rel);
            } else {
                let size = entry.size();
                sink.file(&rel, mode, &mut entry, size)?;
            }
        } else {
            sink.offender(&rel);
        }
    }
    Ok(())
}

fn extract_tar_gz(file: fs::File, sink: &mut Sink) -> Outcome<()> {
    let gz = flate2::read::GzDecoder::new(io::BufReader::new(file));
    let mut archive = tar::Archive::new(gz);
    let entries = archive
        .entries()
        .map_err(|e| unreadable(ArchiveKind::TarGz, e))?;
    for entry in entries {
        let mut entry = entry.map_err(|e| unreadable(ArchiveKind::TarGz, e))?;
        let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let kind = entry.header().entry_type();
        if kind.is_pax_global_extensions() {
            continue;
        }
        let rel = checked_rel(&name)?;
        let mode = entry.header().mode().unwrap_or(0o644);
        let size = entry.header().size().unwrap_or(0);
        match kind {
            tar::EntryType::Regular | tar::EntryType::Continuous => {
                sink.file(&rel, mode, &mut entry, size)?;
            }
            tar::EntryType::Directory => sink.dir(&rel)?,
            tar::EntryType::Symlink
            | tar::EntryType::Link
            | tar::EntryType::Char
            | tar::EntryType::Block
            | tar::EntryType::Fifo => sink.offender(&rel),
            other => {
                return Err(Refusal(format!(
                    "the archive entry {name:?} has an unsupported type ({other:?}); the archive is refused"
                )));
            }
        }
    }
    Ok(())
}

/// The entry's relative path, judged on its raw name: refused when it is
/// absolute, holds a `\`, has a `..` component, or names nothing. `.`
/// components and a trailing `/` are dropped.
fn checked_rel(name: &str) -> Outcome<String> {
    let refuse = |why: &str| {
        Err(Refusal(format!(
            "the archive entry {name:?} {why}; the archive is refused"
        )))
    };
    if name.starts_with('/') {
        return refuse("is an absolute path");
    }
    if name.contains('\\') {
        return refuse("holds a backslash");
    }
    if name.contains('\0') {
        return refuse("holds a NUL byte");
    }
    let mut parts = Vec::new();
    for part in name.split('/') {
        match part {
            "" | "." => {}
            ".." => return refuse("has a `..` component"),
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return refuse("names no path");
    }
    Ok(parts.join("/"))
}

/// What the extraction has written so far, and the limits it writes
/// under.
struct Sink {
    root: PathBuf,
    caps: Caps,
    outcome: FetchOutcome,
    /// Every path seen, file or directory, so a duplicate or a
    /// file/directory clash refuses.
    seen: BTreeMap<String, bool>,
}

impl Sink {
    fn new(root: &Path, caps: Caps) -> Self {
        Sink {
            root: root.to_path_buf(),
            caps,
            outcome: FetchOutcome::default(),
            seen: BTreeMap::new(),
        }
    }

    fn offender(&mut self, rel: &str) {
        self.outcome.offenders.push(rel.to_string());
    }

    /// Record `rel` as a file (`is_dir` false) or directory, refusing a
    /// duplicate file or a path whose parent was a file.
    fn claim(&mut self, rel: &str, is_dir: bool) -> Outcome<()> {
        let parts: Vec<&str> = rel.split('/').collect();
        let mut prefix = String::new();
        for part in &parts[..parts.len() - 1] {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            if self.seen.get(&prefix) == Some(&false) {
                return Err(Refusal(format!(
                    "the archive entry {rel:?} sits under the file {prefix:?}; the archive is refused"
                )));
            }
            self.seen.insert(prefix.clone(), true);
        }
        match self.seen.get(rel) {
            Some(true) if is_dir => Ok(()),
            Some(_) => Err(Refusal(format!(
                "the archive holds {rel:?} twice; the archive is refused"
            ))),
            None => {
                self.seen.insert(rel.to_string(), is_dir);
                Ok(())
            }
        }
    }

    fn dir(&mut self, rel: &str) -> Outcome<()> {
        self.claim(rel, true)?;
        self.mkdirs(&self.root.join(rel))
    }

    fn mkdirs(&self, dir: &Path) -> Outcome<()> {
        fs::create_dir_all(dir).map_err(|e| {
            Refusal(format!(
                "the directory {} could not be created: {e}",
                dir.display()
            ))
        })?;
        let mut cur = dir;
        while cur != self.root {
            let _ = fs::set_permissions(cur, fs::Permissions::from_mode(0o755));
            match cur.parent() {
                Some(parent) => cur = parent,
                None => break,
            }
        }
        Ok(())
    }

    /// Write one regular file of `declared` bytes, reading at most one
    /// byte past what the byte cap still allows.
    fn file(&mut self, rel: &str, mode: u32, data: &mut dyn Read, declared: u64) -> Outcome<()> {
        self.claim(rel, false)?;
        if self.outcome.files >= self.caps.files {
            return Err(Refusal(format!(
                "the archive holds more than {} files; it is refused",
                self.caps.files
            )));
        }
        let remaining = self.caps.bytes.saturating_sub(self.outcome.bytes);
        if declared > remaining {
            return Err(over_bytes(self.caps.bytes));
        }
        let dst = self.root.join(rel);
        if let Some(parent) = dst.parent() {
            self.mkdirs(parent)?;
        }
        let mode = (mode & 0o777) | 0o600;
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&dst)
            .map_err(|e| {
                Refusal(format!(
                    "the archive entry {rel:?} could not be written: {e}"
                ))
            })?;
        let written = io::copy(&mut data.take(remaining + 1), &mut out)
            .map_err(|e| Refusal(format!("the archive entry {rel:?} could not be read: {e}")))?;
        if written > remaining {
            return Err(over_bytes(self.caps.bytes));
        }
        out.flush().map_err(|e| {
            Refusal(format!(
                "the archive entry {rel:?} could not be written: {e}"
            ))
        })?;
        // `mode` on open is filtered by the umask; set it exactly.
        let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(mode));
        self.outcome.files += 1;
        self.outcome.bytes += written;
        Ok(())
    }
}

fn over_bytes(cap: u64) -> Refusal {
    Refusal(format!(
        "the archive holds more than {cap} bytes once extracted; it is refused"
    ))
}

#[cfg(test)]
#[path = "extract_tests.rs"]
mod tests;
