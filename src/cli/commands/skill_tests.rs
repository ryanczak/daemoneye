//! Tests for `src/cli/commands/skill.rs`: the pure renders over a scan.
//! The scans themselves run against temp-dir roots through the store tests;
//! here the render functions are driven with scans built in a temp HOME.

use super::{
    SkillCommands, check_exit_code, render_check, render_info, render_list, render_unknown,
};
use crate::config::diagnostic::Severity;
use crate::skills::lock::{LockEntry, LockFile, LockSource, LockSourceKind, Origin, lock_update};
use crate::skills::store::{Scan, scan};

/// Hold the test-HOME guard and build a skills root in a unique temp dir.
struct Root {
    _guard: crate::TestHomeGuard,
    dir: std::path::PathBuf,
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A unique temp dir without importing tempfile: a pid+n counter under
/// std::env::temp_dir, the same shape `src/search_tests.rs` uses.
fn unique_temp_dir() -> std::path::PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("de_skill_test_{}_{}", std::process::id(), n));
    std::fs::create_dir_all(&p).expect("temp dir");
    p
}

impl Root {
    fn new() -> Self {
        let guard = crate::test_home_guard();
        let dir = unique_temp_dir();
        let skills = dir.join("skills");
        std::fs::create_dir_all(&skills).expect("skills dir");
        Root {
            _guard: guard,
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

// list --------------------------------------------------------------------

#[test]
fn render_list_on_an_empty_root_says_none_installed() {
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
fn render_list_names_status_validity_readiness_and_description() {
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
fn render_list_shows_a_modified_skill() {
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
fn render_list_shows_a_missing_skill() {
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
fn render_list_cuts_long_descriptions() {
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

// info --------------------------------------------------------------------

#[test]
fn render_info_shows_every_readout_field_and_the_lock() {
    let root = Root::new();
    write_skill(
        &root.skills(),
        "pdf",
        "name: pdf\ndescription: Read PDFs.\nlicense: MIT\nallowed-tools: Bash\nmetadata.openclaw.requires.bins: [jq]",
    );
    let ((), _d) = lock_update(&root.skills(), |file: &mut LockFile| {
        file.skills.insert("pdf".to_string(), entry("sha256:ab"));
        Ok::<(), crate::skills::lock::LockError>(())
    })
    .expect("seed lock");
    let scan = scan(&root.skills());
    let out = render_info(&scan, "pdf").expect("found");

    for needle in [
        "status:",
        "valid:",
        "name: pdf",
        "description: Read PDFs.",
        "license: MIT",
        "requirements:",
        "ready:",
        "ignored:",
        "diagnostics:",
        "lock:",
        "content_hash",
        "installed_at",
        "origin installed",
        "source git:anthropics/skills",
    ] {
        assert!(out.contains(needle), "info shows {needle}: {out}");
    }
}

#[test]
fn render_info_on_an_unknown_name_is_none() {
    let root = Root::new();
    write_skill(&root.skills(), "pdf", PDF);
    let scan = scan(&root.skills());
    assert!(render_info(&scan, "nope").is_none());
}

#[test]
fn render_unknown_lists_the_installed_names() {
    let root = Root::new();
    write_skill(&root.skills(), "pdf", PDF);
    write_skill(&root.skills(), "reader", "name: reader\ndescription: r");
    let scan = scan(&root.skills());
    let out = render_unknown(&scan, "nope");
    assert!(
        out.contains("no skill named 'nope'"),
        "the refusal names the asked-for skill: {out}"
    );
    assert!(
        out.contains("pdf") && out.contains("reader"),
        "the refusal lists the installed names: {out}"
    );
}

#[test]
fn render_unknown_on_an_empty_root_says_none() {
    let root = Root::new();
    let scan = scan(&root.skills());
    let out = render_unknown(&scan, "nope");
    assert!(
        out.contains("installed: (none)"),
        "an empty root says so: {out}"
    );
}

// check -------------------------------------------------------------------

#[test]
fn render_check_with_no_problems_says_so() {
    let root = Root::new();
    write_skill(&root.skills(), "pdf", PDF);
    let scan = scan(&root.skills());
    let out = render_check(&scan);
    assert_eq!(out, "no problems found\n", "{out}");
}

#[test]
fn render_check_lines_have_severity_file_key_and_message() {
    let root = Root::new();
    write_skill(&root.skills(), "pdf", PDF);
    // A directory with no SKILL.md: an Error whose file is the missing file.
    std::fs::create_dir_all(root.skills().join("hollow")).expect("dir");
    let scan = scan(&root.skills());
    let out = render_check(&scan);
    let error_line = out
        .lines()
        .find(|l| l.starts_with("error "))
        .expect("an error line");
    assert!(
        error_line.contains("hollow/SKILL.md"),
        "the line names the file: {error_line}"
    );
    assert!(
        error_line.contains("- :") || error_line.contains("-:"),
        "a scan diagnostic carries a `-` key-path field: {error_line}"
    );
    let count = out.lines().last().expect("count line");
    assert!(
        count.contains("1 error, 0 warnings"),
        "the count line splits errors and warnings: {count}"
    );
}

#[test]
fn render_check_includes_lock_diagnostics() {
    let root = Root::new();
    write_skill(&root.skills(), "pdf", PDF);
    std::fs::write(root.skills().join(".lock.json"), "{not json").expect("bad lock");
    let scan = scan(&root.skills());
    let out = render_check(&scan);
    assert!(
        out.contains(".lock.json"),
        "the lock file's own error appears: {out}"
    );
}

#[test]
fn check_exit_code_is_1_on_an_error_and_0_on_warnings_only() {
    // A skill Error: a SKILL.md with no description.
    let root = Root::new();
    write_skill(&root.skills(), "empty", "name: empty");
    assert_eq!(check_exit_code(&scan(&root.skills())), 1, "a skill Error");
    // The test-HOME guard is not re-entrant: release it before taking it again.
    drop(root);

    // A lock-file Error: an unparseable .lock.json.
    let root = Root::new();
    write_skill(&root.skills(), "pdf", PDF);
    std::fs::write(root.skills().join(".lock.json"), "{not json").expect("bad lock");
    assert_eq!(
        check_exit_code(&scan(&root.skills())),
        1,
        "a lock-file Error"
    );
    drop(root);

    // Warnings only: a duplicate frontmatter name.
    let root = Root::new();
    write_skill(&root.skills(), "aaa", "name: pdf\ndescription: one");
    write_skill(&root.skills(), "zzz", "name: pdf\ndescription: two");
    let warned = scan(&root.skills());
    assert!(
        warned
            .entries
            .iter()
            .flat_map(|e| e.diagnostics.iter())
            .any(|d| d.severity == Severity::Warning),
        "the duplicate name is a Warning"
    );
    assert_eq!(check_exit_code(&warned), 0, "warnings only");
}

#[test]
fn the_subcommand_enum_has_the_three_readonly_verbs() {
    // Pin the shape: list, info, check. Install/update/remove arrive in
    // phase 04 and extend this enum.
    let _list = SkillCommands::List;
    let _info = SkillCommands::Info {
        name: "pdf".to_string(),
    };
    let _check = SkillCommands::Check;
}

#[test]
fn the_subcommand_enum_has_the_install_and_remove_verbs() {
    // Phase 04a added install and remove.
    let _install = SkillCommands::Install {
        source: "/tmp/skills".to_string(),
        name: Some("pdf".to_string()),
        yes: false,
    };
    let _remove = SkillCommands::Remove {
        name: "pdf".to_string(),
        yes: true,
    };
}

#[test]
fn a_scan_type_is_shared_between_the_cli_and_the_store() {
    // The CLI renders over the store's Scan; nothing copies production logic.
    let root = Root::new();
    write_skill(&root.skills(), "pdf", PDF);
    let scan: Scan = scan(&root.skills());
    assert_eq!(scan.entries.len(), 1);
}
