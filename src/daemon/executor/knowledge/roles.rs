//! `list_roles`, `write_role` and `delete_role` (08a): the role prompts
//! under `etc/prompts/<name>.md`. A role write or delete goes through the
//! one `prompts` gate — never grantable, so no session approval covers one.
//! A delete of a modified built-in restores the shipped text instead of
//! removing the role. A child module of `knowledge/mod.rs`.

use super::super::ToolCallOutcome;
use super::ArtifactCtx;
use super::artifact_gate::{self, Asker};
use crate::config::roles::{
    DeletePlan, atomic_write, builtin_role_of, check_role_content, check_role_name, delete_plan,
    role_file, role_rows,
};
use crate::daemon::approval::gate::Gate;
use crate::daemon::session::SessionStore;
use crate::daemon::utils::log_event;

fn result(text: String) -> anyhow::Result<ToolCallOutcome> {
    Ok(ToolCallOutcome::Result(text))
}

/// `list_roles`: one line per role, sorted by name, plus the pointer lines
/// that say how to read a role and how to switch one. Rendered from the
/// shared `config::roles::role_rows`. Refused to ghosts, like the role
/// writers.
pub async fn list_roles(is_ghost: bool) -> anyhow::Result<ToolCallOutcome> {
    if is_ghost {
        return result("Error: the role tools are not available in a Ghost Shell.".to_string());
    }
    let configured = configured_role();
    let mut lines = Vec::new();
    for row in role_rows(&configured) {
        let kind = if row.built_in { "built-in" } else { "custom" };
        let state = row.state.map(|s| format!(", {s}")).unwrap_or_default();
        let configured_mark = if row.configured { " (configured)" } else { "" };
        lines.push(format!(
            "{} — {kind}{state}{configured_mark}: {}",
            row.name,
            row.path.display()
        ));
    }
    lines.push(
        "Read a role's text with read_file on its path. Switch the configured role with \
         set_config ai.role <name>, or the user's /prompt <name> in this chat."
            .to_string(),
    );
    let out = lines.join("\n");
    result(crate::ai::filter::mask_sensitive(&out))
}

/// The `[ai] role` the running config names (`config::current()`).
fn configured_role() -> String {
    crate::config::current().ai.role.clone()
}

/// The `prompts` gate, always asked: a role write is never session-approved.
async fn ask_prompts<C: crate::daemon::executor::client::ToolClient>(
    call: &crate::daemon::approval::ask::GateCall,
    sessions: &SessionStore,
    client: &mut C,
) -> anyhow::Result<Result<(), ToolCallOutcome>> {
    artifact_gate::ask_counted(call, sessions, client).await
}

/// `write_role`: create or replace `etc/prompts/<name>.md`. Refusals come
/// before the prompt (a bad name, empty or oversized content, identical
/// content, a ghost); then the `prompts` gate; then the atomic write.
pub async fn write_role<C>(
    id: &str,
    name: &str,
    content: &str,
    artifact_ctx: &ArtifactCtx<'_>,
    sessions: &SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    if let Err(e) = check_role_name(name) {
        return result(format!("Role '{name}' not written: {e}"));
    }
    if artifact_ctx.is_ghost {
        return result(
            "Error: cannot write roles in a Ghost Shell (requires user approval).".to_string(),
        );
    }
    if let Err(e) = check_role_content(content) {
        return result(format!("Role '{name}' not written: {e}"));
    }
    let path = role_file(name);
    let existing = std::fs::read_to_string(&path).ok();
    if existing.as_deref() == Some(content) {
        return result(format!(
            "Nothing changed: {} already holds that text.",
            path.display()
        ));
    }
    let op = if existing.is_some() {
        "update"
    } else {
        "create"
    };
    let where_label = path.display().to_string();
    let mut call = artifact_gate::gate_call(
        Asker {
            id,
            session_id: artifact_ctx.session_id,
            human,
        },
        "write_role",
        Gate::Prompts,
        name,
        "Write role",
        name,
        where_label.clone(),
    );
    call.diff = artifact_gate::writer_diff(
        &where_label,
        existing
            .as_deref()
            .map(crate::ai::filter::mask_sensitive)
            .as_deref(),
        &crate::ai::filter::mask_sensitive(content),
    );
    if let Err(outcome) = ask_prompts(&call, sessions, client).await? {
        return Ok(outcome);
    }
    match atomic_write(&path, content) {
        Ok(()) => {
            log::info!("Role '{name}' written");
            log_event(
                "role_write",
                serde_json::json!({
                    "session": artifact_ctx.session_id.unwrap_or("-"),
                    "role": name,
                    "op": op,
                }),
            );
            result(format!(
                "Role '{name}' written to {}. It applies from the next turn of any chat \
                 using it.",
                path.display()
            ))
        }
        Err(e) => result(format!("Failed to write role '{name}': {e}")),
    }
}

/// `delete_role`. A custom role: refused when configured, otherwise removed
/// after the gate. A built-in: never removed — a modified file is restored
/// to its shipped text after the gate; the shipped text answers without a
/// prompt. An unknown name is refused with the role list. The decision is
/// `config::roles::delete_plan`, shared with `daemoneye prompts delete`.
pub async fn delete_role<C>(
    id: &str,
    name: &str,
    artifact_ctx: &ArtifactCtx<'_>,
    sessions: &SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    if let Err(e) = check_role_name(name) {
        return result(format!("Role '{name}' not deleted: {e}"));
    }
    if artifact_ctx.is_ghost {
        return result(
            "Error: cannot delete roles in a Ghost Shell (requires user approval).".to_string(),
        );
    }
    let configured = configured_role();
    let path = role_file(name);
    match delete_plan(name, &configured) {
        DeletePlan::Refused { message } => result(message),
        DeletePlan::Nothing { message } => result(message),
        DeletePlan::Restore { name: builtin } => {
            let on_disk = std::fs::read_to_string(&path).ok();
            let shipped = builtin_role_of(&builtin).unwrap_or_default();
            let where_label = path.display().to_string();
            let mut call = artifact_gate::gate_call(
                Asker {
                    id,
                    session_id: artifact_ctx.session_id,
                    human,
                },
                "delete_role",
                Gate::Prompts,
                &builtin,
                "Reset built-in role",
                &builtin,
                where_label.clone(),
            );
            call.diff = artifact_gate::writer_diff(
                &where_label,
                on_disk
                    .as_ref()
                    .map(|t| crate::ai::filter::mask_sensitive(t))
                    .as_deref(),
                &crate::ai::filter::mask_sensitive(shipped),
            );
            if let Err(outcome) = ask_prompts(&call, sessions, client).await? {
                return Ok(outcome);
            }
            match crate::config::restore_builtin_role(&builtin) {
                Ok(()) => {
                    log::info!("Built-in role '{builtin}' restored to the shipped text");
                    log_event(
                        "role_write",
                        serde_json::json!({
                            "session": artifact_session(artifact_ctx),
                            "role": builtin,
                            "op": "restore",
                        }),
                    );
                    result(format!(
                        "'{builtin}' is a built-in role: its file was restored to the shipped \
                         text at {} instead of being deleted.",
                        path.display()
                    ))
                }
                Err(e) => result(format!("Failed to restore role '{builtin}': {e}")),
            }
        }
        DeletePlan::Remove { path } => {
            let on_disk = std::fs::read_to_string(&path).ok();
            let where_label = path.display().to_string();
            let mut call = artifact_gate::gate_call(
                Asker {
                    id,
                    session_id: artifact_ctx.session_id,
                    human,
                },
                "delete_role",
                Gate::Prompts,
                name,
                "Delete role",
                name,
                where_label.clone(),
            );
            call.diff = artifact_gate::writer_diff(
                &where_label,
                on_disk
                    .as_ref()
                    .map(|t| crate::ai::filter::mask_sensitive(t))
                    .as_deref(),
                "",
            );
            if let Err(outcome) = ask_prompts(&call, sessions, client).await? {
                return Ok(outcome);
            }
            match std::fs::remove_file(&path) {
                Ok(()) => {
                    log::info!("Role '{name}' deleted");
                    log_event(
                        "role_write",
                        serde_json::json!({
                            "session": artifact_session(artifact_ctx),
                            "role": name,
                            "op": "delete",
                        }),
                    );
                    result(format!("Role '{name}' deleted ({}).", path.display()))
                }
                Err(e) => result(format!("Failed to delete role '{name}': {e}")),
            }
        }
    }
}

fn artifact_session(ctx: &ArtifactCtx<'_>) -> String {
    ctx.session_id.unwrap_or("-").to_string()
}

#[cfg(test)]
#[path = "roles_tests.rs"]
mod tests;
