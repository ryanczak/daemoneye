//! The activation text-builder, shared by `activate_skill` (the model path,
//! `src/daemon/executor/dispatch_skills.rs`) and the daemon's `/skill` path
//! (`src/daemon/server/ask_skill.rs`). One lookup, one parts list, one
//! resources block — the two paths cannot drift. The model-only checks
//! (`disable-model-invocation`, the already-active note) stay with the
//! model path; the user-invocable check stays with the `/skill` path.

use super::readiness::RealHost;
use super::readout::Skill;
use super::store::Scan;

/// The most resource lines listed; the rest become `(+N more)`.
const RESOURCE_LIMIT: usize = 200;

/// What one activation produced. A refusal carries its reason without the
/// `Error: ` prefix — the model path prepends it, the `/skill` path sends it
/// as a bare `Response::Error`.
#[derive(Debug)]
pub enum Activation {
    /// No skill by this name: the reason lists the installed valid names.
    UnknownName(String),
    /// The skill's `SKILL.md` is invalid: the reason lists its `Error`
    /// diagnostics.
    Invalid(String),
    /// The activation text, the skill's directory name (the `active_skills`
    /// key) and the parsed skill, for the caller's own invocability checks.
    Ready {
        text: String,
        directory: String,
        skill: Box<Skill>,
    },
}

/// Build the activation for `name` over `scan`, substituting `arguments`.
/// Pure apart from the resource-directory read and the masking call.
pub fn build(scan: &Scan, name: &str, arguments: &str, session_id: Option<&str>) -> Activation {
    let Some(entry) = lookup(scan, name) else {
        return Activation::UnknownName(unknown_reason(scan, name));
    };
    let Some(skill) = &entry.skill else {
        return Activation::Invalid(invalid_reason(entry, name));
    };
    let substituted = super::activate::substitute(
        &skill.body,
        &entry.path,
        arguments,
        &skill.arguments,
        session_id,
    );
    let mut parts = Vec::new();
    parts.push(format!(
        "<skill_content name=\"{}\">\n{}\n</skill_content>",
        skill.name, substituted.body
    ));
    parts.push(format!("Skill directory: {}", entry.path.display()));
    let missing = skill.requirements.missing(&RealHost);
    if missing.is_empty() {
        parts.push("Ready.".to_string());
    } else {
        let list = missing
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        parts.push(format!("Not ready on this host — missing: {list}"));
    }
    if substituted.commands_neutralised {
        parts.push(
            "The skill asks to run shell commands inline; they were not run. You may run \
             them yourself with run_terminal_command, approved like any command."
                .to_string(),
        );
    }
    parts.push(
        "The skill's files live on the daemon host: its scripts run in daemon-host \
         shells, not with `host` on a remote machine."
            .to_string(),
    );
    parts.push(resources_block(&entry.path));
    Activation::Ready {
        text: crate::ai::mask_sensitive(&parts.join("\n")),
        directory: entry.name.clone(),
        skill: Box::new(skill.clone()),
    }
}

/// The scan's entry for `name`: a directory-name match first, then the first
/// valid skill in sorted order whose frontmatter name equals it.
fn lookup<'a>(scan: &'a Scan, name: &str) -> Option<&'a super::store::Entry> {
    if let Some(entry) = scan.entry(name) {
        return Some(entry);
    }
    scan.entries
        .iter()
        .find(|e| e.is_valid() && e.skill.as_ref().is_some_and(|s| s.name == name))
}

/// The refusal reason for an unknown name: the valid installed names, or none.
fn unknown_reason(scan: &Scan, name: &str) -> String {
    let valid: Vec<&str> = scan
        .entries
        .iter()
        .filter(|e| e.is_valid())
        .map(|e| e.name.as_str())
        .collect();
    if valid.is_empty() {
        format!("no skill named {name:?} — no skills are installed.")
    } else {
        format!(
            "no skill named {name:?}. Installed skills: {}.",
            valid.join(", ")
        )
    }
}

/// The refusal reason for an invalid skill: its `Error` diagnostics.
fn invalid_reason(entry: &super::store::Entry, name: &str) -> String {
    format!(
        "skill {name:?} is invalid and cannot be activated:\n{}",
        entry
            .diagnostics
            .iter()
            .filter(|d| d.severity == crate::config::diagnostic::Severity::Error)
            .map(|d| format!("- {d}"))
            .collect::<Vec<_>>()
            .join("\n")
    )
}

/// The `<skill_resources>` block: every other file under the directory, one
/// relative path per line, sorted; dot entries, `SKILL.md`/`skill.md` and
/// symlinks skipped; capped at 200 lines with `(+N more)`.
fn resources_block(dir: &std::path::Path) -> String {
    let mut files = Vec::new();
    collect_resources(dir, dir, &mut files);
    files.sort();
    let total = files.len();
    let mut out = String::from("<skill_resources>\n");
    for rel in files.iter().take(RESOURCE_LIMIT) {
        out.push_str(rel);
        out.push('\n');
    }
    if total > RESOURCE_LIMIT {
        out.push_str(&format!("(+{} more)\n", total - RESOURCE_LIMIT));
    }
    out.push_str("</skill_resources>");
    out
}

fn collect_resources(root: &std::path::Path, dir: &std::path::Path, out: &mut Vec<String>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for raw in read.flatten() {
        let name = raw.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name.eq_ignore_ascii_case("SKILL.md") {
            continue;
        }
        let path = raw.path();
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        if raw.file_type().map(|t| t.is_symlink()).unwrap_or(false) {
            continue;
        }
        if raw.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            collect_resources(root, &raw.path(), out);
        } else {
            out.push(rel.to_string_lossy().into_owned());
        }
    }
}
