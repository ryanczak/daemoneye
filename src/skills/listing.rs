//! The skill listing renderer, shared by `daemoneye skill list` (CLI) and
//! the `list_skills` tool (deferred `skills` group). The CLI form is one
//! `name  status  valid  readiness  description` line per entry; the tool
//! form adds the lock origin (or `untracked`) and the skill's ignored
//! fields. Nothing here installs, updates or removes; the disk is read by
//! the caller's scan.

use std::path::Path;

use crate::skills::readiness::RealHost;
use crate::skills::store::{Entry, Scan};

/// `skill list` — one line per entry, or `no skills installed in <path>`.
pub fn render_list(scan: &Scan, root: &Path) -> String {
    if scan.entries.is_empty() && scan.missing.is_empty() {
        return format!("no skills installed in {}\n", root.display());
    }
    let mut out = String::new();
    for entry in &scan.entries {
        out.push_str(&cli_line(entry));
    }
    for (name, _entry) in &scan.missing {
        out.push_str(&format!("{name}  missing  invalid\n"));
    }
    out
}

/// One `skill list` line: name, status, valid/invalid, readiness, description.
fn cli_line(entry: &Entry) -> String {
    format!(
        "{}  {}  {}  {}  {}\n",
        entry.name,
        entry.status.render(),
        entry.valid_word(),
        readiness_word(entry),
        cut(description_of(entry), 60)
    )
}

/// The `list_skills` tool's form: one block per entry, plus the missing
/// lock entries, masked like any result that can carry text the model
/// echoes. An empty scan says so and names the directory.
pub fn render_tool(scan: &Scan, root: &Path) -> String {
    if scan.entries.is_empty() && scan.missing.is_empty() {
        return format!("No skills are installed in {}.", root.display());
    }
    let mut out = String::new();
    for entry in &scan.entries {
        out.push_str(&format!(
            "{}  {}  {}  {}  {}\n",
            entry.name,
            entry.status.render(),
            entry.valid_word(),
            readiness_word(entry),
            origin_word(entry)
        ));
        let description = description_of(entry);
        if !description.is_empty() {
            out.push_str(&format!("  description: {}\n", cut(description, 60)));
        }
        let ignored = entry
            .skill
            .as_ref()
            .map(|s| s.ignored.as_slice())
            .unwrap_or_default();
        if !ignored.is_empty() {
            out.push_str(&format!("  ignored: {}\n", ignored.join(", ")));
        }
    }
    for (name, _entry) in &scan.missing {
        out.push_str(&format!(
            "{name}  missing  invalid  (a lock entry with no directory)\n"
        ));
    }
    out
}
/// The readiness column: `ready`, `needs: …`, or `needs: unknown (invalid)`
/// for a directory whose skill did not parse.
fn readiness_word(entry: &Entry) -> String {
    match &entry.skill {
        Some(skill) => {
            let missing = skill.requirements.missing(&RealHost);
            if missing.is_empty() {
                "ready".to_string()
            } else {
                format!(
                    "needs: {}",
                    missing
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
        }
        None => "needs: unknown (invalid)".to_string(),
    }
}

/// The origin column, tool form only: the lock entry's origin, or
/// `untracked` with no lock entry.
fn origin_word(entry: &Entry) -> &'static str {
    match &entry.lock_entry {
        Some(lock) => match lock.origin {
            crate::skills::lock::Origin::Installed => "installed",
            crate::skills::lock::Origin::Authored => "authored",
        },
        None => "untracked",
    }
}

fn description_of(entry: &Entry) -> &str {
    entry
        .skill
        .as_ref()
        .map(|s| s.description.as_str())
        .unwrap_or("")
}

/// Cut `text` to at most `max` characters, appending `…` when cut.
fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max).collect();
    format!("{cut}…")
}

#[cfg(test)]
#[path = "listing_tests.rs"]
mod tests;
