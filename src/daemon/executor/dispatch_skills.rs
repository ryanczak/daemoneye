//! `activate_skill`'s executor arm (M47 phase 03a): look the skill up in the
//! store, substitute its body, and answer with the content, directory,
//! readiness, resources — or a refusal with no side effect. Masked like every
//! result that can carry text the model echoes. A child module of
//! `src/daemon/executor/mod.rs`.
//!
//! Phase 10a: a ghost may activate and list only the skills its runbook or
//! agent named — the `skills` on its session's `GhostConfig`, read through
//! the session store. A ghost whose commands run in the sbx sandbox is
//! refused outright until skills are staged (phase 10b).

use super::*;

use crate::ai::types::SkillCall;

/// The calling session's `GhostPolicy`, read in one acquisition: `None` for
/// a chat session or an unknown id.
fn policy_for(session_id: Option<&str>, sessions: &SessionStore) -> Option<GhostPolicy> {
    let sid = session_id?;
    with_sessions(sessions, |store| {
        store
            .get(sid)
            .and_then(|e| e.ghost_config().cloned())
            .map(|config| GhostPolicy::from_config(&config))
    })
}

/// The chat `list_skills` body: the full listing, or the empty-store note.
fn chat_listing(scan: &crate::skills::store::Scan, dir: &std::path::Path) -> String {
    if scan.entries.is_empty() && scan.missing.is_empty() {
        return format!(
            "No skills are installed in {}. Install one with \
             `daemoneye skill install <source>`, or ask the user to.",
            dir.display()
        );
    }
    crate::ai::mask_sensitive(&crate::skills::listing::render_tool(scan, dir))
}

/// `list_skills` for a ghost: only the skills its policy names, in the same
/// format as the chat listing. No named skill says so.
fn ghost_listing(
    policy: &GhostPolicy,
    scan: &crate::skills::store::Scan,
    dir: &std::path::Path,
) -> String {
    let kept: Vec<crate::skills::store::Entry> = scan
        .entries
        .iter()
        .filter(|e| policy.skills.contains(&e.name))
        .cloned()
        .collect();
    let missing: Vec<(String, crate::skills::lock::LockEntry)> = scan
        .missing
        .iter()
        .filter(|(name, _)| policy.skills.contains(name))
        .cloned()
        .collect();
    if kept.is_empty() && missing.is_empty() {
        if policy.skills.is_empty() {
            return "This Ghost Shell may use no skills: its runbook and agent name none."
                .to_string();
        }
        let named = policy.skills.join(", ");
        return format!(
            "This Ghost Shell may use only: {named} — but none of them is installed. \
             Ask the user to install them with `daemoneye skill install <source>`."
        );
    }
    let filtered = crate::skills::store::Scan {
        entries: kept,
        lock_diagnostics: Vec::new(),
        missing,
    };
    crate::ai::mask_sensitive(&crate::skills::listing::render_tool(&filtered, dir))
}

/// True when this ghost's commands run in the sbx sandbox: skills are not
/// staged into sandboxes yet (phase 10b), so every skill call is refused.
fn ghost_sandbox_refusal(policy: &GhostPolicy, config: &crate::config::Config) -> Option<String> {
    if super::ghost_sandbox::ghost_sandbox_pty(true, &config.sandbox, Some(policy)) {
        return Some(
            "Error: skills are not available to this Ghost Shell: it runs its \
             commands in a sandbox, and skills are not staged into sandboxes yet."
                .to_string(),
        );
    }
    None
}

/// The refusal for a ghost whose resolved skill is not in its list. Names
/// the allowed set (`none` when the list is empty).
fn ghost_allow_refusal(policy: &GhostPolicy, resolved: Option<&str>) -> String {
    let named = if policy.skills.is_empty() {
        "none".to_string()
    } else {
        policy.skills.join(", ")
    };
    match resolved {
        Some(directory) => format!(
            "Error: skill {directory:?} is not available to this Ghost Shell. It may \
             use only the skills its runbook or agent names ({named})."
        ),
        None => format!(
            "Error: no skill by that name is installed. This Ghost Shell may use \
             only the skills its runbook or agent names ({named})."
        ),
    }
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
    let skills_dir = crate::config::skills_dir();
    let scan = crate::skills::store::scan(&skills_dir);
    if is_ghost {
        let Some(policy) = policy_for(session_id, sessions) else {
            let text = "Error: a Ghost Shell has no policy, so it may not use skills.";
            return send_result(client, id, text).await;
        };
        if let Some(text) = ghost_sandbox_refusal(&policy, &config) {
            return send_result(client, id, &text).await;
        }
        let resolved = resolve(&scan, name);
        let allowed = resolved
            .as_deref()
            .is_some_and(|directory| policy.skills.iter().any(|s| s == directory));
        if !allowed {
            let text = ghost_allow_refusal(&policy, resolved.as_deref());
            return send_result(client, id, &text).await;
        }
        let directory = resolved.unwrap_or_default();
        return activate(
            &scan,
            ActivationRequest {
                lookup_name: &directory,
                display_name: name,
                arguments,
                id,
                session_id,
            },
            client,
            sessions,
        )
        .await;
    }
    activate(
        &scan,
        ActivationRequest {
            lookup_name: name,
            display_name: name,
            arguments,
            id,
            session_id,
        },
        client,
        sessions,
    )
    .await
}

/// The name `activate_skill` resolves to: the directory name when `scan`
/// holds it, else the first valid skill whose frontmatter name equals it.
/// Mirrors `crate::skills::activation::lookup` so a ghost's gate checks the
/// same name the chat path would activate.
fn resolve(scan: &crate::skills::store::Scan, name: &str) -> Option<String> {
    if scan.entry(name).is_some() {
        return Some(name.to_string());
    }
    scan.entries
        .iter()
        .find(|e| e.is_valid() && e.skill.as_ref().is_some_and(|s| s.name == name))
        .map(|e| e.name.clone())
}

/// `list_skills` with the calling session known: a ghost is narrowed to the
/// skills its policy names, after the sandbox refusal; a chat session gets
/// the full listing. The four writers stay refused to ghosts
/// (`dispatch_skills_write`). `is_ghost` short-circuits the no-policy
/// refusal for a ghost the caller resolved but whose session is gone.
pub(super) async fn dispatch_skill_call<C>(
    call: &SkillCall,
    id: &str,
    client: &mut C,
    is_ghost: bool,
    session_id: Option<&str>,
    sessions: &SessionStore,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    if is_ghost && policy_for(session_id, sessions).is_none() {
        let text = "Error: a Ghost Shell has no policy, so it may not use skills.";
        return send_result(client, id, text).await;
    }
    dispatch_skill_call_in_session(call, id, client, session_id, sessions).await
}

async fn dispatch_skill_call_in_session<C>(
    call: &SkillCall,
    id: &str,
    client: &mut C,
    session_id: Option<&str>,
    sessions: &SessionStore,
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
    let skills_dir = crate::config::skills_dir();
    let scan = crate::skills::store::scan(&skills_dir);
    let is_ghost = sessions_ghost(session_id, sessions);
    if is_ghost {
        let Some(policy) = policy_for(session_id, sessions) else {
            let text = "Error: a Ghost Shell has no policy, so it may not use skills.";
            return send_result(client, id, text).await;
        };
        if let Some(text) = ghost_sandbox_refusal(&policy, &config) {
            return send_result(client, id, &text).await;
        }
        let text = ghost_listing(&policy, &scan, &skills_dir);
        return send_result(client, id, &text).await;
    }
    let text = chat_listing(&scan, &skills_dir);
    send_result(client, id, &text).await
}

/// Whether `session_id` names a ghost session. `None` (a caller with no
/// session) is chat.
fn sessions_ghost(session_id: Option<&str>, sessions: &SessionStore) -> bool {
    session_id.is_some_and(|sid| {
        with_sessions(sessions, |store| {
            store.get(sid).is_some_and(|e| e.is_ghost())
        })
    })
}

/// The activation request minus the pieces `dispatch` already holds: the
/// resolved name to build from, the name the model used, the arguments, and
/// the caller's id/session.
struct ActivationRequest<'a> {
    lookup_name: &'a str,
    display_name: &'a str,
    arguments: Option<&'a str>,
    id: &'a str,
    session_id: Option<&'a str>,
}

/// The shared activation body: build the activation, apply the
/// model-invocability and already-active checks, send the result. Every
/// refusal leaves the session's `active_skills` untouched.
async fn activate<C>(
    scan: &crate::skills::store::Scan,
    request: ActivationRequest<'_>,
    client: &mut C,
    sessions: &SessionStore,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let ActivationRequest {
        lookup_name,
        display_name,
        arguments,
        id,
        session_id,
    } = request;
    let activation =
        crate::skills::activation::build(scan, lookup_name, arguments.unwrap_or(""), session_id);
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
                    "Error: skill {display_name:?} sets disable-model-invocation: true — only the user \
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
                        "Skill {display_name:?} is already active in this session — its instructions are \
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
