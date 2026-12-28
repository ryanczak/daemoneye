//! From a step's end to an outcome: the driver's map from a role loop's end
//! to a ledger record. Each park's detail is masked and cut to a fixed size,
//! so nothing sensitive and nothing unbounded reaches the ledger.

use crate::ai::filter::mask_sensitive;
use crate::factory::ledger::{OutcomeResult, ParkGate};
use crate::factory::role_loop::StepEnd;
use crate::factory::roles::{ArchitectResult, ReviewerResult, architect_outcome, review_outcome};

/// The most bytes a park's detail carries.
const DETAIL_CAP: usize = 2000;

/// Map a step's end to its outcome. A `Review` end carries the branch's new
/// commit when there is one.
pub fn step_outcome(end: &StepEnd, commit: Option<String>) -> OutcomeResult {
    match end {
        StepEnd::Architect(ArchitectResult::Blocked { blocker }) => {
            park(ParkGate::Blocker, blocker)
        }
        StepEnd::Review(ReviewerResult::Blocked { blocker }) => park(ParkGate::Blocker, blocker),
        StepEnd::Architect(result) => architect_outcome(result),
        StepEnd::Review(result) => review_outcome(result, commit),
        StepEnd::InvalidResult(detail) => park(ParkGate::Blocker, detail),
        StepEnd::NoResult => park(
            ParkGate::Blocker,
            "the step made two replies in a row without calling its result tool",
        ),
        StepEnd::Rejected(detail) => park(ParkGate::Blocker, detail),
        StepEnd::TurnBudget => park(
            ParkGate::Budget,
            "the step reached its turn budget without a result",
        ),
        StepEnd::CostCap { spent_usd } => park(
            ParkGate::Budget,
            format!("the step spent {spent_usd:.2} USD and reached the run's cost cap"),
        ),
        StepEnd::Quota(detail) => park(ParkGate::Quota, detail),
        StepEnd::Infra(detail) => park(ParkGate::Infra, detail),
        StepEnd::DailyCap(detail) => park(ParkGate::Quota, detail),
    }
}

/// A park whose detail says what happened: masked, stripped of control
/// characters except `\n`, and cut to 2,000 bytes on a character boundary.
fn park(gate: ParkGate, detail: impl std::fmt::Display) -> OutcomeResult {
    let masked = mask_sensitive(&detail.to_string());
    let stripped: String = masked
        .chars()
        .filter(|&c| c == '\n' || !c.is_control())
        .collect();
    let mut cut = stripped.len().min(DETAIL_CAP);
    while cut > 0 && !stripped.is_char_boundary(cut) {
        cut -= 1;
    }
    OutcomeResult::Park {
        gate,
        detail: stripped[..cut].to_string(),
    }
}

/// The blocked results, from [`roles.rs`](super::roles): they go through the
/// same masking as every other park.
pub fn architect_blocked(blocker: &str) -> OutcomeResult {
    park(ParkGate::Blocker, blocker)
}

pub fn reviewer_blocked(blocker: &str) -> OutcomeResult {
    park(ParkGate::Blocker, blocker)
}

#[cfg(test)]
#[path = "step_outcome_tests.rs"]
mod tests;
