//! `activate_skill`'s executor arm (M47 phase 03a): look the skill up in the
//! store, substitute its body, and answer with the content, directory,
//! readiness, resources — or a refusal with no side effect. Masked like every
//! result that can carry text the model echoes. A child module of
//! `src/daemon/executor/mod.rs`.

use super::*;

use crate::ai::types::SkillCall;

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
    let activation =
        crate::skills::activation::build(&scan, name, arguments.unwrap_or(""), session_id);
    let text = match activation {
        crate::skills::activation::Activation::UnknownName(reason) => format!("Error: {reason}"),
        crate::skills::activation::Activation::Invalid(reason) => format!("Error: {reason}"),
        crate::skills::activation::Activation::Ready {
            text,
            directory,
            skill,
        } => {
            if !skill.model_invocable {
                format!(
                    "Error: skill {name:?} sets disable-model-invocation: true — only the user \
                     can run it (with /skill)."
                )
            } else if let Some(sid) = session_id {
                let already = with_sessions(sessions, |store| {
                    store
                        .get(sid)
                        .is_some_and(|session| session.active_skills.contains(&directory))
                });
                if already {
                    format!(
                        "Skill {name:?} is already active in this session — its instructions are \
                         already in the conversation."
                    )
                } else {
                    with_sessions(sessions, |store| {
                        if let Some(session) = store.get_mut(sid) {
                            session.active_skills.insert(directory.clone());
                            session.persistence.dirty = true;
                        }
                    });
                    text
                }
            } else {
                text
            }
        }
    };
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

#[cfg(test)]
#[path = "dispatch_skills_tests.rs"]
mod tests;
