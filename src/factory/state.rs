//! The pure state machine: fold a ledger into a `RunState`, then ask
//! `next_action` what the driver does next. No I/O, task, shell, model or
//! sandbox lives here, so restarts fold the ledger and ask again.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::ledger::{
    DispatchStatus, FinishReason, LedgerRecord, OutcomeResult, ParkAnswer, ParkGate, ReviewVerdict,
    StepKind,
};

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;

/// The run's tunables, passed in by the caller so nothing here reads config.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    pub max_assists: u32,
    pub cost_cap_usd: Option<f64>,
}

/// What the driver does next.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Step {
        step: String,
        phase: u32,
        kind: StepKind,
        note: Option<String>,
    },
    Reconcile {
        step: String,
    },
    Park {
        gate: ParkGate,
        detail: String,
        resume: Box<Action>,
    },
    Wait {
        park: String,
    },
    Finish {
        reason: FinishReason,
    },
    Done,
}

/// The step an open intent refers to.
#[derive(Debug, Clone, PartialEq)]
pub struct StepRef {
    pub step: String,
    pub phase: u32,
    pub kind: StepKind,
}

/// The park a run is waiting behind.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenPark {
    pub park: String,
    pub gate: ParkGate,
    pub detail: String,
    pub resume: Action,
}

/// The facts a `run_started` record carries.
#[derive(Debug, Clone, PartialEq)]
pub struct RunFacts {
    pub run: String,
    pub repo: String,
    pub milestone: String,
    pub branch: String,
    pub base_sha: String,
}

/// The fold of one run's ledger.
#[derive(Debug, Clone, PartialEq)]
pub struct RunState {
    pub facts: Option<RunFacts>,
    pub phase: u32,
    pub phase_id: Option<String>,
    pub open_step: Option<StepRef>,
    pub last_result: Option<(StepRef, OutcomeResult)>,
    pub assists: u32,
    pub open_park: Option<OpenPark>,
    pub total_cost: f64,
    pub cap_approvals: u32,
    pub finished: bool,
    pub stop_requested: bool,
    pub resumed: Option<Action>,
    pub pending_note: Option<String>,
    /// How many intents each (phase, kind) has had, so step ids are stable.
    pub intents: BTreeMap<(u32, StepKind), u32>,
}

impl Default for RunState {
    fn default() -> Self {
        RunState {
            facts: None,
            phase: 1,
            phase_id: None,
            open_step: None,
            last_result: None,
            assists: 0,
            open_park: None,
            total_cost: 0.0,
            cap_approvals: 0,
            finished: false,
            stop_requested: false,
            resumed: None,
            pending_note: None,
            intents: BTreeMap::new(),
        }
    }
}

/// Folds the records in order. The error names the record's index and why.
pub fn fold(records: &[LedgerRecord]) -> Result<RunState, String> {
    match records.first() {
        None => return Ok(RunState::default()),
        Some(LedgerRecord::RunStarted { .. }) => {}
        Some(_) => return Err("record 0: ledger must start with run_started".to_string()),
    }
    let mut state = RunState::default();
    for (i, record) in records.iter().enumerate() {
        apply(&mut state, record).map_err(|e| format!("record {i}: {e}"))?;
    }
    Ok(state)
}

fn apply(state: &mut RunState, record: &LedgerRecord) -> Result<(), String> {
    if state.finished {
        return Err("record after run_finished".to_string());
    }
    match record {
        LedgerRecord::RunStarted {
            run,
            repo,
            milestone,
            branch,
            base_sha,
            ..
        } => {
            if state.facts.is_some() {
                return Err("second run_started".to_string());
            }
            state.facts = Some(RunFacts {
                run: run.clone(),
                repo: repo.clone(),
                milestone: milestone.clone(),
                branch: branch.clone(),
                base_sha: base_sha.clone(),
            });
            state.phase = 1;
        }
        LedgerRecord::StepIntent {
            step, phase, kind, ..
        } => {
            if let Some(open) = &state.open_step {
                return Err(format!(
                    "intent for step {step} while step {} is open",
                    open.step
                ));
            }
            if *phase > state.phase {
                state.phase = *phase;
                state.assists = 0;
            }
            if kind == &StepKind::Dispatch
                && state
                    .last_result
                    .as_ref()
                    .is_some_and(|(_, r)| is_assist_trigger(r))
            {
                state.assists += 1;
            }
            *state.intents.entry((*phase, *kind)).or_insert(0) += 1;
            state.open_step = Some(StepRef {
                step: step.clone(),
                phase: *phase,
                kind: *kind,
            });
            state.resumed = None;
            state.pending_note = None;
        }
        LedgerRecord::StepOutcome {
            step,
            cost_usd,
            result,
            ..
        } => {
            if let Some((last_step, _)) = &state.last_result
                && last_step.step == *step
            {
                // A duplicate outcome: the first wins, so running a step
                // twice is safe.
                return Ok(());
            }
            let open = match &state.open_step {
                Some(s) if s.step == *step => s.clone(),
                Some(s) => {
                    return Err(format!(
                        "outcome for step {step} does not match open intent {}",
                        s.step
                    ));
                }
                None => return Err(format!("outcome for step {step} with no open intent")),
            };
            state.open_step = None;
            state.total_cost += cost_usd;
            state.last_result = Some((open, result.clone()));
            if let OutcomeResult::Drafted { phase_id, .. } = result {
                state.phase_id = Some(phase_id.clone());
            }
        }
        LedgerRecord::Parked {
            park,
            gate,
            detail,
            resume,
            ..
        } => {
            if state.open_park.is_some() {
                return Err("parked while already parked".to_string());
            }
            state.open_park = Some(OpenPark {
                park: park.clone(),
                gate: *gate,
                detail: detail.clone(),
                resume: resume.clone(),
            });
            state.resumed = None;
        }
        LedgerRecord::Answered { park, answer, .. } => {
            let open = state
                .open_park
                .take()
                .ok_or_else(|| "answer names no open park".to_string())?;
            if open.park != *park {
                return Err(format!(
                    "answer names park {park}, but park {} is open",
                    open.park
                ));
            }
            match answer {
                ParkAnswer::Approve => {
                    if is_assist_park(state, &open) {
                        state.assists = 0;
                    } else if open.gate == ParkGate::Budget {
                        state.cap_approvals += 1;
                    }
                    state.resumed = Some(open.resume.clone());
                }
                ParkAnswer::Reject { note } => state.pending_note = Some(note.clone()),
                ParkAnswer::Stop => state.stop_requested = true,
            }
        }
        LedgerRecord::RunFinished { .. } => {
            state.finished = true;
            state.resumed = None;
        }
    }
    Ok(())
}

/// A budget park is an assist park when it resumes a dispatch after an
/// assist-triggering result; any other budget park is a cost-cap park.
fn is_assist_park(state: &RunState, park: &OpenPark) -> bool {
    let assist_result = state
        .last_result
        .as_ref()
        .is_some_and(|(_, r)| is_assist_trigger(r));
    park.gate == ParkGate::Budget
        && assist_result
        && matches!(
            park.resume,
            Action::Step {
                kind: StepKind::Dispatch,
                ..
            }
        )
}

fn is_assist_trigger(result: &OutcomeResult) -> bool {
    matches!(
        result,
        OutcomeResult::Gates { passed: false, .. }
            | OutcomeResult::Reviewed {
                verdict: ReviewVerdict::Bounced,
                ..
            }
            | OutcomeResult::Refined
    )
}

/// The next action for a run whose way is clear. Deterministic: the same
/// state always gives the same action, including the same step id.
pub fn next_action(state: &RunState, limits: &Limits) -> Action {
    if state.finished {
        return Action::Done;
    }
    if let Some(park) = &state.open_park {
        return Action::Wait {
            park: park.park.clone(),
        };
    }
    if let Some(step) = &state.open_step {
        return Action::Reconcile {
            step: step.step.clone(),
        };
    }
    if state.stop_requested {
        return Action::Finish {
            reason: FinishReason::Stopped,
        };
    }
    if let Some(cap) = limits.cost_cap_usd
        && state.total_cost >= cap * (1.0 + state.cap_approvals as f64)
    {
        let resume = Box::new(match &state.resumed {
            Some(action) => action.clone(),
            None => next_step_action(state, limits),
        });
        return Action::Park {
            gate: ParkGate::Budget,
            detail: format!(
                "cost {:.2} USD is at or over the {:.2} USD cap",
                state.total_cost, cap
            ),
            resume,
        };
    }
    if let Some(action) = &state.resumed {
        return action.clone();
    }
    if let Some(note) = &state.pending_note {
        let phase = state.phase;
        return Action::Step {
            step: next_step_id(state, phase, StepKind::Draft),
            phase,
            kind: StepKind::Draft,
            note: Some(note.clone()),
        };
    }
    next_step_action(state, limits)
}

fn next_step_action(state: &RunState, limits: &Limits) -> Action {
    let phase = state.phase;
    match &state.last_result {
        None => step_action(state, 1, StepKind::Draft, None),
        Some((last, result)) => match result {
            OutcomeResult::Drafted { .. } => step_action(state, phase, StepKind::Dispatch, None),
            OutcomeResult::MilestoneComplete => Action::Park {
                gate: ParkGate::Boundary,
                detail: "milestone complete — awaiting boundary approval".to_string(),
                resume: Box::new(Action::Finish {
                    reason: FinishReason::Finished,
                }),
            },
            OutcomeResult::Dispatched {
                status: DispatchStatus::Complete,
            } => step_action(state, phase, StepKind::Gates, None),
            OutcomeResult::Dispatched {
                status: DispatchStatus::HardFail | DispatchStatus::BudgetExceeded,
            } => step_action(state, phase, StepKind::Escalate, None),
            OutcomeResult::Dispatched {
                status: DispatchStatus::Cancelled,
            } => Action::Park {
                gate: ParkGate::Blocker,
                detail: "dispatch cancelled — awaiting a person".to_string(),
                resume: Box::new(step_action(state, phase, StepKind::Dispatch, None)),
            },
            OutcomeResult::Gates { passed: true, .. } => {
                step_action(state, phase, StepKind::Review, None)
            }
            OutcomeResult::Gates { passed: false, .. } => assist_dispatch(state, limits),
            OutcomeResult::Reviewed {
                verdict: ReviewVerdict::Approved,
                ..
            } => step_action(state, phase + 1, StepKind::Draft, None),
            OutcomeResult::Reviewed {
                verdict: ReviewVerdict::Bounced,
                ..
            } => assist_dispatch(state, limits),
            OutcomeResult::Refined => assist_dispatch(state, limits),
            OutcomeResult::Park { gate, detail } => Action::Park {
                gate: *gate,
                detail: detail.clone(),
                resume: Box::new(step_action(state, last.phase, last.kind, None)),
            },
            OutcomeResult::Error { detail } => Action::Park {
                gate: ParkGate::Infra,
                detail: detail.clone(),
                resume: Box::new(step_action(state, last.phase, last.kind, None)),
            },
        },
    }
}

/// An assist, then dispatch: past the assist budget the run parks, resuming
/// the dispatch; otherwise the dispatch is returned and the fold counts the
/// assist when its intent lands.
fn assist_dispatch(state: &RunState, limits: &Limits) -> Action {
    let dispatch = step_action(state, state.phase, StepKind::Dispatch, None);
    if state.assists >= limits.max_assists {
        Action::Park {
            gate: ParkGate::Budget,
            detail: format!(
                "phase {} has spent {} assists of max {}",
                state.phase, state.assists, limits.max_assists
            ),
            resume: Box::new(dispatch),
        }
    } else {
        dispatch
    }
}

fn step_action(state: &RunState, phase: u32, kind: StepKind, note: Option<String>) -> Action {
    Action::Step {
        step: next_step_id(state, phase, kind),
        phase,
        kind,
        note,
    }
}

fn next_step_id(state: &RunState, phase: u32, kind: StepKind) -> String {
    let n = state.intents.get(&(phase, kind)).copied().unwrap_or(0) + 1;
    format!("p{phase:02}-{}-{n}", kind_name(kind))
}

fn kind_name(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Draft => "draft",
        StepKind::Dispatch => "dispatch",
        StepKind::Gates => "gates",
        StepKind::Review => "review",
        StepKind::Escalate => "escalate",
    }
}
