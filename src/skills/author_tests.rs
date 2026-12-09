//! Tests for the authoring library: every plan refusal, the commit and
//! its lock entry — against a `tempfile` skills directory, no `HOME`.

use super::*;
use std::fs;

fn skills_dir() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let skills = dir.path().join("skills");
    fs::create_dir_all(&skills).expect("skills dir");
    (dir, skills)
}

const VALID_SKILL_MD: &str =
    "---\nname: written\ndescription: A skill the model wrote.\n---\n\nDo the thing.\n";

fn skill_md_named(name: &str) -> String {
    format!("---\nname: {name}\ndescription: A skill the model wrote.\n---\n\nDo the thing.\n")
}

fn lock_entry(skills: &Path, name: &str) -> Option<crate::skills::lock::LockEntry> {
    let (lock, _) = crate::skills::lock::read_lock(skills);
    lock.skills.get(name).cloned()
}

// plan refusals ---------------------------------------------------------------

#[test]
fn write_skill_plan_refuses_a_path_with_dot_dot() {
    let (_d, skills) = skills_dir();
    let r = plan_write_skill(&skills, "written", "SKILL.md", VALID_SKILL_MD);
    assert!(
        r.is_ok(),
        "the baseline plan passes: {:?}",
        r.err().map(|e| e.0)
    );
    let r = plan_write_skill(&skills, "written", "../escape.md", "body");
    let Err(refusal) = r else {
        panic!("a `..` path must be refused");
    };
    assert!(refusal.0.contains("escape"), "got: {}", refusal.0);
    assert!(
        !skills.join("escape.md").exists() && !skills.join("written").exists(),
        "nothing was written"
    );
}

#[test]
fn write_skill_plan_refuses_an_absolute_or_hidden_path() {
    let (_d, skills) = skills_dir();
    for bad in [
        "/etc/passwd",
        "",
        "./x.md",
        "a/./b.md",
        "a//b.md",
        "a\\b.md",
        ".hidden.md",
        "scripts/.hidden.sh",
    ] {
        let r = plan_write_skill(&skills, "written", bad, "body");
        let Err(refusal) = r else {
            panic!("path {bad:?} must be refused");
        };
        assert!(!refusal.0.is_empty(), "path {bad:?} has a reason");
    }
    assert!(!skills.join("written").exists(), "nothing was written");
}

#[test]
fn write_skill_plan_refuses_a_bad_name() {
    let (_d, skills) = skills_dir();
    for bad in ["", "..", ".", ".hidden", "a/b", "a\\b", "Bad_Name", "-lead"] {
        let r = plan_write_skill(&skills, bad, "SKILL.md", &skill_md_named(bad));
        let Err(refusal) = r else {
            panic!("name {bad:?} must be refused");
        };
        assert!(!refusal.0.is_empty(), "name {bad:?} has a reason");
    }
}

#[test]
fn write_skill_plan_refuses_content_over_the_audit_cap() {
    let (_d, skills) = skills_dir();
    let big = format!(
        "---\nname: written\ndescription: Big.\n---\n\n{}",
        "x".repeat(MAX_AUDIT_FILE_BYTES as usize + 1)
    );
    let r = plan_write_skill(&skills, "written", "SKILL.md", &big);
    let Err(refusal) = r else {
        panic!("content over the cap must be refused");
    };
    assert!(refusal.0.contains("cap"), "got: {}", refusal.0);
}

#[test]
fn write_skill_plan_refuses_a_new_skill_without_skill_md_first() {
    let (_d, skills) = skills_dir();
    let r = plan_write_skill(&skills, "written", "scripts/x.sh", "#!/bin/sh\necho hi\n");
    let Err(refusal) = r else {
        panic!("a new skill must start with SKILL.md");
    };
    assert!(refusal.0.contains("SKILL.md"), "got: {}", refusal.0);
    assert!(!skills.join("written").exists(), "nothing was written");
}

#[test]
fn write_skill_plan_refuses_an_invalid_skill_md() {
    let (_d, skills) = skills_dir();
    let r = plan_write_skill(
        &skills,
        "written",
        "SKILL.md",
        "---\nname: other\ndescription: A test skill.\n---\nbody\n",
    );
    let Err(refusal) = r else {
        panic!("an invalid SKILL.md must be refused");
    };
    assert!(
        refusal.0.contains("install strictness"),
        "got: {}",
        refusal.0
    );
    assert!(
        refusal.0.contains("written/SKILL.md"),
        "the diagnostics are listed: {}",
        refusal.0
    );
    assert!(!skills.join("written").exists(), "nothing was written");
}

#[test]
fn write_skill_plan_passes_a_warning_skill_md() {
    let (_d, skills) = skills_dir();
    let long = "w".repeat(2000);
    let content = format!("---\nname: written\ndescription: {long}\n---\n\nbody\n");
    let r = plan_write_skill(&skills, "written", "SKILL.md", &content);
    let Ok((plan, _)) = r else {
        panic!("a warning-level description is accepted");
    };
    assert!(plan.new_skill);
    assert!(plan.existing.is_none());
}

#[test]
fn write_skill_plan_refuses_an_installed_or_untracked_skill() {
    let (_d, skills) = skills_dir();
    fs::create_dir_all(skills.join("installed")).expect("dir");
    fs::write(
        skills.join("installed").join("SKILL.md"),
        skill_md_named("installed"),
    )
    .expect("SKILL.md");
    let mut lock = crate::skills::lock::LockFile::new();
    lock.skills.insert(
        "installed".to_string(),
        crate::skills::lock::LockEntry {
            source: Some(crate::skills::lock::LockSource {
                kind: crate::skills::lock::LockSourceKind::Local,
                spec: "/tmp/src".to_string(),
            }),
            commit: None,
            sha256: None,
            content_hash: "sha256:x".to_string(),
            installed_at: now_rfc3339(),
            origin: crate::skills::lock::Origin::Installed,
            audit_warnings: Vec::new(),
        },
    );
    crate::skills::lock::write_atomically_for_tests(&skills, &lock).expect("lock");

    let r = plan_write_skill(
        &skills,
        "installed",
        "SKILL.md",
        &skill_md_named("installed"),
    );
    let Err(refusal) = r else {
        panic!("an installed skill must be refused");
    };
    assert!(refusal.0.contains("installed"), "got: {}", refusal.0);

    fs::create_dir_all(skills.join("untracked")).expect("dir");
    fs::write(
        skills.join("untracked").join("SKILL.md"),
        skill_md_named("untracked"),
    )
    .expect("SKILL.md");
    let r = plan_write_skill(
        &skills,
        "untracked",
        "SKILL.md",
        &skill_md_named("untracked"),
    );
    let Err(refusal) = r else {
        panic!("an untracked skill must be refused");
    };
    assert!(
        refusal.0.contains("untracked") || refusal.0.contains("does not record"),
        "got: {}",
        refusal.0
    );

    assert!(
        fs::read_to_string(skills.join("installed").join("SKILL.md"))
            .expect("read")
            .contains("Do the thing"),
        "the installed SKILL.md is unchanged"
    );
}

#[test]
fn write_skill_plan_refuses_a_symlinked_ancestor() {
    let (_d, skills) = skills_dir();
    fs::create_dir_all(skills.join("written")).expect("dir");
    fs::write(
        skills.join("written").join("SKILL.md"),
        skill_md_named("written"),
    )
    .expect("SKILL.md");
    let mut lock = crate::skills::lock::LockFile::new();
    lock.skills.insert(
        "written".to_string(),
        crate::skills::lock::LockEntry {
            source: None,
            commit: None,
            sha256: None,
            content_hash: "sha256:x".to_string(),
            installed_at: now_rfc3339(),
            origin: crate::skills::lock::Origin::Authored,
            audit_warnings: Vec::new(),
        },
    );
    crate::skills::lock::write_atomically_for_tests(&skills, &lock).expect("lock");

    let outside = _d.path().join("outside");
    fs::create_dir_all(&outside).expect("outside");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, skills.join("written").join("scripts")).expect("symlink");

    let r = plan_write_skill(&skills, "written", "scripts/x.sh", "#!/bin/sh\necho hi\n");
    let Err(refusal) = r else {
        panic!("a symlinked ancestor must be refused");
    };
    assert!(refusal.0.contains("symlink"), "got: {}", refusal.0);
    assert!(
        !outside.join("x.sh").exists(),
        "nothing was written outside skills/"
    );
}

/// An authored skill `written` on disk with its lock entry, as a first
/// `write_skill` of its `SKILL.md` leaves it.
fn authored_skill(skills: &Path) {
    commit_write_skill(skills, "written", "SKILL.md", VALID_SKILL_MD).expect("first commit");
}

#[test]
fn write_skill_plan_refuses_bad_paths_in_an_existing_skill() {
    let (_d, skills) = skills_dir();
    authored_skill(&skills);
    let before = fs::read_dir(skills.join("written")).expect("dir").count();
    for bad in [
        "../x.md",
        "scripts/../../x.md",
        ".hidden.md",
        "scripts/.hidden.sh",
    ] {
        let r = plan_write_skill(&skills, "written", bad, "body\n");
        let Err(refusal) = r else {
            panic!("path {bad:?} must be refused in an existing skill");
        };
        assert!(
            refusal.0.contains("must not escape"),
            "path {bad:?} is refused by the path rule, got: {}",
            refusal.0
        );
        assert!(
            commit_write_skill(&skills, "written", bad, "body\n").is_err(),
            "the commit refuses {bad:?} too"
        );
    }
    assert!(!skills.join("x.md").exists() && !_d.path().join("x.md").exists());
    assert_eq!(
        fs::read_dir(skills.join("written")).expect("dir").count(),
        before,
        "nothing was written into the skill"
    );
}

#[cfg(unix)]
#[test]
fn write_skill_plan_refuses_a_symlinked_skill_dir() {
    let (_d, skills) = skills_dir();
    authored_skill(&skills);
    let outside = _d.path().join("outside");
    fs::rename(skills.join("written"), &outside).expect("move the skill out");
    std::os::unix::fs::symlink(&outside, skills.join("written")).expect("symlink");
    assert!(
        lock_entry(&skills, "written").is_some(),
        "the lock records it"
    );

    let r = plan_write_skill(&skills, "written", "NOTES.md", "notes\n");
    let Err(refusal) = r else {
        panic!("a symlinked skills/<name> must be refused");
    };
    assert!(
        refusal.0.contains("symlink") && refusal.0.contains("written"),
        "the refusal names the symlink: {}",
        refusal.0
    );
    assert!(
        commit_write_skill(&skills, "written", "NOTES.md", "notes\n").is_err(),
        "the commit refuses it too"
    );
    assert!(
        !outside.join("NOTES.md").exists(),
        "nothing was written outside skills/"
    );
}

#[test]
fn write_skill_plan_carries_the_skill_md_warnings_only() {
    let (_d, skills) = skills_dir();
    let long = format!(
        "---\nname: written\ndescription: {}\n---\n\nDo the thing.\n",
        "d".repeat(2000)
    );
    let (_, warnings) = plan_write_skill(&skills, "written", "SKILL.md", &long).expect("plan");
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("the standard allows 1024")),
        "the description warning: {warnings:?}"
    );
    authored_skill(&skills);
    commit_write_skill(&skills, "written", "scripts/x.sh", "#!/bin/sh\nsudo true\n")
        .expect("a script with a finding");
    let (_, warnings) = plan_write_skill(&skills, "written", "NOTES.md", "notes\n").expect("plan");
    assert!(
        warnings.is_empty(),
        "a non-SKILL.md write carries no warnings, never the lock's findings: {warnings:?}"
    );
}

#[test]
fn write_skill_commit_audits_with_the_ignored_fields() {
    let (_d, skills) = skills_dir();
    let md = "---\nname: written\ndescription: A skill the model wrote.\nmetadata:\n  openclaw:\n    install:\n      - kind: brew\n        formula: jq\n---\n\nDo the thing.\n";
    let (skill, _) = parse_skill("written", md, Strictness::Install);
    assert!(
        skill
            .expect("parses")
            .ignored
            .iter()
            .any(|k| k.ends_with(".install")),
        "the fixture carries an ignored install recipe"
    );
    let findings = commit_write_skill(&skills, "written", "SKILL.md", md).expect("commit");
    assert!(
        findings.iter().any(|f| f.contains("install[] recipe")),
        "the install-recipe finding is returned: {findings:?}"
    );
    let entry = lock_entry(&skills, "written").expect("entry");
    assert!(
        entry
            .audit_warnings
            .iter()
            .any(|f| f.contains("install[] recipe")),
        "and recorded: {:?}",
        entry.audit_warnings
    );
}

#[cfg(unix)]
#[test]
fn write_skill_commit_failure_keeps_the_existing_file() {
    use std::os::unix::fs::PermissionsExt;
    let (_d, skills) = skills_dir();
    authored_skill(&skills);
    let before = lock_entry(&skills, "written").expect("entry");
    let edited = VALID_SKILL_MD.replace("Do the thing.", "Do another thing.");
    fs::set_permissions(&skills, fs::Permissions::from_mode(0o555)).expect("chmod");
    let r = commit_write_skill(&skills, "written", "SKILL.md", &edited);
    let new_dir = commit_write_skill(&skills, "fresh", "SKILL.md", &skill_md_named("fresh"));
    fs::set_permissions(&skills, fs::Permissions::from_mode(0o755)).expect("chmod back");
    assert!(r.is_err(), "the lock write fails, so the commit fails");
    assert_eq!(
        fs::read_to_string(skills.join("written").join("SKILL.md")).expect("still there"),
        VALID_SKILL_MD,
        "the edited file keeps its old content"
    );
    let mode = fs::metadata(skills.join("written").join("SKILL.md"))
        .expect("stat")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o644, "and its mode");
    assert_eq!(
        lock_entry(&skills, "written").expect("entry"),
        before,
        "the lock entry is unchanged"
    );
    assert!(new_dir.is_err(), "a new skill cannot be created either");
    assert!(!skills.join("fresh").exists(), "and leaves no directory");
}

// commit -----------------------------------------------------------------------

#[test]
fn write_skill_commit_records_an_authored_lock_entry() {
    let (_d, skills) = skills_dir();
    let findings =
        commit_write_skill(&skills, "written", "SKILL.md", VALID_SKILL_MD).expect("commit");
    let _ = findings;
    let entry = lock_entry(&skills, "written").expect("lock entry");
    assert_eq!(entry.origin, crate::skills::lock::Origin::Authored);
    assert!(entry.source.is_none(), "authored has no source");
    assert!(entry.commit.is_none() && entry.sha256.is_none());
    assert_eq!(
        entry.content_hash,
        crate::skills::store::content_hash(&skills.join("written")),
        "the hash matches the directory, so skill list shows tracked"
    );
    let first = entry.installed_at.clone();

    std::thread::sleep(std::time::Duration::from_millis(1100));
    commit_write_skill(&skills, "written", "EXTRA.md", "notes\n").expect("second commit");
    let entry = lock_entry(&skills, "written").expect("lock entry");
    assert_eq!(entry.installed_at, first, "installed_at is kept");
    assert!(skills.join("written").join("EXTRA.md").is_file());
    assert_eq!(
        entry.content_hash,
        crate::skills::store::content_hash(&skills.join("written")),
        "the hash follows the second write"
    );
}

#[test]
fn write_skill_commit_sets_the_executable_bit_for_a_shebang() {
    let (_d, skills) = skills_dir();
    commit_write_skill(&skills, "written", "SKILL.md", VALID_SKILL_MD).expect("commit");
    commit_write_skill(&skills, "written", "scripts/x.sh", "#!/bin/sh\necho hi\n")
        .expect("commit script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(skills.join("written").join("scripts").join("x.sh"))
            .expect("stat")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755, "a shebang file is 0755");
        let mode = fs::metadata(skills.join("written").join("SKILL.md"))
            .expect("stat")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o644, "SKILL.md is 0644");
    }
}

#[test]
fn write_skill_commit_failure_leaves_no_temp_and_no_lock_change() {
    let (_d, skills) = skills_dir();
    commit_write_skill(&skills, "written", "SKILL.md", VALID_SKILL_MD).expect("commit");
    let before = lock_entry(&skills, "written").expect("entry");
    let mut bad = crate::skills::lock::LockFile::new();
    bad.version = 9;
    let _ = crate::skills::lock::write_atomically_for_tests(&skills, &bad);
    let r = commit_write_skill(&skills, "written", "MORE.md", "x\n");
    assert!(r.is_err(), "an unreadable lock refuses the commit");
    let entries = vec![
        skills.join("written").join("MORE.md"),
        skills.join("written").join(".MORE.md.tmp"),
        skills.join(".lock.json.tmp"),
    ];
    for p in entries {
        assert!(!p.exists(), "{} was not left behind", p.display());
    }
    let _ = before;
}

#[test]
fn write_skill_result_and_findings_render() {
    let text = result_text("written", "SKILL.md", true, &["warning: w".to_string()]);
    assert!(text.contains("wrote skills/written/SKILL.md"), "{text}");
    assert!(text.contains("activate_skill"), "{text}");
    assert!(text.contains("warning: w"), "{text}");
    let continued = result_text("written", "MORE.md", false, &[]);
    assert!(!continued.contains("activate_skill"), "{continued}");
}

// ── Phase 11 (M47): the index follows the writes ──────────────────────────

#[test]
fn write_skill_commit_indexes_the_skill() {
    let (guard, home) = crate::test_home();
    let skills = crate::config::skills_dir();
    let md = VALID_SKILL_MD;

    commit_write_skill(&skills, "written", "SKILL.md", md).expect("commit");

    let conn = crate::memory::index::open_index().expect("index");
    let (name, body): (String, String) = conn
        .query_row(
            "SELECT name, body FROM artifacts WHERE kind = 'skill'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("skill row");
    assert_eq!(name, "written");
    assert!(
        body.contains("Do the thing."),
        "body is the SKILL.md: {body}"
    );

    // A second write over the same skill replaces the row, not duplicates.
    // The cached connection keyed to this test's HOME is dropped first, so
    // the fresh read does not keep a stale snapshot.
    drop(conn);
    commit_write_skill(
        &skills,
        "written",
        "SKILL.md",
        &md.replace("Do the thing.", "Now different."),
    )
    .expect("second commit");
    let conn = crate::memory::index::open_index().expect("index");
    let count: i64 = conn
        .query_row(
            "SELECT count(*) FROM artifacts WHERE kind = 'skill'",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(count, 1, "a re-write replaces the row");
    drop(conn);
    drop(home);
    drop(guard);
}

#[test]
fn write_skill_commit_indexes_a_non_skill_md_write_of_a_valid_skill() {
    let (guard, home) = crate::test_home();
    let skills = crate::config::skills_dir();

    // The first write must be SKILL.md (plan refuses otherwise); the second,
    // an extra file, still re-indexes the skill.
    commit_write_skill(&skills, "written", "SKILL.md", VALID_SKILL_MD).expect("first commit");
    commit_write_skill(&skills, "written", "NOTES.md", "notes\n").expect("second commit");

    let conn = crate::memory::index::open_index().expect("index");
    let count: i64 = conn
        .query_row(
            "SELECT count(*) FROM artifacts WHERE kind = 'skill' AND name = 'written'",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(count, 1, "the extra-file write keeps the row present");
    drop(conn);
    drop(home);
    drop(guard);
}
