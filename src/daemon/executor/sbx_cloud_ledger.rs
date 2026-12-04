//! The ledger of the cloud sandbox names **this daemon** minted, at
//! `var_run_dir()/sbx-cloud-sandboxes`, one name per line. Cloud sandbox
//! names are account-wide — a daemon on another machine signed in to the
//! same Docker account mints `de-cloud-*` names too — so a sweep may touch
//! only the names this daemon recorded, never every `de-cloud-*` the
//! listing shows. Ledger I/O never fails a caller: an error is logged and
//! the operation answers as if it happened.

use std::path::PathBuf;
use std::sync::Mutex;

/// Serialises every ledger read-modify-write, so two concurrent `record`s
/// never lose one another.
static LEDGER_LOCK: Mutex<()> = Mutex::new(());

/// True for a name the ledger records: a daemon cloud sandbox name.
fn is_ledger_name(name: &str) -> bool {
    crate::daemon::executor::sbx::is_cloud_sandbox(name)
}

/// The ledger file: `~/.daemoneye/var/run/sbx-cloud-sandboxes`.
fn ledger_path() -> PathBuf {
    crate::config::var_run_dir().join("sbx-cloud-sandboxes")
}

/// The recorded names, in file order. A missing file is an empty ledger; a
/// line that is not a `de-cloud-*` name is ignored; duplicates are
/// collapsed. An unreadable file logs a warning and answers empty — the
/// sweep's guard (touch only ledger names) then holds, because an empty
/// ledger sweeps nothing.
pub fn names() -> Vec<String> {
    let _guard = crate::util::UnpoisonExt::unwrap_or_log(LEDGER_LOCK.lock());
    read_names()
}

/// [`names`] without the lock, for a caller that already holds it.
fn read_names() -> Vec<String> {
    let path = ledger_path();
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            log::warn!("reading the cloud sandbox ledger {}: {e}", path.display());
            return Vec::new();
        }
    };
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if is_ledger_name(line) && !out.iter().any(|n| n == line) {
            out.push(line.to_string());
        }
    }
    out
}

/// Record `name` in the ledger. Recording a name twice keeps one line; a
/// name that is not a `de-cloud-*` name is never recorded. Returns whether
/// the ledger now holds `name` (false when the write failed) —
/// informational only.
pub fn record(name: &str) -> bool {
    if !is_ledger_name(name) {
        return false;
    }
    let _guard = crate::util::UnpoisonExt::unwrap_or_log(LEDGER_LOCK.lock());
    let mut out = read_names();
    if out.iter().any(|n| n == name) && on_disk_is_clean(&out) {
        return true;
    }
    if !out.iter().any(|n| n == name) {
        out.push(name.to_string());
    }
    write_names(&out)
}

/// Remove `name` from the ledger. Absent is fine and writes nothing.
/// Returns whether the ledger held it.
pub fn forget(name: &str) -> bool {
    let _guard = crate::util::UnpoisonExt::unwrap_or_log(LEDGER_LOCK.lock());
    let mut out = read_names();
    let before = out.len();
    out.retain(|n| n != name);
    if out.len() == before {
        return false;
    }
    write_names(&out);
    true
}

/// Whether the file already holds exactly `names`, one per line (so a
/// repeat record need not rewrite it).
fn on_disk_is_clean(names: &[String]) -> bool {
    std::fs::read_to_string(ledger_path()).is_ok_and(|text| text == render(names))
}

fn render(names: &[String]) -> String {
    names.iter().map(|n| format!("{n}\n")).collect()
}

/// Write `names` atomically: a temp file in the same directory, renamed
/// over the ledger. An error is logged and answers false. The caller holds
/// the lock.
fn write_names(names: &[String]) -> bool {
    let path = ledger_path();
    if let Some(dir) = path.parent()
        && let Err(e) = std::fs::create_dir_all(dir)
    {
        log::warn!(
            "creating {} for the cloud sandbox ledger: {e}",
            dir.display()
        );
        return false;
    }
    let temp = path.with_extension("tmp");
    if let Err(e) = std::fs::write(&temp, render(names)) {
        log::warn!("writing the cloud sandbox ledger {}: {e}", temp.display());
        return false;
    }
    match std::fs::rename(&temp, &path) {
        Ok(()) => true,
        Err(e) => {
            log::warn!("replacing the cloud sandbox ledger {}: {e}", path.display());
            let _ = std::fs::remove_file(&temp);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::var_run_dir;

    #[test]
    fn cloud_ledger_records_forgets_and_ignores_strangers() {
        let (_home, _dir) = crate::test_home();
        let path = var_run_dir().join("sbx-cloud-sandboxes");
        assert!(
            !path.exists(),
            "the file is absent before the first record: {}",
            path.display()
        );

        assert!(names().is_empty(), "a missing file is an empty ledger");

        let a = crate::daemon::executor::sbx::sandbox_name(
            crate::daemon::executor::sbx::SandboxKind::CloudGhost,
            "ledger-a",
        );
        let b = crate::daemon::executor::sbx::sandbox_name(
            crate::daemon::executor::sbx::SandboxKind::CloudGhost,
            "ledger-b",
        );
        assert!(record(&a), "the first record writes the file");
        assert!(names() == vec![a.clone()], "{:?}", names());

        // A foreign line in the file is ignored on read.
        std::fs::write(&path, format!("{a}\nde-ghost-not-cloud\nnonsense\n{b}\n"))
            .unwrap_or_else(|e| panic!("seeding the ledger: {e}"));
        assert_eq!(names(), vec![a.clone(), b.clone()], "{:?}", names());

        // A record rewrites the file, dropping the stranger lines.
        assert!(record(&a), "a duplicate record keeps one line");
        assert_eq!(names(), vec![a.clone(), b.clone()], "{:?}", names());
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading: {e}"));
        assert!(
            !text.contains("de-ghost-not-cloud") && !text.contains("nonsense"),
            "the strangers are dropped on write: {text:?}"
        );

        assert!(forget(&a), "forgetting a recorded name reports it");
        assert_eq!(names(), vec![b.clone()], "{:?}", names());
        assert!(!forget(&a), "forgetting an absent name is fine");
        assert_eq!(names(), vec![b.clone()], "{:?}", names());
    }

    #[test]
    fn cloud_ledger_serialises_concurrent_records() {
        let (_home, _dir) = crate::test_home();
        let a = crate::daemon::executor::sbx::sandbox_name(
            crate::daemon::executor::sbx::SandboxKind::CloudGhost,
            "ledger-race",
        );
        let path = var_run_dir().join("sbx-cloud-sandboxes");
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let a = a.clone();
                std::thread::spawn(move || {
                    if i % 2 == 0 {
                        record(&a);
                    } else {
                        record(&format!("{a}-x{i}"));
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().expect("the record thread");
        }
        let got = names();
        assert_eq!(got.len(), 5, "no record was lost: {got:?}");
        assert!(got.contains(&a), "{got:?}");
        assert_eq!(
            std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("reading: {e}"))
                .lines()
                .count(),
            5,
            "the file holds one line per name"
        );
    }
}
