//! Entry-point tests: the wiring of split → parse → validate → readout,
//! at both strictness levels.

use crate::config::diagnostic::Severity;
use crate::skills::load::parse_skill;
use crate::skills::parse::Strictness;

#[test]
fn install_strictness_turns_violations_into_errors() {
    let text = "---\nname: PDF\ndescription: d\n---\nBody.\n";
    let (skill, load_diagnostics) = parse_skill("pdf", text, Strictness::Load);
    assert!(skill.is_some());
    assert!(
        load_diagnostics
            .iter()
            .all(|d| d.severity == Severity::Warning),
        "expected all Warnings at Load, got {load_diagnostics:?}"
    );

    let (skill, install_diagnostics) = parse_skill("pdf", text, Strictness::Install);
    assert!(skill.is_some(), "a violation loads but must not refuse");
    assert!(
        install_diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error),
        "expected an Error at Install, got {install_diagnostics:?}"
    );
}

#[test]
fn a_good_name_in_its_own_directory_passes() {
    let text = "---\nname: pdf-tools2\ndescription: d\n---\nBody.\n";
    let (skill, diagnostics) = parse_skill("pdf-tools2", text, Strictness::Install);
    assert!(
        diagnostics.is_empty(),
        "unexpected diagnostics: {diagnostics:?}"
    );
    let skill = skill.expect("a skill");
    assert_eq!(skill.name, "pdf-tools2");
}

#[test]
fn missing_name_takes_the_directory_name() {
    let text = "---\ndescription: d\n---\nBody.\n";
    let (skill, diagnostics) = parse_skill("pdf-fallback", text, Strictness::Load);
    let skill = skill.expect("a skill");
    assert_eq!(skill.name, "pdf-fallback");
    assert!(
        diagnostics
            .iter()
            .any(|d| d.path.to_string() == "name" && d.severity == Severity::Warning)
    );

    let (_, install_diagnostics) = parse_skill("pdf-fallback", text, Strictness::Install);
    assert!(
        install_diagnostics
            .iter()
            .any(|d| d.path.to_string() == "name" && d.severity == Severity::Error)
    );
}

#[test]
fn a_non_mapping_frontmatter_is_skipped() {
    let text = "---\n- just\n- a list\n---\nBody.\n";
    let (skill, diagnostics) = parse_skill("x", text, Strictness::Load);
    assert!(skill.is_none());
    assert!(diagnostics.iter().any(|d| d.severity == Severity::Error));
}

#[test]
fn long_description_warns_and_long_compatibility_is_an_install_error() {
    let long_description = "d".repeat(1100);
    let long_compatibility = "c".repeat(510);
    let text = format!(
        "---\nname: x\ndescription: {long_description}\ncompatibility: {long_compatibility}\n---\nBody.\n"
    );
    let (skill, diagnostics) = parse_skill("x", &text, Strictness::Load);
    assert!(skill.is_some(), "a length violation loads with a warning");
    assert!(
        diagnostics
            .iter()
            .any(|d| d.path.to_string() == "description" && d.severity == Severity::Warning)
    );
    assert!(
        diagnostics
            .iter()
            .any(|d| d.path.to_string() == "compatibility" && d.severity == Severity::Warning)
    );

    let (_, install_diagnostics) = parse_skill("x", &text, Strictness::Install);
    assert!(
        install_diagnostics
            .iter()
            .any(|d| d.path.to_string() == "description" && d.severity == Severity::Warning),
        "an over-long description warns at install too"
    );
    assert!(
        !install_diagnostics
            .iter()
            .any(|d| d.path.to_string() == "description" && d.severity == Severity::Error)
    );
    assert!(
        install_diagnostics
            .iter()
            .any(|d| d.path.to_string() == "compatibility" && d.severity == Severity::Error)
    );
}

#[test]
fn non_string_optional_fields_warn_and_are_dropped() {
    let text = "---\nname: x\ndescription: d\nlicense: [MIT]\nversion: {a: b}\nhomepage: 3\nwhen_to_use: true\n---\nBody.\n";
    let (skill, diagnostics) = parse_skill("x", text, Strictness::Load);
    let skill = skill.expect("a skill");
    for field in ["license", "homepage", "when_to_use"] {
        assert!(
            diagnostics
                .iter()
                .any(|d| d.path.to_string() == field && d.severity == Severity::Warning),
            "expected a Warning on {field}, got {diagnostics:?}"
        );
    }
    assert!(
        diagnostics
            .iter()
            .any(|d| d.path.to_string() == "version" && d.severity == Severity::Warning)
    );
    assert_eq!(skill.license, None);
    assert_eq!(skill.homepage, None);
    assert_eq!(skill.when_to_use, None);
    assert_eq!(skill.version, None);
}

#[test]
fn a_numeric_version_is_kept() {
    let text = "---\nname: x\ndescription: d\nversion: 1.2\n---\nBody.\n";
    let (skill, diagnostics) = parse_skill("x", text, Strictness::Load);
    assert!(
        diagnostics.is_empty(),
        "unexpected diagnostics: {diagnostics:?}"
    );
    assert_eq!(skill.expect("a skill").version.as_deref(), Some("1.2"));
}
