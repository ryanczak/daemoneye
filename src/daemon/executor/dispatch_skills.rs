//! `activate_skill`'s executor arm (M47 phase 03a): look the skill up in the
//! store, substitute its body, and answer with the content, directory,
//! readiness, resources — or a refusal with no side effect. Masked like every
//! result that can carry text the model echoes. A child module of
//! `src/daemon/executor/mod.rs`.

use super::*;

use crate::ai::types::SkillCall;

/// The most resource lines listed; the rest become `(+N more)`.
const RESOURCE_LIMIT: usize = 200;

/// The `skills` group's `SkillCall` arm: `list_skills` for now. The
/// refusals carry `activate_skill`'s wording, so the model sees one reason
/// for the whole group.
pub(super) async fn dispatch_skill_call<C>(
    call: &SkillCall,
    id: &str,
    client: &mut C,
    is_ghost: bool,
    _sessions: &SessionStore,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let SkillCall::List {} = call else {
        // `route` sends the writers to `dispatch_skills_write`.
        let text = "Error: a skill writer reached list_skills (internal routing error).";
        return send_result(client, id, text).await;
    };
    let config = crate::config::current();
    if !config.skills.enabled {
        let text = "Error: skills are disabled ([skills] enabled = false in config.toml).";
        return send_result(client, id, text).await;
    }
    if is_ghost {
        let text = "Error: a Ghost Shell cannot list skills (only the skills its \
                    runbook or agent names may be used, and none can be named yet).";
        return send_result(client, id, text).await;
    }
    let skills_dir = crate::config::skills_dir();
    let scan = crate::skills::store::scan(&skills_dir);
    if scan.entries.is_empty() && scan.missing.is_empty() {
        let text = format!(
            "No skills are installed in {}. Install one with \
             `daemoneye skill install <source>`, or ask the user to.",
            skills_dir.display()
        );
        return send_result(client, id, &text).await;
    }
    let text = crate::ai::mask_sensitive(&crate::skills::listing::render_tool(&scan, &skills_dir));
    send_result(client, id, &text).await
}

pub(super) async fn dispatch<C>(
    name: &str,
    arguments: Option<&str>,
    id: &str,
    client: &mut C,
    session_id: Option<&str>,
    is_ghost: bool,
    sessions: &SessionStore,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let config = crate::config::current();
    if !config.skills.enabled {
        let text = "Error: skills are disabled ([skills] enabled = false in config.toml).";
        return send_result(client, id, text).await;
    }
    if is_ghost {
        let text = "Error: a Ghost Shell cannot activate a skill (only the skills its \
                    runbook or agent names may be used, and none can be named yet).";
        return send_result(client, id, text).await;
    }
    let skills_dir = crate::config::skills_dir();
    let scan = crate::skills::store::scan(&skills_dir);
    let entry = match lookup(&scan, name) {
        Some(entry) => entry,
        None => return unknown_name(client, id, &scan, name).await,
    };
    let Some(skill) = &entry.skill else {
        let text = format!(
            "Error: skill {name:?} is invalid and cannot be activated:\n{}",
            entry
                .diagnostics
                .iter()
                .filter(|d| d.severity == crate::config::diagnostic::Severity::Error)
                .map(|d| format!("- {d}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
        return send_result(client, id, &text).await;
    };
    if !skill.model_invocable {
        let text = format!(
            "Error: skill {name:?} sets disable-model-invocation: true — only the user \
             can run it (with /skill)."
        );
        return send_result(client, id, &text).await;
    }
    let arguments = arguments.unwrap_or("");
    if let Some(sid) = session_id {
        let already = with_sessions(sessions, |store| {
            store
                .get(sid)
                .is_some_and(|session| session.active_skills.contains(&entry.name))
        });
        if already {
            let text = format!(
                "Skill {name:?} is already active in this session — its instructions are \
                 already in the conversation."
            );
            return send_result(client, id, &text).await;
        }
    }
    let session_id_for_sub = session_id;
    let substituted = crate::skills::activate::substitute(
        &skill.body,
        &entry.path,
        arguments,
        &skill.arguments,
        session_id_for_sub,
    );
    let mut parts = Vec::new();
    parts.push(format!(
        "<skill_content name=\"{}\">\n{}\n</skill_content>",
        skill.name, substituted.body
    ));
    parts.push(format!("Skill directory: {}", entry.path.display()));
    let missing = skill
        .requirements
        .missing(&crate::skills::readiness::RealHost);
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
    let text = crate::ai::mask_sensitive(&parts.join("\n"));
    if let Some(sid) = session_id {
        with_sessions(sessions, |store| {
            // Keyed by directory name, whichever name the call used.
            if let Some(session) = store.get_mut(sid) {
                session.active_skills.insert(entry.name.clone());
                session.persistence.dirty = true;
            }
        });
    }
    send_result(client, id, &text).await
}

/// Send the text as the tool's result and return the same text as the
/// outcome.
async fn send_result<C>(client: &mut C, id: &str, text: &str) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    client
        .send(Response::ToolResult {
            tool_call_id: id.to_string(),
            output: text.to_string(),
        })
        .await?;
    Ok(ToolCallOutcome::Result(text.to_string()))
}

/// The scan's entry for `name`: a directory-name match first, then the first
/// valid skill in sorted order whose frontmatter name equals it.
fn lookup<'a>(
    scan: &'a crate::skills::store::Scan,
    name: &str,
) -> Option<&'a crate::skills::store::Entry> {
    if let Some(entry) = scan.entry(name) {
        return Some(entry);
    }
    scan.entries
        .iter()
        .find(|e| e.is_valid() && e.skill.as_ref().is_some_and(|s| s.name == name))
}

/// The refusal for an unknown name: the valid installed names, or none.
async fn unknown_name<C>(
    client: &mut C,
    id: &str,
    scan: &crate::skills::store::Scan,
    name: &str,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let valid: Vec<&str> = scan
        .entries
        .iter()
        .filter(|e| e.is_valid())
        .map(|e| e.name.as_str())
        .collect();
    let text = if valid.is_empty() {
        format!("Error: no skill named {name:?} — no skills are installed.")
    } else {
        format!(
            "Error: no skill named {name:?}. Installed skills: {}.",
            valid.join(", ")
        )
    };
    send_result(client, id, &text).await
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

#[cfg(test)]
#[path = "dispatch_skills_tests.rs"]
mod tests;
