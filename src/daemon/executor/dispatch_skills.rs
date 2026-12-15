//! `activate_skill`'s executor arm (M47 phase 03a): look the skill up in the
//! store, substitute its body, and answer with the content, directory,
//! readiness, resources — or a refusal with no side effect. Masked like every
//! result that can carry text the model echoes. A child module of
//! `src/daemon/executor/mod.rs`.
//!
//! Phase 10a: a ghost may activate and list only the skills its runbook or
//! agent named — the `skills` on its session's `GhostConfig`, read through
//! the session store. Phase 10b: a ghost whose commands run in the sbx
//! sandbox has the skill staged into its sandbox at `/de/skills/<name>/`
//! before the activation is recorded, and the activation names that in-VM
//! path; `list_skills` lists as for any other ghost and stages nothing.

use super::*;

use crate::ai::types::SkillCall;
use crate::shell::{SbxRunner, real_runner, which_sbx};

/// The calling session's `GhostPolicy`, read in one acquisition: `None` for
/// a chat session or an unknown id.
fn policy_for(session_id: Option<&str>, sessions: &SessionStore) -> Option<GhostPolicy> {
    ghost_config_for(session_id, sessions).map(|config| GhostPolicy::from_config(&config))
}

/// The calling session's `GhostConfig`: `None` for a chat session or an
/// unknown id.
fn ghost_config_for(
    session_id: Option<&str>,
    sessions: &SessionStore,
) -> Option<crate::ipc::GhostConfig> {
    let sid = session_id?;
    with_sessions(sessions, |store| {
        store.get(sid).and_then(|e| e.ghost_config().cloned())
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

/// True when this ghost's commands run in the sbx sandbox: its skill is
/// staged into the sandbox before the activation is recorded, and the
/// activation names the in-VM path. A `host`-profile ghost runs unsandboxed
/// on the daemon host, so its skill is not staged and the activation names
/// the host path.
fn ghost_is_sandboxed(
    policy: &GhostPolicy,
    config: &crate::config::Config,
    ghost: Option<&crate::ipc::GhostConfig>,
) -> bool {
    super::ghost_sandbox::ghost_sandbox_pty(
        true,
        &config.sandbox,
        Some(policy),
        super::ghost_sandbox::ghost_unsandboxed(ghost),
    )
}

/// The runner the sandboxed-activation path uses, exactly as
/// `run_ghost_sandbox_branch` builds it: the installed `sbx`, or the bare
/// name when `which_sbx` cannot see it (the sandbox create will refuse
/// with its own `sandbox unavailable:` reason either way).
fn ghost_sbx_runner() -> SbxRunner {
    let program = which_sbx().unwrap_or_else(|_| "sbx".to_string());
    real_runner(program)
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

#[allow(clippy::too_many_arguments)]
pub(super) async fn dispatch<C>(
    name: &str,
    arguments: Option<&str>,
    id: &str,
    client: &mut C,
    session_id: Option<&str>,
    is_ghost: bool,
    sandboxes: &super::ghost_sandbox::SandboxState,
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
        let resolved = resolve(&scan, name);
        let allowed = resolved
            .as_deref()
            .is_some_and(|directory| policy.skills.iter().any(|s| s == directory));
        if !allowed {
            let text = ghost_allow_refusal(&policy, resolved.as_deref());
            return send_result(client, id, &text).await;
        }
        let directory = resolved.unwrap_or_default();
        let ghost = ghost_config_for(session_id, sessions);
        let stage = if ghost_is_sandboxed(&policy, &config, ghost.as_ref()) {
            Some(StagePlan {
                session_id: session_id.unwrap_or_default().to_string(),
                ghost: ghost_config_for(session_id, sessions),
                runner: ghost_sbx_runner(),
                sandboxes,
                sandbox_cfg: config.sandbox.clone(),
            })
        } else {
            None
        };
        return activate(
            &scan,
            ActivationRequest {
                lookup_name: &directory,
                display_name: name,
                arguments,
                id,
                session_id,
                stage,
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
            stage: None,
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
/// the caller's id/session. `stage` runs after the model-invocability and
/// already-active checks pass and before `active_skills` records the skill;
/// `Err` is a refusal reason (a sandbox that cannot be had, or a staging
/// failure) and leaves `active_skills` untouched. `None` for chat and an
/// unsandboxed ghost, which stage nothing.
struct ActivationRequest<'a> {
    lookup_name: &'a str,
    display_name: &'a str,
    arguments: Option<&'a str>,
    id: &'a str,
    session_id: Option<&'a str>,
    stage: Option<StagePlan<'a>>,
}

/// How a sandboxed ghost's skill reaches its sandbox before activation:
/// the runner to call `sbx` through, the state that owns the run's sandbox,
/// the sandbox config, and the ghost config the sandbox is created from.
/// Built only for a ghost `ghost_is_sandboxed` is true for.
struct StagePlan<'a> {
    session_id: String,
    ghost: Option<crate::ipc::GhostConfig>,
    runner: SbxRunner,
    sandboxes: &'a super::ghost_sandbox::SandboxState,
    sandbox_cfg: crate::config::SandboxConfig,
}

impl StagePlan<'_> {
    /// Make sure the ghost run's sandbox exists, then stage the skill named
    /// `directory` (whose files are under `skills_dir/<directory>`) into it.
    /// `Err` is the operator-facing reason, already prefixed.
    async fn run(&self, directory: &str) -> Result<(), String> {
        let host_dir = crate::config::skills_dir().join(directory);
        let sandbox = super::ghost_sandbox::ensure_ghost_sandbox(
            self.sandboxes,
            &self.runner,
            &self.sandbox_cfg,
            &self.session_id,
            self.ghost.as_ref(),
        )
        .await?;
        super::ghost_skill_staging::stage_skill(&self.runner, &sandbox, directory, &host_dir).await
    }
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
        stage,
    } = request;
    // A sandboxed ghost's skill is staged at `/de/skills/<name>/`, so its
    // text names the in-VM directory; chat and an unsandboxed ghost keep
    // the host text.
    let location = if stage.is_some() {
        crate::skills::activation::Location::Sandbox
    } else {
        crate::skills::activation::Location::Host
    };
    let activation = crate::skills::activation::build_with(
        scan,
        lookup_name,
        arguments.unwrap_or(""),
        session_id,
        location,
    );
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
                } else if let Some(plan) = &stage
                    && let Err(reason) = plan.run(&directory).await
                {
                    // A sandbox that cannot be had, or a staging failure:
                    // refused with no side effect, so a later call retries.
                    format!("Error: {reason}")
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
