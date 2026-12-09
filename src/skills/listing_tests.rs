//! Tests for [`super`] — the shared listing renderer. The CLI form's
//! assertions are the ones `src/cli/commands/skill_tests.rs` held before
//! the move; the tool form's are new here.

use super::{render_list, render_tool};
use crate::skills::lock::{LockEntry, LockFile, LockSource, LockSourceKind, Origin, lock_update};
use crate::skills::store::scan;

/// Hold the test-HOME guard and build a skills root in a temp dir, removed
/// when dropped (even after a panic).
struct Root {
    _guard: crate::TestHomeGuard,
    _tmp: tempfile::TempDir,
    dir: std::path::PathBuf,
}

impl Root {
    fn new() -> Self {
        let guard = crate::test_home_guard();
        let tmp = tempfile::Builder::new()
            .prefix("de_listing_test_")
            .tempdir()
            .expect("temp dir");
        let skills = tmp.path().join("skills");
        std::fs::create_dir_all(&skills).expect("skills dir");
        Root {
            _guard: guard,
            _tmp: tmp,
            dir: skills,
        }
    }

    fn skills(&self) -> std::path::PathBuf {
        self.dir.clone()
    }
}

fn write_skill(root: &std::path::Path, name: &str, frontmatter: &str) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).expect("skill dir");
    std::fs::write(
        dir.join("SKILL.md"),
        format!("---\n{frontmatter}\n---\nbody\n"),
    )
    .expect("SKILL.md");
}

const PDF: &str = "name: pdf\ndescription: Read PDFs.";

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

// The CLI form -------------------------------------------------------------

#[test]
fn cli_form_on_an_empty_root_says_none_installed() {
    let root = Root::new();
    let scan = scan(&root.skills());
    let out = render_list(&scan, &root.skills());
    assert_eq!(
        out,
        format!("no skills installed in {}\n", root.skills().display()),
        "the empty line names the path: {out}"
    );
}

#[test]
fn cli_form_names_status_validity_readiness_and_description() {
    let root = Root::new();
    write_skill(&root.skills(), "pdf", PDF);
    write_skill(&root.skills(), "empty", "name: empty");
    let scan = scan(&root.skills());
    let out = render_list(&scan, &root.skills());

    let pdf_line = out
        .lines()
        .find(|l| l.starts_with("pdf "))
        .expect("a pdf line");
    assert!(
        pdf_line.contains("untracked") && pdf_line.contains("valid") && pdf_line.contains("ready"),
        "the pdf line carries status, validity and readiness: {pdf_line}"
    );
    assert!(
        pdf_line.contains("Read PDFs."),
        "the description is shown: {pdf_line}"
    );

    let empty_line = out
        .lines()
        .find(|l| l.starts_with("empty "))
        .expect("an empty line");
    assert!(
        empty_line.contains("invalid"),
        "the directory without SKILL.md is invalid: {empty_line}"
    );
}

#[test]
fn cli_form_shows_a_modified_skill() {
    let root = Root::new();
    write_skill(&root.skills(), "pdf", PDF);
    let ((), _d) = lock_update(&root.skills(), |file: &mut LockFile| {
        file.skills.insert("pdf".to_string(), entry("sha256:stale"));
        Ok::<(), crate::skills::lock::LockError>(())
    })
    .expect("seed lock");
    let scan = scan(&root.skills());
    let out = render_list(&scan, &root.skills());
    let pdf_line = out.lines().find(|l| l.starts_with("pdf ")).expect("line");
    assert!(
        pdf_line.contains("modified"),
        "a hash mismatch shows modified: {pdf_line}"
    );
}

#[test]
fn cli_form_shows_a_missing_skill() {
    let root = Root::new();
    write_skill(&root.skills(), "pdf", PDF);
    let ((), _d) = lock_update(&root.skills(), |file: &mut LockFile| {
        file.skills.insert("gone".to_string(), entry("sha256:x"));
        Ok::<(), crate::skills::lock::LockError>(())
    })
    .expect("seed lock");
    let scan = scan(&root.skills());
    let out = render_list(&scan, &root.skills());
    let gone = out.lines().find(|l| l.starts_with("gone ")).expect("line");
    assert!(
        gone.contains("missing"),
        "a lock entry with no directory shows missing: {gone}"
    );
}

#[test]
fn cli_form_cuts_long_descriptions() {
    let root = Root::new();
    write_skill(
        &root.skills(),
        "long",
        "name: long\ndescription: aaa bbb ccc ddd eee fff ggg hhh iii jjj kkk lll mmm nnn ooo ppp",
    );
    let scan = scan(&root.skills());
    let out = render_list(&scan, &root.skills());
    let line = out.lines().find(|l| l.starts_with("long ")).expect("line");
    assert!(line.contains('…'), "a cut description ends with …: {line}");
    let description_start = line.find("aaa").expect("description");
    assert!(
        line[description_start..].chars().count() <= 61,
        "the description is cut to 60 characters plus the ellipsis: {line}"
    );
}

// The tool form ------------------------------------------------------------

#[test]
fn tool_form_shows_origin_and_ignored_fields() {
    let root = Root::new();
    write_skill(&root.skills(), "pdf", PDF);
    let ((), _d) = lock_update(&root.skills(), |file: &mut LockFile| {
        file.skills.insert("pdf".to_string(), entry("sha256:x"));
        Ok::<(), crate::skills::lock::LockError>(())
    })
    .expect("seed lock");
    write_skill(
        &root.skills(),
        "extra",
        "name: extra\ndescription: Has extras.\nallowed-tools: Bash",
    );
    let scan = scan(&root.skills());
    let out = render_tool(&scan, &root.skills());

    let pdf = out.lines().find(|l| l.starts_with("pdf ")).expect("line");
    assert!(pdf.contains("installed"), "the lock origin shows: {out}");
    let extra = out.lines().find(|l| l.starts_with("extra ")).expect("line");
    assert!(
        extra.contains("untracked"),
        "no lock entry shows untracked: {out}"
    );
    assert!(
        out.contains("ignored: allowed-tools"),
        "the ignored fields line shows: {out}"
    );
    assert!(out.contains("description: Read PDFs."), "{out}");
}

#[test]
fn tool_form_shows_an_authored_origin() {
    let root = Root::new();
    write_skill(&root.skills(), "mine", PDF);
    let ((), _d) = lock_update(&root.skills(), |file: &mut LockFile| {
        let mut e = entry("sha256:x");
        e.origin = Origin::Authored;
        file.skills.insert("mine".to_string(), e);
        Ok::<(), crate::skills::lock::LockError>(())
    })
    .expect("seed lock");
    let scan = scan(&root.skills());
    let out = render_tool(&scan, &root.skills());
    assert!(out.contains("authored"), "{out}");
}

#[test]
fn tool_form_on_an_empty_root_says_none_and_names_the_directory() {
    let root = Root::new();
    let scan = scan(&root.skills());
    let out = render_tool(&scan, &root.skills());
    assert!(
        out.contains("No skills are installed") && out.contains("skills"),
        "{out}"
    );
    assert!(out.contains("skills"), "{out}");
}

#[test]
fn tool_form_lists_a_missing_skill() {
    let root = Root::new();
    let ((), _d) = lock_update(&root.skills(), |file: &mut LockFile| {
        file.skills.insert("gone".to_string(), entry("sha256:x"));
        Ok::<(), crate::skills::lock::LockError>(())
    })
    .expect("seed lock");
    let scan = scan(&root.skills());
    let out = render_tool(&scan, &root.skills());
    assert!(
        out.lines().any(|l| l.starts_with("gone ")),
        "the lock entry with no directory is listed: {out}"
    );
    assert!(out.contains("missing"), "{out}");
}
