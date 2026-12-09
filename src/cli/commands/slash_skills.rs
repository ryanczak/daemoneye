//! The `/skills` slash command: a pure render over a scan of the skills
//! directory, plus the `/skill <name> [args]` handler that sends a turn
//! with a `SkillInvocation`.

use super::{SlashCtx, note};
use crate::cli::render_ratatui::RatatuiRendererStdout;

/// The description width a `/skills` row shows before eliding it.
const DESCRIPTION_WIDTH: usize = 60;

/// Render the `/skills` panel body over a scan. Pure so it is testable
/// without a terminal; the caller does the scan against `skills_dir()`.
pub(super) fn render_skill_list(
    scan: &crate::skills::store::Scan,
    root: &std::path::Path,
) -> Vec<String> {
    let cfg = crate::config::current();
    if !cfg.skills.enabled {
        return vec!["skills are disabled ([skills] enabled = false in config.toml)".to_string()];
    }
    if scan.entries.is_empty() && scan.missing.is_empty() {
        return vec![format!(
            "no skills installed in {} — install one with `daemoneye skill install <source>`",
            root.display()
        )];
    }
    scan.entries.iter().map(skill_row).collect()
}

/// One `/skills` row: `name [hint] — description  (tags…)`.
fn skill_row(entry: &crate::skills::store::Entry) -> String {
    let hint = entry
        .skill
        .as_ref()
        .and_then(|s| s.argument_hint.as_deref())
        .unwrap_or_default();
    let name = if hint.is_empty() {
        entry.name.clone()
    } else {
        format!("{} {hint}", entry.name)
    };
    let description = entry
        .skill
        .as_ref()
        .map(|s| s.description.as_str())
        .unwrap_or("");
    let mut tags: Vec<String> = Vec::new();
    if let Some(skill) = &entry.skill {
        if !skill.model_invocable {
            tags.push("user only".to_string());
        }
        if !skill.user_invocable {
            tags.push("model only".to_string());
        }
    }
    let missing = entry
        .skill
        .as_ref()
        .map(|s| s.requirements.missing(&crate::skills::readiness::RealHost));
    match missing {
        Some(m) if !m.is_empty() => {
            tags.push(format!(
                "not ready: {}",
                m.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        _ => {}
    }
    if entry.skill.is_none()
        || entry
            .diagnostics
            .iter()
            .any(|d| d.severity == crate::config::diagnostic::Severity::Error)
    {
        tags.push("invalid".to_string());
    }
    let tags_line = if tags.is_empty() {
        String::new()
    } else {
        format!("  ({})", tags.join("; "))
    };
    format!(
        "{name} — {}{tags_line}",
        cut(description, DESCRIPTION_WIDTH)
    )
}

/// Cut `text` to at most `max` characters, appending `…` when cut.
fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max).collect();
    format!("{kept}…")
}

/// `/skill <name> [args]`: split the rest of the line into the name and the
/// argument string. `None` when no name was typed (the caller prints usage).
pub(super) fn parse_skill_command(rest: &str) -> Option<(String, String)> {
    let rest = rest.trim();
    let (name, args) = match rest.split_once(char::is_whitespace) {
        Some((n, a)) => (n, a.trim()),
        None => (rest, ""),
    };
    if name.is_empty() {
        return None;
    }
    Some((name.to_string(), args.to_string()))
}

/// The usage line `/skill` with no name prints.
pub(super) const SKILL_USAGE: &str = "usage: /skill <name> [args]  (see /skills)";

// ── /skills and /skill ───────────────────────────────────────────────────────

/// `/skills` — list the installed skills. Client-side: the chat client runs
/// as the daemon's user on the daemon's host, as `/prompt` already assumes
/// when it reads the prompts directory. No daemon request.
pub(super) fn cmd_skills(r: &mut RatatuiRendererStdout) {
    let root = crate::config::skills_dir();
    let scan = crate::skills::store::scan(&root);
    let body = render_skill_list(&scan, &root);
    let _ = r.commit_panel("skills", &body, false);
}

/// `/skill <name> [args]` — send a turn whose user message is the skill's
/// activated instructions plus the arguments. The daemon refuses or injects.
pub(super) async fn cmd_skill(ctx: SlashCtx<'_>, rest: &str) {
    let Some((name, arguments)) = parse_skill_command(rest) else {
        note(ctx.renderer, SKILL_USAGE);
        return;
    };
    // The echo and the transcript show what the user typed, so `query` is
    // the line as typed; the daemon's `skill` field carries the split.
    let query = if arguments.is_empty() {
        format!("/skill {name}")
    } else {
        format!("/skill {name} {arguments}")
    };
    let skill = Some(crate::ipc::SkillInvocation { name, arguments });
    let mut typeahead = crate::cli::commands::stream::Typeahead::default();
    let result = crate::cli::commands::stream::ask_with_session_ratatui(
        crate::cli::commands::stream::QueryArgs {
            query,
            prompt_override: ctx.current_prompt.as_deref(),
            skill,
        },
        Some(ctx.session_id),
        ctx.approval,
        crate::cli::commands::stream::RatatuiQueryCtx {
            chat_width: Some(ctx.chat_width),
            renderer: ctx.renderer,
            stdin: ctx.stdin,
            transcript: ctx.transcript,
            typeahead: &mut typeahead,
            status: ctx.status,
            sb: ctx.sb,
        },
    )
    .await;
    if let Err(e) = result {
        note(ctx.renderer, &format!("✗ {e}"));
    }
}

#[cfg(test)]
#[path = "slash_skills_tests.rs"]
mod tests;
