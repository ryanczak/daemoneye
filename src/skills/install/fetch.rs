//! Fetch: copy the source tree into the quarantine. Copy, never link.
//! `.git` directories are not copied; symlinks, hard-linked files
//! (`nlink > 1`), devices, FIFOs and sockets are not copied and their
//! relative paths are recorded; copied files keep their mode bits
//! `& 0o777` (setuid, setgid and sticky are dropped). A source over the
//! total-bytes or file-count cap is refused.

use std::fs;
use std::io;
use std::path::Path;

use super::{MAX_FILES, MAX_TOTAL_BYTES, Outcome, Refusal};

/// What one fetch produced: nothing to report, or the relative paths (to
/// the quarantine root) of entries that were not copied.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FetchOutcome {
    /// Relative paths of entries not copied: symlinks, hard links,
    /// devices, FIFOs, sockets.
    pub offenders: Vec<String>,
    /// Files copied.
    pub files: usize,
    /// Bytes copied.
    pub bytes: u64,
}

/// Copy the source tree at `from` into the quarantine directory `to`
/// (`to` must already exist). The cap check runs over the source before
/// anything is copied, so an oversized source never lands in the
/// quarantine at all.
pub fn fetch_local(from: &Path, to: &Path) -> Outcome<FetchOutcome> {
    let stats = measure(from).map_err(|e| Refusal(format!("the source could not be read: {e}")))?;
    if stats.bytes > MAX_TOTAL_BYTES {
        return Err(Refusal(format!(
            "the source is {} bytes; over the 50 MiB cap it is not copied",
            stats.bytes
        )));
    }
    if stats.files > MAX_FILES {
        return Err(Refusal(format!(
            "the source holds {} files; over the 10,000-file cap it is not copied",
            stats.files
        )));
    }
    let mut outcome = FetchOutcome::default();
    copy_tree(from, to, &mut outcome)
        .map_err(|e| Refusal(format!("the source could not be copied: {e}")))?;
    outcome.offenders.sort();
    Ok(outcome)
}

/// Record one not-copied entry, relative to the quarantine root.
fn push_offender(outcome: &mut FetchOutcome, root: &Path, dst: &Path) {
    let rel = dst
        .strip_prefix(root)
        .unwrap_or(dst)
        .to_string_lossy()
        .into_owned();
    outcome.offenders.push(rel);
}

struct SourceStats {
    files: usize,
    bytes: u64,
}

/// Walk the source once for the cap check. Uses `symlink_metadata` /
/// `DirEntry::file_type` — never `metadata` — so a symlinked directory is
/// not descended into.
fn measure(root: &Path) -> io::Result<SourceStats> {
    let mut stats = SourceStats { files: 0, bytes: 0 };
    measure_into(root, &mut stats)?;
    Ok(stats)
}

fn measure_into(dir: &Path, stats: &mut SourceStats) -> io::Result<()> {
    let read = fs::read_dir(dir)?;
    for entry in read {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let name = entry.file_name();
        if file_type.is_dir() {
            // `.git` is never copied; it does not count toward the caps
            // either, so a large checkout's history cannot refuse an
            // install (phase 04b fetches git checkouts here).
            if name == ".git" {
                continue;
            }
            measure_into(&entry.path(), stats)?;
            continue;
        }
        if file_type.is_symlink() {
            stats.files += 1;
            continue;
        }
        stats.files += 1;
        if let Ok(meta) = entry.metadata() {
            stats.bytes += meta.len();
        }
    }
    Ok(())
}

/// Copy `from`'s tree into `to`. `from` itself is not copied as an entry —
/// its *contents* land directly in `to` (the quarantine directory stands
/// in for the source directory). `.git` directories are skipped. Offender
/// paths are recorded relative to the *quarantine root*, so they line up
/// with the discovery scan's paths; the recursion carries that root.
fn copy_tree(from: &Path, to: &Path, outcome: &mut FetchOutcome) -> io::Result<()> {
    copy_tree_rooted(from, to, to, outcome)
}

fn copy_tree_rooted(
    from: &Path,
    to: &Path,
    root: &Path,
    outcome: &mut FetchOutcome,
) -> io::Result<()> {
    let read = fs::read_dir(from)?;
    for entry in read {
        let entry = entry?;
        let name = entry.file_name();
        let file_type = entry.file_type()?;
        let src = entry.path();
        let dst = to.join(&name);

        if file_type.is_dir() {
            if name == ".git" {
                continue;
            }
            fs::create_dir(&dst)?;
            set_mode(&dst, &entry);
            copy_tree_rooted(&src, &dst, root, outcome)?;
            continue;
        }
        if file_type.is_symlink() {
            push_offender(outcome, root, &dst);
            continue;
        }
        if is_special(&src) {
            push_offender(outcome, root, &dst);
            continue;
        }
        let meta = entry.metadata()?;
        if hard_linked(&meta) {
            push_offender(outcome, root, &dst);
            continue;
        }
        fs::copy(&src, &dst)?;
        drop_mode_high_bits(&dst, &meta);
        outcome.files += 1;
        outcome.bytes += meta.len();
    }
    Ok(())
}

/// FIFO, socket or device file.
fn is_special(path: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt;
    match fs::symlink_metadata(path) {
        Ok(m) => {
            let t = m.file_type();
            t.is_fifo() || t.is_socket() || t.is_char_device() || t.is_block_device()
        }
        Err(_) => false,
    }
}

/// `nlink > 1` — a hard-linked file.
fn hard_linked(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.nlink() > 1
}

/// Copy the source mode, dropping setuid/setgid/sticky.
fn drop_mode_high_bits(dst: &Path, meta: &fs::Metadata) {
    use std::os::unix::fs::PermissionsExt;
    let mode = meta.permissions().mode() & 0o777;
    let _ = fs::set_permissions(dst, fs::Permissions::from_mode(mode));
}

/// Directory mode: the source's, masked to `0o777`.
fn set_mode(dst: &Path, entry: &fs::DirEntry) {
    if let Ok(meta) = entry.metadata() {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o777;
        let _ = fs::set_permissions(dst, fs::Permissions::from_mode(mode));
    }
}
