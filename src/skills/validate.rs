//! Skill frontmatter validation: the agentskills.io standard constraints
//! (design § 2.1). A *violation* is a `Warning` at `Load` and an `Error` at
//! `Install`; a *skip* is an `Error` with no skill at both levels.

use crate::config::diagnostic::{Diagnostic, KeyPath, Severity};
use serde_json::Value;

use super::parse::Strictness;

/// The agentskills.io `name` charset: lowercase ASCII letters, digits, `-`.
fn name_is_clean(name: &str) -> bool {
    name.chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn violation(strictness: Strictness, path: KeyPath, file: &str, message: String) -> Diagnostic {
    Diagnostic::new(
        match strictness {
            Strictness::Load => Severity::Warning,
            Strictness::Install => Severity::Error,
        },
        path,
        file,
        message,
    )
}

/// The standard `name` rules. Returns the diagnostics (empty when the name
/// passes): over 64 characters, a character outside `a-z 0-9 -`, a leading
/// or trailing `-`, a `--`, or a name that differs from the directory name.
pub fn check_name(name: &str, dir: &str, file: &str, strictness: Strictness) -> Vec<Diagnostic> {
    let path = KeyPath::new().key("name");
    let mut out = Vec::new();
    if name.chars().count() > 64 {
        out.push(violation(
            strictness,
            path.clone(),
            file,
            format!(
                "name is {} characters; the standard allows 64",
                name.chars().count()
            ),
        ));
    }
    if !name_is_clean(name) {
        out.push(violation(
            strictness,
            path.clone(),
            file,
            "name must use only lowercase letters, numbers and hyphens".to_string(),
        ));
    }
    if name.starts_with('-') || name.ends_with('-') {
        out.push(violation(
            strictness,
            path.clone(),
            file,
            "name must not start or end with a hyphen".to_string(),
        ));
    }
    if name.contains("--") {
        out.push(violation(
            strictness,
            path.clone(),
            file,
            "name must not contain consecutive hyphens".to_string(),
        ));
    }
    if name != dir {
        out.push(violation(
            strictness,
            path,
            file,
            format!("name {name:?} does not match the directory {dir:?}"),
        ));
    }
    out
}

/// A missing `name`: the skill takes the directory name, and it is a
/// violation (a `Warning` at `Load`, an `Error` at `Install`).
pub fn violation_missing_name(file: &str, strictness: Strictness) -> Diagnostic {
    violation(
        strictness,
        KeyPath::new().key("name"),
        file,
        "name is missing; the directory name is used".to_string(),
    )
}

/// Over 1024 characters breaks the standard's `description` cap. It is a
/// `Warning` at every strictness, install included (PE, 2026-12-08): skills
/// published for other harnesses, Anthropic's `claude-api` among them, carry
/// longer descriptions, and the catalog shortens a long one anyway.
pub fn check_description_len(description: &str, file: &str) -> Option<Diagnostic> {
    (description.chars().count() > 1024).then(|| {
        Diagnostic::new(
            Severity::Warning,
            KeyPath::new().key("description"),
            file,
            format!(
                "description is {} characters; the standard allows 1024",
                description.chars().count()
            ),
        )
    })
}

/// Over 500 characters is a violation of the standard's `compatibility` cap.
pub fn check_compatibility_len(
    compatibility: &str,
    file: &str,
    strictness: Strictness,
) -> Option<Diagnostic> {
    (compatibility.chars().count() > 500).then(|| {
        violation(
            strictness,
            KeyPath::new().key("compatibility"),
            file,
            format!(
                "compatibility is {} characters; the standard allows 500",
                compatibility.chars().count()
            ),
        )
    })
}

/// A field that must be a string (a number for `version`) that is not one:
/// a `Warning` at both strictnesses, and the field is dropped.
pub fn wrong_type(field: &str, file: &str, value: &Value) -> Diagnostic {
    let expected = if field == "version" {
        "a string or a number"
    } else {
        "a string"
    };
    Diagnostic::new(
        Severity::Warning,
        KeyPath::new().key(field),
        file,
        format!("expected {expected}, found {}", kind_name(value)),
    )
}

fn kind_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "a list",
        Value::Object(_) => "a mapping",
    }
}

#[cfg(test)]
#[path = "validate_tests.rs"]
mod tests;
