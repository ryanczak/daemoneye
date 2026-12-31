//! The executor's step, all of it pure: what it submits, its task list and the
//! brief it starts from.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::config::RepoConfig;
use crate::factory::escalation::{PhaseInHand, gate_lines};
use crate::factory::roles::quote_block;
use crate::factory::run_facts::Before;

#[cfg(test)]
#[path = "execute_tests.rs"]
mod tests;

/// What the executor is told of the repository's standards doc: its path and
/// its text, when the checkout has one.
pub struct Standards {
    pub path: String,
    pub text: String,
}

/// The brief the executor's step starts from. `before` is what was
/// done of the phase. Everything is given; the function
/// reads no file.
pub fn execute_brief(
    phase: &PhaseInHand,
    tasks: &crate::factory::tasks::TaskList,
    repo: &RepoConfig,
    standards: Option<&Standards>,
    before: Before,
) -> String {
    let mut out = String::new();
    if let Some(standards) = standards {
        out.push_str("## The repository's standards\n\n");
        out.push_str(&format!("At `{}`:\n\n", standards.path));
        out.push_str(&quote_block(&standards.text));
        out.push('\n');
    }
    // They end with the heading of the task.
    out.push_str(&phase.sections());
    if before != Before::Nothing {
        out.push_str(
            "This phase was tried before, and what was done is on the branch: go on from it.",
        );
        if before == Before::SentBack {
            out.push_str(
                " The architect looked at the last attempt and sent the phase back to you. Its \
                 entry at the end of the phase doc's Update Log says what is left to do. That \
                 comes first.",
            );
        } else if matches!(phase.gates, Some((false, _))) {
            out.push_str(" The gates failed on it, as shown above. Fix the cause first.");
        }
        out.push_str("\n\n");
    }
    out.push_str("Do what the phase doc's `## Spec` asks, and nothing else.\n\n");
    out.push_str("Your task list, as it stands now:\n\n");
    out.push_str(&quote_block(&tasks.render()));
    out.push_str(
        "\n`update_tasks` keeps it: mark a task `in_progress` when you begin it and `done` \
         when it is done.\n\n",
    );
    out.push_str("When the step ends, the driver runs these gates in a fresh checkout:\n\n");
    out.push_str(&gate_lines(&repo.gates()));
    out.push_str(
        "\n`run_checks` runs them for you on the files as they are, all or some, and shows what \
         failed. Use it and not the commands themselves: it runs nothing twice on the same \
         files.",
    );
    let after_edits: Vec<String> = [&repo.fix, &repo.check]
        .iter()
        .filter(|command| !command.is_empty())
        .map(|command| format!("`{command}`"))
        .collect();
    if !after_edits.is_empty() {
        out.push_str(&format!(
            " After each reply that changed a file, {} {}, and what is said comes \
             with the results of the reply. So put all the edits that belong together in one \
             reply.",
            after_edits.join(" and then "),
            if after_edits.len() == 1 {
                "runs by itself"
            } else {
                "run by themselves"
            }
        ));
    }
    out.push_str(
        "\n\n`submit_work` with `done` is accepted when all gates pass, every task of your list \
         is done, and each acceptance criterion that names a test or a command holds. What does \
         not comes back to you, and the step goes on.\n\n",
    );
    if !repo.protected.is_empty() {
        out.push_str("A change to a protected path stops the run for a person to look at it:\n\n");
        for p in &repo.protected {
            out.push_str(&format!("- `{p}`\n"));
        }
        out.push('\n');
    }
    if !repo.manifests.is_empty() {
        out.push_str(
            "A change to a dependency manifest stops the run for a person to look at it:\n\n",
        );
        for m in &repo.manifests {
            out.push_str(&format!("- `{m}`\n"));
        }
        out.push('\n');
    }
    out.push_str(
        "The driver writes the phase doc's Update Log and makes the commit: you do neither. \
         End the step with `submit_work`.\n",
    );
    out
}

/// How an executor's step ended, in its own words.
#[derive(Debug, Clone, PartialEq)]
pub enum WorkResult {
    /// The phase is done. `notes` is what the reviewer should know.
    Done {
        summary: String,
        notes: Option<String>,
    },
    /// The executor cannot go on. The architect looks at it first.
    Blocked { blocker: String },
}

/// The description and the schema of `submit_work`.
pub(super) fn work_schema() -> (&'static str, Value) {
    (
        "Submit the end of the phase. The driver checks `done` before it ends the step: the \
         gates, your task list, and the acceptance criteria that name a check. What does not \
         hold comes back as this tool's error, and you go on.",
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["outcome"],
            "properties": {
                "outcome": {
                    "type": "string",
                    "enum": ["done", "blocked"],
                    "description": "`done`: everything the phase doc asks for is there and its \
                                    gates pass. `blocked`: you cannot go on; your work so far \
                                    is kept."
                },
                "summary": {
                    "type": "string",
                    "description": "What you changed, and how you checked it. It is written into \
                                    the phase doc. Its readers see nothing of this \
                                    conversation: copy the evidence that the phase doc asks \
                                    for into it. `done` only."
                },
                "notes": {
                    "type": "string",
                    "description": "What the reviewer should know: a deviation from the phase \
                                    doc, or a thing you could not check. `done` only, and \
                                    optional."
                },
                "blocker": {
                    "type": "string",
                    "description": "What stops you, what you tried, and what you need. \
                                    `blocked` only."
                }
            }
        }),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkArgs {
    outcome: String,
    summary: Option<String>,
    notes: Option<String>,
    blocker: Option<String>,
}

/// Checks a submitted end of an executor's step. An empty text in a field that
/// the outcome does not take is a model filling in every field.
pub fn parse_work_result(args: &Value) -> Result<WorkResult, String> {
    let args: WorkArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("invalid result: {e}"))?;
    let given = |text: Option<String>| text.filter(|t| !t.trim().is_empty());
    let (summary, notes) = (given(args.summary), given(args.notes));
    let blocker = given(args.blocker);
    match args.outcome.as_str() {
        "done" if blocker.is_some() => Err("`done` carries no `blocker`".into()),
        "done" => Ok(WorkResult::Done {
            summary: summary.ok_or("`done` needs a non-empty `summary`")?,
            notes,
        }),
        "blocked" if summary.is_some() || notes.is_some() => {
            Err("`blocked` carries no `summary` and no `notes`: say all in `blocker`".into())
        }
        "blocked" => Ok(WorkResult::Blocked {
            blocker: blocker.ok_or("`blocked` needs a non-empty `blocker`")?,
        }),
        other => Err(format!(
            "unknown `outcome` {other:?}: expected \"done\" or \"blocked\""
        )),
    }
}
