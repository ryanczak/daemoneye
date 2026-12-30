//! A run from a goal: the milestone it makes, the brief its planning step
//! starts from, and the result that ends the step.

use serde::Deserialize;

use super::roles::{ArchitectResult, strip_controls};
use crate::ai::filter::mask_sensitive;

#[cfg(test)]
#[path = "scope_tests.rs"]
mod tests;

/// The most characters a goal has.
const MAX_GOAL: usize = 4000;
const MAX_SLUG: usize = 40;

/// The goal as the run keeps it: masked, with no control character but the
/// line break.
pub fn tidy_goal(goal: &str) -> Result<String, String> {
    let goal = strip_controls(&goal.replace('\t', " "));
    let goal = goal.trim();
    if goal.is_empty() {
        return Err("the goal is empty".to_string());
    }
    let length = goal.chars().count();
    if length > MAX_GOAL {
        return Err(format!(
            "the goal has {length} characters, and the most is {MAX_GOAL}: \
             put the detail in a doc of the repository and name it"
        ));
    }
    Ok(mask_sensitive(goal))
}

/// The directory name of the milestone a goal becomes: the number after the
/// highest in `taken`, and the goal's first words.
pub fn milestone_name(goal: &str, taken: &[String]) -> String {
    let number = |name: &String| -> Option<u32> {
        let digits = name.strip_prefix('M')?.split(|c: char| !c.is_ascii_digit());
        digits.into_iter().next()?.parse().ok()
    };
    let highest = taken.iter().filter_map(number).max().unwrap_or(0);
    let mut slug = String::new();
    let lower = goal.to_lowercase();
    let words = lower.split(|c: char| !c.is_ascii_alphanumeric());
    for word in words.filter(|word| !word.is_empty()).take(5) {
        if slug.len() + word.len() >= MAX_SLUG {
            break;
        }
        if !slug.is_empty() {
            slug.push('-');
        }
        slug.push_str(word);
    }
    if slug.is_empty() {
        slug.push_str("goal");
    }
    format!("M{}-{slug}", highest.saturating_add(1))
}

/// What the planning step's brief carries.
#[derive(Debug, Clone, PartialEq)]
pub struct ScopeBrief {
    pub goal: String,
    pub milestone_dir: String,
    pub note: Option<String>,
    /// The step goes on from an earlier plan.
    pub continues: bool,
}

/// The brief the planning step starts from.
pub fn scope_brief(brief: &ScopeBrief) -> String {
    let mut out = format!("## The person's goal\n\n{}\n\n## Your task\n\n", brief.goal);
    if let Some(note) = &brief.note {
        out.insert_str(
            0,
            &format!(
                "## The person's note\n\nThe person sent this step back, and what it wrote is \
                 undone: {note}\n\n"
            ),
        );
    }
    if brief.continues {
        out.push_str(
            "The messages above are from your own earlier work on this plan. The checkout may \
             have changed since then: read a file again before you rely on it.\n\n",
        );
    }
    out.push_str(&format!(
        "Plan one milestone that reaches this goal, and write it to `{}/README.md`, which is \
         not there yet. Say what a person can do when it is done, what is in scope as behaviour \
         that can be checked, what is left out, the phases with one line each, and the exit \
         criteria. When the goal is more than one milestone, plan the first and name the rest \
         under what is left out. Where the goal can be read in two ways, say which one you took.\n\n\
         The person approves this scope before any phase is drafted, so write no phase doc. \
         The step ends with `submit_milestone`.\n",
        brief.milestone_dir
    ));
    out
}

/// The description and the schema of `submit_milestone`.
pub fn milestone_schema() -> (&'static str, serde_json::Value) {
    (
        "Submit the outcome of this step: that the milestone's README is \
         written, or that you are blocked. This call ends the step; a refused \
         result comes back as this tool's error and can be corrected once.",
        serde_json::json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["outcome"],
            "properties": {
                "outcome": {
                    "type": "string",
                    "enum": ["written", "blocked"],
                    "description": "What this step produced."
                },
                "blocker": {
                    "type": "string",
                    "description": "Why no milestone can be planned."
                }
            }
        }),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MilestoneArgs {
    outcome: String,
    blocker: Option<String>,
}

/// Checks a submitted plan against the schema's rules.
pub fn parse_milestone_result(args: &serde_json::Value) -> Result<ArchitectResult, String> {
    let args: MilestoneArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("invalid result: {e}"))?;
    match (args.outcome.as_str(), args.blocker) {
        ("written", None) => Ok(ArchitectResult::Scoped),
        ("written", Some(_)) => Err("written refuses `blocker`".to_string()),
        ("blocked", Some(blocker)) if !blocker.trim().is_empty() => {
            Ok(ArchitectResult::Blocked { blocker })
        }
        ("blocked", _) => Err("blocked needs `blocker`: why you cannot go on".to_string()),
        (other, _) => Err(format!(
            "unknown `outcome` {other:?}: expected \"written\" or \"blocked\""
        )),
    }
}
