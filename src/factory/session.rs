//! The architect's conversation across the steps of a run. Every role step
//! keeps its own part of it as a transcript in its directory; the next step of
//! the architect starts from the transcripts of the earlier ones. What a
//! transcript says of a step is what became of its work, so the conversation
//! never disagrees with the branch.

use serde::{Deserialize, Serialize};

use crate::ai::filter::{mask_json_value, mask_sensitive};
use crate::ai::types::ToolCall;
use crate::ai::{Message, ToolResult};
use crate::factory::ledger::OutcomeResult;
use crate::factory::role_loop::{StepEnd, elided_text, is_outcome, message_bytes};
use crate::factory::step_outcome::{NOT_PUT_BACK, WORK_KEPT};

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;

/// The most bytes of earlier steps that a step starts with.
pub const SESSION_CAP: usize = 200_000;

/// The bytes over which a carried tool result is cut down.
const RESULT_CAP: usize = 2_000;

/// What one role step said and was told, from its brief on.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Transcript {
    /// The provider's id of the model that spoke.
    pub model: String,
    /// The role ended the step with its result tool, and the last message
    /// tells it what became of that. Only such a step is carried on.
    pub closed: bool,
    pub messages: Vec<Message>,
}

/// The call that ended the step: the last one of the last reply, when nothing
/// has answered it.
fn closing_call(messages: &[Message]) -> Option<ToolCall> {
    let at = messages.iter().rposition(|m| m.role == "assistant")?;
    let (_, after) = messages.split_at(at);
    let call = after.first()?.tool_calls.as_ref()?.last()?;
    let answered = after
        .iter()
        .flat_map(|m| m.tool_results.iter().flatten())
        .any(|r| r.tool_call_id == call.id);
    (!answered).then(|| call.clone())
}

/// What the transcript says became of the step's work.
fn outcome_text(outcome: &OutcomeResult) -> String {
    match outcome {
        OutcomeResult::Park { detail, .. } if detail.starts_with(NOT_PUT_BACK) => {
            format!("This step was not kept. {detail}")
        }
        OutcomeResult::Park { detail, .. } if detail.starts_with(WORK_KEPT) => {
            format!("This step did not finish. {detail}")
        }
        OutcomeResult::Error { detail } => format!("This step was not kept. {detail}"),
        OutcomeResult::Park { detail, .. } => {
            format!("This step was not kept: its file changes are undone. {detail}")
        }
        OutcomeResult::Proposed { detail, .. } => {
            format!("Committed. A person is asked to approve it: {detail}")
        }
        _ => "Accepted.".to_string(),
    }
}

/// Adds the closing call's result to those of the same reply, or as a message
/// of its own.
fn answer(messages: &mut Vec<Message>, call: ToolCall, content: String) {
    let result = ToolResult {
        tool_call_id: call.id,
        tool_name: call.name,
        content,
    };
    if let Some(results) = messages.last_mut().and_then(|m| m.tool_results.as_mut()) {
        results.push(result);
        return;
    }
    messages.push(Message {
        role: "user".to_string(),
        content: String::new(),
        tool_calls: None,
        tool_results: Some(vec![result]),
        turn: None,
    });
}

/// Masks a message's text, its results and the string values inside its calls'
/// arguments, which stay valid JSON.
pub(crate) fn mask(m: &mut Message) {
    m.content = mask_sensitive(&m.content);
    for call in m.tool_calls.iter_mut().flatten() {
        let mut arguments = serde_json::from_str(&call.arguments)
            .unwrap_or_else(|_| serde_json::Value::Object(serde_json::Map::new()));
        mask_json_value(&mut arguments);
        call.arguments = arguments.to_string();
    }
    for result in m.tool_results.iter_mut().flatten() {
        result.content = mask_sensitive(&result.content);
    }
}

impl Transcript {
    /// The transcript of a step that ended as `end` and had `outcome`.
    pub fn new(
        model: &str,
        end: &StepEnd,
        mut messages: Vec<Message>,
        outcome: &OutcomeResult,
    ) -> Transcript {
        let call = match end {
            StepEnd::Architect(_)
            | StepEnd::Escalation(_)
            | StepEnd::Takeover(_)
            | StepEnd::Review(_) => closing_call(&messages),
            _ => None,
        };
        let closed = call.is_some();
        if let Some(call) = call {
            answer(&mut messages, call, outcome_text(outcome));
        }
        messages.iter_mut().for_each(mask);
        Transcript {
            model: model.to_string(),
            closed,
            messages,
        }
    }

    /// Says of the step what `outcome`, the run's own record, says when a later
    /// step starts. A person can have answered since the step ended: an approved
    /// change has its own outcome by then, and one still `Proposed` was
    /// rejected and is undone.
    pub fn settle(&mut self, outcome: &OutcomeResult) {
        if !self.closed {
            return;
        }
        let text = match outcome {
            OutcomeResult::Proposed { detail, .. } => {
                format!("A person rejected this change, and it is undone: {detail}")
            }
            _ => outcome_text(outcome),
        };
        let results = self
            .messages
            .last_mut()
            .and_then(|m| m.tool_results.as_mut());
        if let Some(result) = results.and_then(|r| r.last_mut()) {
            result.content = mask_sensitive(&text);
        }
    }
}

/// The messages a new step of `model` starts with, from the transcripts of the
/// earlier steps in their order: at most `cap` bytes. Long tool output is cut
/// first; then the oldest steps are dropped, always whole.
pub fn carried(earlier: Vec<Transcript>, model: &str, cap: usize) -> Vec<Message> {
    let mut left = cap;
    let mut steps: Vec<Vec<Message>> = earlier
        .into_iter()
        .filter(|t| t.closed && t.model == model)
        .map(|t| t.messages.into_iter().map(shortened).collect())
        .rev()
        .take_while(|step: &Vec<Message>| {
            let bytes = step.iter().map(message_bytes).sum();
            let fits = left.checked_sub(bytes);
            left = fits.unwrap_or(0);
            fits.is_some()
        })
        .collect();
    steps.reverse();
    steps.into_iter().flatten().collect()
}

/// A message as a later step sees it: of no turn, and without long output.
/// What became of a step is not output, and stays.
fn shortened(mut m: Message) -> Message {
    m.turn = None;
    for r in m.tool_results.iter_mut().flatten() {
        if r.content.len() > RESULT_CAP && !is_outcome(r) {
            r.content = elided_text(r.content.len());
        }
    }
    m
}
