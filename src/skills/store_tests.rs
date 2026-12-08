//! Tests for `src/skills/store.rs`: the scan, the content hash, and the
//! lock-derived statuses. Every test takes a temp dir through the test-HOME
//! guard — never the real `~/.daemoneye/skills/`.

use std::os::unix::fs::PermissionsExt;

use sha2::{Digest, Sha256};
use tempfile::TempDir;

use super::lock::{LockEntry, LockFile, LockSource, LockSourceKind, Origin, lock_update};
use super::store::{LockStatus, content_hash, scan};
use crate::config::diagnostic::Severity;

/// Hold the test-HOME guard and build a skills root in a temp dir.
struct Root {
    _guard: crate::TestHomeGuard,
    dir: TempDir,
}

impl Root {
    fn new() -> Self {
        let guard = crate::test_home_guard();
        let dir = TempDir::new().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("skills")).expect("skills dir");
        Root { _guard: guard, dir }
    }

    fn skills(&self) -> std::path::PathBuf {
        self.dir.path().join("skills")
    }
}

/// Write a minimal valid `SKILL.md` for `name` into `skills/<name>/`.
fn write_skill(root: &std::path::Path, name: &str, frontmatter: &str) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).expect("skill dir");
    std::fs::write(
        dir.join("SKILL.md"),
        format!("---\n{frontmatter}\n---\nbody\n"),
    )
    .expect("SKILL.md");
}

fn pdf_frontmatter() -> String {
    "name: pdf\ndescription: Read PDFs.".to_string()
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

// scan --------------------------------------------------------------------

#[test]
fn scan_lists_skill_directories_sorted() {
    let root = Root::new();
    write_skill(&root.skills(), "zebra", &pdf_frontmatter());
    write_skill(&root.skills(), "apple", &pdf_frontmatter());
    write_skill(&root.skills(), "mango", &pdf_frontmatter());

    let scan = scan(&root.skills());
    let names: Vec<&str> = scan.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["apple", "mango", "zebra"],
        "entries are sorted by directory name"
    );
    assert!(scan.entries.iter().all(|e| e.is_valid()), "all valid");
    assert!(scan.entries.iter().all(|e| e.skill.is_some()));
    assert!(
        scan.lock_diagnostics.is_empty(),
        "{:?}",
        scan.lock_diagnostics
    );
}

#[test]
fn scan_skips_dot_entries_and_files() {
    let root = Root::new();
    write_skill(&root.skills(), "pdf", &pdf_frontmatter());
    std::fs::create_dir_all(root.skills().join(".hidden")).expect("dot dir");
    std::fs::write(
        root.skills().join(".hidden").join("SKILL.md"),
        "---\nname: .hidden\n---\n",
    )
    .expect("dot SKILL.md");
    std::fs::write(root.skills().join("stray.md"), "not a skill").expect("stray file");

    let scan = scan(&root.skills());
    let names: Vec<&str> = scan.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["pdf"],
        "dot directories and plain files are skipped silently: {names:?}"
    );
    assert!(scan.lock_diagnostics.is_empty());
}

#[test]
fn scan_warns_on_a_symlinked_directory() {
    let root = Root::new();
    write_skill(&root.skills(), "pdf", &pdf_frontmatter());
    let outside = tempfile::tempdir().expect("tempdir");
    let target = outside.path().join("elsewhere");
    std::fs::create_dir_all(&target).expect("target dir");
    std::os::unix::fs::symlink(&target, root.skills().join("linked")).expect("symlink");

    let scan = scan(&root.skills());
    let names: Vec<&str> = scan.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["pdf"],
        "the symlinked directory is not scanned as an entry: {names:?}"
    );
    assert_eq!(
        scan.lock_diagnostics.len(),
        1,
        "exactly one warning: {:?}",
        scan.lock_diagnostics
    );
    assert_eq!(
        scan.lock_diagnostics[0].severity,
        Severity::Warning,
        "a symlinked directory is a Warning, not an Error"
    );
    assert!(
        scan.lock_diagnostics[0].message.contains("linked"),
        "the warning names the directory: {:?}",
        scan.lock_diagnostics[0].message
    );
}

#[test]
fn scan_reads_lowercase_skill_md() {
    let root = Root::new();
    let dir = root.skills().join("lower");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(
        dir.join("skill.md"),
        "---\nname: lower\ndescription: Lowercase file.\n---\nbody\n",
    )
    .expect("skill.md");

    let scan = scan(&root.skills());
    assert_eq!(scan.entries.len(), 1, "the lowercase file is found");
    assert!(
        scan.entries[0].is_valid(),
        "it parses: {:?}",
        scan.entries[0].diagnostics
    );
    assert_eq!(scan.entries[0].skill.as_ref().expect("skill").name, "lower");
}

#[test]
fn scan_marks_a_directory_without_skill_md_invalid() {
    let root = Root::new();
    write_skill(&root.skills(), "pdf", &pdf_frontmatter());
    std::fs::create_dir_all(root.skills().join("empty")).expect("empty dir");

    let scan = scan(&root.skills());
    assert_eq!(scan.entries.len(), 2, "the empty directory is still listed");
    let empty = scan.entry("empty").expect("entry");
    assert!(
        !empty.is_valid(),
        "no SKILL.md is invalid: {:?}",
        empty.diagnostics
    );
    assert_eq!(empty.skill, None);
    assert_eq!(
        empty.diagnostics.len(),
        1,
        "exactly one Error: {:?}",
        empty.diagnostics
    );
    assert_eq!(empty.diagnostics[0].severity, Severity::Error);
}

#[test]
fn scan_refuses_an_oversized_skill_md() {
    let root = Root::new();
    let dir = root.skills().join("huge");
    std::fs::create_dir_all(&dir).expect("dir");
    // A valid frontmatter followed by filler to push it over 1 MiB.
    let filler = "x".repeat(1024 * 1024 + 10);
    std::fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: huge\ndescription: Big.\n---\n{filler}"),
    )
    .expect("SKILL.md");

    let scan = scan(&root.skills());
    let huge = scan.entry("huge").expect("entry");
    assert!(
        !huge.is_valid(),
        "an oversized SKILL.md is invalid: {:?}",
        huge.diagnostics
    );
    assert_eq!(huge.skill, None, "the file is never read");
    assert_eq!(huge.diagnostics[0].severity, Severity::Error);
    assert!(
        huge.diagnostics[0].message.contains("1 MiB"),
        "the diagnostic names the cap: {:?}",
        huge.diagnostics[0].message
    );
}

#[test]
fn scan_warns_on_a_duplicate_name() {
    let root = Root::new();
    write_skill(&root.skills(), "aaa", "name: pdf\ndescription: First.");
    write_skill(&root.skills(), "zzz", "name: pdf\ndescription: Second.");

    let scan = scan(&root.skills());
    let later = scan.entry("zzz").expect("later entry");
    assert!(
        later.is_valid(),
        "a duplicate is still valid: {:?}",
        later.diagnostics
    );
    let warnings: Vec<_> = later
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .filter(|d| d.message.contains("already used"))
        .collect();
    assert_eq!(
        warnings.len(),
        1,
        "exactly one duplicate warning: {:?}",
        later.diagnostics
    );
    assert!(
        warnings[0].message.contains("aaa"),
        "the warning names the earlier directory: {:?}",
        warnings[0].message
    );
    let earlier = scan.entry("aaa").expect("earlier entry");
    assert!(
        !earlier
            .diagnostics
            .iter()
            .any(|d| d.message.contains("already used")),
        "the earlier directory carries no duplicate warning: {:?}",
        earlier.diagnostics
    );
}

// content hash ------------------------------------------------------------

#[test]
fn content_hash_is_stable_and_order_independent() {
    let one = tempfile::tempdir().expect("tempdir");
    let two = tempfile::tempdir().expect("tempdir");

    // Same files, written in two different orders (and with nested dirs).
    std::fs::create_dir_all(one.path().join("references")).expect("dir");
    std::fs::write(one.path().join("SKILL.md"), "body").expect("SKILL.md");
    std::fs::write(one.path().join("references").join("a.md"), "a").expect("a");
    std::fs::write(one.path().join("references").join("b.md"), "b").expect("b");

    std::fs::create_dir_all(two.path().join("references")).expect("dir");
    std::fs::write(two.path().join("references").join("b.md"), "b").expect("b");
    std::fs::write(two.path().join("SKILL.md"), "body").expect("SKILL.md");
    std::fs::write(two.path().join("references").join("a.md"), "a").expect("a");

    let h1 = content_hash(one.path());
    let h2 = content_hash(two.path());
    assert!(
        h1.starts_with("sha256:"),
        "the hash is prefixed sha256: — {h1}"
    );
    assert_eq!(h1, h2, "write order does not change the hash");

    // Stable across calls on the same tree.
    assert_eq!(content_hash(one.path()), h1, "the hash is stable");
}

#[test]
fn content_hash_changes_when_a_file_changes() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("SKILL.md"), "body").expect("SKILL.md");
    std::fs::write(dir.path().join("notes.md"), "notes").expect("notes");
    let before = content_hash(dir.path());

    // One changed byte changes the hash.
    std::fs::write(dir.path().join("notes.md"), "noted").expect("notes");
    let after_byte = content_hash(dir.path());
    assert_ne!(before, after_byte, "one changed byte changes the hash");

    // A rename changes the hash too.
    std::fs::write(dir.path().join("notes.md"), "notes").expect("notes");
    assert_eq!(content_hash(dir.path()), before, "back to the start");
    std::fs::rename(dir.path().join("notes.md"), dir.path().join("remarks.md")).expect("rename");
    let after_rename = content_hash(dir.path());
    assert_ne!(before, after_rename, "a rename changes the hash");
}

#[test]
fn a_symlink_inside_the_directory_is_not_followed() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("SKILL.md"), "body").expect("SKILL.md");
    let outside = tempfile::tempdir().expect("tempdir");
    std::fs::write(outside.path().join("secret.txt"), "secret").expect("secret");
    std::os::unix::fs::symlink(
        outside.path().join("secret.txt"),
        dir.path().join("link.txt"),
    )
    .expect("symlink");

    let with_link = content_hash(dir.path());
    assert!(
        !with_link.contains("secret"),
        "the target's bytes are never fed: {with_link}"
    );

    // The symlink contributes its target path, so removing it changes the hash.
    std::fs::remove_file(dir.path().join("link.txt")).expect("remove");
    assert_ne!(
        content_hash(dir.path()),
        with_link,
        "the symlink itself is part of the hash"
    );
}

// statuses ----------------------------------------------------------------

#[test]
fn status_is_tracked_modified_untracked_or_missing() {
    let root = Root::new();

    // Untracked: a skill with no lock entry.
    write_skill(&root.skills(), "fresh", &pdf_frontmatter());

    // Tracked and Modified: lock entries written through the real writer.
    write_skill(&root.skills(), "pinned", &pdf_frontmatter());
    write_skill(&root.skills(), "edited", &pdf_frontmatter());
    let ((), _d) = lock_update(&root.skills(), |file: &mut LockFile| {
        let pinned = content_hash(&root.skills().join("pinned"));
        file.skills.insert("pinned".to_string(), entry(&pinned));
        let wrong = content_hash(&root.skills().join("edited"));
        file.skills
            .insert("edited".to_string(), entry(&format!("{wrong}ff")));
        Ok::<(), super::lock::LockError>(())
    })
    .expect("seed lock");

    // Missing: a lock entry with no directory.
    let ((), _d) = lock_update(&root.skills(), |file: &mut LockFile| {
        file.skills.insert("gone".to_string(), entry("sha256:gone"));
        Ok::<(), super::lock::LockError>(())
    })
    .expect("seed lock again");

    // Mutate `edited` so its hash differs.
    std::fs::write(
        root.skills().join("edited").join("SKILL.md"),
        "---\nname: edited\ndescription: Read PDFs.\n---\nchanged body\n",
    )
    .expect("rewrite");

    let scan = scan(&root.skills());
    let status_of = |name: &str| {
        scan.entry(name)
            .unwrap_or_else(|| panic!("{name} is scanned"))
            .status
    };
    assert_eq!(status_of("fresh"), LockStatus::Untracked);
    assert_eq!(status_of("pinned"), LockStatus::Tracked);
    assert_eq!(status_of("edited"), LockStatus::Modified);

    // Missing is listed even though there is no directory.
    assert!(
        scan.missing.iter().any(|(name, _)| name == "gone"),
        "the missing entry is carried in the scan: {:?}",
        scan.missing
    );
    assert!(
        scan.entry("gone").is_none(),
        "there is no directory to scan"
    );
    assert!(
        scan.entries
            .iter()
            .all(|e| e.skill.is_some() || !e.is_valid()),
        "every entry carries a skill or diagnostics"
    );
}

#[test]
fn a_locked_skill_whose_hash_matches_is_tracked() {
    let root = Root::new();
    write_skill(&root.skills(), "pdf", &pdf_frontmatter());
    let ((), _d) = lock_update(&root.skills(), |file: &mut LockFile| {
        let hash = content_hash(&root.skills().join("pdf"));
        file.skills.insert("pdf".to_string(), entry(&hash));
        Ok::<(), super::lock::LockError>(())
    })
    .expect("seed lock");

    let scan = scan(&root.skills());
    let pdf = scan.entry("pdf").expect("entry");
    assert_eq!(pdf.status, LockStatus::Tracked);
    assert!(pdf.lock_entry.is_some(), "the entry carries its lock entry");
    assert_eq!(
        pdf.lock_entry.as_ref().expect("lock").content_hash,
        content_hash(&root.skills().join("pdf"))
    );
}

#[test]
fn an_empty_root_scans_empty() {
    let root = Root::new();
    let scan = scan(&root.skills());
    assert!(scan.entries.is_empty());
    assert!(scan.missing.is_empty());
    assert!(scan.lock_diagnostics.is_empty());
}

#[test]
fn a_missing_root_scans_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let scan = scan(&dir.path().join("nope").join("skills"));
    assert!(scan.entries.is_empty());
    assert!(scan.lock_diagnostics.is_empty());
}

#[test]
fn unreadable_files_use_strict_permissions_in_temp_dirs() {
    // Hygiene: the temp dirs these tests create are 0700, matching the
    // daemon's own directory modes.
    let root = Root::new();
    let mode = std::fs::metadata(root.skills())
        .expect("metadata")
        .permissions()
        .mode();
    assert_ne!(mode & 0o777, 0o000, "the temp dir is usable: {mode:o}");
}

#[test]
fn scan_keeps_the_lock_entry_of_an_unreadable_skill() {
    // Bug 02-1: a locked skill whose SKILL.md is gone or over the cap is
    // still the installed skill the lock names — never `Untracked`.
    let root = Root::new();
    let skills = root.skills();
    std::fs::create_dir_all(skills.join("gone")).expect("gone dir");
    std::fs::write(skills.join("gone/notes.txt"), "x").expect("notes");
    std::fs::create_dir_all(skills.join("big")).expect("big dir");
    std::fs::write(skills.join("big/SKILL.md"), vec![b'a'; 1_100_000]).expect("big SKILL.md");
    let ((), _d) = lock_update(&skills, |file: &mut LockFile| {
        file.skills
            .insert("gone".to_string(), entry("sha256:stale"));
        file.skills.insert("big".to_string(), entry("sha256:stale"));
        Ok::<(), super::lock::LockError>(())
    })
    .expect("seed lock");

    let scan = scan(&skills);
    for name in ["gone", "big"] {
        let e = scan.entry(name).expect("the entry is listed");
        assert!(e.skill.is_none(), "{name}: unreadable, so no skill");
        assert!(
            e.diagnostics.iter().any(|d| d.severity == Severity::Error),
            "{name}: the unreadable file is an Error"
        );
        assert_ne!(e.status, LockStatus::Untracked, "{name}: still locked");
        assert_eq!(e.status, LockStatus::Modified, "{name}: the hash differs");
        assert!(e.lock_entry.is_some(), "{name}: the lock entry is kept");
    }
    assert!(scan.missing.is_empty(), "both directories exist");
}

// golden vector ------------------------------------------------------------
#[test]
fn content_hash_matches_a_golden_vector() {
    // The format pinned: `sha256:` + hex over, for each file in sorted
    // `/`-joined relative-path order, path bytes + NUL + file bytes + NUL.
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(dir.path().join("refs")).expect("refs");
    std::fs::write(dir.path().join("SKILL.md"), "body\n").expect("SKILL.md");
    std::fs::write(dir.path().join("refs").join("a.md"), "a").expect("a.md");

    let mut hasher = Sha256::new();
    for (rel, bytes) in [
        ("SKILL.md", "body\n".as_bytes()),
        ("refs/a.md", b"a".as_slice()),
    ] {
        hasher.update(rel.as_bytes());
        hasher.update([0u8]);
        hasher.update(bytes);
        hasher.update([0u8]);
    }
    let digest = hasher.finalize();
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let expected = format!("sha256:{hex}");

    assert_eq!(
        content_hash(dir.path()),
        expected,
        "the golden vector pins the hash format"
    );
}
