//! The architect's two steps for a phase that came back: the decision what to
//! do with it, and the takeover. Their results, their tools and checks, what
//! the driver writes into the phase doc, and their briefs. All of it is pure.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::factory::roles::{quote_block, strip_controls};

#[cfg(test)]
#[path = "escalation_tests.rs"]
mod tests;

/// What the architect decided about a phase that came back.
#[derive(Debug, Clone, PartialEq)]
pub enum EscalationResult {
    /// The executor tries again, by the phase doc as it is now.
    Refine {
        reason: String,
    },
    /// The architect does the phase itself, in a step of its own.
    TakeOver {
        reason: String,
    },
    Blocked {
        blocker: String,
    },
}

/// How a takeover ended.
#[derive(Debug, Clone, PartialEq)]
pub enum TakeoverResult {
    Done { summary: String },
    Blocked { blocker: String },
}

/// The description and the schema of `submit_escalation`.
pub(super) fn escalation_schema() -> (&'static str, Value) {
    (
        "Submit what is to be done with the phase that came back. This call \
         ends the step; a refused result comes back as this tool's error and \
         can be corrected once.",
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["decision"],
            "properties": {
                "decision": {
                    "type": "string",
                    "enum": ["refine", "take_over", "blocked"],
                    "description": "`refine`: the executor tries again by the phase doc as it \
                                    is now. `take_over`: you do the phase yourself, in the next \
                                    step. `blocked`: a person must act."
                },
                "reason": {
                    "type": "string",
                    "description": "Why, and what is to be done differently. It is written into \
                                    the phase doc, where the next step reads it. `refine` and \
                                    `take_over` only."
                },
                "blocker": {
                    "type": "string",
                    "description": "What a person has to decide or put right. `blocked` only."
                }
            }
        }),
    )
}

/// The description and the schema of `submit_takeover`.
pub(super) fn takeover_schema() -> (&'static str, Value) {
    (
        "Submit the end of the takeover. This call ends the step; a refused \
         result comes back as this tool's error and can be corrected once.",
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["outcome"],
            "properties": {
                "outcome": {
                    "type": "string",
                    "enum": ["done", "blocked"],
                    "description": "`done`: the phase is finished and its gates should pass. \
                                    `blocked`: a person must act; your work so far is kept."
                },
                "summary": {
                    "type": "string",
                    "description": "What you changed, and how you checked it. It is written into \
                                    the phase doc for the reviewer. `done` only."
                },
                "blocker": {
                    "type": "string",
                    "description": "What a person has to decide or put right. `blocked` only."
                }
            }
        }),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EscalationArgs {
    decision: String,
    reason: Option<String>,
    blocker: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TakeoverArgs {
    outcome: String,
    summary: Option<String>,
    blocker: Option<String>,
}

/// The one text `word` needs. An empty one in the other field is a model
/// filling in every field, not a contradiction.
fn only(
    word: &str,
    (name, wanted): (&str, Option<String>),
    (other_name, other): (&str, Option<String>),
) -> Result<String, String> {
    let given = |text: Option<String>| text.filter(|t| !t.trim().is_empty());
    if given(other).is_some() {
        return Err(format!("`{word}` carries no `{other_name}`"));
    }
    given(wanted).ok_or_else(|| format!("`{word}` needs a non-empty `{name}`"))
}

/// Checks a submitted decision.
pub fn parse_escalation_result(args: &Value) -> Result<EscalationResult, String> {
    let args: EscalationArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("invalid result: {e}"))?;
    let (reason, blocker) = (("reason", args.reason), ("blocker", args.blocker));
    match args.decision.as_str() {
        "refine" => {
            only("refine", reason, blocker).map(|reason| EscalationResult::Refine { reason })
        }
        "take_over" => {
            only("take_over", reason, blocker).map(|reason| EscalationResult::TakeOver { reason })
        }
        "blocked" => {
            only("blocked", blocker, reason).map(|blocker| EscalationResult::Blocked { blocker })
        }
        other => Err(format!(
            "unknown `decision` {other:?}: expected \"refine\", \"take_over\" or \"blocked\""
        )),
    }
}

/// Checks the submitted end of a takeover.
pub fn parse_takeover_result(args: &Value) -> Result<TakeoverResult, String> {
    let args: TakeoverArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("invalid result: {e}"))?;
    let (summary, blocker) = (("summary", args.summary), ("blocker", args.blocker));
    match args.outcome.as_str() {
        "done" => only("done", summary, blocker).map(|summary| TakeoverResult::Done { summary }),
        "blocked" => {
            only("blocked", blocker, summary).map(|blocker| TakeoverResult::Blocked { blocker })
        }
        other => Err(format!(
            "unknown `outcome` {other:?}: expected \"done\" or \"blocked\""
        )),
    }
}

/// An entry for the phase doc's Update Log. `role` wrote it.
fn log_entry(
    (title, role): (&str, &str),
    line: &str,
    text: &str,
    date: chrono::NaiveDate,
    model: &str,
) -> String {
    format!(
        "\n### {title} — {date} (factory {role}, {})\n{line}{}\n",
        strip_controls(model).replace('\n', " "),
        strip_controls(text)
    )
}

/// Whether the line begins an entry that the factory writes into a phase doc,
/// the review included.
pub(crate) fn is_log_entry(line: &str) -> bool {
    line.starts_with("### ") && line.contains(" (factory ")
}

/// What the phase doc says of a decision, or `None` for one that parks.
pub fn escalation_log_entry(
    result: &EscalationResult,
    date: chrono::NaiveDate,
    model: &str,
) -> Option<String> {
    let (decision, reason) = match result {
        EscalationResult::Refine { reason } => ("refined, back to the executor", reason),
        EscalationResult::TakeOver { reason } => ("the architect takes the phase over", reason),
        EscalationResult::Blocked { .. } => return None,
    };
    let line = format!("- **Decision:** {decision}\n");
    Some(log_entry(
        ("Escalation", "architect"),
        &line,
        reason,
        date,
        model,
    ))
}

/// What the phase doc says of the executor's finished work.
pub fn work_log_entry(
    summary: &str,
    notes: Option<&str>,
    date: chrono::NaiveDate,
    model: &str,
) -> String {
    let text = match notes {
        Some(notes) => format!("{summary}\n\nFor the reviewer: {notes}"),
        None => summary.to_string(),
    };
    log_entry(("Executor", "executor"), "", &text, date, model)
}

/// `now` without the entries of [`work_log_entry`] that `before` does not have.
/// `None` when there are none.
pub fn without_new_entries(before: &str, now: &str) -> Option<String> {
    let is_entry = |line: &str| line.starts_with("### Executor ") && is_log_entry(line);
    let mut old = before.lines().filter(|line| is_entry(line)).count();
    let (mut text, mut is_new, mut any) = (String::new(), false, false);
    for line in now.split_inclusive('\n') {
        if is_entry(line) {
            is_new = old == 0;
            old = old.saturating_sub(1);
            any |= is_new;
        } else if ["# ", "## ", "### "].iter().any(|h| line.starts_with(h)) {
            is_new = false;
        }
        if !is_new {
            text.push_str(line);
        }
    }
    any.then_some(text)
}

/// What the phase doc says of a finished takeover.
pub fn takeover_log_entry(summary: &str, date: chrono::NaiveDate, model: &str) -> String {
    log_entry(("Takeover", "architect"), "", summary, date, model)
}

/// What the architect is told of a phase that came back. The caller masks
/// every text that is not the driver's own.
#[derive(Debug, Clone, PartialEq)]
pub struct PhaseInHand {
    pub phase_id: String,
    /// The phase doc's path and text.
    pub doc: String,
    pub text: String,
    /// The commit the phase began at, and the files changed since.
    pub base: String,
    pub changed: Vec<String>,
    /// The executor's own words on a run that failed.
    pub executor: Option<String>,
    /// The gate run of the work as it is now: whether it passed, and its summary.
    pub gates: Option<(bool, String)>,
    /// The step goes on from the architect's earlier steps.
    pub continues: bool,
}

/// The most changed files a brief names.
const CHANGED_CAP: usize = 200;

impl PhaseInHand {
    pub(super) fn sections(&self) -> String {
        let mut out = format!("## Phase {}\n\n{}\n\n", self.phase_id, self.doc);
        out.push_str(&quote_block(&self.text));
        out.push_str(&format!(
            "\n## The work so far\n\nThe phase began at commit {base}. `git diff {base}` shows \
             everything done since, all of it committed. ",
            base = self.base
        ));
        if self.changed.is_empty() {
            out.push_str("No file changed.\n\n");
        } else {
            let mut names = self.changed[..self.changed.len().min(CHANGED_CAP)].join("\n");
            if let Some(more @ 1..) = self.changed.len().checked_sub(CHANGED_CAP) {
                names.push_str(&format!("\nand {more} more"));
            }
            out.push_str("The changed files:\n\n");
            out.push_str(&quote_block(&names));
            out.push('\n');
        }
        if let Some(executor) = &self.executor {
            out.push_str("## The executor's last run failed\n\nIt said of itself:\n\n");
            out.push_str(&quote_block(executor));
            out.push('\n');
        }
        if let Some((passed, summary)) = &self.gates {
            let word = if *passed { "passed" } else { "failed" };
            out.push_str(&format!(
                "## The newest gate run (by the driver): {word}\n\n"
            ));
            out.push_str(&quote_block(summary));
            out.push('\n');
        }
        out.push_str("## Your task\n\n");
        if self.continues {
            out.push_str(
                "The messages above are from your own earlier steps of this milestone. The \
                 checkout has changed since then: read a file again before you rely on it.\n\n",
            );
        }
        out
    }
}

pub(super) fn gate_lines(gates: &[(&str, &str)]) -> String {
    let line = |(name, command): &(&str, &str)| format!("- {name}: `{command}`\n");
    gates.iter().map(line).collect()
}

/// The brief of the step that decides. `assists` counts this one.
pub fn escalation_brief(
    phase: &PhaseInHand,
    gates: &[(&str, &str)],
    assists: u32,
    max_assists: u32,
) -> String {
    format!(
        "{}Phase {} came back: its executor failed, its gates failed, or the reviewer bounced it. \
         A review is an entry of the phase doc's Update Log. Find out why, and decide what is done \
         with it. This is assist {assists} of {max_assists} for the phase; after the last one a \
         person is asked.\n\nThe driver's gates are:\n\n{}\nEnd the step with `submit_escalation`.\n",
        phase.sections(),
        phase.phase_id,
        gate_lines(gates),
    )
}

/// The brief of a takeover. `gates` are the names and commands of what the
/// driver runs afterwards.
pub fn takeover_brief(phase: &PhaseInHand, gates: &[(&str, &str)]) -> String {
    let mut out = phase.sections();
    out.push_str(&format!(
        "You decided to take phase {} over. Finish it by its phase doc: go on from the work so \
         far, or replace what is wrong. When the step ends, the driver runs these gates in a fresh \
         checkout, and a reviewer judges the commit:\n\n",
        phase.phase_id
    ));
    out.push_str(&gate_lines(gates));
    out.push_str("\nRun them yourself first. End the step with `submit_takeover`.\n");
    out
}
