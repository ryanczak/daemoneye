//! What a person sees of one run (M54 10d2): its phases with their cost, its
//! steps, and what each answer to its open park does. Pure functions over the
//! ledger's records. An answer's effect is read from the state machine, by
//! folding the answer in, so that it says what the run will do.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};

use crate::factory::StepKind;
use crate::factory::ledger::{
    AnswerKind, DispatchStatus, FinishReason, LedgerRecord, OutcomeResult, ParkGate, ReviewVerdict,
};
use crate::factory::run_facts::numbered_phases;
use crate::factory::state::{Action, BudgetKind, Limits, RunState, fold, next_action};
use crate::ipc::{FactoryPhase, FactoryStep};

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;

/// The phases that have a draft, each with what its steps cost so far.
pub fn phases(records: &[LedgerRecord], state: &RunState) -> Vec<FactoryPhase> {
    let mut of_step = BTreeMap::new();
    let mut costs: BTreeMap<u32, f64> = BTreeMap::new();
    for record in records {
        match record {
            // The plan is of the whole milestone.
            LedgerRecord::StepIntent {
                kind: StepKind::Scope,
                ..
            } => {}
            LedgerRecord::StepIntent { step, phase, .. } => {
                of_step.insert(step, *phase);
            }
            LedgerRecord::StepOutcome { step, cost_usd, .. } => {
                if let Some(phase) = of_step.get(step) {
                    *costs.entry(*phase).or_default() += cost_usd;
                }
            }
            _ => {}
        }
    }
    let phase = |(number, line): (u32, crate::factory::roles::PhaseLine)| FactoryPhase {
        name: line.phase_id,
        doc: line.doc,
        outcome: line.outcome,
        cost_usd: costs.get(&number).copied().unwrap_or(0.0),
    };
    numbered_phases(state).into_iter().map(phase).collect()
}

/// What happened, oldest first: one entry for each step, park, answer and end.
/// A step that is still open has no end.
pub fn history(records: &[LedgerRecord]) -> Vec<FactoryStep> {
    let mut out: Vec<FactoryStep> = Vec::new();
    let mut at_step = BTreeMap::new();
    let entry = |ts: &DateTime<Utc>, what: String, end: &str| FactoryStep {
        at: ts.timestamp(),
        what,
        end: Some(end.to_string()),
        took_secs: None,
        cost_usd: 0.0,
    };
    for record in records {
        match record {
            LedgerRecord::RunStarted { ts, .. } => {
                out.push(entry(ts, "the run".to_string(), "started"));
            }
            LedgerRecord::StepIntent {
                ts,
                step,
                phase,
                kind,
            } => {
                at_step.insert(step, out.len());
                out.push(FactoryStep {
                    end: None,
                    ..entry(ts, step_name(*kind, *phase), "")
                });
            }
            LedgerRecord::StepOutcome {
                ts,
                step,
                cost_usd,
                result,
            } => {
                if let Some(open) = at_step.get(step).and_then(|at| out.get_mut(*at)) {
                    open.end = Some(ended(result));
                    open.took_secs = Some(ts.timestamp() - open.at);
                    open.cost_usd = *cost_usd;
                }
            }
            LedgerRecord::Parked { ts, gate, .. } => {
                out.push(entry(
                    ts,
                    "the run".to_string(),
                    &format!("asks: {}", gate_word(*gate)),
                ));
            }
            LedgerRecord::Answered {
                ts, answer, note, ..
            } => {
                let word = match answer {
                    AnswerKind::Approve => "approve",
                    AnswerKind::Reject => "reject",
                    AnswerKind::Stop => "stop",
                };
                let note = note.as_ref().map(|note| format!(": {note}"));
                let end = format!("{word}{}", note.unwrap_or_default());
                out.push(entry(ts, "your answer".to_string(), &end));
            }
            LedgerRecord::Resumed { ts, .. } => {
                out.push(entry(ts, "the run".to_string(), "tries again"));
            }
            LedgerRecord::RunFinished { ts, reason } => {
                let word = match reason {
                    FinishReason::Finished => "finished",
                    FinishReason::Stopped => "stopped",
                };
                out.push(entry(ts, "the run".to_string(), word));
            }
        }
    }
    out
}

fn step_name(kind: StepKind, phase: u32) -> String {
    match kind {
        StepKind::Scope => "the plan".to_string(),
        StepKind::Draft => format!("phase {phase}, draft"),
        StepKind::Dispatch => format!("phase {phase}, dispatch"),
        StepKind::Gates => format!("phase {phase}, gates"),
        StepKind::Review => format!("phase {phase}, review"),
        StepKind::Escalate => format!("phase {phase}, escalate"),
        StepKind::Takeover => format!("phase {phase}, takeover"),
    }
}

fn ended(result: &OutcomeResult) -> String {
    match result {
        OutcomeResult::Scoped => "planned".to_string(),
        OutcomeResult::Drafted { phase_id, .. } => format!("drafted {phase_id}"),
        OutcomeResult::MilestoneComplete => "every phase is done".to_string(),
        OutcomeResult::Dispatched { status } => match status {
            DispatchStatus::Complete => "complete",
            DispatchStatus::HardFail => "failed",
            DispatchStatus::BudgetExceeded => "over its budget",
            DispatchStatus::Cancelled => "cancelled",
        }
        .to_string(),
        OutcomeResult::Gates { passed: true, .. } => "passed".to_string(),
        OutcomeResult::Gates { passed: false, .. } => "failed".to_string(),
        OutcomeResult::Reviewed { verdict, .. } => match verdict {
            ReviewVerdict::Approved => "approved",
            ReviewVerdict::Bounced => "bounced",
        }
        .to_string(),
        OutcomeResult::Refined => "sent back to the executor".to_string(),
        OutcomeResult::TakeoverChosen => "chose to take over".to_string(),
        OutcomeResult::TakenOver => "taken over".to_string(),
        OutcomeResult::Park { gate, .. } => format!("stopped: {}", gate_word(*gate)),
        OutcomeResult::Error { .. } => "failed: infra".to_string(),
        OutcomeResult::Proposed { gate, .. } => format!("proposed: {}", gate_word(*gate)),
    }
}

fn gate_word(gate: ParkGate) -> &'static str {
    match gate {
        ParkGate::Boundary => "boundary",
        ParkGate::Ship => "ship",
        ParkGate::Dependency => "dependency",
        ParkGate::ContractDoc => "contract doc",
        ParkGate::Blocker => "blocker",
        ParkGate::Budget => "budget",
        ParkGate::Quota => "quota",
        ParkGate::Infra => "infra",
    }
}

/// What `answer` to the open park does. `None` when no park is open. `undone`
/// is what the run keeps of the rejected changes that are undone already, or
/// `None` when that cannot be read.
pub fn effect(
    records: &[LedgerRecord],
    limits: &Limits,
    undone: Option<&BTreeSet<String>>,
    answer: AnswerKind,
) -> Option<String> {
    let before = fold(records).ok()?;
    let open = before.open_park.as_ref()?;
    let mut answered = records.to_vec();
    answered.push(LedgerRecord::Answered {
        ts: open.since,
        park: open.park.clone(),
        answer,
        note: None,
    });
    let after = fold(&answered).ok()?;
    let proposes = matches!(
        before.last_result,
        Some((_, OutcomeResult::Proposed { gate, .. })) if gate == open.gate
    );
    let next = next_action(&after, limits);
    let mut said = Vec::new();
    match (answer, open.budget) {
        (AnswerKind::Approve, Some(BudgetKind::Assists)) => said.push(format!(
            "phase {} gets {} more assists",
            before.phase, limits.max_assists
        )),
        (AnswerKind::Approve, Some(BudgetKind::CostCap)) => {
            if let Some(cap) = limits.cost_cap_usd {
                let raised = cap * (1.0 + f64::from(after.cap_approvals));
                said.push(format!("the run may cost up to ${raised:.2}"));
            }
        }
        (AnswerKind::Approve, None) if proposes => said.push("the change stays".to_string()),
        _ => {}
    }
    // Only a plan or a draft undoes, and it does so before anything else.
    let undoes = matches!(
        next,
        Action::Step {
            kind: StepKind::Scope | StepKind::Draft,
            ..
        }
    );
    let due = undone.map(|undone| after.undo_due(undone).is_some());
    match (due, undoes) {
        (None, true) if after.undo_to.is_some() => {
            return Some(format!(
                "the run asks again: {}; it cannot tell which changes are undone",
                gate_word(ParkGate::Blocker)
            ));
        }
        (Some(true), true) => said.push(
            "the rejected change is undone, and kept as a patch in the run's record".to_string(),
        ),
        (Some(true), false) if !matches!(next, Action::Finish { .. }) => {
            said.push("the change is on the branch until the run goes on".to_string());
        }
        _ => {}
    }
    said.push(match next {
        Action::Step { phase, kind, .. } => {
            let step = work(kind, phase);
            match answer {
                AnswerKind::Reject => format!("{step} again, with your note"),
                _ => step,
            }
        }
        Action::Finish { .. } | Action::Done => {
            let branch = before.facts.as_ref().map_or("", |facts| &facts.branch);
            let stays = undone.is_some_and(|undone| !after.rejected().is_subset(undone));
            let with = if stays { ", with this change," } else { "" };
            format!("the run ends; its work{with} is on the branch {branch}")
        }
        Action::Park { gate, .. } => format!("the run asks again: {}", gate_word(gate)),
        Action::Reconcile { .. } | Action::Wait { .. } => "the run goes on".to_string(),
    });
    Some(said.join("; "))
}

/// A step, as a sentence.
fn work(kind: StepKind, phase: u32) -> String {
    match kind {
        StepKind::Scope => "the architect plans the milestone".to_string(),
        StepKind::Draft => format!("the architect writes phase {phase}"),
        StepKind::Dispatch => format!("the executor works on phase {phase}"),
        StepKind::Gates => format!("the gates run on phase {phase}"),
        StepKind::Review => format!("the reviewer looks at phase {phase}"),
        StepKind::Escalate => format!("the architect decides what to do with phase {phase}"),
        StepKind::Takeover => format!("the architect finishes phase {phase} itself"),
    }
}
