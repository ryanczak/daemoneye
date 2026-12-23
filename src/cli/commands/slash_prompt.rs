//! The chat's `/prompt`: list, show, create, edit, delete and diff the
//! prompt roles, through the same cores as `daemoneye prompts`
//! (`cli::commands::prompts`). The pure decisions — [`prompt_action`], the
//! list body and the delete follow-up — are tested in
//! `slash_prompt_tests.rs`; the editor handoff is checked live at milestone
//! close (phase 11).

use super::*;

/// What one `/prompt <rest>` line asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PromptAction {
    /// `/prompt` or `/prompt list`: the role panel.
    List,
    /// `/prompt default` or `/prompt none`: back to the configured role.
    Default,
    /// `/prompt show <name>`: the role's text.
    Show(String),
    /// `/prompt create <name>`: a new role, opened in the editor.
    Create(String),
    /// `/prompt edit <name>`: the role, opened in the editor.
    Edit(String),
    /// `/prompt delete <name> [--yes]`.
    Delete { name: String, yes: bool },
    /// `/prompt diff [name]`: the on-disk copy against the built-in,
    /// `daemoneye` by default.
    Diff(Option<String>),
    /// A verb that needs a name got none: the one-line usage note.
    Usage(&'static str),
    /// Any other word: switch this chat to that role, as today.
    Switch(String),
}

/// The decision for one `/prompt` line, before anything acts on it.
pub(crate) fn prompt_action(rest: &str) -> PromptAction {
    let rest = rest.trim();
    let (verb, arg) = match rest.split_once(' ') {
        Some((v, a)) => (v, a.trim()),
        None => (rest, ""),
    };
    match verb {
        "" | "list" => PromptAction::List,
        "default" | "none" => PromptAction::Default,
        "show" => named(arg, "usage: /prompt show <name>", PromptAction::Show),
        "create" => named(arg, "usage: /prompt create <name>", PromptAction::Create),
        "edit" => named(arg, "usage: /prompt edit <name>", PromptAction::Edit),
        "delete" => {
            let mut words = arg.split_whitespace();
            let Some(name) = words.next() else {
                return PromptAction::Usage("usage: /prompt delete <name> [--yes]");
            };
            PromptAction::Delete {
                name: name.to_string(),
                yes: words.any(|w| w == "--yes"),
            }
        }
        "diff" => PromptAction::Diff(arg.split_whitespace().next().map(str::to_string)),
        _ => PromptAction::Switch(rest.to_string()),
    }
}

fn named(
    arg: &str,
    usage: &'static str,
    action: impl FnOnce(String) -> PromptAction,
) -> PromptAction {
    if arg.is_empty() {
        PromptAction::Usage(usage)
    } else {
        action(arg.to_string())
    }
}

/// The `/prompt` panel body over [`crate::config::role_rows`]: the active
/// role marked with `●` — `current`, or the configured role when the chat
/// has none — and the switch footer.
pub(crate) fn prompt_list_body(
    rows: &[crate::config::RoleRow],
    current: Option<&str>,
    configured: &str,
) -> Vec<String> {
    let active = current.unwrap_or(configured);
    let mut body = Vec::new();
    for row in rows {
        let marker = if row.name == active { "●" } else { " " };
        let kind = if row.built_in { "built-in" } else { "custom" };
        let state = row.state.map_or(String::new(), |s| format!(" ({s})"));
        let conf = if row.configured { " (configured)" } else { "" };
        body.push(format!("{marker} {} {kind}{state}{conf}", row.name));
    }
    body.push(String::new());
    body.push(
        "switch with: /prompt <name>  ·  reset: /prompt default  ·  \
         show · create · edit · delete · diff"
            .to_string(),
    );
    body
}

/// What `current_prompt` becomes after `/prompt delete <name> --yes`: when
/// the deleted role was the chat's active one, the chat goes back to the
/// configured role (`None`); any other outcome leaves it as it was.
pub(crate) fn current_prompt_after_delete(
    current: Option<&str>,
    name: &str,
    deleted: bool,
) -> Option<String> {
    if deleted && current == Some(name) {
        None
    } else {
        current.map(str::to_string)
    }
}

pub(in crate::cli::commands) async fn cmd_prompt(ctx: SlashCtx<'_>, rest: &str) {
    let SlashCtx {
        renderer,
        current_prompt,
        ..
    } = ctx;
    match prompt_action(rest) {
        PromptAction::List => {
            let configured = crate::config::current().ai.role.clone();
            let rows = crate::config::role_rows(&configured);
            let body = prompt_list_body(&rows, current_prompt.as_deref(), &configured);
            let _ = renderer.commit_panel("prompts", &body, false);
        }
        PromptAction::Default => {
            *current_prompt = None;
            note(renderer, "✓ using the daemon default role");
        }
        PromptAction::Show(name) => match crate::cli::commands::prompts::prompts_show(&name) {
            Ok((text, 0, _)) => {
                let body: Vec<String> = text.lines().map(str::to_string).collect();
                let _ = renderer.commit_panel(&name, &body, false);
            }
            Ok((text, _, _)) => note(renderer, text.trim_end()),
            Err(e) => note(renderer, &format!("✗ {e}")),
        },
        PromptAction::Diff(name) => {
            let name = name.unwrap_or_else(|| "daemoneye".to_string());
            match crate::cli::commands::prompts::prompts_diff_report(&name) {
                Ok(()) => note(
                    renderer,
                    &format!("✓ {name}.md matches the built-in prompt"),
                ),
                Err((text, 2)) => note(renderer, text.trim_end()),
                Err((text, _)) => {
                    let body: Vec<String> = text.lines().map(str::to_string).collect();
                    let _ = renderer.commit_panel(&format!("diff {name}"), &body, false);
                }
            }
        }
        PromptAction::Delete { name, yes } => {
            delete_role(renderer, current_prompt, &name, yes).await;
        }
        PromptAction::Create(name) => {
            let text = run_role_editor(renderer, move |editor| {
                crate::cli::commands::prompts::prompts_create(&name, None, editor)
            })
            .await;
            note(renderer, &text);
        }
        PromptAction::Edit(name) => {
            let text = run_role_editor(renderer, move |editor| {
                crate::cli::commands::prompts::prompts_edit(&name, editor)
            })
            .await;
            note(renderer, &text);
        }
        PromptAction::Usage(usage) => note(renderer, usage),
        PromptAction::Switch(name) => {
            if crate::config::role_text(&name).is_none() {
                note(
                    renderer,
                    &format!("✗ no role '{name}' with text (run /prompt to list)"),
                );
                return;
            }
            let msg = format!("✓ system prompt set to role '{name}'");
            *current_prompt = Some(name);
            note(renderer, &msg);
        }
    }
}

/// `/prompt delete`: without `--yes` nothing happens — the note names what
/// `delete_plan` would do and the line that confirms it. With `--yes` the
/// core runs, its text is a note, and a deleted active custom role sends
/// the chat back to the configured role.
async fn delete_role(
    renderer: &mut RatatuiRendererStdout,
    current_prompt: &mut Option<String>,
    name: &str,
    yes: bool,
) {
    use crate::config::DeletePlan;
    let configured = crate::config::current().ai.role.clone();
    let plan = crate::config::delete_plan(name, &configured);
    if !yes {
        let what = match &plan {
            DeletePlan::Remove { path } => format!("would remove {}", path.display()),
            DeletePlan::Restore { name } => {
                format!("would restore the built-in role '{name}' to its shipped text")
            }
            DeletePlan::Nothing { message } | DeletePlan::Refused { message } => message.clone(),
        };
        note(renderer, &what);
        if matches!(plan, DeletePlan::Remove { .. } | DeletePlan::Restore { .. }) {
            note(
                renderer,
                &format!("confirm with: /prompt delete {name} --yes"),
            );
        }
        return;
    }
    match crate::cli::commands::prompts::prompts_delete(name, true, &configured) {
        Ok((text, code, stderr)) => {
            note(renderer, text.trim_end());
            let deleted = code == 0 && !stderr && matches!(plan, DeletePlan::Remove { .. });
            let after = current_prompt_after_delete(current_prompt.as_deref(), name, deleted);
            if after != *current_prompt {
                *current_prompt = after;
                note(
                    renderer,
                    &format!("this chat now uses the configured role '{configured}'"),
                );
            }
        }
        Err(e) => note(renderer, &format!("✗ {e}")),
    }
}

/// Hand the terminal to the editor that `core` runs, and return its text.
/// Raw mode goes off while the editor owns the screen (fd 0 stays blocking,
/// so the editor reads it; nothing else draws — the chat loop is inside this
/// dispatch, and the presence pushes wait in their channel), and the guard
/// restores raw mode, turns bracketed paste and focus reporting back on (an
/// editor such as vim turns both off as it exits) and re-pins the viewport
/// on every exit path.
async fn run_role_editor(
    r: &mut RatatuiRendererStdout,
    core: impl FnOnce(&str) -> anyhow::Result<(String, i32, bool)> + Send + 'static,
) -> String {
    let guard = crate::cli::viewer::AltScreenGuard::new(|| {
        let _ = crossterm::terminal::enable_raw_mode();
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::event::EnableBracketedPaste,
            crossterm::event::EnableFocusChange
        );
        r.reanchor();
    });
    let _ = crossterm::terminal::disable_raw_mode();
    let editor = crate::cli::commands::prompts::editor_command();
    let outcome = tokio::task::spawn_blocking(move || core(&editor)).await;
    drop(guard);
    match outcome {
        Ok(Ok((text, _, _))) => text.trim_end().to_string(),
        Ok(Err(e)) => format!("✗ {e}"),
        Err(e) => format!("✗ the editor turn failed: {e}"),
    }
}

#[cfg(test)]
#[path = "slash_prompt_tests.rs"]
mod tests;
