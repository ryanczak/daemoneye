//! What a role's brief takes from the run's record: the phases so far, the
//! phase doc in hand and the newest gate results. Pure functions over the
//! folded state. A change nobody approved counts as nothing here.

use std::collections::BTreeMap;

use crate::factory::ledger::{OutcomeResult, ReviewVerdict};
use crate::factory::roles::PhaseLine;
use crate::factory::state::RunState;
use crate::factory::step_outcome::WORK_KEPT;

#[cfg(test)]
#[path = "run_facts_tests.rs"]
mod tests;

/// One line for each phase that has a draft, in phase order.
pub fn phase_lines(state: &RunState) -> Vec<PhaseLine> {
    let phases = numbered_phases(state).into_iter();
    phases.map(|(_, line)| line).collect()
}

/// [`phase_lines`], each with its phase's number.
pub fn numbered_phases(state: &RunState) -> Vec<(u32, PhaseLine)> {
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
        .map(|(phase, (phase_id, doc))| {
            let outcome = match verdicts.get(&phase) {
                Some(ReviewVerdict::Approved) => "approved",
                Some(ReviewVerdict::Bounced) => "bounced",
                None => "in progress",
            };
            let line = PhaseLine {
                phase_id: phase_id.clone(),
                doc: doc.clone(),
                outcome: outcome.to_string(),
            };
            (phase, line)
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

/// Whether the current phase's latest gates passed, and their summary. `None`
/// when they are older than the work: an executor's run or a takeover that
/// ended after them.
pub fn last_gates(state: &RunState) -> Option<(bool, String)> {
    for step in state.finished_steps.iter().rev() {
        if step_numbers(step).is_none_or(|(phase, _)| phase != state.phase) {
            return None;
        }
        match state.outcomes.get(step) {
            Some(OutcomeResult::Gates { passed, summary }) => {
                return Some((*passed, summary.clone()));
            }
            Some(OutcomeResult::Dispatched { .. } | OutcomeResult::TakenOver) => return None,
            _ => {}
        }
    }
    None
}

/// Whether a takeover was finished after `step` ended.
pub fn taken_over_since(state: &RunState, step: &str) -> bool {
    let later = state.finished_steps.iter().rev();
    later
        .take_while(|done| *done != step)
        .any(|done| state.outcomes.get(done) == Some(&OutcomeResult::TakenOver))
}

/// Whether a person said no to what `step` changed. One that still waits for
/// its answer is not that.
pub fn was_undone(state: &RunState, step: &str) -> bool {
    let newest = state.finished_steps.last().map(String::as_str) == Some(step);
    let waits = newest && state.open_park.is_some() && state.undo_to.is_none();
    let proposed = matches!(
        state.outcomes.get(step),
        Some(OutcomeResult::Proposed { .. })
    );
    proposed && !waits
}

/// What an executor's step has behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Before {
    /// Nobody worked on the phase, or what they did was undone.
    Nothing,
    /// Work that is on the branch.
    Tried,
    /// The same, and the architect sent the phase back.
    SentBack,
}

/// What was done of the current phase before its next step.
pub fn before(state: &RunState) -> Before {
    let tried = state.finished_steps.iter().any(|step| {
        let phase = step_numbers(step).map(|(phase, _)| phase);
        let stays = match state.outcomes.get(step) {
            Some(OutcomeResult::Dispatched { .. } | OutcomeResult::TakenOver) => true,
            Some(OutcomeResult::Park { detail, .. }) => detail.starts_with(WORK_KEPT),
            _ => false,
        };
        stays && phase == Some(state.phase)
    });
    match tried {
        false => Before::Nothing,
        true if sent_back(state) => Before::SentBack,
        true => Before::Tried,
    }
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
