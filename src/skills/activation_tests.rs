//! Tests for [`super::activation`] — the shared activation text-builder.
//! The model path's coverage lives in
//! `src/daemon/executor/dispatch_skills_tests.rs` (untouched); these cover
//! the builder's own branches: the three outcomes, the lookup order and the
//! resources block.

use super::activation::{Activation, Location, build, build_with};
use crate::config::diagnostic::{Diagnostic, KeyPath, Severity};
use crate::skills::readout::read_out;
use crate::skills::store::{Entry, LockStatus, Scan};

/// A valid skill entry with `body` as its body, under `root/<name>`.
fn entry_with(root: &std::path::Path, name: &str, body: &str) -> Entry {
    let path = root.join(name);
    std::fs::create_dir_all(&path).expect("skill dir");
    Entry {
        name: name.to_string(),
        path,
        skill: Some(read_out(&serde_json::Map::new(), body, name)),
        diagnostics: Vec::new(),
        status: LockStatus::Untracked,
        lock_entry: None,
    }
}

fn scan_of(entries: Vec<Entry>) -> Scan {
    Scan {
        entries,
        lock_diagnostics: Vec::new(),
        missing: Vec::new(),
    }
}

/// A frontmatter mapping with `name` and `description`.
fn mapping(name: &str) -> serde_json::Map<String, serde_json::Value> {
    let mut m = serde_json::Map::new();
    m.insert("name".to_string(), name.into());
    m.insert(
        "description".to_string(),
        "A skill for the test.".to_string().into(),
    );
    m
}

#[test]
fn build_returns_the_substituted_body_and_readiness() {
    let (guard, dir) = crate::test_home();
    let _guard = guard;
    let mut skill = read_out(&mapping("probe"), "Say $ARGUMENTS loudly.\n", "probe");
    skill.body = "Say $ARGUMENTS loudly.\n".to_string();
    let entry = Entry {
        name: "probe".to_string(),
        path: dir.path().join("probe"),
        skill: Some(skill),
        diagnostics: Vec::new(),
        status: LockStatus::Untracked,
        lock_entry: None,
    };
    std::fs::create_dir_all(&entry.path).expect("dir");
    let scan = scan_of(vec![entry]);
    match build(&scan, "probe", "hello", Some("s1")) {
        Activation::Ready {
            text,
            directory,
            skill,
        } => {
            assert!(text.contains("<skill_content name=\"probe\">"), "{text}");
            assert!(text.contains("Say hello loudly."), "{text}");
            assert!(text.contains("Ready."), "{text}");
            assert!(text.contains("Skill directory:"), "{text}");
            assert!(text.contains("<skill_resources>"), "{text}");
            assert_eq!(directory, "probe");
            assert_eq!(skill.name, "probe");
        }
        other => panic!("expected Ready, got {other:?}"),
    }
}

#[test]
fn build_refuses_an_unknown_name_with_the_valid_names() {
    let (guard, dir) = crate::test_home();
    let _guard = guard;
    let scan = scan_of(vec![entry_with(dir.path(), "alpha", "Body.")]);
    match build(&scan, "nosuch", "", None) {
        Activation::UnknownName(reason) => {
            assert!(reason.contains("no skill named \"nosuch\""), "{reason}");
            assert!(reason.contains("alpha"), "{reason}");
        }
        other => panic!("expected UnknownName, got {other:?}"),
    }
}

#[test]
fn build_says_none_are_installed_on_an_empty_scan() {
    let scan = scan_of(Vec::new());
    match build(&scan, "nosuch", "", None) {
        Activation::UnknownName(reason) => {
            assert!(reason.contains("no skills are installed"), "{reason}");
        }
        other => panic!("expected UnknownName, got {other:?}"),
    }
}

#[test]
fn build_refuses_an_invalid_skill_with_its_diagnostics() {
    let (guard, dir) = crate::test_home();
    let _guard = guard;
    let path = dir.path().join("broken");
    std::fs::create_dir_all(&path).expect("dir");
    let entry = Entry {
        name: "broken".to_string(),
        path,
        skill: None,
        diagnostics: vec![Diagnostic::new(
            Severity::Error,
            KeyPath::new(),
            "broken/SKILL.md",
            "no description".to_string(),
        )],
        status: LockStatus::Untracked,
        lock_entry: None,
    };
    let scan = scan_of(vec![entry]);
    match build(&scan, "broken", "", None) {
        Activation::Invalid(reason) => {
            assert!(reason.contains("broken"), "{reason}");
            assert!(reason.contains("no description"), "{reason}");
        }
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[test]
fn build_resolves_a_frontmatter_name_to_its_directory() {
    let (guard, dir) = crate::test_home();
    let _guard = guard;
    let path = dir.path().join("dir-name");
    std::fs::create_dir_all(&path).expect("dir");
    let mut skill = read_out(&mapping("front-name"), "Body $ARGUMENTS.\n", "dir-name");
    skill.body = "Body $ARGUMENTS.\n".to_string();
    let entry = Entry {
        name: "dir-name".to_string(),
        path,
        skill: Some(skill),
        diagnostics: Vec::new(),
        status: LockStatus::Untracked,
        lock_entry: None,
    };
    let scan = scan_of(vec![entry]);
    match build(&scan, "front-name", "x", None) {
        Activation::Ready {
            text, directory, ..
        } => {
            assert!(text.contains("Body x."), "{text}");
            assert_eq!(directory, "dir-name", "the directory name is the key");
        }
        other => panic!("expected Ready, got {other:?}"),
    }
}

#[test]
fn resources_block_lists_other_files_sorted_and_skips_hidden_and_skill_md() {
    let (guard, dir) = crate::test_home();
    let _guard = guard;
    let skill_dir = dir.path().join("probe");
    std::fs::create_dir_all(skill_dir.join("scripts")).expect("dirs");
    std::fs::write(skill_dir.join("SKILL.md"), "---\n---\n").expect("SKILL.md");
    std::fs::write(skill_dir.join("scripts/run.sh"), "#!/bin/sh\n").expect("script");
    std::fs::write(skill_dir.join(".hidden"), "secret\n").expect("hidden");
    std::fs::write(skill_dir.join("reference.md"), "ref\n").expect("ref");
    let scan = scan_of(vec![entry_with(dir.path(), "probe", "Body.")]);
    match build(&scan, "probe", "", None) {
        Activation::Ready { text, .. } => {
            let resources = text
                .split("<skill_resources>")
                .nth(1)
                .unwrap_or_default()
                .to_string();
            assert!(resources.contains("reference.md"), "{resources}");
            assert!(resources.contains("scripts/run.sh"), "{resources}");
            assert!(!resources.contains(".hidden"), "{resources}");
            assert!(resources.contains("</skill_resources>"), "{resources}");
        }
        other => panic!("expected Ready, got {other:?}"),
    }
}

// Phase 10b: the activation in a sandboxed ghost. --------------------------

#[test]
fn activation_in_a_sandbox_names_the_in_vm_directory() {
    let (guard, dir) = crate::test_home();
    let _guard = guard;
    let body = "run ${CLAUDE_SKILL_DIR}/scripts/run.sh from {baseDir}\n";
    let scan = scan_of(vec![entry_with(dir.path(), "probe", body)]);
    match build_with(&scan, "probe", "", None, Location::Sandbox) {
        Activation::Ready {
            text,
            directory,
            skill,
        } => {
            assert_eq!(directory, "probe");
            assert_eq!(skill.name, "probe");
            assert!(
                text.contains("/de/skills/probe/scripts/run.sh"),
                "the placeholder names the in-VM path: {text}"
            );
            assert!(
                text.contains("from /de/skills/probe"),
                "`{{baseDir}}` names the in-VM path too: {text}"
            );
            assert!(
                text.contains("Skill directory: /de/skills/probe"),
                "the Skill directory line names the in-VM path: {text}"
            );
            assert!(
                text.contains("Readiness not checked"),
                "the host is not probed: {text}"
            );
            assert!(
                !text.contains(dir.path().to_str().expect("utf-8 home")),
                "the host directory's path never appears: {text}"
            );
            assert!(
                text.contains("staged in the sandbox at /de/skills/probe"),
                "the sandbox note names the staged directory: {text}"
            );
            assert!(
                !text.contains("its scripts run in daemon-host"),
                "the daemon-host note is replaced: {text}"
            );
        }
        other => panic!("expected Ready, got {other:?}"),
    }
}

#[test]
fn activation_on_the_host_is_unchanged() {
    let (guard, dir) = crate::test_home();
    let _guard = guard;
    let body = "run ${CLAUDE_SKILL_DIR}/scripts/run.sh\n";
    let scan = scan_of(vec![entry_with(dir.path(), "probe", body)]);
    match build_with(&scan, "probe", "", None, Location::Host) {
        Activation::Ready { text, .. } => {
            let host = dir.path().join("probe").display().to_string();
            assert!(
                text.contains(&format!("Skill directory: {host}")),
                "the host path: {text}"
            );
            assert!(
                text.contains(&format!("run {host}/scripts/run.sh")),
                "the placeholder names the host path: {text}"
            );
            assert!(!text.contains("Readiness not checked"), "{text}");
            assert!(
                text.contains("The skill's files live on the daemon host"),
                "the daemon-host note stays: {text}"
            );
        }
        other => panic!("expected Ready, got {other:?}"),
    }
}

#[test]
fn activation_in_a_sandbox_keeps_the_resources_block_relative() {
    let (guard, dir) = crate::test_home();
    let _guard = guard;
    let skill_dir = dir.path().join("probe");
    std::fs::create_dir_all(skill_dir.join("scripts")).expect("dirs");
    std::fs::write(skill_dir.join("SKILL.md"), "---\n---\n").expect("SKILL.md");
    std::fs::write(skill_dir.join("scripts/run.sh"), "#!/bin/sh\n").expect("script");
    let scan = scan_of(vec![entry_with(dir.path(), "probe", "Body.")]);
    match build_with(&scan, "probe", "", None, Location::Sandbox) {
        Activation::Ready { text, .. } => {
            let resources = text
                .split("<skill_resources>")
                .nth(1)
                .unwrap_or_default()
                .to_string();
            assert!(resources.contains("scripts/run.sh"), "{resources}");
            assert!(
                !resources.contains(dir.path().to_str().expect("utf-8 home")),
                "relative paths only: {resources}"
            );
        }
        other => panic!("expected Ready, got {other:?}"),
    }
}
