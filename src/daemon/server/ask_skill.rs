//! The daemon's `/skill <name> [args]` path (M47 phase 09): resolve the
//! invocation before the session is touched, refuse with no side effect, or
//! hand back the user message the turn runs with. Tested without a model —
//! `handle_ask` itself has no end-to-end harness.

use super::*;

/// What resolving one `/skill` invocation produced.
pub(super) enum AskSkillOutcome {
    /// The refusal reason; the daemon sends it as `Response::Error` and runs
    /// no turn. The session is untouched.
    Refusal(String),
    /// The user message the turn runs with: the activation text, then the
    /// `The user ran /skill …` line. The session's `active_skills` records
    /// the skill and the session is marked dirty.
    Injected(String),
}

/// Resolve one `/skill` invocation. `query` is the line as typed; the
/// session id may be `None` (a one-shot ask).
pub(super) fn resolve_ask_skill(
    invocation: &crate::ipc::SkillInvocation,
    _query: &str,
    session_id: Option<&str>,
    sessions: &SessionStore,
) -> AskSkillOutcome {
    let config = crate::config::current();
    if !config.skills.enabled {
        return AskSkillOutcome::Refusal(
            "skills are disabled ([skills] enabled = false in config.toml)".to_string(),
        );
    }
    if session_id.is_some_and(|id| {
        with_sessions(sessions, |store| {
            store.get(id).is_some_and(|entry| entry.is_ghost())
        })
    }) {
        return AskSkillOutcome::Refusal(
            "a Ghost Shell cannot run a skill (only the skills its runbook or agent \
             names may be used, and none can be named yet)"
                .to_string(),
        );
    }
    let skills_dir = crate::config::skills_dir();
    let scan = crate::skills::store::scan(&skills_dir);
    let activation = crate::skills::activation::build(
        &scan,
        &invocation.name,
        &invocation.arguments,
        session_id,
    );
    let ready = match activation {
        crate::skills::activation::Activation::UnknownName(reason) => {
            return AskSkillOutcome::Refusal(reason);
        }
        crate::skills::activation::Activation::Invalid(reason) => {
            return AskSkillOutcome::Refusal(reason);
        }
        crate::skills::activation::Activation::Ready {
            text,
            directory,
            skill,
        } => (text, directory, skill),
    };
    let (text, directory, skill) = ready;
    // `disable-model-invocation: true` is not a refusal here: the user asked.
    if !skill.user_invocable {
        return AskSkillOutcome::Refusal(format!(
            "skill {:?} is not user-invocable (user-invocable: false) — only the \
             model can activate it",
            invocation.name
        ));
    }
    if let Some(id) = session_id {
        with_sessions(sessions, |store| {
            // Keyed by directory name, whichever name the user typed.
            if let Some(entry) = store.get_mut(id) {
                entry.active_skills.insert(directory.clone());
                entry.persistence.dirty = true;
            }
        });
    }
    AskSkillOutcome::Injected(format!(
        "{text}\n\nThe user ran /skill {}{}.",
        invocation.name,
        if invocation.arguments.is_empty() {
            String::new()
        } else {
            format!(" {}", invocation.arguments)
        }
    ))
}

#[cfg(test)]
#[path = "ask_skill_tests.rs"]
mod tests;
