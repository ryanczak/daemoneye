//! The drive loop: fold the ledger, ask `next_action`, write an intent, run
//! the step through a runner, write the outcome, repeat until the run parks,
//! finishes or is stopped. The runner is a trait the real roles, executor
//! and gates implement in later phases; the driver is the ledger's only
//! writer here.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use super::facts::StepFacts;
use super::ledger::{FinishReason, LedgerRecord, OutcomeResult, ParkGate, append, read_ledger};
use super::state::{Action, Limits, RunState};
use super::{RunId, ledger_path, run_dir};

#[cfg(test)]
#[path = "driver_tests.rs"]
mod tests;

/// What one run step produced. The outcome is written under the step the
/// intent opened, so a runner cannot name another step.
#[derive(Debug, Clone)]
pub struct StepReport {
    pub cost_usd: f64,
    pub result: OutcomeResult,
    /// Of a step that had a model.
    pub facts: Option<Box<StepFacts>>,
}

impl StepReport {
    /// Of a step, or a part of one, that called no model.
    pub fn without_model(result: OutcomeResult) -> StepReport {
        StepReport {
            cost_usd: 0.0,
            result,
            facts: None,
        }
    }
}

/// Runs one step and answers questions about steps a crash left open. A
/// runner never writes the ledger; the driver is its only writer.
#[async_trait]
pub trait StepRunner {
    /// Runs one step and reports its outcome. `note` is a person's, and is
    /// the same when a crash made the step run again.
    async fn run(&self, state: &RunState, step: &super::StepRef, note: Option<&str>) -> StepReport;

    /// Asked about an open step left by a crash. `Some` means the step's
    /// work is already done and here is its outcome; `None` means the step
    /// runs again. The default is `None`.
    async fn reconcile(&self, _state: &RunState, _step: &super::StepRef) -> Option<StepReport> {
        None
    }

    /// Each role's model, or what is missing for it, with no call made.
    async fn roles(&self, _repo: &std::path::Path) -> Vec<crate::ipc::FactoryKeyProbe> {
        Vec::new()
    }

    /// Tries each role's model with one small call, before a run starts. The
    /// executor's can be named by the repository.
    async fn probe(&self, _repo: Option<&std::path::Path>) -> Vec<crate::ipc::FactoryKeyProbe> {
        Vec::new()
    }

    /// What the run's step waits for, if it does: a sandbox, and why there is
    /// none.
    fn waits(&self, _run: &str) -> Option<&'static str> {
        None
    }

    /// Whether a person has stopped the run: a step that only waits for
    /// something then gives up, and a role at work ends with what it has.
    fn stopping(&self, _run: &str, _yes: bool) {}

    /// The run's drive has ended, by a park, a stop or its finish: what is
    /// held for the run between its steps is let go.
    async fn release(&self, _run: &str) {}
}

/// The driver's controls: the stop flag and the clock that stamps `ts`.
pub struct DriveControl {
    stop: AtomicBool,
    now: Box<dyn Fn() -> DateTime<Utc> + Send + Sync>,
}

impl DriveControl {
    /// A control whose clock is `now`, not stopped.
    pub fn new(now: impl Fn() -> DateTime<Utc> + Send + Sync + 'static) -> DriveControl {
        DriveControl {
            stop: AtomicBool::new(false),
            now: Box::new(now),
        }
    }

    /// Asks the drive to stop before its next action. A step in flight is told
    /// by [`StepRunner::stopping`].
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn stamp(&self) -> DateTime<Utc> {
        (self.now)()
    }
}

/// How a drive ended.
#[derive(Debug, Clone, PartialEq)]
pub enum DriveEnd {
    /// The run parked: `park` is the park id the ledger records.
    Parked { park: String, gate: ParkGate },
    /// The run finished with the reason its `run_finished` carries.
    Finished(FinishReason),
    /// A stop was requested before an action; nothing was written.
    Stopped,
}

/// Drives one run. Repairs a torn ledger tail, then loops: fold, ask
/// `next_action`, act. An unreadable or unfoldable ledger is an error and
/// nothing is written; an append error is an error naming the path.
pub async fn drive<R: StepRunner + Sync + ?Sized>(
    path: &Path,
    limits: &Limits,
    runner: &R,
    ctl: &DriveControl,
) -> Result<DriveEnd, String> {
    repair_torn_tail(path)?;
    loop {
        let records = read_ledger(path)?;
        let state = super::state::fold(&records)?;
        if ctl.stopped() {
            return Ok(DriveEnd::Stopped);
        }
        let ts = ctl.stamp();
        let action = super::state::next_action(&state, limits);
        match action {
            Action::Step {
                step,
                phase,
                kind,
                note,
            } => {
                append(
                    path,
                    &LedgerRecord::StepIntent {
                        ts,
                        step: step.clone(),
                        phase,
                        kind,
                    },
                )
                .map_err(|e| append_error(path, e))?;
                let opened = super::StepRef { step, phase, kind };
                let report = runner.run(&state, &opened, note.as_deref()).await;
                append(
                    path,
                    &LedgerRecord::StepOutcome {
                        ts: ctl.stamp(),
                        step: opened.step,
                        cost_usd: report.cost_usd,
                        result: report.result,
                        facts: report.facts,
                    },
                )
                .map_err(|e| append_error(path, e))?;
            }
            Action::Reconcile { step } => {
                let open = state.open_step.clone().ok_or_else(|| {
                    format!("reconcile for step {step}, but the fold shows no open step")
                })?;
                if let Some(report) = runner.reconcile(&state, &open).await {
                    append(
                        path,
                        &LedgerRecord::StepOutcome {
                            ts: ctl.stamp(),
                            step,
                            cost_usd: report.cost_usd,
                            result: report.result,
                            facts: report.facts,
                        },
                    )
                    .map_err(|e| append_error(path, e))?;
                } else {
                    let report = runner.run(&state, &open, state.step_note.as_deref()).await;
                    append(
                        path,
                        &LedgerRecord::StepOutcome {
                            ts: ctl.stamp(),
                            step,
                            cost_usd: report.cost_usd,
                            result: report.result,
                            facts: report.facts,
                        },
                    )
                    .map_err(|e| append_error(path, e))?;
                }
            }
            Action::Park {
                gate,
                detail,
                resume,
                budget,
            } => {
                let park = format!("park-{}", count_parks(&records) + 1);
                append(
                    path,
                    &LedgerRecord::Parked {
                        ts,
                        park: park.clone(),
                        gate,
                        detail,
                        resume: *resume,
                        budget,
                    },
                )
                .map_err(|e| append_error(path, e))?;
                return Ok(DriveEnd::Parked { park, gate });
            }
            Action::Wait { park } => {
                let gate =
                    state.open_park.as_ref().map(|p| p.gate).ok_or_else(|| {
                        format!("wait for park {park}, but the fold shows no park")
                    })?;
                return Ok(DriveEnd::Parked { park, gate });
            }
            Action::Finish { reason } => {
                append(path, &LedgerRecord::RunFinished { ts, reason })
                    .map_err(|e| append_error(path, e))?;
                return Ok(DriveEnd::Finished(reason));
            }
            Action::Done => {
                let reason = records
                    .iter()
                    .rev()
                    .find_map(|r| match r {
                        LedgerRecord::RunFinished { reason, .. } => Some(*reason),
                        _ => None,
                    })
                    .ok_or_else(|| "done, but the ledger holds no run_finished".to_string())?;
                return Ok(DriveEnd::Finished(reason));
            }
        }
    }
}

fn append_error(path: &Path, e: std::io::Error) -> String {
    format!("cannot append to {}: {e}", path.display())
}

/// One more than the ledger's parked records: `park-1` is the first park.
fn count_parks(records: &[LedgerRecord]) -> usize {
    records
        .iter()
        .filter(|r| matches!(r, LedgerRecord::Parked { .. }))
        .count()
}

/// A ledger whose last line has no trailing newline is a torn append:
/// truncate to just after the last newline, so the next append cannot join
/// the torn line. A missing file is the caller's business (an error on
/// read); a whole-file write is guarded by the read that precedes it.
fn repair_torn_tail(path: &Path) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if bytes.is_empty() {
        return Ok(());
    }
    if bytes[bytes.len() - 1] == b'\n' {
        return Ok(());
    }
    let keep = match bytes.iter().rposition(|b| *b == b'\n') {
        Some(i) => i + 1,
        None => 0,
    };
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|e| format!("cannot open {} for repair: {e}", path.display()))?;
    file.set_len(keep as u64)
        .map_err(|e| format!("cannot truncate {}: {e}", path.display()))?;
    Ok(())
}

/// Starts a run: makes the id from `now` and `suffix`, creates
/// `<root>/<run>/`, refuses an existing directory, and writes the ledger
/// with one `run_started` carrying `facts`. The inner form a test can pin
/// the suffix with.
pub fn start_run_at(
    root: &Path,
    facts: &RunFacts,
    now: DateTime<Utc>,
    suffix: &str,
) -> Result<RunId, String> {
    let run = RunId::new(now, suffix);
    let dir = run_dir(root, &run);
    if dir.exists() {
        return Err(format!("run {} already exists at {}", run, dir.display()));
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let path = ledger_path(root, &run);
    append(
        &path,
        &LedgerRecord::RunStarted {
            ts: now,
            run: run.as_str().to_string(),
            repo: facts.repo.clone(),
            milestone: facts.milestone.clone(),
            branch: facts.branch.clone(),
            base_sha: facts.base_sha.clone(),
            goal: facts.goal.clone(),
        },
    )
    .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(run)
}

/// Starts a run with the facts a caller carries: the run id comes from `now`
/// and a v4 UUID's first four hex digits.
pub fn start_run(root: &Path, facts: &RunFacts, now: DateTime<Utc>) -> Result<RunId, String> {
    let suffix = uuid::Uuid::new_v4().simple().to_string()[..4].to_string();
    start_run_at(root, facts, now, &suffix)
}

/// The facts a run starts with.
#[derive(Debug, Clone, PartialEq)]
pub struct RunFacts {
    pub repo: String,
    pub milestone: String,
    pub branch: String,
    pub base_sha: String,
    pub goal: Option<String>,
}
