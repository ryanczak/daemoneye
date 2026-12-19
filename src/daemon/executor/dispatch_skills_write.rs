//! The skill writers' executor arm (M47 phase 07b): `install_skill`,
//! `update_skill`, `remove_skill` and `write_skill`, behind the one `skills`
//! gate, never session-granted. A refusal — an invalid or dangerous skill,
//! a name already installed, a modified skill without `force`, an unknown
//! name — comes back with no prompt. A child module of
//! `src/daemon/executor/mod.rs`.

use super::client::with_keepalive_client;
use super::*;
use crate::ai::types::SkillCall;
use crate::daemon::approval::gate::Gate;
use crate::daemon::executor::knowledge::artifact_gate;
use crate::daemon::session::SessionStore;

/// The prologue every writer shares: skills disabled, then a ghost. The
/// wording follows `dispatch_skill_call`'s and `write_kit`'s.
async fn refuse<C>(
    call: &SkillCall,
    id: &str,
    client: &mut C,
    is_ghost: bool,
) -> anyhow::Result<Option<ToolCallOutcome>>
where
    C: super::client::ToolClient,
{
    if !crate::config::current().skills.enabled {
        return Ok(Some(
            send_text(
                client,
                id,
                "Error: skills are disabled ([skills] enabled = false in config.toml).",
            )
            .await,
        ));
    }
    if is_ghost {
        let verb = match call {
            SkillCall::Install { .. } => "install",
            SkillCall::Update { .. } => "update",
            SkillCall::Remove { .. } => "remove",
            SkillCall::Write { .. } => "write",
            SkillCall::List {} => "list",
        };
        return Ok(Some(
            send_text(
                client,
                id,
                &format!("Error: cannot {verb} skills in a Ghost Shell (requires user approval)."),
            )
            .await,
        ));
    }
    Ok(None)
}

async fn send_text<C>(client: &mut C, id: &str, text: &str) -> ToolCallOutcome
where
    C: super::client::ToolClient,
{
    if let Err(e) = client
        .send(Response::ToolResult {
            tool_call_id: id.to_string(),
            output: text.to_string(),
        })
        .await
    {
        log::debug!("ToolResult frame not sent: {e}");
    }
    ToolCallOutcome::Result(text.to_string())
}

/// The `SkillCall` writers' arm. `List` stays in `dispatch_skills`.
pub(super) async fn dispatch_skill_call_write<C>(
    call: &SkillCall,
    id: &str,
    client: &mut C,
    is_ghost: bool,
    session_id: Option<&str>,
    sessions: &SessionStore,
    human: bool,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    if let Some(outcome) = refuse(call, id, client, is_ghost).await? {
        return Ok(outcome);
    }
    match call {
        SkillCall::Install { source, name } => {
            install_skill(
                id,
                source,
                name.as_deref(),
                session_id,
                sessions,
                human,
                client,
            )
            .await
        }
        SkillCall::Update { name, r#ref, force } => {
            update_skill(
                id,
                name,
                r#ref.as_deref(),
                *force,
                session_id,
                sessions,
                human,
                client,
            )
            .await
        }
        SkillCall::Remove { name } => {
            remove_skill(id, name, session_id, sessions, human, client).await
        }
        SkillCall::Write {
            name,
            path,
            content,
        } => {
            write_skill(
                id,
                name,
                path.as_deref().unwrap_or("SKILL.md"),
                content,
                session_id,
                sessions,
                human,
                client,
            )
            .await
        }
        // `route` sends `List` to `dispatch_skills`; answer rather than panic.
        SkillCall::List {} => Ok(send_text(
            client,
            id,
            "Error: list_skills is not a skill writer (internal routing error).",
        )
        .await),
    }
}

/// Run a blocking pipeline step, mapping a spawn failure to a result text —
/// the join error is infrastructure, not something the model can fix.
async fn on_blocking_pool<T, F>(what: &str, f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    match tokio::task::spawn_blocking(f).await {
        Ok(value) => Ok(value),
        Err(e) => Err(format!("Error: {what} failed: {e}")),
    }
}

/// The `installed <name> (<n> files) from <spec>[ at <commit> | (sha256 …)]`
/// success line the CLI prints, plus the audit warnings.
fn install_success_text(
    name: &str,
    file_count: usize,
    spec: &str,
    pinned: Option<String>,
    audit_warnings: &[String],
) -> String {
    let plural = if file_count == 1 { "file" } else { "files" };
    let mut text = format!(
        "installed {name} ({file_count} {plural}) from {spec}{}",
        pinned.unwrap_or_default()
    );
    for warning in audit_warnings {
        text.push('\n');
        text.push_str(warning);
    }
    text.push_str("\nLoad it with activate_skill.");
    text
}

/// `install_skill(source, name?)`.
async fn install_skill<C>(
    id: &str,
    source: &str,
    name: Option<&str>,
    session_id: Option<&str>,
    sessions: &SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let skills_dir = crate::config::skills_dir();
    let quarantine_root = crate::config::skills_quarantine_dir();
    let source = source.to_string();
    let name = name.map(str::to_string);
    let prepared = with_keepalive_client(
        client,
        on_blocking_pool("install_skill", move || {
            crate::skills::install::prepare_install(
                &source,
                name.as_deref(),
                &skills_dir,
                &quarantine_root,
            )
        }),
    )
    .await?;
    let prepared = match prepared {
        Ok(Ok(p)) => p,
        Ok(Err(refusal)) => return Ok(send_text(client, id, &refusal.0).await),
        Err(text) => return Ok(send_text(client, id, &text).await),
    };

    let selected = prepared.plan.name.clone();
    let spec = prepared.plan.source_spec.clone();
    let file_count = prepared.plan.files.len();
    let audit_warnings: Vec<String> = prepared.plan.audit.iter().map(|f| f.render()).collect();
    let pinned = match (&prepared.commit, &prepared.plan.sha256) {
        (Some(commit), _) => Some(format!(" at {}", &commit[..commit.len().min(7)])),
        (None, Some(sha256)) => Some(format!(" (sha256 {})", &sha256[..sha256.len().min(12)])),
        (None, None) => None,
    };
    let skill_md = read_selected_skill_md(prepared.quarantine_path(), &prepared.selected);
    let mut content = prepared.render_plan();
    content.push('\n');
    content.push_str(&skill_md.unwrap_or_default());
    let content = crate::ai::mask_sensitive(&content);

    let target = crate::config::skills_dir().join(&selected);
    let where_label = format!("{}/ (the whole skill directory)", target.display());
    let mut call = artifact_gate::gate_call(
        artifact_gate::Asker {
            id,
            session_id,
            human,
        },
        "install_skill",
        Gate::Skills,
        &selected,
        "Install skill",
        &selected,
        where_label.clone(),
    );
    call.diff = artifact_gate::writer_diff(&where_label, None, &content);
    if let Err(outcome) = artifact_gate::ask_counted(&call, sessions, client).await? {
        return Ok(outcome);
    }

    let skills_dir = crate::config::skills_dir();
    let committed = on_blocking_pool("install_skill", move || {
        crate::skills::install::commit_install(prepared, &skills_dir)
    })
    .await;
    match committed {
        Ok(Ok(())) => {
            crate::daemon::utils::log_event(
                "skill_install",
                serde_json::json!({
                    "session": session_id.unwrap_or("-"),
                    "skill": selected,
                    "source": spec,
                }),
            );
            Ok(send_text(
                client,
                id,
                &install_success_text(&selected, file_count, &spec, pinned, &audit_warnings),
            )
            .await)
        }
        Ok(Err(refusal)) => Ok(send_text(client, id, &refusal.0).await),
        Err(text) => Ok(send_text(client, id, &text).await),
    }
}

/// The selected `SKILL.md`'s text, for the approval panel — the same read
/// the CLI's approval step makes.
fn read_selected_skill_md(
    quarantine: &std::path::Path,
    selected: &crate::skills::install::Candidate,
) -> Option<String> {
    let path = quarantine
        .join(&selected.rel_dir)
        .join(&selected.skill_md_name);
    std::fs::read_to_string(path).ok()
}

/// `update_skill(name, ref?, force?)`.
#[allow(clippy::too_many_arguments)]
async fn update_skill<C>(
    id: &str,
    name: &str,
    new_ref: Option<&str>,
    force: bool,
    session_id: Option<&str>,
    sessions: &SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let skills_dir = crate::config::skills_dir();
    let quarantine_root = crate::config::skills_quarantine_dir();
    let owned_name = name.to_string();
    let owned_ref = new_ref.map(str::to_string);
    let outcome = with_keepalive_client(
        client,
        on_blocking_pool("update_skill", move || {
            crate::skills::install::prepare_update(
                &owned_name,
                owned_ref.as_deref(),
                force,
                &skills_dir,
                &quarantine_root,
            )
        }),
    )
    .await?;
    let outcome = match outcome {
        Ok(Ok(outcome)) => outcome,
        Ok(Err(refusal)) => return Ok(send_text(client, id, &refusal.0).await),
        Err(text) => return Ok(send_text(client, id, &text).await),
    };
    let prepared_update = match outcome {
        crate::skills::install::UpdateOutcome::UpToDate(u) => {
            return Ok(send_text(
                client,
                id,
                &format!("{} is up to date ({})", u.name, u.current),
            )
            .await);
        }
        crate::skills::install::UpdateOutcome::Prepared(p) => *p,
    };

    let update = &prepared_update.update;
    let old = update
        .old_commit
        .clone()
        .unwrap_or_else(|| update.old_hash.clone());
    let new = update
        .new_commit
        .clone()
        .unwrap_or_else(|| update.plan.content_hash.clone());
    let audit_warnings: Vec<String> = update.plan.audit.iter().map(|f| f.render()).collect();
    let source_spec = update.plan.source_spec.clone();
    let skill_md =
        read_selected_skill_md(prepared_update.quarantine_path(), &prepared_update.selected);
    let mut content = prepared_update.render();
    content.push('\n');
    content.push_str(&skill_md.unwrap_or_default());
    let content = crate::ai::mask_sensitive(&content);
    let existing = std::fs::read_to_string(crate::config::skills_dir().join(name).join("SKILL.md"))
        .ok()
        .map(|s| crate::ai::mask_sensitive(&s));

    let where_label = format!(
        "{}/ (the whole skill directory)",
        crate::config::skills_dir().join(name).display()
    );
    let mut call = artifact_gate::gate_call(
        artifact_gate::Asker {
            id,
            session_id,
            human,
        },
        "update_skill",
        Gate::Skills,
        name,
        "Update skill",
        name,
        where_label.clone(),
    );
    call.diff = artifact_gate::writer_diff(&where_label, existing.as_deref(), &content);
    if let Err(outcome) = artifact_gate::ask_counted(&call, sessions, client).await? {
        return Ok(outcome);
    }

    let skills_dir = crate::config::skills_dir();
    let name_owned = name.to_string();
    let committed = on_blocking_pool("update_skill", move || {
        crate::skills::install::commit_update(prepared_update, &skills_dir)
    })
    .await;
    match committed {
        Ok(Ok(())) => {
            crate::daemon::utils::log_event(
                "skill_update",
                serde_json::json!({
                    "session": session_id.unwrap_or("-"),
                    "skill": name_owned,
                    "source": source_spec,
                }),
            );
            let text = if old == new {
                match new_ref {
                    Some(r) => format!("updated {name}: now follows {r} ({new})"),
                    None => format!("updated {name}: local changes replaced ({new})"),
                }
            } else {
                format!("updated {name}: {old} → {new}")
            };
            let mut text = text;
            for warning in &audit_warnings {
                text.push('\n');
                text.push_str(warning);
            }
            Ok(send_text(client, id, &text).await)
        }
        Ok(Err(refusal)) => Ok(send_text(client, id, &refusal.0).await),
        Err(text) => Ok(send_text(client, id, &text).await),
    }
}

/// `remove_skill(name)`.
async fn remove_skill<C>(
    id: &str,
    name: &str,
    session_id: Option<&str>,
    sessions: &SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let skills_dir = crate::config::skills_dir();
    if let Err(refusal) = crate::skills::install::check_removable(&skills_dir, name) {
        return Ok(send_text(client, id, &refusal.0).await);
    }
    let existing = std::fs::read_to_string(skills_dir.join(name).join("SKILL.md"))
        .map(|s| crate::ai::mask_sensitive(&s))
        .ok();
    let where_label = format!(
        "{}/ (the whole skill directory)",
        skills_dir.join(name).display()
    );
    let mut call = artifact_gate::gate_call(
        artifact_gate::Asker {
            id,
            session_id,
            human,
        },
        "remove_skill",
        Gate::Skills,
        name,
        "Remove skill",
        name,
        where_label.clone(),
    );
    call.diff = artifact_gate::writer_diff(
        &where_label,
        Some(&existing.unwrap_or_else(|| {
            "The directory is already gone; only the lock entry is removed.".to_string()
        })),
        "",
    );
    if let Err(outcome) = artifact_gate::ask_counted(&call, sessions, client).await? {
        return Ok(outcome);
    }

    let skills_dir = crate::config::skills_dir();
    let quarantine_root = crate::config::skills_quarantine_dir();
    let owned_name = name.to_string();
    let removed = on_blocking_pool("remove_skill", move || {
        crate::skills::install::remove(&skills_dir, &quarantine_root, &owned_name)
    })
    .await;
    match removed {
        Ok(Ok(note)) => {
            crate::daemon::utils::log_event(
                "skill_remove",
                serde_json::json!({ "session": session_id.unwrap_or("-"), "skill": name }),
            );
            let text = if note.is_empty() {
                format!("removed {name}")
            } else {
                format!("removed {name} ({note})")
            };
            Ok(send_text(client, id, &text).await)
        }
        Ok(Err(refusal)) => Ok(send_text(client, id, &refusal.0).await),
        Err(text) => Ok(send_text(client, id, &text).await),
    }
}

/// `write_skill(name, path?, content)` — the model authors one skill file.
#[allow(clippy::too_many_arguments)]
async fn write_skill<C>(
    id: &str,
    name: &str,
    path: &str,
    content: &str,
    session_id: Option<&str>,
    sessions: &SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let skills_dir = crate::config::skills_dir();
    let owned_name = name.to_string();
    let owned_path = path.to_string();
    let owned_content = content.to_string();
    let planned = on_blocking_pool("write_skill", move || {
        crate::skills::author::plan_write_skill(
            &skills_dir,
            &owned_name,
            &owned_path,
            &owned_content,
        )
    })
    .await;
    let (plan, validation_warnings) = match planned {
        Ok(Ok(planned)) => planned,
        Ok(Err(refusal)) => return Ok(send_text(client, id, &refusal.0).await),
        Err(text) => return Ok(send_text(client, id, &text).await),
    };

    let existing = plan.existing.as_deref().map(crate::ai::mask_sensitive);
    let new_content = crate::ai::mask_sensitive(content);
    let where_label = plan.target.display().to_string();
    let mut call = artifact_gate::gate_call(
        artifact_gate::Asker {
            id,
            session_id,
            human,
        },
        "write_skill",
        Gate::Skills,
        name,
        "Write skill file",
        name,
        where_label.clone(),
    );
    call.diff = artifact_gate::writer_diff(&where_label, existing.as_deref(), &new_content);
    if let Err(outcome) = artifact_gate::ask_counted(&call, sessions, client).await? {
        return Ok(outcome);
    }

    let skills_dir = crate::config::skills_dir();
    let owned_name = name.to_string();
    let owned_path = path.to_string();
    let owned_content = content.to_string();
    let new_skill = plan.new_skill;
    let committed = on_blocking_pool("write_skill", move || {
        crate::skills::author::commit_write_skill(
            &skills_dir,
            &owned_name,
            &owned_path,
            &owned_content,
        )
    })
    .await;
    match committed {
        Ok(Ok(findings)) => {
            crate::daemon::utils::log_event(
                "skill_write",
                serde_json::json!({
                    "session": session_id.unwrap_or("-"),
                    "skill": name,
                    "path": path,
                }),
            );
            let mut text =
                crate::skills::author::result_text(name, path, new_skill, &validation_warnings);
            if !findings.is_empty() {
                text.push('\n');
                text.push_str(&findings.join("\n"));
            }
            Ok(send_text(client, id, &text).await)
        }
        Ok(Err(refusal)) => Ok(send_text(client, id, &refusal.0).await),
        Err(text) => Ok(send_text(client, id, &text).await),
    }
}

#[cfg(test)]
#[path = "dispatch_skills_write_tests.rs"]
mod tests;
