//! The one entry point: a `SKILL.md`'s text becomes a [`Skill`] plus every
//! diagnostic. Pure — the caller owns reading the file.

use serde_json::Value;

use crate::config::diagnostic::{Diagnostic, KeyPath, Severity};

use super::parse::{self, Strictness};
use super::readout::{self, Skill};
use super::validate;

/// Parse and validate one `SKILL.md`. `dir` is the skill's directory name;
/// `text` is the whole file. Returns the skill — `None` when it is skipped —
/// with every diagnostic, each with `file` set to `<dir>/SKILL.md`.
pub fn parse_skill(
    dir: &str,
    text: &str,
    strictness: Strictness,
) -> (Option<Skill>, Vec<Diagnostic>) {
    let file = format!("{dir}/SKILL.md");
    let mut diagnostics = Vec::new();
    let split = match parse::split(text) {
        Ok(split) => split,
        Err(parse::SplitError::TooLarge) => {
            diagnostics.push(error(KeyPath::new(), &file, "frontmatter is over 64 KiB"));
            return (None, diagnostics);
        }
        Err(parse::SplitError::NoFrontmatter) => {
            diagnostics.push(error(KeyPath::new(), &file, "no `---` frontmatter block"));
            return (None, diagnostics);
        }
    };

    let parsed = match parse::parse_yaml(split.frontmatter) {
        Ok((value, repaired)) => {
            if repaired {
                let repaired_diagnostic = match strictness {
                    Strictness::Load => Diagnostic::new(
                        Severity::Warning,
                        KeyPath::new(),
                        &file,
                        "frontmatter needed a lenient repair (an unquoted `:` in a value)"
                            .to_string(),
                    ),
                    Strictness::Install => error(
                        KeyPath::new(),
                        &file,
                        "frontmatter needed a lenient repair (an unquoted `:` in a value)",
                    ),
                };
                diagnostics.push(repaired_diagnostic);
                if strictness == Strictness::Install {
                    return (None, diagnostics);
                }
            }
            value
        }
        Err(message) => {
            diagnostics.push(error(KeyPath::new(), &file, message));
            return (None, diagnostics);
        }
    };

    let Some(mapping) = parsed.as_object() else {
        diagnostics.push(error(
            KeyPath::new(),
            &file,
            format!("frontmatter is a {}, not a mapping", kind_name(&parsed)),
        ));
        return (None, diagnostics);
    };

    let Some(description) = description_or_skip(mapping, &mut diagnostics, &file, strictness)
    else {
        return (None, diagnostics);
    };

    let name = match mapping.get("name") {
        Some(Value::String(s)) => s.trim().to_string(),
        _ => {
            diagnostics.push(validate::violation_missing_name(&file, strictness));
            dir.to_string()
        }
    };

    diagnostics.extend(validate::check_name(&name, dir, &file, strictness));
    diagnostics.extend(validate::check_description_len(
        &description,
        &file,
        strictness,
    ));
    if let Some(compatibility) = mapping.get("compatibility").and_then(Value::as_str) {
        diagnostics.extend(validate::check_compatibility_len(
            compatibility,
            &file,
            strictness,
        ));
    }
    for field in ["license", "compatibility", "when_to_use", "homepage"] {
        if let Some(value) = mapping.get(field)
            && !matches!(value, Value::String(_) | Value::Null)
        {
            diagnostics.push(validate::wrong_type(field, &file, value));
        }
    }
    if let Some(value) = mapping.get("version")
        && !matches!(value, Value::String(_) | Value::Number(_))
    {
        diagnostics.push(validate::wrong_type("version", &file, value));
    }

    let skill = readout::read_out(mapping, split.body, dir);
    (Some(skill), diagnostics)
}

/// The description: present and non-empty, or the skill is skipped.
fn description_or_skip(
    mapping: &serde_json::Map<String, Value>,
    diagnostics: &mut Vec<Diagnostic>,
    file: &str,
    _strictness: Strictness,
) -> Option<String> {
    let present = mapping.get("description");
    let text = present.and_then(Value::as_str).map(str::trim);
    match (present, text) {
        (Some(Value::String(_)), Some(t)) if !t.is_empty() => Some(t.to_string()),
        (Some(value), _) => {
            let found = match value {
                Value::Null => "null",
                Value::Bool(_) => "a boolean",
                Value::Number(_) => "a number",
                Value::Array(_) => "a list",
                Value::Object(_) => "a mapping",
                Value::String(s) if s.trim().is_empty() => "an empty string",
                _ => "nothing",
            };
            diagnostics.push(error(
                KeyPath::new().key("description"),
                file,
                format!("description is missing or empty ({found}); the skill is skipped"),
            ));
            None
        }
        (None, _) => {
            diagnostics.push(error(
                KeyPath::new().key("description"),
                file,
                "description is missing; the skill is skipped",
            ));
            None
        }
    }
}

fn error(path: KeyPath, file: &str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(Severity::Error, path, file, message.into())
}

fn kind_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "list",
        Value::Object(_) => "mapping",
    }
}

#[cfg(test)]
#[path = "load_tests.rs"]
mod tests;
