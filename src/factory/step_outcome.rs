//! From a step's end to an outcome: the driver's map from a role loop's end
//! to a ledger record. Each park's detail is masked and cut to a fixed size,
//! so nothing sensitive and nothing unbounded reaches the ledger.

use crate::ai::filter::mask_sensitive;
use crate::factory::escalation::{EscalationResult, TakeoverResult};
use crate::factory::execute::WorkResult;
use crate::factory::ledger::{DispatchStatus, OutcomeResult, ParkGate};
use crate::factory::role_loop::StepEnd;
use crate::factory::roles::{ArchitectResult, ReviewerResult, architect_outcome, review_outcome};
use crate::factory::stop::STOPPED;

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
        StepEnd::Escalation(EscalationResult::Refine { .. }) => OutcomeResult::Refined,
        StepEnd::Escalation(EscalationResult::TakeOver { .. }) => OutcomeResult::TakeoverChosen,
        StepEnd::Takeover(TakeoverResult::Done { .. }) => OutcomeResult::TakenOver,
        StepEnd::Escalation(EscalationResult::Blocked { blocker })
        | StepEnd::Takeover(TakeoverResult::Blocked { blocker }) => {
            park(ParkGate::Blocker, blocker)
        }
        StepEnd::Work(WorkResult::Done { .. }) => OutcomeResult::Dispatched {
            status: DispatchStatus::Complete,
        },
        // The architect looks at it before a person is asked.
        StepEnd::Work(WorkResult::Blocked { .. }) => OutcomeResult::Dispatched {
            status: DispatchStatus::HardFail,
        },
        StepEnd::Review(result) => review_outcome(result, commit),
        StepEnd::InvalidResult(detail) => park(ParkGate::Blocker, detail),
        StepEnd::NoResult => park(
            ParkGate::Blocker,
            "the step made two replies in a row without calling its result tool",
        ),
        StepEnd::Stuck(_, why) => park(ParkGate::Blocker, format!("the step was stuck: {why}")),
        StepEnd::Stopped => park(ParkGate::Blocker, STOPPED),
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

/// How a park begins whose step left its changes in the worktree.
pub const NOT_PUT_BACK: &str = "the worktree could not be put back";

/// How a park begins whose step did not finish but left its work on the branch.
pub const WORK_KEPT: &str = "the work so far is committed";

/// `outcome`, a park, saying that the step's work is on the branch.
pub fn with_work_kept(outcome: OutcomeResult) -> OutcomeResult {
    match outcome {
        OutcomeResult::Park { gate, detail } => park(gate, format!("{WORK_KEPT}: {detail}")),
        other => other,
    }
}

/// A park for a person, on something the driver itself ran into.
pub fn blocked(detail: &str) -> OutcomeResult {
    park(ParkGate::Blocker, detail)
}

/// The outcome of a step that finished but changed something a person must
/// approve. `start` is the commit the step started from.
pub fn proposed(
    outcome: OutcomeResult,
    gate: ParkGate,
    detail: &str,
    start: &str,
) -> OutcomeResult {
    OutcomeResult::Proposed {
        gate,
        detail: safe_detail(detail),
        start: start.to_string(),
        outcome: Box::new(outcome),
    }
}

fn park(gate: ParkGate, detail: impl std::fmt::Display) -> OutcomeResult {
    OutcomeResult::Park {
        gate,
        detail: safe_detail(&detail.to_string()),
    }
}

/// What a park says happened: stripped of control characters
/// except `\n`, masked, and cut to 2,000 bytes on a character boundary. The
/// strip comes first, so a control character inside a secret cannot hide it
/// from the mask.
fn safe_detail(detail: &str) -> String {
    let stripped: String = detail
        .chars()
        .filter(|&c| c == '\n' || !c.is_control())
        .collect();
    let mut masked = mask_sensitive(&stripped);
    if masked.trim().is_empty() {
        masked = "the step ended without saying why".to_string();
    }
    let mut cut = masked.len().min(DETAIL_CAP);
    while cut > 0 && !masked.is_char_boundary(cut) {
        cut -= 1;
    }
    masked[..cut].to_string()
}

#[cfg(test)]
#[path = "step_outcome_tests.rs"]
mod tests;
