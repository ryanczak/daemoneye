//! What the factory requests answer with (M54).

use serde::{Deserialize, Serialize};

/// One factory run's summary (response to `Request::FactoryStatus`, M54
/// 06b): the run's facts and its folded state, one row per run whose ledger
/// reads and folds, newest first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FactoryRunSummary {
    pub run: String,
    pub repo: String,
    pub milestone: String,
    pub branch: String,
    /// `running`, `finished`, `parked` or `queued`.
    pub state_word: String,
    pub phase: u32,
    pub phase_id: Option<String>,
    pub total_cost_usd: f64,
    pub assists: u32,
    /// The open park's id, when the run is parked.
    #[serde(default)]
    pub park: Option<String>,
    /// The open park's gate, snake_case.
    #[serde(default)]
    pub park_gate: Option<String>,
    /// The open park's detail.
    #[serde(default)]
    pub park_detail: Option<String>,
    /// The project's name, empty when the repository has none (M54 10a).
    #[serde(default)]
    pub project: String,
    /// The step at work: `scope`, `draft`, `dispatch`, `gates`, `review`,
    /// `escalate` or `takeover`.
    #[serde(default)]
    pub step: Option<String>,
    /// When that step, or the open park, began. Unix seconds.
    #[serde(default)]
    pub since: Option<i64>,
    /// When the open park ends by itself, if it does. Unix seconds.
    #[serde(default)]
    pub retry_at: Option<i64>,
    /// What the step at work waits for, if it does: `a sandbox`, or
    /// that and why there is none (M54 10d1).
    #[serde(default)]
    pub waits_for: Option<String>,
    /// What the role of the step at work does now.
    #[serde(default)]
    pub at_work: Option<FactoryAtWork>,
}

/// What the role of a step does now.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FactoryAtWork {
    /// The replies of its model, and what they cost so far.
    pub turns: usize,
    pub cost_usd: f64,
    /// The task under way, with how many are done.
    pub task: Option<String>,
    /// Its last call in one line, and when it was made. Unix seconds.
    pub call: Option<String>,
    pub call_at: Option<i64>,
    /// When it last changed a file of the product, as far as it is known.
    pub changed_at: Option<i64>,
}

/// Whether one factory role's model answers (M54 09).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactoryKeyProbe {
    /// `architect`, `reviewer` or `executor`.
    pub role: String,
    /// The `[models]` name, empty when the role has none.
    pub model: String,
    /// What is wrong, masked. `None` when the model answered.
    pub error: Option<String>,
}

/// What the chat's status bar shows of the factory (M54 10d1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactoryCounts {
    /// The runs that have not ended.
    pub runs: u32,
    /// Those that only the person's answer moves on.
    pub needs_you: u32,
}

/// One factory project (M54 10a).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FactoryProject {
    pub name: String,
    pub repo: String,
    /// Whether the repository is still there.
    pub present: bool,
    /// Its unfinished run, else its newest one.
    pub run: Option<FactoryRunSummary>,
}

/// One project as its page shows it (M54 10d2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FactoryView {
    pub project: FactoryProject,
    /// What the run made its milestone from.
    #[serde(default)]
    pub goal: Option<String>,
    /// Where the run's branch is checked out, while it is.
    #[serde(default)]
    pub worktree: Option<String>,
    #[serde(default)]
    pub phases: Vec<FactoryPhase>,
    /// Oldest first.
    #[serde(default)]
    pub history: Vec<FactoryStep>,
    #[serde(default)]
    pub ask: Option<FactoryAsk>,
    /// The project's other runs, newest first.
    #[serde(default)]
    pub others: Vec<FactoryRunSummary>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FactoryPhase {
    pub name: String,
    pub doc: String,
    /// `approved`, `bounced` or `in progress`.
    pub outcome: String,
    pub cost_usd: f64,
}

/// One thing that happened in a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FactoryStep {
    /// Unix seconds.
    pub at: i64,
    pub what: String,
    /// How it ended. None while it goes on.
    #[serde(default)]
    pub end: Option<String>,
    #[serde(default)]
    pub took_secs: Option<i64>,
    #[serde(default)]
    pub cost_usd: f64,
}

/// What an open park asks beyond its detail.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FactoryAsk {
    pub evidence: Vec<FactoryEvidence>,
    /// What each answer does.
    pub approve: String,
    pub reject: String,
    pub stop: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FactoryEvidence {
    pub title: String,
    /// Masked, and cut.
    pub text: String,
}
