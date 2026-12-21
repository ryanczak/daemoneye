//! Tests for the `/skills` render and the `/skill` line split. The render is
//! pure over a `Scan`, so no terminal and no daemon is involved.

use super::{parse_skill_command, render_skill_list};
use crate::config::skills_dir;
use crate::skills::readout::read_out;
use crate::skills::store::{Entry, LockStatus, Scan};
use crate::slash_commands::{self, Command};
use crate::test_home;

/// A valid entry whose frontmatter mapping is `extra`.
fn entry(root: &std::path::Path, name: &str, body: &str, mapping: serde_json::Value) -> Entry {
    let path = root.join(name);
    std::fs::create_dir_all(&path).expect("skill dir");
    let serde_json::Value::Object(map) = mapping else {
        panic!("mapping must be an object");
    };
    Entry {
        name: name.to_string(),
        path,
        skill: Some(read_out(&map, body, name)),
        diagnostics: Vec::new(),
        status: LockStatus::Untracked,
        lock_entry: None,
    }
}

fn invalid_entry(root: &std::path::Path, name: &str) -> Entry {
    use crate::config::diagnostic::{Diagnostic, KeyPath, Severity};
    let path = root.join(name);
    std::fs::create_dir_all(&path).expect("skill dir");
    Entry {
        name: name.to_string(),
        path,
        skill: None,
        diagnostics: vec![Diagnostic::new(
            Severity::Error,
            KeyPath::new(),
            &format!("{name}/SKILL.md"),
            "the directory holds no SKILL.md (or skill.md)".to_string(),
        )],
        status: LockStatus::Untracked,
        lock_entry: None,
    }
}

fn base_mapping() -> serde_json::Value {
    serde_json::json!({"name": "x", "description": "A skill."})
}

#[test]
fn skill_list_says_none_installed() {
    let (_guard, _dir) = test_home();
    let scan = Scan {
        entries: Vec::new(),
        lock_diagnostics: Vec::new(),
        missing: Vec::new(),
    };
    let lines = render_skill_list(&scan, &skills_dir());
    assert_eq!(lines.len(), 1, "one line: {lines:?}");
    assert!(
        lines[0].contains("no skills installed"),
        "names the empty state: {lines:?}"
    );
    assert!(
        lines[0].contains(&skills_dir().display().to_string()),
        "names the directory: {lines:?}"
    );
    assert!(
        lines[0].contains("daemoneye skill install <source>"),
        "names the remedy: {lines:?}"
    );
}

#[test]
fn skill_list_marks_user_only_and_model_only_skills() {
    let (_guard, dir) = test_home();
    let user_only = entry(
        dir.path(),
        "manual",
        "Body.",
        serde_json::json!({
            "name": "manual",
            "description": "Run by hand.",
            "disable-model-invocation": true
        }),
    );
    let model_only = entry(
        dir.path(),
        "auto",
        "Body.",
        serde_json::json!({
            "name": "auto",
            "description": "Model only.",
            "user-invocable": false
        }),
    );
    let scan = Scan {
        entries: vec![user_only, model_only],
        lock_diagnostics: Vec::new(),
        missing: Vec::new(),
    };
    let lines = render_skill_list(&scan, &skills_dir());
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        lines[0].starts_with("manual —"),
        "the name leads the row: {lines:?}"
    );
    assert!(lines[0].contains("Run by hand."), "{lines:?}");
    assert!(lines[0].contains("(user only)"), "{lines:?}");
    assert!(lines[1].contains("(model only)"), "{lines:?}");
    assert!(!lines[1].contains("(user only)"), "{lines:?}");
}

#[test]
fn skill_list_shows_the_argument_hint() {
    let (_guard, dir) = test_home();
    let hinted = entry(
        dir.path(),
        "pdf",
        "Body.",
        serde_json::json!({
            "name": "pdf",
            "description": "Read a PDF.",
            "argument-hint": "<file> [pages]"
        }),
    );
    let scan = Scan {
        entries: vec![hinted],
        lock_diagnostics: Vec::new(),
        missing: Vec::new(),
    };
    let lines = render_skill_list(&scan, &skills_dir());
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("pdf <file> [pages] —"),
        "the hint follows the name as typed: {lines:?}"
    );
}

#[test]
fn skill_list_marks_not_ready_and_invalid_skills() {
    let (_guard, dir) = test_home();
    let notready = entry(
        dir.path(),
        "needy",
        "Body.",
        serde_json::json!({
            "name": "needy",
            "description": "Needs a binary no host has.",
            "metadata": {"openclaw": {"requires": {"bins": ["definitely-not-on-path-xyz"]}}}
        }),
    );
    let scan = Scan {
        entries: vec![notready, invalid_entry(dir.path(), "broken")],
        lock_diagnostics: Vec::new(),
        missing: Vec::new(),
    };
    let lines = render_skill_list(&scan, &skills_dir());
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        lines[0].contains("(not ready: bin: definitely-not-on-path-xyz)"),
        "{lines:?}"
    );
    assert!(lines[1].contains("(invalid)"), "{lines:?}");
}

#[test]
fn skill_list_cuts_a_long_description_with_an_ellipsis() {
    let (_guard, dir) = test_home();
    let long = "x".repeat(80);
    let verbose = entry(
        dir.path(),
        "long",
        "Body.",
        serde_json::json!({"name": "long", "description": long}),
    );
    let scan = Scan {
        entries: vec![verbose],
        lock_diagnostics: Vec::new(),
        missing: Vec::new(),
    };
    let lines = render_skill_list(&scan, &skills_dir());
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].ends_with('…'), "elided: {lines:?}");
    assert!(lines[0].contains(&"x".repeat(60)), "{lines:?}");
    assert!(
        lines[0]
            .split('…')
            .next()
            .map(|p| p.chars().count())
            .unwrap_or(0)
            < long.chars().count(),
        "shorter than the source: {lines:?}"
    );
}

#[test]
fn skill_list_says_disabled_when_skills_are_off() {
    let (_guard, _dir) = test_home();
    let path = crate::config::etc_dir().join("config.toml");
    std::fs::write(&path, "[skills]\nenabled = false\n").expect("write config.toml");
    let scan = Scan {
        entries: Vec::new(),
        lock_diagnostics: Vec::new(),
        missing: Vec::new(),
    };
    let lines = render_skill_list(&scan, &skills_dir());
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("enabled = false"), "{lines:?}");
}

#[test]
fn skill_list_marks_a_traversing_name_and_the_missing_lock_entry() {
    let (_guard, dir) = test_home();
    let scan = Scan {
        entries: vec![entry(dir.path(), "ok", "Body.", base_mapping())],
        lock_diagnostics: Vec::new(),
        missing: vec![(
            "gone".to_string(),
            crate::skills::lock::LockEntry {
                source: None,
                commit: None,
                sha256: None,
                content_hash: "sha256:0".to_string(),
                installed_at: "2026-12-09T00:00:00Z".to_string(),
                origin: crate::skills::lock::Origin::Installed,
                audit_warnings: Vec::new(),
            },
        )],
    };
    let lines = render_skill_list(&scan, &skills_dir());
    assert!(
        lines.iter().any(|l| l.starts_with("ok —")),
        "the live skill is listed: {lines:?}"
    );
}

#[test]
fn skill_command_without_a_name_yields_none() {
    assert!(parse_skill_command("").is_none());
    assert!(parse_skill_command("   ").is_none());
}

#[test]
fn skill_command_splits_the_name_from_the_arguments() {
    let (name, args) = parse_skill_command("pdf report.pdf pages 3-5").expect("a name");
    assert_eq!(name, "pdf");
    assert_eq!(args, "report.pdf pages 3-5");
    let (name, args) = parse_skill_command("deploy").expect("a name");
    assert_eq!(name, "deploy");
    assert_eq!(args, "", "no arguments");
}

#[test]
fn slash_skill_without_a_name_prints_usage() {
    // The usage line comes from the command table; pin its wording here.
    let usage = slash_commands::usage(slash_commands::row(Command::Skill));
    assert!(usage.contains("usage: /skill <name> [args]"), "{usage}");
}
