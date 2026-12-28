//! Each factory role step's system prompt and tool list: the agent's own
//! prompt, the shared factory rules compiled in from
//! `assets/prompts/factory.md`, and a `## This step` section naming the
//! place the step runs in. The caller passes everything; this module knows
//! neither the config nor the agent registry.

use std::path::PathBuf;

use crate::factory::roles::Role;
use crate::ipc::tool_policy::ToolPolicy;

#[cfg(test)]
#[path = "role_prompt_tests.rs"]
mod tests;

/// The shared factory rules, for both roles.
const FACTORY_RULES: &str = include_str!("../../assets/prompts/factory.md");

/// The host tools each role may call. The step's result tool is added by the
/// role loop and is not listed here.
const ARCHITECT_TOOLS: &[&str] = &["read_file", "edit_file", "run_terminal_command"];
const REVIEWER_TOOLS: &[&str] = &["read_file", "run_terminal_command"];

fn base_tool_names(role: Role) -> &'static [&'static str] {
    match role {
        Role::Architect => ARCHITECT_TOOLS,
        Role::Reviewer => REVIEWER_TOOLS,
    }
}

/// The tool names a step of `role` renders: the role's list, minus any tool
/// the agent's policy does not permit. A policy only narrows; a tool the
/// role never has is not added back by naming it in `allow`.
pub fn role_tool_names(role: Role, policy: Option<&ToolPolicy>) -> Vec<String> {
    base_tool_names(role)
        .iter()
        .filter(|name| policy.is_none_or(|p| p.permits(name)))
        .map(|name| name.to_string())
        .collect()
}

/// Where one step runs, and what bounds it. The caller fills it from the
/// resolved repo config and the step's budget.
pub struct RolePlace {
    pub role: Role,
    /// The checkout's path, absolute.
    pub root: PathBuf,
    /// The repo config's `docs.root`.
    pub docs_root: String,
    /// The repo config's `watch.protected`; the architect alone is told them.
    pub protected: Vec<String>,
    /// The step's turn budget, from `[factory] max_step_turns`.
    pub max_turns: usize,
}

/// The system prompt for one role step: the agent's prompt, then the shared
/// factory rules, then `## This step`. The same input gives the same text, so
/// a provider can cache it.
pub fn role_system_prompt(agent_prompt: &str, place: &RolePlace) -> String {
    let section = step_section(place);
    let mut parts: Vec<&str> = Vec::new();
    let agent = agent_prompt.trim();
    if !agent.is_empty() {
        parts.push(agent);
    }
    parts.push(FACTORY_RULES.trim());
    parts.push(&section);
    parts.join("\n\n")
}

fn step_section(place: &RolePlace) -> String {
    let (role_name, work) = match place.role {
        Role::Architect => (
            "factory-architect",
            "You design the next phase of the milestone and write its phase doc; \
             you write no product code.",
        ),
        Role::Reviewer => (
            "factory-reviewer",
            "You review a commit you did not write. This step changes no file.",
        ),
    };
    let mut section = format!(
        "## This step\n\nYou are the {role_name} of this step. {work}\n\n\
         - The checkout is at `{}`; paths are relative to it, or absolute inside it.\n\
         - The docs root is `{}`.\n\
         - The step has at most {} turns.\n",
        place.root.display(),
        place.docs_root,
        place.max_turns,
    );
    if place.role == Role::Architect {
        section.push_str("- `edit_file` writes only under the docs root.\n");
        if place.protected.is_empty() {
            section.push_str("- Protected paths: none.\n");
        } else {
            section.push_str(
                "- Protected paths: a change to any of these needs a \
                              person, so submit `blocked` naming it:\n",
            );
            for p in &place.protected {
                section.push_str(&format!("  - `{p}`\n"));
            }
        }
    }
    section
}
