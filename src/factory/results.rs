//! What the ledgers say of finished work, a phase at a time: whether a model is
//! good enough, why phases failed, where time and money went, and how big it
//! all was. Pure functions over the records, and the reading of them.

use std::collections::BTreeMap;
use std::path::Path;

use chrono::{DateTime, Utc};

use crate::factory::facts::{DONE, FindingKind, Found, PhaseSize, StepFacts, Used};
use crate::factory::ledger::{
    AnswerKind, DispatchStatus, LedgerRecord, OutcomeResult, ParkGate, ReviewVerdict, StepKind,
};
use crate::factory::{RunId, conversation, ledger_path, read_ledger, step_dir};

#[cfg(test)]
#[path = "results_tests.rs"]
mod tests;

/// Who a step's time and money went to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Architect,
    Executor,
    Gates,
    Reviewer,
}

impl Part {
    pub const ALL: [Part; 4] = [Part::Architect, Part::Executor, Part::Gates, Part::Reviewer];

    pub fn word(self) -> &'static str {
        match self {
            Part::Architect => "architect",
            Part::Executor => "executor",
            Part::Gates => "gates",
            Part::Reviewer => "reviewer",
        }
    }

    fn of(kind: StepKind) -> Part {
        match kind {
            StepKind::Dispatch => Part::Executor,
            StepKind::Gates => Part::Gates,
            StepKind::Review => Part::Reviewer,
            StepKind::Scope | StepKind::Draft | StepKind::Escalate | StepKind::Takeover => {
                Part::Architect
            }
        }
    }
}

/// What the steps of one part used.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Spent {
    pub cost_usd: f64,
    /// From the start of each step to its end.
    pub secs: f64,
    pub turns: usize,
    pub used: Used,
}

impl Spent {
    pub fn add(&mut self, other: &Spent) {
        self.cost_usd += other.cost_usd;
        self.secs += other.secs;
        self.turns += other.turns;
        self.used.add(&other.used);
    }
}

/// How one phase went whose executor got to work.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhaseResult {
    pub run: String,
    pub repo: String,
    pub phase: u32,
    /// The doc's id of the phase.
    pub phase_id: String,
    /// The executor's, as its last step had them. Empty in a ledger from before
    /// they were kept.
    pub model: String,
    pub thinking: Option<String>,
    /// Whether the executor's first commit passed all gates. A first step that
    /// failed made none.
    pub gates_first: Option<bool>,
    /// Whether the first review approved, with no help of the architect's until
    /// then.
    pub approved_first: Option<bool>,
    pub approved: bool,
    /// The reviews that sent it back.
    pub bounced: usize,
    /// Those among them whose grave findings are all about the doc.
    pub bounced_for_doc: usize,
    pub taken_over: bool,
    /// The executor has ended a step with its work, or with what is in its way.
    pub worked: bool,
    /// How the executor's steps ended that did not do the work. One that parked
    /// the run is not among them: it says nothing of the work.
    pub ends: Vec<String>,
    pub failed_gates: Vec<String>,
    /// `None` when no review kept its findings.
    pub findings: Option<Vec<Found>>,
    pub spent: BTreeMap<Part, Spent>,
    pub size: Option<PhaseSize>,
}

/// A person's no, and the phases it was about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    pub run: String,
    pub phases: Vec<String>,
    /// It was about the finished milestone.
    pub is_milestone: bool,
    pub note: Option<String>,
}

/// What the runs came to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Results {
    pub phases: Vec<PhaseResult>,
    pub rejections: Vec<Rejection>,
}

/// Reads one run's records.
pub fn results_of(records: &[LedgerRecord]) -> Results {
    let mut phases: BTreeMap<u32, PhaseResult> = BTreeMap::new();
    let mut steps: BTreeMap<&str, (u32, StepKind, DateTime<Utc>)> = BTreeMap::new();
    let mut rejections = Vec::new();
    let (mut run, mut repo) = (String::new(), String::new());
    // The phases since the last milestone that a person was asked about.
    let mut since: Vec<u32> = Vec::new();
    let mut now = 1;
    let mut gate = ParkGate::Blocker;
    for record in records {
        match record {
            LedgerRecord::RunStarted {
                run: id, repo: at, ..
            } => (run, repo) = (id.clone(), at.clone()),
            LedgerRecord::StepIntent {
                ts,
                step,
                phase,
                kind,
            } => {
                now = *phase;
                steps.insert(step, (*phase, *kind, *ts));
            }
            LedgerRecord::StepOutcome {
                ts,
                step,
                cost_usd,
                result,
                facts,
            } => {
                let Some((phase, kind, began)) = steps.remove(step.as_str()) else {
                    continue;
                };
                // The plan is of the whole milestone.
                if kind == StepKind::Scope {
                    continue;
                }
                let of = phases.entry(phase).or_insert_with(|| PhaseResult {
                    phase,
                    phase_id: format!("phase {phase}"),
                    ..PhaseResult::default()
                });
                let facts = facts.as_deref();
                let spent = Spent {
                    cost_usd: *cost_usd,
                    secs: (*ts - began).as_seconds_f64().max(0.0),
                    turns: facts.map_or(0, |f| f.turns),
                    used: facts.map(|f| f.used.clone()).unwrap_or_default(),
                };
                of.spent.entry(Part::of(kind)).or_default().add(&spent);
                of.after(kind, result, facts);
                if of.approved && !since.contains(&phase) {
                    since.push(phase);
                }
            }
            LedgerRecord::Parked { gate: at, .. } => gate = *at,
            LedgerRecord::Answered { answer, note, .. } => {
                let is_milestone = gate == ParkGate::Boundary && !since.is_empty();
                let about = match is_milestone {
                    true => std::mem::take(&mut since),
                    false => vec![now],
                };
                if *answer != AnswerKind::Reject {
                    continue;
                }
                let name = |n| phases.get(n).map(|p: &PhaseResult| p.phase_id.clone());
                rejections.push(Rejection {
                    run: run.clone(),
                    phases: about.iter().filter_map(name).collect(),
                    is_milestone,
                    note: note.clone(),
                });
            }
            LedgerRecord::Resumed { .. } | LedgerRecord::RunFinished { .. } => {}
        }
    }
    let mut phases: Vec<PhaseResult> = phases.into_values().collect();
    phases.retain(|p| p.gates_first.is_some());
    for phase in &mut phases {
        (phase.run, phase.repo) = (run.clone(), repo.clone());
    }
    Results { phases, rejections }
}

impl PhaseResult {
    /// Counts one step's outcome.
    fn after(&mut self, kind: StepKind, result: &OutcomeResult, facts: Option<&StepFacts>) {
        if let (StepKind::Dispatch, Some(facts)) = (kind, facts)
            && !facts.model.is_empty()
        {
            self.model = facts.model.clone();
            self.thinking = facts.thinking.clone();
        }
        // A person who approves a change approves how the step ended.
        let result = match result {
            OutcomeResult::Proposed { outcome, .. } => outcome.as_ref(),
            other => other,
        };
        match result {
            OutcomeResult::Drafted { phase_id, .. } => {
                self.phase_id = phase_id.clone();
                // A person sent the executor's work back, and the architect
                // made another doc.
                if self.worked {
                    self.gates_first.get_or_insert(false);
                    self.approved_first.get_or_insert(false);
                }
            }
            OutcomeResult::Dispatched { status } => {
                self.worked = true;
                if *status != DispatchStatus::Complete {
                    self.gates_first.get_or_insert(false);
                    let ended = facts.and_then(|f| f.ended.clone());
                    let ended = ended.filter(|word| word != DONE);
                    self.ends
                        .push(ended.unwrap_or_else(|| status_word(*status).to_string()));
                }
            }
            OutcomeResult::Gates { passed, summary } => {
                self.gates_first.get_or_insert(*passed);
                self.failed_gates.extend(failed_gate(summary));
            }
            OutcomeResult::Reviewed { verdict, .. } => {
                let findings = facts.map(|f| f.findings.as_slice());
                if let Some(findings) = findings {
                    self.findings.get_or_insert_default().extend(findings);
                }
                self.size = facts.and_then(|f| f.size.clone()).or(self.size.take());
                self.approved = *verdict == ReviewVerdict::Approved;
                let first = self.approved;
                self.approved_first.get_or_insert(first);
                if !self.approved {
                    self.bounced += 1;
                    let mut grave = findings.unwrap_or_default().iter().filter(|f| f.is_grave());
                    let doc = |f: &Found| f.kind == FindingKind::DocWrong;
                    let is_doc = grave.next().is_some_and(doc) && grave.all(doc);
                    self.bounced_for_doc += usize::from(is_doc);
                }
            }
            OutcomeResult::Refined | OutcomeResult::TakeoverChosen => {
                self.approved_first.get_or_insert(false);
            }
            OutcomeResult::TakenOver => self.taken_over = true,
            OutcomeResult::Scoped
            | OutcomeResult::MilestoneComplete
            | OutcomeResult::Park { .. }
            | OutcomeResult::Proposed { .. }
            | OutcomeResult::Error { .. } => {}
        }
    }

    pub fn total(&self) -> Spent {
        let mut total = Spent::default();
        self.spent.values().for_each(|part| total.add(part));
        total
    }
}

fn status_word(status: DispatchStatus) -> &'static str {
    match status {
        DispatchStatus::Complete => DONE,
        DispatchStatus::HardFail => "failed",
        DispatchStatus::BudgetExceeded => "over its budget",
        DispatchStatus::Cancelled => "cancelled",
    }
}

/// The gate that a summary says failed: `lint: failed(1)`. The gates' own
/// output comes after their lines, and the first that failed is the last of
/// them that ran.
fn failed_gate(summary: &str) -> Option<String> {
    summary.lines().find_map(|line| {
        let (name, ended) = line.split_once(": ")?;
        let failed = ended.starts_with("failed(") || ended == "timed_out";
        failed.then(|| name.to_string())
    })
}

/// The runs under `root`, oldest first, and those whose ledger cannot be read.
pub fn read_runs(root: &Path) -> (Vec<(RunId, Vec<LedgerRecord>)>, Vec<String>) {
    let entries = std::fs::read_dir(root).into_iter().flatten().flatten();
    let mut ids: Vec<RunId> = entries
        .filter_map(|entry| RunId::parse(entry.file_name().to_str()?).ok())
        .filter(|id| ledger_path(root, id).is_file())
        .collect();
    ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    let (mut runs, mut unread) = (Vec::new(), Vec::new());
    for id in ids {
        match read_ledger(&ledger_path(root, &id)) {
            Ok(records) => runs.push((id, records)),
            Err(e) => unread.push(e),
        }
    }
    (runs, unread)
}

/// What the reviews of a project found most, for the architect: the kinds that
/// came up in two phases or more, three at most, with how many phases.
pub fn frequent(phases: &[PhaseResult]) -> Vec<(FindingKind, usize)> {
    let has = |kind, phase: &&PhaseResult| {
        let findings = phase.findings.iter().flatten();
        findings.into_iter().any(|f| f.kind == kind)
    };
    let mut kinds: Vec<(FindingKind, usize)> = FindingKind::ALL
        .into_iter()
        .map(|kind| (kind, phases.iter().filter(|p| has(kind, p)).count()))
        .filter(|(_, n)| *n >= 2)
        .collect();
    kinds.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    kinds.truncate(3);
    kinds
}

/// The conversations of a finished run are kept so long.
pub const KEEP_CONVERSATIONS: chrono::Duration = chrono::Duration::days(30);

/// Removes the conversations of runs that finished more than
/// [`KEEP_CONVERSATIONS`] before `now`. The ledger, the results and the patches
/// of undone work stay.
pub fn sweep_conversations(root: &Path, now: DateTime<Utc>) {
    let (runs, _) = read_runs(root);
    for (id, records) in runs {
        let old = matches!(records.last(), Some(LedgerRecord::RunFinished { ts, .. })
            if now - *ts > KEEP_CONVERSATIONS);
        if !old {
            continue;
        }
        let steps = std::fs::read_dir(super::run_dir(root, &id).join("steps"));
        let steps = steps.into_iter().flatten().flatten();
        // Not through a link.
        for step in steps.filter(|s| s.file_type().is_ok_and(|t| t.is_dir())) {
            for name in [step_dir::TRANSCRIPT, conversation::FILE, "brief.md"] {
                let file = step.path().join(name);
                match std::fs::remove_file(&file) {
                    Ok(()) => log::info!("factory: removed the old {}", file.display()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => log::warn!("factory: cannot remove {}: {e}", file.display()),
                }
            }
        }
    }
}
