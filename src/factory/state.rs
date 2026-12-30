//! The pure state machine: fold a ledger into a `RunState`, then ask
//! `next_action` what the driver does next. No I/O, task, shell, model or
//! sandbox lives here, so restarts fold the ledger and ask again.

use std::collections::{BTreeMap, BTreeSet};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use super::ledger::{
    AnswerKind, DispatchStatus, FinishReason, LedgerRecord, OutcomeResult, ParkGate, ReviewVerdict,
    StepKind,
};
use super::run_facts::numbered_phases;

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;

/// The run's tunables, passed in by the caller so nothing here reads config.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    pub max_assists: u32,
    pub cost_cap_usd: Option<f64>,
}

/// Which budget a `budget` park is against, recorded on the park so the fold
/// can attribute an approval from the ledger alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetKind {
    Assists,
    CostCap,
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
        budget: Option<BudgetKind>,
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
    pub budget: Option<BudgetKind>,
    /// When the park was written: a self-resume's backoff starts here.
    pub since: chrono::DateTime<Utc>,
}

/// The facts a `run_started` record carries.
#[derive(Debug, Clone, PartialEq)]
pub struct RunFacts {
    pub run: String,
    pub repo: String,
    pub milestone: String,
    pub branch: String,
    pub base_sha: String,
    /// What the run makes its milestone from, when it started from a goal.
    pub goal: Option<String>,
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
    /// A person rejected the last park: the next action redrafts the current
    /// phase, carrying `pending_note` (which may be `None`).
    pub reject_pending: bool,
    /// The self-resumes of the current park streak: any step outcome that
    /// does not park on `quota` or `infra`, and any person's answer, resets
    /// it to 0.
    pub auto_resumes: u32,
    /// How many intents each (phase, kind) has had, so step ids are stable.
    pub intents: BTreeMap<(u32, StepKind), u32>,
    /// The steps that already have an outcome, for the duplicate rule.
    pub outcomes: BTreeMap<String, OutcomeResult>,
    /// The steps that have an outcome, oldest first.
    pub finished_steps: Vec<String>,
    /// The architect's among them, oldest first.
    pub architect_steps: Vec<String>,
    /// The commit a rejected change is undone to. The next step does it, so
    /// this stays until a step finishes without a park or an error.
    pub undo_to: Option<String>,
    /// The note the newest step was started with. The step gets it again when
    /// it runs again, after a park as after a crash.
    pub step_note: Option<String>,
    /// What the person wrote with their approvals, oldest first. Every role's
    /// brief says it, until the architect's work with it stands.
    pub approval_notes: Vec<String>,
    /// The newest of them came after the newest reject.
    pub approval_is_newer: bool,
    /// When the run started.
    pub started: Option<chrono::DateTime<Utc>>,
    /// When the newest step began.
    pub step_started: Option<chrono::DateTime<Utc>>,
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
            reject_pending: false,
            auto_resumes: 0,
            intents: BTreeMap::new(),
            outcomes: BTreeMap::new(),
            finished_steps: Vec::new(),
            architect_steps: Vec::new(),
            undo_to: None,
            step_note: None,
            approval_notes: Vec::new(),
            approval_is_newer: false,
            started: None,
            step_started: None,
        }
    }
}

impl RunState {
    /// The steps whose proposed change a person rejected, or was not asked
    /// about yet: approving one replaces its `Proposed`.
    pub fn rejected(&self) -> BTreeSet<String> {
        self.outcomes
            .iter()
            .filter(|(_, outcome)| matches!(outcome, OutcomeResult::Proposed { .. }))
            .map(|(step, _)| step.clone())
            .collect()
    }

    /// The commit the next plan or draft undoes to, before it does anything
    /// else. `undone` holds the changes that are undone already: one is undone
    /// once.
    pub fn undo_due(&self, undone: &BTreeSet<String>) -> Option<&str> {
        self.undo_to
            .as_deref()
            .filter(|_| !self.rejected().is_subset(undone))
    }

    /// Whether the step already has an outcome (the duplicate rule).
    fn has_outcome(&self, step: &str) -> bool {
        self.outcomes.contains_key(step)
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

/// Takes a run's open park, refused unless its id is `park`. Shared by the
/// `Answered` and `Resumed` arms of [`apply`].
fn take_open_park(state: &mut RunState, park: &str) -> Result<OpenPark, String> {
    let open = state
        .open_park
        .take()
        .ok_or_else(|| format!("answer names park {park}, but no park is open"))?;
    if open.park != park {
        return Err(format!(
            "answer names park {park}, but park {} is open",
            open.park
        ));
    }
    Ok(open)
}

fn step_begins(
    state: &mut RunState,
    step: &str,
    phase: u32,
    kind: StepKind,
    ts: chrono::DateTime<Utc>,
) -> Result<(), String> {
    if let Some(open) = &state.open_step {
        return Err(format!(
            "intent for step {step} while step {} is open",
            open.step
        ));
    }
    if phase > state.phase {
        state.phase = phase;
        state.assists = 0;
    }
    if state
        .last_result
        .as_ref()
        .is_some_and(|(_, r)| is_assist(kind, r))
    {
        state.assists += 1;
    }
    *state.intents.entry((phase, kind)).or_insert(0) += 1;
    state.open_step = Some(StepRef {
        step: step.to_string(),
        phase,
        kind,
    });
    state.step_started = Some(ts);
    state.step_note = starting_note(state);
    state.resumed = None;
    state.pending_note = None;
    state.reject_pending = false;
    Ok(())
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
            goal,
            ts,
        } => {
            if state.facts.is_some() {
                return Err("second run_started".to_string());
            }
            state.started = Some(*ts);
            state.facts = Some(RunFacts {
                run: run.clone(),
                repo: repo.clone(),
                milestone: milestone.clone(),
                branch: branch.clone(),
                base_sha: base_sha.clone(),
                goal: goal.clone(),
            });
            state.phase = 1;
        }
        LedgerRecord::StepIntent {
            step,
            phase,
            kind,
            ts,
        } => {
            step_begins(state, step, *phase, *kind, *ts)?;
        }
        LedgerRecord::StepOutcome {
            step,
            cost_usd,
            result,
            ..
        } => {
            if state.has_outcome(step) {
                // A duplicate outcome: the first wins, its cost is not
                // counted, and running a step twice is safe.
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
            state.outcomes.insert(step.clone(), result.clone());
            state.finished_steps.push(step.clone());
            if open.kind.is_architects() {
                state.architect_steps.push(step.clone());
            }
            let by_architect = open.kind.is_architects();
            state.last_result = Some((open, result.clone()));
            if !matches!(
                result,
                OutcomeResult::Park {
                    gate: ParkGate::Quota | ParkGate::Infra,
                    ..
                }
            ) {
                state.auto_resumes = 0;
            }
            if let OutcomeResult::Drafted { phase_id, .. } = result {
                state.phase_id = Some(phase_id.clone());
            }
            if !matches!(
                result,
                OutcomeResult::Park { .. } | OutcomeResult::Error { .. }
            ) {
                state.undo_to = None;
                // A proposed change may still be rejected.
                if by_architect && !matches!(result, OutcomeResult::Proposed { .. }) {
                    state.approval_notes.clear();
                }
            }
        }
        LedgerRecord::Parked {
            park,
            gate,
            detail,
            resume,
            budget,
            ts,
        } => {
            if state.open_park.is_some() {
                return Err("parked while already parked".to_string());
            }
            state.open_park = Some(OpenPark {
                park: park.clone(),
                gate: *gate,
                detail: detail.clone(),
                resume: resume.clone(),
                budget: *budget,
                since: *ts,
            });
            state.resumed = None;
        }
        LedgerRecord::Answered {
            park, answer, note, ..
        } => {
            let open = take_open_park(state, park)?;
            apply_answer(state, open, *answer, note.clone());
        }
        LedgerRecord::Resumed { park, .. } => {
            let open = take_open_park(state, park)?;
            if !matches!(open.gate, ParkGate::Quota | ParkGate::Infra) {
                return Err(format!(
                    "park {} has gate {:?}, which never resumes itself",
                    open.park, open.gate
                ));
            }
            state.resumed = Some(open.resume.clone());
            state.auto_resumes += 1;
        }
        LedgerRecord::RunFinished { .. } => {
            state.finished = true;
            state.resumed = None;
        }
    }
    Ok(())
}

/// Applies a person's answer to the taken park: approve redrives the
/// recorded resume (resetting the budget it names) and keeps the note for the
/// next role, reject queues the note, stop requests the stop. Either way the self-resume streak ends.
fn apply_answer(state: &mut RunState, open: OpenPark, answer: AnswerKind, note: Option<String>) {
    match answer {
        AnswerKind::Approve => {
            match open.budget {
                Some(BudgetKind::Assists) => state.assists = 0,
                Some(BudgetKind::CostCap) => state.cap_approvals += 1,
                None => keep_proposed(state, open.gate),
            }
            state.resumed = Some(open.resume.clone());
            if let Some(note) = note {
                // A narrow yes must not be read as one to all that comes after.
                let about = open.gate.word();
                let at = drafted_id(state).unwrap_or_else(|| state.phase.to_string());
                let note = format!("In phase {at}, asked about a {about}: {note}");
                state.approval_notes.push(note);
                state.approval_is_newer = true;
            }
        }
        AnswerKind::Reject => {
            // A second reject without a note does not take back the first's.
            let earlier = state.pending_note.take();
            state.pending_note = note.or(earlier);
            state.reject_pending = true;
            state.approval_is_newer = false;
            if let Some((_, OutcomeResult::Proposed { start, .. })) = &state.last_result {
                state.undo_to = Some(start.clone());
            }
        }
        AnswerKind::Stop => state.stop_requested = true,
    }
    state.auto_resumes = 0;
}

/// The id of the phase the run is at, as its doc has it. `None` before that is
/// drafted: the last one is then of the phase before.
fn drafted_id(state: &RunState) -> Option<String> {
    let mut phases = numbered_phases(state).into_iter();
    let (_, line) = phases.find(|(number, _)| *number == state.phase)?;
    Some(line.phase_id)
}

/// The note the step whose intent is being applied was started with.
fn starting_note(state: &RunState) -> Option<String> {
    match &state.resumed {
        Some(Action::Step { note, .. }) => note.clone(),
        _ if state.reject_pending => state.pending_note.clone(),
        _ => None,
    }
}

/// A person approved the park at `gate`. When it stood for a proposed
/// change, the change's own outcome takes the place of the `Proposed`.
fn keep_proposed(state: &mut RunState, gate: ParkGate) {
    let Some((step, result)) = &mut state.last_result else {
        return;
    };
    let kept = match result {
        OutcomeResult::Proposed {
            gate: asked,
            outcome,
            ..
        } if *asked == gate => (**outcome).clone(),
        _ => return,
    };
    if let OutcomeResult::Drafted { phase_id, .. } = &kept {
        state.phase_id = Some(phase_id.clone());
    }
    if step.kind.is_architects() {
        state.approval_notes.clear();
    }
    state.outcomes.insert(step.step.clone(), kept.clone());
    *result = kept;
}

/// The assists the phase has spent, `step` included. A step gets the state from
/// before its intent, or from after it when it runs again.
pub fn assists_with(state: &RunState, step: &StepRef) -> u32 {
    let result = state.last_result.as_ref().map(|(_, result)| result);
    let counted = state.open_step.as_ref() == Some(step);
    let spends = !counted && result.is_some_and(|result| is_assist(step.kind, result));
    state.assists + u32::from(spends)
}

/// Whether a step of `kind` right after `result` spends an assist: it answers a
/// failure. What an escalation leads to is counted with the escalation.
fn is_assist(kind: StepKind, result: &OutcomeResult) -> bool {
    match result {
        OutcomeResult::Gates { passed: false, .. } => {
            matches!(kind, StepKind::Dispatch | StepKind::Escalate)
        }
        OutcomeResult::Dispatched {
            status: DispatchStatus::HardFail | DispatchStatus::BudgetExceeded,
        }
        | OutcomeResult::Reviewed {
            verdict: ReviewVerdict::Bounced,
            ..
        } => kind == StepKind::Escalate,
        _ => false,
    }
}

/// Who a phase goes back to when its gates failed: the first time to the
/// executor, with what they said. After that, or once the architect had the
/// phase in hand, the architect decides.
fn after_failed_gates(state: &RunState) -> StepKind {
    let count = |kind| {
        let tried = state.intents.get(&(state.phase, kind)).copied();
        tried.unwrap_or(0)
    };
    let failed = (1..=count(StepKind::Gates))
        .filter(|n| {
            matches!(
                state
                    .outcomes
                    .get(&step_id(state.phase, StepKind::Gates, *n)),
                Some(OutcomeResult::Gates { passed: false, .. })
            )
        })
        .count();
    if failed <= 1 && count(StepKind::Escalate) == 0 {
        StepKind::Dispatch
    } else {
        StepKind::Escalate
    }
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
        let next = uncapped_action(state, limits);
        // A step that reached the cap itself parked `Budget` already. This park
        // stands for that one, so one approval resumes the step. A park with
        // any other gate stays: a person must still see it.
        let resume = match next {
            Action::Park {
                gate: ParkGate::Budget,
                resume,
                budget: None,
                ..
            } => resume,
            other => Box::new(other),
        };
        return Action::Park {
            gate: ParkGate::Budget,
            detail: format!(
                "cost {:.2} USD is at or over the {:.2} USD cap",
                state.total_cost,
                cap * (1.0 + state.cap_approvals as f64)
            ),
            resume,
            budget: Some(BudgetKind::CostCap),
        };
    }
    uncapped_action(state, limits)
}

/// What the run does next when its cost is no obstacle: the action a park
/// held back, else the redraft after a reject, else the next step.
fn uncapped_action(state: &RunState, limits: &Limits) -> Action {
    if let Some(action) = &state.resumed {
        return action.clone();
    }
    if state.reject_pending {
        let note = state.pending_note.clone();
        return step_action(state, state.phase, planning_kind(state), note);
    }
    next_step_action(state, limits)
}

/// The architect's step that plans what comes next: the milestone while the
/// run has a goal and no approved scope, else the phase.
fn planning_kind(state: &RunState) -> StepKind {
    let scoping = match &state.last_result {
        None => state.facts.as_ref().is_some_and(|f| f.goal.is_some()),
        Some((last, result)) => last.kind == StepKind::Scope && *result != OutcomeResult::Scoped,
    };
    match scoping {
        true => StepKind::Scope,
        false => StepKind::Draft,
    }
}

fn next_step_action(state: &RunState, limits: &Limits) -> Action {
    let phase = state.phase;
    match &state.last_result {
        None => step_action(state, 1, planning_kind(state), None),
        Some((last, result)) => match result {
            OutcomeResult::Scoped => step_action(state, phase, StepKind::Draft, None),
            OutcomeResult::Drafted { .. } => step_action(state, phase, StepKind::Dispatch, None),
            OutcomeResult::MilestoneComplete => Action::Park {
                gate: ParkGate::Boundary,
                detail: "milestone complete — awaiting boundary approval".to_string(),
                resume: Box::new(Action::Finish {
                    reason: FinishReason::Finished,
                }),
                budget: None,
            },
            OutcomeResult::Dispatched {
                status: DispatchStatus::Complete,
            } => step_action(state, phase, StepKind::Gates, None),
            OutcomeResult::Dispatched {
                status: DispatchStatus::HardFail | DispatchStatus::BudgetExceeded,
            } => assist(state, limits, StepKind::Escalate),
            OutcomeResult::Dispatched {
                status: DispatchStatus::Cancelled,
            } => Action::Park {
                gate: ParkGate::Blocker,
                detail: "dispatch cancelled — awaiting a person".to_string(),
                resume: Box::new(step_action(state, phase, StepKind::Dispatch, None)),
                budget: None,
            },
            OutcomeResult::Gates { passed: true, .. } => {
                step_action(state, phase, StepKind::Review, None)
            }
            OutcomeResult::Gates { passed: false, .. } => {
                assist(state, limits, after_failed_gates(state))
            }
            OutcomeResult::Reviewed {
                verdict: ReviewVerdict::Approved,
                ..
            } => step_action(state, phase + 1, StepKind::Draft, None),
            OutcomeResult::Reviewed {
                verdict: ReviewVerdict::Bounced,
                ..
            } => assist(state, limits, StepKind::Escalate),
            OutcomeResult::Refined => step_action(state, phase, StepKind::Dispatch, None),
            OutcomeResult::TakeoverChosen => step_action(state, phase, StepKind::Takeover, None),
            OutcomeResult::TakenOver => step_action(state, phase, StepKind::Gates, None),
            OutcomeResult::Proposed {
                gate,
                detail,
                outcome,
                ..
            } => {
                let mut approved = state.clone();
                approved.last_result = Some((last.clone(), (**outcome).clone()));
                Action::Park {
                    gate: *gate,
                    detail: detail.clone(),
                    resume: Box::new(next_step_action(&approved, limits)),
                    budget: None,
                }
            }
            OutcomeResult::Park { gate, detail } => park_and_retry(state, last, *gate, detail),
            OutcomeResult::Error { detail } => park_and_retry(state, last, ParkGate::Infra, detail),
        },
    }
}

/// A park that runs the step `last` again, with the note it had.
fn park_and_retry(state: &RunState, last: &StepRef, gate: ParkGate, detail: &str) -> Action {
    let note = state.step_note.clone();
    Action::Park {
        gate,
        detail: detail.to_string(),
        resume: Box::new(step_action(state, last.phase, last.kind, note)),
        budget: None,
    }
}

/// The step of `kind` that answers a failure. Past the assist budget the run
/// parks and resumes with it; the fold counts the assist when its intent
/// lands.
fn assist(state: &RunState, limits: &Limits, kind: StepKind) -> Action {
    let step = step_action(state, state.phase, kind, None);
    if state.assists >= limits.max_assists {
        Action::Park {
            gate: ParkGate::Budget,
            detail: format!(
                "phase {} has spent {} assists of max {}",
                state.phase, state.assists, limits.max_assists
            ),
            resume: Box::new(step),
            budget: Some(BudgetKind::Assists),
        }
    } else {
        step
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
    step_id(phase, kind, n)
}

/// The id of the `n`th step of a kind in a phase, from 1.
pub fn step_id(phase: u32, kind: StepKind, n: u32) -> String {
    format!("p{phase:02}-{}-{n}", kind_name(kind))
}

fn kind_name(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Scope => "scope",
        StepKind::Draft => "draft",
        StepKind::Dispatch => "dispatch",
        StepKind::Gates => "gates",
        StepKind::Review => "review",
        StepKind::Escalate => "escalate",
        StepKind::Takeover => "takeover",
    }
}

/// The first backoff step: a quota or infra park resumes itself after this.
const AUTO_RESUME_BASE_SECS: u64 = 60;
/// The backoff's ceiling.
const AUTO_RESUME_MAX_SECS: u64 = 3600;

/// The delay before a quota or infra park resumes itself: `60 s × 2^auto_resumes`,
/// capped at an hour. `None` when the open park never resumes itself. The
/// doubling saturates instead of overflowing.
pub fn auto_resume_delay(state: &RunState) -> Option<std::time::Duration> {
    let open = state.open_park.as_ref()?;
    if !matches!(open.gate, ParkGate::Quota | ParkGate::Infra) {
        return None;
    }
    // `checked_shl` checks only the shift, not the value, so the factor
    // is shifted alone and the product checked: any overflow is the cap.
    let delay = 1u64
        .checked_shl(state.auto_resumes)
        .and_then(|factor| AUTO_RESUME_BASE_SECS.checked_mul(factor))
        .map_or(AUTO_RESUME_MAX_SECS, |d| d.min(AUTO_RESUME_MAX_SECS));
    Some(std::time::Duration::from_secs(delay))
}
