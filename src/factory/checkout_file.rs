//! Files of a checkout that a role can change, read and written so that no
//! link, pipe or endless file leads out of it. The role's own file tools and
//! the driver share these.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::util::{Unreadable, read_inside};

/// A local `read_file` never reads more than this many bytes: a file over the
/// cap is refused, pointed at `run_terminal_command`.
const READ_CAP_BYTES: u64 = 8 * 1024 * 1024;

/// What a role does about a file over the cap. It is of no use to a person.
const READ_ADVICE: &str = "; use run_terminal_command to inspect it.";

/// A resolved path: where it lands below the checkout's canonical form, how it
/// is named in results (relative to `root`), and that canonical form. Every
/// check compares against `canon`, whichever form the call used.
pub(super) struct Resolved {
    pub(super) joined: PathBuf,
    pub(super) display: String,
    pub(super) canon: PathBuf,
}

/// The bytes of a file a call reads from: inside the checkout once its
/// symlinks are followed, a regular file (checked before it is opened, so a
/// FIFO cannot block), and within the read cap.
pub(super) fn read_source(path: &Resolved) -> Result<Vec<u8>, String> {
    let name = &path.display;
    read_inside(&path.canon, &path.joined, READ_CAP_BYTES).map_err(|e| match e {
        Unreadable::Io(e) => format!("Error: cannot read {name}: {e}"),
        Unreadable::Outside => format!("Error: {name} resolves outside the checkout."),
        Unreadable::NotRegular => format!("Error: {name} is not a regular file."),
        Unreadable::TooBig => format!("Error: {name} is over the 8 MiB read cap{READ_ADVICE}"),
    })
}

/// The text of a file of the checkout that a role could have changed, under
/// the rules of the role's own `read_file`.
pub fn read_checkout_file(root: &Path, path: &Path) -> Result<String, String> {
    let canon = std::fs::canonicalize(root)
        .map_err(|e| format!("cannot open the checkout {}: {e}", root.display()))?;
    let bytes = read_source(&Resolved {
        joined: canon.join(path),
        canon,
        display: path.display().to_string(),
    })
    .map_err(|e| {
        let e = e.trim_start_matches("Error: ");
        e.strip_suffix(READ_ADVICE).unwrap_or(e).to_string()
    })?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Adds `text` to a file of the checkout. A role could have put a link in
/// the way, so only a plain file at its own place is written.
pub fn append_checkout_file(root: &Path, path: &Path, text: &str) -> Result<(), String> {
    check_plain_file(root, path)?;
    let real = root.join(path);
    let mut bytes =
        std::fs::read(&real).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    bytes.extend_from_slice(text.as_bytes());
    put(&real, path, &bytes)
}

/// Gives a plain file of the checkout another text.
pub fn write_checkout_file(root: &Path, path: &Path, text: &str) -> Result<(), String> {
    check_plain_file(root, path)?;
    put(&root.join(path), path, text.as_bytes())
}

fn put(real: &Path, path: &Path, bytes: &[u8]) -> Result<(), String> {
    replace_file(real, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// An error unless `path` is a regular file of the checkout with no link on
/// the way to it.
pub fn check_plain_file(root: &Path, path: &Path) -> Result<(), String> {
    let name = path.display();
    let cannot = |e: std::io::Error| format!("cannot read {name}: {e}");
    let here = std::fs::canonicalize(root).map_err(cannot)?.join(path);
    let plain = std::fs::canonicalize(&here).map_err(cannot)? == here && here.is_file();
    if plain {
        Ok(())
    } else {
        Err(format!("{name} is not a plain file at its own place"))
    }
}

/// Writes a file that must not exist yet. Nothing at `path`, a symlink
/// included, is opened.
pub(super) fn write_new(path: &Path, content: &[u8]) -> std::io::Result<()> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?
        .write_all(content)
}

/// Replaces a file through a new temp file beside it, keeping its mode. Not
/// `config::atomic_write`: its temp name can be guessed, and a symlink of
/// that name in the checkout would be written through.
pub(super) fn replace_file(path: &Path, content: &[u8]) -> std::io::Result<()> {
    let mode = std::fs::metadata(path)?.permissions();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = path.with_file_name(format!(".{name}.{}.de_tmp", uuid::Uuid::new_v4()));
    let done = write_new(&tmp, content)
        .and_then(|()| std::fs::set_permissions(&tmp, mode))
        .and_then(|()| std::fs::rename(&tmp, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}
