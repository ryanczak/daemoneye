//! What a role's brief takes from the run's record: the phases so far, the
//! phase doc in hand and the newest gate results. Pure functions over the
//! folded state. A change nobody approved counts as nothing here.

use std::collections::BTreeMap;

use crate::factory::ledger::{OutcomeResult, ReviewVerdict};
use crate::factory::roles::PhaseLine;
use crate::factory::state::RunState;

#[cfg(test)]
#[path = "run_facts_tests.rs"]
mod tests;

/// One line for each phase that has a draft, in phase order.
pub fn phase_lines(state: &RunState) -> Vec<PhaseLine> {
    let mut drafts = BTreeMap::new();
    let mut verdicts = BTreeMap::new();
    for (phase, outcome) in in_order(state) {
        match outcome {
            OutcomeResult::Drafted { phase_id, doc } => {
                drafts.insert(phase, (phase_id, doc));
            }
            OutcomeResult::Reviewed { verdict, .. } => {
                verdicts.insert(phase, *verdict);
            }
            _ => {}
        }
    }
    drafts
        .into_iter()
        .map(|(phase, (phase_id, doc))| PhaseLine {
            phase_id: phase_id.clone(),
            doc: doc.clone(),
            outcome: match verdicts.get(&phase) {
                Some(ReviewVerdict::Approved) => "approved",
                Some(ReviewVerdict::Bounced) => "bounced",
                None => "in progress",
            }
            .to_string(),
        })
        .collect()
}

/// The phase id and doc of the current phase's latest draft.
pub fn current_draft(state: &RunState) -> Option<(String, String)> {
    in_order(state)
        .into_iter()
        .rev()
        .find_map(|(phase, outcome)| match outcome {
            OutcomeResult::Drafted { phase_id, doc } if phase == state.phase => {
                Some((phase_id.clone(), doc.clone()))
            }
            _ => None,
        })
}

/// Whether the current phase's latest gates passed, and their summary.
pub fn last_gates(state: &RunState) -> Option<(bool, String)> {
    in_order(state)
        .into_iter()
        .rev()
        .find_map(|(phase, outcome)| match outcome {
            OutcomeResult::Gates { passed, summary } if phase == state.phase => {
                Some((*passed, summary.clone()))
            }
            _ => None,
        })
}

/// Whether the architect's newest step sent the phase back to the executor.
pub fn sent_back(state: &RunState) -> bool {
    let newest = state.architect_steps.last();
    newest.and_then(|step| state.outcomes.get(step)) == Some(&OutcomeResult::Refined)
}

/// Every outcome with its phase, by phase and then by the step's number, so
/// that of one kind of step the latest comes last. An id that is not
/// `p<phase>-<kind>-<n>` is left out.
fn in_order(state: &RunState) -> Vec<(u32, &OutcomeResult)> {
    let mut steps: Vec<_> = state
        .outcomes
        .iter()
        .filter_map(|(id, outcome)| Some((step_numbers(id)?, outcome)))
        .collect();
    steps.sort_by_key(|(numbers, _)| *numbers);
    steps
        .into_iter()
        .map(|((phase, _), outcome)| (phase, outcome))
        .collect()
}

fn step_numbers(id: &str) -> Option<(u32, u32)> {
    let (phase, rest) = id.strip_prefix('p')?.split_once('-')?;
    let (_, n) = rest.rsplit_once('-')?;
    Some((phase.parse().ok()?, n.parse().ok()?))
}
