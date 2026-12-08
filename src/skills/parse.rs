//! `SKILL.md` parsing: frontmatter fences, the size cap, and the YAML →
//! `serde_json::Value` parse with the unquoted-colon retry (design § 2,
//! agentskills.io "parse leniently").

use serde_json::Value;

/// How strictly the caller treats lenient-parse recoveries and standard
/// violations: a `Warning` when loading installed skills, an `Error` when
/// installing or authoring one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strictness {
    Load,
    Install,
}

/// The frontmatter is larger than the 64 KiB cap: an `Error`, and the text
/// is never handed to the YAML parser.
const MAX_FRONTMATTER_BYTES: usize = 64 * 1024;

/// One `SKILL.md` split into its parts, before validation.
pub struct Split<'a> {
    /// The YAML frontmatter text, between the fences.
    pub frontmatter: &'a str,
    /// Everything after the closing fence, verbatim.
    pub body: &'a str,
}

/// The reason a `SKILL.md` could not be read at all (an `Error` with no
/// skill, at both strictnesses).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitError {
    NoFrontmatter,
    TooLarge,
}

/// Split `text` into frontmatter and body. The text must open with a `---`
/// line (after an optional UTF-8 BOM); the frontmatter ends at the next
/// `---` line. `\r\n` line endings are accepted. Frontmatter over 64 KiB is
/// a [`SplitError::TooLarge`] and is never handed to the YAML parser.
pub fn split(text: &str) -> Result<Split<'_>, SplitError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Some((opener, after_opener)) = split_after_first_line(text) else {
        return Err(SplitError::NoFrontmatter);
    };
    if opener != "---" {
        return Err(SplitError::NoFrontmatter);
    }
    let mut consumed = 0usize;
    let mut fence_len = 0usize;
    let mut closed = false;
    for line in after_opener.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\r', '\n']);
        consumed += line.len();
        if bare == "---" {
            fence_len = line.len();
            closed = true;
            break;
        }
    }
    if !closed {
        return Err(SplitError::NoFrontmatter);
    }
    // `fence_len` is the closing fence line in full (`---`, `---\r\n` or
    // `---\n`); the frontmatter is everything before it.
    let frontmatter = &after_opener[..consumed - fence_len];
    let frontmatter = frontmatter.strip_suffix('\n').unwrap_or(frontmatter);
    let frontmatter = frontmatter.strip_suffix('\r').unwrap_or(frontmatter);
    if frontmatter.len() > MAX_FRONTMATTER_BYTES {
        return Err(SplitError::TooLarge);
    }
    Ok(Split {
        frontmatter,
        body: &after_opener[consumed..],
    })
}

/// The first line of `text` without its terminator, and the rest.
fn split_after_first_line(text: &str) -> Option<(&str, &str)> {
    let end = text.find('\n').map(|i| i + 1).unwrap_or(text.len());
    if text.is_empty() {
        return None;
    }
    let first = &text[..end];
    let rest = &text[end..];
    let bare = first.trim_end_matches(['\r', '\n']);
    if rest.is_empty() && first == bare {
        // A final line with no newline at all: there is no next line.
        return None;
    }
    Some((bare, rest))
}

/// Parse the frontmatter YAML into a `serde_json::Value`. On failure, retry
/// once with each top-level `key: value` line whose unquoted value contains
/// `": "` wrapped in double quotes (escaping `\` and `"`).
pub fn parse_yaml(frontmatter: &str) -> Result<(Value, bool), String> {
    parse_once(frontmatter)
        .map(|value| (value, false))
        .or_else(|first| {
            let repaired = quote_ambiguous_values(frontmatter);
            parse_once(&repaired)
                .map(|value| (value, true))
                .map_err(|second| {
                    format!("first error: {first}; after quoting ambiguous values: {second}")
                })
        })
}

fn parse_once(text: &str) -> Result<Value, String> {
    serde_saphyr::from_str::<Value>(text).map_err(|e| e.to_string())
}

/// Quote the value of each top-level `key: value` line whose unquoted value
/// contains `": "` — the one shape a lenient parse sees fail (an unquoted
/// colon, `description: Use when: things happen`).
fn quote_ambiguous_values(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for line in text.lines() {
        out.push_str(&maybe_quote(line));
        out.push('\n');
    }
    out
}

fn maybe_quote(line: &str) -> String {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        return line.to_string();
    }
    let Some((key, value)) = line.split_once(": ") else {
        return line.to_string();
    };
    if key.contains(' ') && !key.trim_start().starts_with('-') {
        return line.to_string();
    }
    let value = value.trim();
    if value.starts_with('"') || value.starts_with('[') || value.starts_with('{') {
        return line.to_string();
    }
    if !value.contains(": ") {
        return line.to_string();
    }
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    format!("{key}: \"{escaped}\"")
}

#[cfg(test)]
#[path = "parse_tests.rs"]
mod tests;
