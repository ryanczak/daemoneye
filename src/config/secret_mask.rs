//! The secret-literal side of `config::edit`: find every string literal
//! sitting at a secret path in a parsed `config.toml`, refuse new ones,
//! and mask them for the approval panel's diff.

use toml_edit;

use super::edit::EditError;
use super::schema::secret_paths;

/// The secret paths as segment lists, `*` matching any one segment (a map
/// key or an array element) — the matching `show.rs` does.
fn secret_patterns() -> Vec<Vec<String>> {
    secret_paths()
        .iter()
        .map(|p| p.split('.').map(str::to_string).collect())
        .collect()
}

/// One step of a path inside a parsed document: a table key, or an array
/// element. Paths stay segment lists — a name may itself contain a `.`
/// (`models."gpt-4.1"`), so they are never joined and split again.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PathSeg {
    Key(String),
    Element(usize),
}

fn at_secret(path: &[PathSeg], patterns: &[Vec<String>]) -> bool {
    patterns.iter().any(|pattern| {
        pattern.len() == path.len()
            && pattern.iter().zip(path).all(|(p, seg)| match seg {
                PathSeg::Key(name) => p == "*" || p == name,
                PathSeg::Element(_) => p == "*",
            })
    })
}

/// Call `f` on every string literal sitting at a secret path in `table`,
/// with its path. Walks standard, inline and array-of-tables tables, and
/// inline arrays.
fn visit_secret_literals(
    table: &mut dyn toml_edit::TableLike,
    path: &mut Vec<PathSeg>,
    patterns: &[Vec<String>],
    f: &mut dyn FnMut(&[PathSeg], &mut toml_edit::Value),
) {
    let keys: Vec<String> = table.iter().map(|(k, _)| k.to_string()).collect();
    for key in keys {
        let Some(item) = table.get_mut(&key) else {
            continue;
        };
        path.push(PathSeg::Key(key));
        match item {
            toml_edit::Item::Table(t) => visit_secret_literals(t, path, patterns, f),
            toml_edit::Item::ArrayOfTables(array) => {
                for (i, element) in array.iter_mut().enumerate() {
                    path.push(PathSeg::Element(i));
                    visit_secret_literals(element, path, patterns, f);
                    path.pop();
                }
            }
            toml_edit::Item::Value(value) => visit_value(value, path, patterns, f),
            toml_edit::Item::None => {}
        }
        path.pop();
    }
}

fn visit_value(
    value: &mut toml_edit::Value,
    path: &mut Vec<PathSeg>,
    patterns: &[Vec<String>],
    f: &mut dyn FnMut(&[PathSeg], &mut toml_edit::Value),
) {
    match value {
        toml_edit::Value::String(_) if at_secret(path, patterns) => f(path, value),
        toml_edit::Value::InlineTable(inline) => visit_secret_literals(inline, path, patterns, f),
        toml_edit::Value::Array(array) => {
            for (i, element) in array.iter_mut().enumerate() {
                path.push(PathSeg::Element(i));
                visit_value(element, path, patterns, f);
                path.pop();
            }
        }
        _ => {}
    }
}

/// Every secret literal in `text`, as `(path, value)`.
fn secret_literals(text: &str, patterns: &[Vec<String>]) -> Vec<(Vec<PathSeg>, String)> {
    let Ok(mut doc) = text.parse::<toml_edit::DocumentMut>() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    visit_secret_literals(
        doc.as_table_mut(),
        &mut Vec::new(),
        patterns,
        &mut |path, value| {
            if let Some(text) = value.as_str() {
                out.push((path.to_vec(), text.to_string()));
            }
        },
    );
    out
}

/// Refuse a candidate that holds a string literal at a secret path unless
/// the current file holds the same literal at the same path. The `{ env }`
/// and `{ file }` forms pass.
pub(super) fn refuse_new_secret_literals(
    current_text: &str,
    candidate: &str,
) -> Result<(), EditError> {
    let patterns = secret_patterns();
    let current = secret_literals(current_text, &patterns);
    let new_literal = secret_literals(candidate, &patterns)
        .into_iter()
        .any(|literal| !current.contains(&literal));
    if new_literal {
        return Err(EditError::Invalid(
            "a secret is never set as a literal: use `{ env = \"NAME\" }` or `{ file = \"PATH\" }`"
                .to_string(),
        ));
    }
    Ok(())
}

/// `text` as an approval panel may show it: every literal at a secret path
/// masked as `"<secret>"`, then the masking filter over the whole text.
pub fn masked_text(text: &str) -> String {
    crate::ai::mask_sensitive(&mask_secrets(text))
}

/// Mask every string literal at a secret path in `text` with
/// `"<secret>"`, by editing a parsed copy with `toml_edit`. The value's
/// decor is kept, so a trailing comment still shows in the diff.
pub(super) fn mask_secrets(text: &str) -> String {
    let patterns = secret_patterns();
    let Ok(mut doc) = text.parse::<toml_edit::DocumentMut>() else {
        return text.to_string();
    };
    visit_secret_literals(
        doc.as_table_mut(),
        &mut Vec::new(),
        &patterns,
        &mut |_, value| {
            let mut masked = toml_edit::Value::from("<secret>");
            *masked.decor_mut() = value.decor().clone();
            *value = masked;
        },
    );
    doc.to_string()
}
