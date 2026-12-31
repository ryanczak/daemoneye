//! The append-only run ledger: run ids, paths, the record enum, and the
//! append/read pair. No task, shell, model or sandbox lives here.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::factory::facts::StepFacts;
use crate::paths::config_dir;

#[cfg(test)]
#[path = "ledger_tests.rs"]
mod tests;

/// A run's directory name: `r<YYYYMMDD>-<HHMMSS>-<suffix>`, or a parsed
/// `[a-z0-9-]` text of at most 64 characters. It never escapes the factory
/// root.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RunId(String);

impl RunId {
    /// Builds the id from a UTC time and a four-hex-digit suffix.
    pub fn new(now: DateTime<Utc>, suffix: &str) -> RunId {
        RunId(format!(
            "r{}-{}-{}",
            now.format("%Y%m%d"),
            now.format("%H%M%S"),
            suffix
        ))
    }

    /// Accepts only `[a-z0-9-]`, 1 to 64 characters, and refuses anything
    /// else with a message naming the text.
    pub fn parse(text: &str) -> Result<RunId, String> {
        if text.is_empty() {
            return Err("run id is empty".to_string());
        }
        if text.len() > 64 {
            return Err(format!("run id {text:?} is longer than 64 characters"));
        }
        if !text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return Err(format!("run id {text:?} has characters outside [a-z0-9-]"));
        }
        Ok(RunId(text.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for RunId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// `~/.daemoneye/var/factory` — where every run directory lives.
pub fn factory_root() -> PathBuf {
    config_dir().join("var/factory")
}

/// `<root>/<run>`.
pub fn run_dir(root: &Path, run: &RunId) -> PathBuf {
    root.join(run.as_str())
}

/// `<root>/<run>/ledger.jsonl`.
pub fn ledger_path(root: &Path, run: &RunId) -> PathBuf {
    run_dir(root, run).join("ledger.jsonl")
}

/// Which step of the phase a step intent runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    /// The architect turns the run's goal into a milestone.
    Scope,
    Draft,
    Dispatch,
    Gates,
    Review,
    /// The architect decides what to do with a phase that came back.
    Escalate,
    /// The architect finishes the phase itself.
    Takeover,
}

impl StepKind {
    /// Whether the architect does it, in its one session.
    pub fn is_architects(self) -> bool {
        matches!(
            self,
            StepKind::Scope | StepKind::Draft | StepKind::Escalate | StepKind::Takeover
        )
    }
}

/// How a dispatched step ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DispatchStatus {
    Complete,
    HardFail,
    BudgetExceeded,
    Cancelled,
}

/// The verdict a review returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewVerdict {
    Approved,
    Bounced,
}

/// The gate a park sits behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParkGate {
    Boundary,
    Ship,
    Dependency,
    ContractDoc,
    Blocker,
    Budget,
    Quota,
    Infra,
}

impl ParkGate {
    /// The gate, as a person reads it.
    pub fn word(self) -> &'static str {
        match self {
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
}

/// Why a run finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishReason {
    Finished,
    Stopped,
}

/// A person's answer to a park.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerKind {
    Approve,
    Reject,
    Stop,
}

/// What a finished step produced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum OutcomeResult {
    /// The milestone's README is written, from the run's goal.
    Scoped,
    Drafted {
        phase_id: String,
        doc: String,
    },
    MilestoneComplete,
    Dispatched {
        status: DispatchStatus,
    },
    Gates {
        passed: bool,
        summary: String,
    },
    Reviewed {
        verdict: ReviewVerdict,
        commit: Option<String>,
    },
    /// An escalation sends the phase back to the executor.
    Refined,
    /// An escalation decided on a takeover, which is the next step.
    TakeoverChosen,
    /// The architect finished the phase itself.
    TakenOver,
    Park {
        gate: ParkGate,
        detail: String,
    },
    Error {
        detail: String,
    },
    /// The step finished and its work is committed, but the change needs a
    /// person. `start` is the commit the step started from, and `outcome` is
    /// what this outcome becomes when a person approves it.
    Proposed {
        gate: ParkGate,
        detail: String,
        start: String,
        outcome: Box<OutcomeResult>,
    },
}

/// One line of the ledger, tagged `event`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum LedgerRecord {
    RunStarted {
        ts: DateTime<Utc>,
        run: String,
        repo: String,
        milestone: String,
        branch: String,
        base_sha: String,
        /// What the run makes its milestone from. Without one the milestone
        /// was there.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        goal: Option<String>,
    },
    StepIntent {
        ts: DateTime<Utc>,
        step: String,
        phase: u32,
        kind: StepKind,
    },
    StepOutcome {
        ts: DateTime<Utc>,
        step: String,
        cost_usd: f64,
        result: OutcomeResult,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        facts: Option<Box<StepFacts>>,
    },
    Parked {
        ts: DateTime<Utc>,
        park: String,
        gate: ParkGate,
        detail: String,
        resume: super::state::Action,
        budget: Option<super::state::BudgetKind>,
    },
    Answered {
        ts: DateTime<Utc>,
        park: String,
        answer: AnswerKind,
        note: Option<String>,
    },
    Resumed {
        ts: DateTime<Utc>,
        park: String,
    },
    RunFinished {
        ts: DateTime<Utc>,
        reason: FinishReason,
    },
}

impl LedgerRecord {
    pub fn ts(&self) -> DateTime<Utc> {
        match self {
            LedgerRecord::RunStarted { ts, .. }
            | LedgerRecord::StepIntent { ts, .. }
            | LedgerRecord::StepOutcome { ts, .. }
            | LedgerRecord::Parked { ts, .. }
            | LedgerRecord::Answered { ts, .. }
            | LedgerRecord::Resumed { ts, .. }
            | LedgerRecord::RunFinished { ts, .. } => *ts,
        }
    }
}

/// Appends one record as a JSON line, creating the parent directories, then
/// syncs. The JSON and the newline leave in one `write_all`, so a torn write
/// can only ever damage the last line.
pub fn append(path: &Path, record: &LedgerRecord) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut line = serde_json::to_vec(record).map_err(std::io::Error::other)?;
    line.push(b'\n');
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(&line)?;
    file.sync_data()
}

/// Reads the ledger's records in order. A missing file is an error naming the
/// path; a torn last line is skipped (that is a crash mid-append); an
/// unparseable line anywhere else is an error naming its 1-based line number.
pub fn read_ledger(path: &Path) -> Result<Vec<LedgerRecord>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read ledger {}: {e}", path.display()))?;
    let mut records = Vec::new();
    let mut lines = text.lines().enumerate().peekable();
    while let Some((i, line)) = lines.next() {
        if line.is_empty() {
            continue;
        }
        let is_last = lines.peek().is_none();
        match serde_json::from_str::<LedgerRecord>(line) {
            Ok(record) => records.push(record),
            Err(e) if is_last => {
                let _ = e;
            }
            Err(e) => return Err(format!("ledger line {}: unparseable: {e}", i + 1)),
        }
    }
    Ok(records)
}
