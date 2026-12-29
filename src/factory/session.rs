//! The architect's conversation across the steps of a run. Every role step
//! keeps its own part of it as a transcript in its directory; the next step of
//! the architect starts from the transcripts of the earlier ones. What a
//! transcript says of a step is what became of its work, so the conversation
//! never disagrees with the branch.

use serde::{Deserialize, Serialize};

use crate::ai::Message;
use crate::factory::ledger::OutcomeResult;
use crate::factory::role_loop::StepEnd;

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;

/// The most bytes of earlier steps that a step starts with.
pub const SESSION_CAP: usize = 200_000;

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

impl Transcript {
    /// The transcript of a step that ended as `end` and had `outcome`.
    pub fn new(
        model: &str,
        _end: &StepEnd,
        messages: Vec<Message>,
        _outcome: &OutcomeResult,
    ) -> Transcript {
        Transcript {
            model: model.to_string(),
            closed: false,
            messages,
        }
    }
}

/// The messages a new step of `model` starts with, from the transcripts of the
/// earlier steps in their order: at most `cap` bytes.
pub fn carried(_earlier: Vec<Transcript>, _model: &str, _cap: usize) -> Vec<Message> {
    Vec::new()
}
