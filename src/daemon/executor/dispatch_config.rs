//! `execute_tool_call`'s arms for the config tools (M46 08c1):
//! `find_config_keys` and `explain_config_key` read; `set_config` and
//! `unset_config` change `config.toml` through the edit core — the
//! candidate is checked before any prompt, the prompt is always asked with
//! secrets masked, a ghost is refused, and the result carries the reload.
//! `set_config_secret` (08d) is the same flow with the value asked through
//! `CredentialPrompt` — see `dispatch_config_secret.rs`.
//! A child module of `src/daemon/executor/mod.rs`.

use super::ToolCallOutcome;
use crate::ai::ConfigCall;
use crate::config::edit::{Edit, EditError, EditPlan, plan_edit, write_config_atomically};
use crate::config::schema::ReloadClass;

/// The most rows `find_config_keys` returns.
const FIND_LIMIT: usize = 20;

/// Refuse what must never reach the panel, then dispatch the call.
#[allow(clippy::too_many_arguments)]
pub(super) async fn dispatch<C>(
    call: &ConfigCall,
    id: &str,
    client: &mut C,
    is_ghost: bool,
    session_id: Option<&str>,
    runs: &crate::daemon::run::RunRegistry,
    sessions: &crate::daemon::session::SessionStore,
    human: bool,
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
            change_config(id, edit, key, is_ghost, session_id, sessions, human, client).await
        }
        ConfigCall::UnsetConfig { key } => {
            let edit = Edit::Unset { key: key.clone() };
            change_config(id, edit, key, is_ghost, session_id, sessions, human, client).await
        }
        ConfigCall::SetConfigSecret { key, move_literal } => {
            secret::set_config_secret(
                id,
                key,
                *move_literal,
                is_ghost,
                session_id,
                sessions,
                human,
                client,
            )
            .await
        }
        ConfigCall::RestartDaemon { cancel_running } => {
            restart::restart_daemon(
                id,
                *cancel_running,
                is_ghost,
                session_id,
                runs,
                sessions,
                human,
                client,
            )
            .await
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

/// A key's documentation, then the value the daemon runs (secrets masked),
/// or `not set`; for a key waiting for a restart, config.toml's value too.
pub(super) fn explain_config_key(key: &str) -> String {
    let doc = match crate::config::explain::explain(key) {
        Ok(doc) => doc,
        Err(e) => return format!("Error: {e}"),
    };
    let text = std::fs::read_to_string(crate::config::config_path()).unwrap_or_default();
    let pending = crate::config::pending_restart_keys();
    let file_cfg = if pending.is_empty() {
        None
    } else {
        crate::config::Config::check_file()
            .into_config(&crate::config::config_path())
            .ok()
    };
    let values = value_text(
        key,
        &crate::config::current(),
        file_cfg.as_ref(),
        &text,
        &pending,
    );
    format!("{doc}\n\n{values}")
}

/// `explain_config_key`'s value part: `running` is the daemon's config,
/// `file` the one config.toml loads to (`None` when nothing is pending),
/// `pending` the keys waiting for a restart.
pub(super) fn value_text(
    key: &str,
    running: &crate::config::Config,
    file: Option<&crate::config::Config>,
    file_text: &str,
    pending: &[String],
) -> String {
    use crate::config::show::{running_values, show_lines};
    let waiting: Vec<String> = running_values(running, file_text, pending)
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    let mut text = String::from("running value (what the daemon uses now):\n");
    match show_lines(running, file_text, Some(key), false) {
        Ok(lines) if lines.is_empty() => text.push_str("not set"),
        Ok(lines) => {
            let rendered: Vec<String> = lines
                .iter()
                .map(|l| match waiting.contains(&l.path) {
                    true => format!("{} = {}  # waiting for a restart", l.path, l.value),
                    false => l.to_string(),
                })
                .collect();
            text.push_str(&rendered.join("\n"));
        }
        Err(e) => text.push_str(&format!("unavailable: {e}")),
    }
    let in_file: Vec<String> = file
        .and_then(|cfg| show_lines(cfg, file_text, Some(key), false).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|l| waiting.contains(&l.path))
        .map(|l| l.to_string())
        .collect();
    if !in_file.is_empty() {
        text.push_str("\n\nin config.toml, waiting for a restart (`restart_daemon` applies it):\n");
        text.push_str(&in_file.join("\n"));
    }
    text
}

const GHOST_REFUSAL: &str =
    "Error: a Ghost Shell cannot change the daemon's config (requires user approval).";

/// `config.toml`'s path and text (missing reads as empty), or the error
/// result.
fn read_current() -> Result<(std::path::PathBuf, String), String> {
    let path = crate::config::config_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok((path, text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((path, String::new())),
        Err(e) => Err(format!("Error: reading {}: {e}", path.display())),
    }
}

/// The edit core's plan, or the refusal as the tool's result text.
fn plan_or_refusal(path: &std::path::Path, current: &str, edit: &Edit) -> Result<EditPlan, String> {
    plan_edit(path, current, edit).map_err(refusal_text)
}

/// An edit-core refusal as the tool's result text.
fn refusal_text(e: EditError) -> String {
    match e {
        EditError::Invalid(reason) => format!("Error: {reason} — config.toml is unchanged."),
        EditError::Refused(errors) => {
            let lines: Vec<String> = errors.iter().map(ToString::to_string).collect();
            format!("Error: {} — config.toml is unchanged.", lines.join("\n"))
        }
    }
}

/// The one gate's panel for `plan`: the `config` gate asks about the edit,
/// with the key's segment names as its key paths, the takes-effect line and
/// the plan's masked diff. `Some(outcome)` when the gate refused or the
/// user redirected: the caller returns that.
#[allow(clippy::too_many_arguments)]
async fn ask_edit<C>(
    who: super::knowledge::artifact_gate::Asker<'_>,
    tool: &str,
    title: &str,
    key: &str,
    path: &std::path::Path,
    plan: &EditPlan,
    sessions: &crate::daemon::session::SessionStore,
    client: &mut C,
) -> anyhow::Result<Option<ToolCallOutcome>>
where
    C: super::client::ToolClient,
{
    use super::knowledge::artifact_gate;
    let mut call = artifact_gate::gate_call(
        who,
        tool,
        crate::daemon::approval::gate::Gate::Config,
        key,
        title,
        key,
        path.display().to_string(),
    );
    call.request.key_paths = match crate::config::explain::key_segments(key) {
        Ok(segments) => vec![
            segments
                .into_iter()
                .map(|(name, _)| name)
                .collect::<Vec<_>>()
                .join("."),
        ],
        Err(_) => vec![key.to_string()],
    };
    call.lines = vec![
        match plan.reload {
            ReloadClass::Live => "takes effect: live (on reload)",
            ReloadClass::Restart => "takes effect: restart (at the next daemon start)",
        }
        .to_string(),
    ];
    call.diff = Some(plan.diff.clone());
    Ok(artifact_gate::ask_counted(&call, sessions, client)
        .await?
        .err())
}

/// The result after a write: `head`, the `takes effect:` line, the plan's
/// warnings, then the reload report.
fn applied_text(head: &str, plan: &EditPlan) -> String {
    let mut text = format!(
        "{head}\ntakes effect: {}",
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
    text
}

/// `set_config` / `unset_config`: refuse a ghost; plan through the edit
/// core (a refusal or an empty diff returns with no prompt); ask, always,
/// with secrets masked; write; reload.
#[allow(clippy::too_many_arguments)]
async fn change_config<C>(
    id: &str,
    edit: Edit,
    key: &str,
    is_ghost: bool,
    session_id: Option<&str>,
    sessions: &crate::daemon::session::SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let result = |text: String| Ok(ToolCallOutcome::Result(text));
    if is_ghost {
        return result(GHOST_REFUSAL.to_string());
    }
    let (op, done) = match edit {
        Edit::Set { .. } => ("set", "Set"),
        Edit::Unset { .. } => ("unset", "Unset"),
    };
    let (path, current) = match read_current() {
        Ok(read) => read,
        Err(text) => return result(text),
    };
    let plan = match plan_or_refusal(&path, &current, &edit) {
        Ok(plan) => plan,
        Err(text) => return result(text),
    };
    if plan.diff.is_empty() {
        return result("nothing changed".to_string());
    }
    let tool = match op {
        "set" => "set_config",
        _ => "unset_config",
    };
    let title = format!("{done} config");
    if let Some(outcome) = ask_edit(
        super::knowledge::artifact_gate::Asker {
            id,
            session_id,
            human,
        },
        tool,
        &title,
        key,
        &path,
        &plan,
        sessions,
        client,
    )
    .await?
    {
        return Ok(outcome);
    }
    if let Err(e) = write_config_atomically(&path, &current, &plan.candidate) {
        return result(format!("Error: {e:#} — config.toml is unchanged."));
    }
    crate::daemon::utils::log_event(
        "config_edit",
        serde_json::json!({ "session": session_id.unwrap_or("-"), "key": key, "op": op }),
    );
    result(applied_text(&format!("{done} {key}."), &plan))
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

#[path = "dispatch_config_secret.rs"]
mod secret;

#[path = "dispatch_config_restart.rs"]
mod restart;

#[cfg(test)]
#[path = "dispatch_config_tests.rs"]
mod tests;
