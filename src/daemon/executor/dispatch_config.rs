//! `execute_tool_call`'s arms for the config tools (M46 08c1):
//! `find_config_keys` and `explain_config_key` read; `set_config` and
//! `unset_config` change `config.toml` through the edit core — the
//! candidate is checked before any prompt, the prompt is always asked with
//! secrets masked, a ghost is refused, and the result carries the reload.
//! A child module of `src/daemon/executor/mod.rs`.

use super::ToolCallOutcome;
use super::file_ops::await_edit_file_response;
use crate::ai::ConfigCall;
use crate::config::edit::{Edit, EditError, masked_text, plan_edit, write_config_atomically};
use crate::config::schema::ReloadClass;
use crate::ipc::Response;

/// The most rows `find_config_keys` returns.
const FIND_LIMIT: usize = 20;

pub(super) async fn dispatch<C>(
    call: &ConfigCall,
    id: &str,
    client: &mut C,
    is_ghost: bool,
    session_id: Option<&str>,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    match call {
        ConfigCall::FindConfigKeys { query } => {
            Ok(ToolCallOutcome::Result(find_config_keys(query)))
        }
        ConfigCall::ExplainConfigKey { key } => {
            Ok(ToolCallOutcome::Result(explain_config_key(key)))
        }
        ConfigCall::SetConfig { key, value } => {
            let edit = Edit::Set {
                key: key.clone(),
                value: value.clone(),
            };
            change_config(id, edit, key, is_ghost, session_id, client).await
        }
        ConfigCall::UnsetConfig { key } => {
            let edit = Edit::Unset { key: key.clone() };
            change_config(id, edit, key, is_ghost, session_id, client).await
        }
    }
}

/// The keys whose path or description holds the query's words, best first:
/// a word in the path counts 2, a word only in the description 1; a tie
/// goes to the shorter path.
pub(super) fn find_config_keys(query: &str) -> String {
    let mut words: Vec<String> = query
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    words.sort();
    words.dedup();
    let mut hits: Vec<(usize, crate::config::reference::ReferenceRow)> =
        crate::config::reference::reference_rows()
            .into_iter()
            .filter_map(|row| {
                let path = row.path.to_ascii_lowercase();
                let description = row.description.to_ascii_lowercase();
                let score: usize = words
                    .iter()
                    .map(|w| {
                        if path.contains(w.as_str()) {
                            2
                        } else if description.contains(w.as_str()) {
                            1
                        } else {
                            0
                        }
                    })
                    .sum();
                (score > 0).then_some((score, row))
            })
            .collect();
    if hits.is_empty() {
        return format!(
            "no config key matches \"{query}\" — try other words (a section name such as \
             `webhook`, or what the setting does)"
        );
    }
    hits.sort_by(|(a, ra), (b, rb)| b.cmp(a).then(ra.path.len().cmp(&rb.path.len())));
    hits.into_iter()
        .take(FIND_LIMIT)
        .map(|(_, row)| {
            format!(
                "{} — {} — {}",
                row.path,
                row.type_words,
                first_sentence(&row.description)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn first_sentence(text: &str) -> &str {
    match text.find(". ") {
        Some(at) => &text[..=at],
        None => text,
    }
}

/// A key's documentation, then its current effective value (secrets
/// masked), or `not set`.
pub(super) fn explain_config_key(key: &str) -> String {
    let doc = match crate::config::explain::explain(key) {
        Ok(doc) => doc,
        Err(e) => return format!("Error: {e}"),
    };
    let text = std::fs::read_to_string(crate::config::config_path()).unwrap_or_default();
    let cfg = crate::config::current();
    let current = match crate::config::show::show_lines(&cfg, &text, Some(key), false) {
        Ok(lines) if lines.is_empty() => "not set".to_string(),
        Ok(lines) => lines
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
        Err(e) => format!("unavailable: {e}"),
    };
    format!("{doc}\n\ncurrent value:\n{current}")
}

/// `set_config` / `unset_config`: refuse a ghost; plan through the edit
/// core (a refusal or an empty diff returns with no prompt); ask, always,
/// with secrets masked; write; reload.
async fn change_config<C>(
    id: &str,
    edit: Edit,
    key: &str,
    is_ghost: bool,
    session_id: Option<&str>,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let result = |text: String| Ok(ToolCallOutcome::Result(text));
    if is_ghost {
        return result(
            "Error: a Ghost Shell cannot change the daemon's config (requires user approval)."
                .to_string(),
        );
    }
    let (op, done) = match edit {
        Edit::Set { .. } => ("set", "Set"),
        Edit::Unset { .. } => ("unset", "Unset"),
    };
    let path = crate::config::config_path();
    let current = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return result(format!("Error: reading {}: {e}", path.display())),
    };
    let plan = match plan_edit(&path, &current, &edit) {
        Ok(plan) => plan,
        Err(EditError::Invalid(reason)) => {
            return result(format!("Error: {reason} — config.toml is unchanged."));
        }
        Err(EditError::Refused(errors)) => {
            let lines: Vec<String> = errors.iter().map(ToString::to_string).collect();
            return result(format!(
                "Error: {} — config.toml is unchanged.",
                lines.join("\n")
            ));
        }
    };
    if plan.diff.is_empty() {
        return result("nothing changed".to_string());
    }

    client
        .send(Response::EditFilePrompt {
            id: id.to_string(),
            path: path.display().to_string(),
            operation: "edit".to_string(),
            existing_content: Some(masked_text(&current)),
            new_content: Some(masked_text(&plan.candidate)),
            dest_path: None,
            sudo: false,
            always_asked: true,
            takes_effect: Some(
                match plan.reload {
                    ReloadClass::Live => "live",
                    ReloadClass::Restart => "restart",
                }
                .to_string(),
            ),
        })
        .await?;
    if let Err(outcome) = await_edit_file_response(id, client).await? {
        return Ok(outcome);
    }

    if let Err(e) = write_config_atomically(&path, &current, &plan.candidate) {
        return result(format!("Error: {e:#} — config.toml is unchanged."));
    }
    crate::daemon::utils::log_event(
        "config_edit",
        serde_json::json!({ "session": session_id.unwrap_or("-"), "key": key, "op": op }),
    );
    let mut text = format!(
        "{done} {key}.\ntakes effect: {}",
        match plan.reload {
            ReloadClass::Live => "live (on reload)",
            ReloadClass::Restart => "restart (at the next daemon start)",
        }
    );
    for warning in &plan.warnings {
        text.push('\n');
        text.push_str(&warning.to_string());
    }
    text.push_str(&format_edit_reload_report());
    result(text)
}

/// Run the phase-19 reload and render its outcome the way `daemoneye
/// reload` does. The formatting seam takes the error only: the applied /
/// restart-required lists come out of [`crate::config::format_reload`]
/// directly, so the wording stays in one place.
pub(in crate::daemon::executor) fn format_edit_reload_report() -> String {
    match crate::config::daemon_reload() {
        Ok(outcome) => format!(
            "\n\nReload: {}",
            crate::config::format_reload(
                &outcome.applied,
                &outcome.restart_required,
                &outcome.warnings
            )
        ),
        Err(e) => format!(
            "\n\nThe write succeeded, but the reload refused it: {e:#}. \
             Restart the daemon (or run `daemoneye reload`) to pick it up."
        ),
    }
}

#[cfg(test)]
#[path = "dispatch_config_tests.rs"]
mod tests;
