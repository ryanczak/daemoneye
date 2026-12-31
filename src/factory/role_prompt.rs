//! Each factory role step's system prompt and tool list: the agent's own
//! prompt, the shared factory rules compiled in from
//! `assets/prompts/factory.md`, and a `## This step` section naming the
//! place the step runs in. The caller passes everything; this module knows
//! neither the config nor the agent registry.

use std::path::PathBuf;

use crate::factory::criteria::HOW_TO_WRITE;
use crate::factory::roles::Task;
use crate::ipc::tool_policy::ToolPolicy;

#[cfg(test)]
#[path = "role_prompt_tests.rs"]
mod tests;

/// The shared factory rules, for both roles.
const FACTORY_RULES: &str = include_str!("../../assets/prompts/factory.md");

/// The host tools each role may call. The step's result tool is added by the
/// role loop and is not listed here.
const WRITER_TOOLS: &[&str] = &["read_file", "edit_file", "run_terminal_command"];
const REVIEWER_TOOLS: &[&str] = &["read_file", "run_terminal_command"];

fn base_tool_names(task: Task) -> &'static [&'static str] {
    match task {
        Task::Scope | Task::Draft | Task::Escalate | Task::Takeover | Task::Execute => WRITER_TOOLS,
        Task::Review => REVIEWER_TOOLS,
    }
}

/// The tool names a step of `role` renders: the role's list, minus any tool
/// the agent's policy does not permit. A policy only narrows; a tool the
/// role never has is not added back by naming it in `allow`.
pub fn role_tool_names(task: Task, policy: Option<&ToolPolicy>) -> Vec<String> {
    base_tool_names(task)
        .iter()
        .filter(|name| policy.is_none_or(|p| p.permits(name)))
        .map(|name| name.to_string())
        .collect()
}

/// Where one step runs, and what bounds it. The caller fills it from the
/// resolved repo config and the step's budget.
pub struct RolePlace {
    pub task: Task,
    /// The checkout's path, absolute.
    pub root: PathBuf,
    /// The repo config's `docs.root`.
    pub docs_root: String,
    /// The repo config's `watch.protected`; the architect alone is told them.
    pub protected: Vec<String>,
    /// The repo config's `watch.manifests`; a takeover alone is told them.
    pub manifests: Vec<String>,
    /// The commands run in a sandbox, on a checkout of its own.
    pub sandboxed: bool,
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

const ESCALATE_WORK: &str = "A phase you designed came back, and you decide what is done with it. \
You write no product code in this step.\n\n\
Look at the work before you judge it: read the diff, run the gate that failed, and read the \
review when there is one. Then choose:\n\n\
- `refine` is the first choice while the executor can still do the phase. Change the phase doc \
so that the same failure cannot happen again: pin the missing case, name the file and the \
function, give an example, or drop what is not needed. Say in `reason` exactly what is left to \
do. A second try at an unchanged doc fails in the same way.\n\
- `take_over` when the same kind of failure came back after a refinement, or when what is left \
is beyond the executor. You then finish the phase yourself, in the next step.\n\
- `blocked` when only a person can decide: a new dependency, a protected path, or a conflict \
between the phase and the architecture.";

const TAKEOVER_WORK: &str = "You finish a phase that its executor could not. In this step you \
write product code, tests and docs, in the whole checkout. Keep to the phase doc: do what it \
asks and nothing else. You do not judge your own work; a reviewer does.";

const EXECUTE_WORK: &str = "You write the product code, the tests and the docs of one phase, in \
the whole checkout. The phase doc in the brief is your order: do what it asks and nothing else. You \
do not judge your own work; the driver runs the gates and a reviewer reads the commit.";

fn step_section(place: &RolePlace) -> String {
    let role_name = place.task.agent_name();
    let work = match place.task {
        Task::Scope => {
            "You turn a person's goal into a milestone and write its README; \
             you write no phase doc and no product code."
        }
        Task::Draft => {
            "You design the next phase of the milestone and write its phase doc; \
             you write no product code."
        }
        Task::Escalate => ESCALATE_WORK,
        Task::Takeover => TAKEOVER_WORK,
        Task::Execute => EXECUTE_WORK,
        Task::Review => "You review a commit you did not write. This step changes no file.",
    };
    let mut section = format!(
        "## This step\n\nYou are the {role_name} of this step. {work}\n\n\
         - The checkout is at `{}`; paths are relative to it, or absolute inside it.\n\
         - The docs root is `{}`.\n\
         - The step has at most {} turns, and ends with `{}`.\n",
        place.root.display(),
        place.docs_root,
        place.max_turns,
        place.task.result_tool(),
    );
    if place.task == Task::Draft {
        section.push_str(&format!(
            "- The driver checks the phase when the executor says it is done, and refuses a phase \
             doc in which it cannot. So each item under `## Acceptance criteria` names its check, \
             in one of these ways:\n\n{HOW_TO_WRITE}\n  \
             A test has to be in the list of the phase's tests, and a command has to fail before \
             the phase is done. Leave to the reviewer only what neither can show. The numbered \
             items under `## Spec` are the executor's task list.\n"
        ));
    }
    if place.sandboxed {
        section.push_str(match place.task {
            Task::Review => {
                "- Your commands run in a sandbox, in another checkout of the same commit, where \
                 the gates may have built already. Use relative paths: the path above is not \
                 there. `read_file` does not see what a command writes, so have the command \
                 print it.\n"
            }
            Task::Takeover | Task::Execute => {
                "- Your commands run in a sandbox, in a checkout that has your edits. Use \
                 relative paths: the path above is not there. What a command changes in the \
                 checkout comes back when it ends. A new file that git ignores goes neither way.\n"
            }
            Task::Scope | Task::Draft | Task::Escalate => {
                "- Your commands run in a sandbox, in a checkout that has your edits. Use \
                 relative paths: the path above is not there. What a command changes there is \
                 dropped, so change files with `edit_file` alone, and have a command print \
                 what you need of what it writes. A new file that git ignores does not go in.\n"
            }
        });
    }
    if place.task != Task::Review {
        section.push_str(match place.task {
            Task::Takeover | Task::Execute => "- `edit_file` writes anywhere in the checkout.\n",
            _ => "- `edit_file` writes only under the docs root.\n",
        });
        let writes_code = matches!(place.task, Task::Takeover | Task::Execute);
        if writes_code && !place.manifests.is_empty() {
            section.push_str(&format!(
                "- A change to a dependency manifest ({}) waits for a person when the step ends. \
                 Do without one when you can; when you cannot, \
                 make the change and say why in `summary`, or submit `blocked`.\n",
                place.manifests.join(", ")
            ));
        }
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
            if writes_code {
                section.push_str(
                    "  When what the person wrote already allows such a change, do not ask again: \
                     make it with a command, since `edit_file` refuses it. The run stops when the \
                     step ends, for the person to look at it.\n",
                );
            } else {
                section.push_str(
                    "  When what the person wrote already allows such a change, do not ask again: \
                     name the edit in the milestone's plan or the phase doc. The executor makes \
                     it, and the run stops then for the person to look at it.\n",
                );
            }
        }
    }
    section
}
