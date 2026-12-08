//! Validation tests: the `name` rules at both strictness levels.

use crate::config::diagnostic::Severity;
use crate::skills::parse::Strictness;
use crate::skills::validate::check_name;

#[test]
fn name_rules_flag_every_bad_name() {
    let cases: &[(&str, &str)] = &[
        ("PDF", "pdf"),
        ("-pdf", "pdf"),
        ("pdf-", "pdf"),
        ("pd--f", "pdf"),
        ("pdf_tool", "pdf"),
        (&"a".repeat(65), "pdf"),
        ("pdf", "pdf-tools"),
    ];
    for (name, dir) in cases {
        let load = check_name(name, dir, "d/SKILL.md", Strictness::Load);
        assert!(
            load.iter().all(|d| d.severity == Severity::Warning),
            "{name:?}: expected all Warnings at Load, got {load:?}"
        );
        assert!(
            !load.is_empty(),
            "{name:?} in {dir:?}: expected at least one diagnostic"
        );
        let install = check_name(name, dir, "d/SKILL.md", Strictness::Install);
        assert!(
            install.iter().all(|d| d.severity == Severity::Error),
            "{name:?}: expected all Errors at Install, got {install:?}"
        );
        assert_eq!(
            load.len(),
            install.len(),
            "{name:?}: same rules both levels"
        );
    }
    // The hyphen-edge names inside directories of the same name: only the
    // leading/trailing-hyphen rule can fire, not the directory mismatch.
    for name in ["-pdf", "pdf-"] {
        let load = check_name(name, name, "d/SKILL.md", Strictness::Load);
        assert_eq!(
            load.len(),
            1,
            "{name:?} in its own directory: exactly one diagnostic: {load:?}"
        );
        assert!(
            load[0].message.contains("hyphen"),
            "{name:?}: the one diagnostic is the hyphen rule: {load:?}"
        );
    }
}

#[test]
fn a_good_name_passes() {
    let diagnostics = check_name(
        "pdf-tools2",
        "pdf-tools2",
        "d/SKILL.md",
        Strictness::Install,
    );
    assert!(
        diagnostics.is_empty(),
        "unexpected diagnostics: {diagnostics:?}"
    );
}

#[test]
fn each_bad_name_gets_its_own_reason() {
    let too_long = check_name(&"a".repeat(65), "pdf", "d", Strictness::Load);
    assert_eq!(
        too_long.len(),
        2,
        "length and directory both fire: {too_long:?}"
    );
    let charset = check_name("pdf_tool", "pdf", "d", Strictness::Load);
    assert_eq!(
        charset.len(),
        2,
        "charset and directory both fire: {charset:?}"
    );
    let double = check_name("pd--f", "pd--f", "d", Strictness::Load);
    assert_eq!(double.len(), 1, "only the `--` rule fires: {double:?}");
    let mismatch = check_name("pdf", "pdf-tools", "d", Strictness::Load);
    assert_eq!(
        mismatch.len(),
        1,
        "only the directory rule fires: {mismatch:?}"
    );
}
