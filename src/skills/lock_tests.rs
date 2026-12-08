//! Tests for `src/skills/lock.rs`: the lock file's serde shape, its read
//! behaviour (missing / unreadable / wrong version), and the one
//! read-modify-write with its `flock`, atomic rename and `0600` mode.

use std::os::unix::fs::PermissionsExt;

use super::lock::{
    LockEntry, LockFile, LockSource, LockSourceKind, LockStatus, Origin, lock_update, read_lock,
};
use crate::config::diagnostic::Severity;

/// Hold the test-HOME guard and build a skills root in a temp dir.
struct Root {
    _guard: crate::TestHomeGuard,
    dir: tempfile::TempDir,
}

impl Root {
    fn new() -> Self {
        let guard = crate::test_home_guard();
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("skills")).expect("skills dir");
        Root { _guard: guard, dir }
    }

    fn root(&self) -> std::path::PathBuf {
        self.dir.path().join("skills")
    }
}

fn entry(hash: &str) -> LockEntry {
    LockEntry {
        source: Some(LockSource {
            kind: LockSourceKind::Git,
            spec: "anthropics/skills".to_string(),
        }),
        commit: None,
        sha256: None,
        content_hash: hash.to_string(),
        installed_at: "2026-12-08T00:00:00Z".to_string(),
        origin: Origin::Installed,
        audit_warnings: Vec::new(),
    }
}

// serde shape -------------------------------------------------------------

#[test]
fn lock_file_serialises_the_pinned_shape() {
    let mut file = LockFile::new();
    file.skills.insert("pdf".to_string(), entry("sha256:ab"));
    let json = serde_json::to_string(&file).expect("serialise");
    assert!(
        json.contains("\"version\":1"),
        "the version literal is pinned: {json}"
    );
    assert!(
        json.contains("\"skills\":{\"pdf\""),
        "the skills map is keyed by directory name: {json}"
    );
    assert!(
        json.contains("\"kind\":\"git\""),
        "the source kind is a string enum: {json}"
    );
    assert!(
        json.contains("\"origin\":\"installed\""),
        "the origin is a string enum: {json}"
    );
}

#[test]
fn lock_entry_optional_fields_default() {
    let json = r#"{
        "content_hash": "sha256:ab",
        "installed_at": "2026-12-08T00:00:00Z"
    }"#;
    let e: LockEntry = serde_json::from_str(json).expect("deserialise");
    assert!(e.source.is_none(), "no source is fine");
    assert!(e.commit.is_none(), "no commit is fine");
    assert!(e.sha256.is_none(), "no sha256 is fine");
    assert!(e.audit_warnings.is_empty(), "no audit warnings is fine");
    assert_eq!(e.origin, Origin::Installed, "origin defaults to installed");
}

// read --------------------------------------------------------------------

#[test]
fn lock_missing_reads_empty() {
    let root = Root::new();
    let (file, diagnostics) = read_lock(&root.root());
    assert!(file.skills.is_empty(), "no lock file reads as empty");
    assert_eq!(file.version, 1, "the empty read is version 1");
    assert!(
        diagnostics.is_empty(),
        "a missing lock file is not a diagnostic: {diagnostics:?}"
    );
}

#[test]
fn lock_round_trips() {
    let root = Root::new();
    let mut file = LockFile::new();
    file.skills.insert("pdf".to_string(), entry("sha256:ab"));
    file.skills.insert("mine".to_string(), entry("sha256:cd"));
    let path = root.root().join(".lock.json");
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&file).expect("serialise"),
    )
    .expect("write lock");

    let (read, diagnostics) = read_lock(&root.root());
    assert!(
        diagnostics.is_empty(),
        "round-trip is clean: {diagnostics:?}"
    );
    assert_eq!(read, file, "the lock reads back what was written");
}

#[test]
fn lock_with_an_unknown_version_is_an_error() {
    let root = Root::new();
    let path = root.root().join(".lock.json");
    std::fs::write(
        &path,
        r#"{"version": 2, "skills": {"pdf": {"content_hash": "sha256:ab", "installed_at": "2026-12-08T00:00:00Z"}}}"#,
    )
    .expect("write lock");

    let (file, diagnostics) = read_lock(&root.root());
    assert!(
        file.skills.is_empty(),
        "an unknown version carries no entries"
    );
    assert_eq!(
        diagnostics.len(),
        1,
        "exactly one diagnostic: {diagnostics:?}"
    );
    assert_eq!(
        diagnostics[0].severity,
        Severity::Error,
        "an unknown version is an Error: {diagnostics:?}"
    );
    assert!(
        diagnostics[0].message.contains("version"),
        "the diagnostic names the problem: {diagnostics:?}"
    );
    assert_eq!(diagnostics[0].file, ".lock.json", "the file is the lock");

    // The file is never rewritten by a read.
    let before = std::fs::read_to_string(&path).expect("read back");
    let (_again, _more) = read_lock(&root.root());
    let after = std::fs::read_to_string(&path).expect("read back");
    assert_eq!(before, after, "reading never rewrites the lock");
}

#[test]
fn an_unparseable_lock_is_an_error_diagnostic() {
    let root = Root::new();
    let path = root.root().join(".lock.json");
    std::fs::write(&path, "{not json").expect("write lock");

    let (file, diagnostics) = read_lock(&root.root());
    assert!(file.skills.is_empty());
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(
        diagnostics[0].severity,
        Severity::Error,
        "unparseable JSON is an Error: {diagnostics:?}"
    );
}

// write -------------------------------------------------------------------

#[test]
fn lock_update_writes_atomically_with_mode_0600() {
    let root = Root::new();
    let root_path = root.root();

    // Seed one entry, then add a second through the read-modify-write.
    let mut seed = LockFile::new();
    seed.skills.insert("pdf".to_string(), entry("sha256:ab"));
    let path = root_path.join(".lock.json");
    std::fs::write(&path, serde_json::to_string(&seed).expect("serialise")).expect("write seed");

    let ((), diagnostics) = lock_update(&root_path, |file: &mut LockFile| {
        file.skills.insert("mine".to_string(), entry("sha256:cd"));
        Ok::<(), super::lock::LockError>(())
    })
    .expect("update");

    assert!(diagnostics.is_empty(), "clean update: {diagnostics:?}");
    let (read, read_diagnostics) = read_lock(&root_path);
    assert!(read_diagnostics.is_empty());
    assert_eq!(read.skills.len(), 2, "both entries survive");
    assert!(read.skills.contains_key("pdf"));
    assert!(read.skills.contains_key("mine"));

    // Mode 0600 on the rewritten file; no temp files left behind.
    let mode = std::fs::metadata(&path)
        .expect("metadata")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "the lock is 0600, got {mode:o}");
    let names: Vec<String> = std::fs::read_dir(&root_path)
        .expect("read dir")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        !names.iter().any(|n| n.ends_with(".tmp")),
        "no temp file left behind: {names:?}"
    );
    assert!(
        names.iter().any(|n| n == ".lock.json.lck"),
        "the lock sidecar stays for reuse: {names:?}"
    );
}

#[test]
fn lock_update_reports_a_failing_change_without_writing() {
    let root = Root::new();
    let root_path = root.root();

    let outcome = lock_update::<(), super::lock::LockError>(&root_path, |_file| {
        Err(super::lock::LockError("refused".into()))
    });
    let Err(super::lock::LockUpdateError::Change(e)) = outcome else {
        panic!("a failing change comes back as a Change error: {outcome:?}");
    };
    assert_eq!(e.0, "refused", "the caller's error comes through");

    let (file, _d) = read_lock(&root_path);
    assert!(
        file.skills.is_empty(),
        "a refused change writes nothing: {}",
        file.skills.len()
    );
}

#[test]
fn lock_update_survives_a_missing_lock_by_starting_empty() {
    let root = Root::new();
    let root_path = root.root();

    let ((), diagnostics) = lock_update(&root_path, |file: &mut LockFile| {
        file.skills.insert("pdf".to_string(), entry("sha256:ab"));
        Ok::<(), super::lock::LockError>(())
    })
    .expect("update on a missing lock");

    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let (read, read_diagnostics) = read_lock(&root_path);
    assert!(read_diagnostics.is_empty());
    assert_eq!(read.skills.len(), 1, "the new entry landed");
}

#[test]
fn the_lock_status_words_are_pinned() {
    assert_eq!(LockStatus::Tracked.render(), "tracked");
    assert_eq!(LockStatus::Modified.render(), "modified");
    assert_eq!(LockStatus::Untracked.render(), "untracked");
    assert_eq!(LockStatus::Missing.render(), "missing");
}

// failed write -------------------------------------------------------------

#[test]
fn a_failed_lock_write_leaves_no_temp_file() {
    let root = Root::new();
    let root_path = root.root();
    // Call the atomic writer directly: `.lock.json` is a directory, so the
    // final rename of the temp file over it fails after the temp file was
    // created. Going through `lock_update` would fail on the read instead
    // (EISDIR) and never reach the writer — the test would prove nothing.
    std::fs::create_dir_all(root_path.join(".lock.json")).expect("lock as dir");
    let mut file = LockFile::new();
    file.skills.insert("pdf".to_string(), entry("sha256:ab"));

    let outcome = super::lock::write_atomically_for_tests(&root_path, &file);
    assert!(outcome.is_err(), "the write fails: {outcome:?}");

    assert!(
        !root_path.join(".lock.json.tmp").exists(),
        "the temp file was removed: {root_path:?}"
    );
    assert!(
        root_path.join(".lock.json").is_dir(),
        "the pre-existing `.lock.json` directory is untouched"
    );
}
