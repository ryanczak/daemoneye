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
    /// The step at work: `draft`, `dispatch`, `gates`, `review`, `escalate`
    /// or `takeover`.
    #[serde(default)]
    pub step: Option<String>,
    /// When that step, or the open park, began. Unix seconds.
    #[serde(default)]
    pub since: Option<i64>,
    /// When the open park ends by itself, if it does. Unix seconds.
    #[serde(default)]
    pub retry_at: Option<i64>,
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
