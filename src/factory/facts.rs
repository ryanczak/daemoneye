//! What the ledger keeps of a step beside its outcome, for
//! `daemoneye factory results`. A field is here only since it answers whether a
//! model is good enough, why a phase failed, where time and money went, or how
//! big the phase was.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::ai::TokenBreakdown;
use crate::config::ModelEntry;
use crate::factory::escalation::{EscalationResult, TakeoverResult};
use crate::factory::execute::WorkResult;
use crate::factory::role_loop::{StepEnd, StepReport};
use crate::factory::roles::{ArchitectResult, ReviewerResult, Severity};

#[cfg(test)]
#[path = "facts_tests.rs"]
mod tests;

/// What a step that had a model leaves in the ledger.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StepFacts {
    /// The provider's name of the model.
    pub model: String,
    /// The model entry's `reasoning_effort`, when it is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    /// How the step ended, in the words of [`end_word`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<String>,
    #[serde(default)]
    pub turns: usize,
    #[serde(flatten)]
    pub used: Used,
    /// The reviewer's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<Found>,
    /// How big the phase was, as the reviewer saw it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<PhaseSize>,
}

/// What a step used beside its turns and its cost. The rest of its time is the
/// driver's own: git, sandboxes and waiting.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Used {
    pub calls: usize,
    /// With what came from a cache.
    pub tokens_in: u64,
    pub tokens_cached: u64,
    pub tokens_out: u64,
    pub model_secs: f64,
    /// The repository's checks, whoever asked for them.
    pub check_secs: f64,
    pub command_secs: f64,
}

impl Used {
    pub fn add_tokens(&mut self, usage: &TokenBreakdown) {
        let cached = u64::from(usage.cache_read_tokens);
        self.tokens_in +=
            u64::from(usage.input_tokens) + u64::from(usage.cache_write_tokens) + cached;
        self.tokens_cached += cached;
        self.tokens_out += u64::from(usage.output_tokens);
    }

    /// Adds the time that a call of the tool `name` took.
    pub fn add_call(&mut self, name: &str, took: Duration) {
        self.calls += 1;
        match name {
            "run_terminal_command" => self.command_secs += took.as_secs_f64(),
            super::checks::RUN_CHECKS => self.check_secs += took.as_secs_f64(),
            _ => {}
        }
    }

    pub fn add(&mut self, other: &Used) {
        self.calls += other.calls;
        self.tokens_in += other.tokens_in;
        self.tokens_cached += other.tokens_cached;
        self.tokens_out += other.tokens_out;
        self.model_secs += other.model_secs;
        self.check_secs += other.check_secs;
        self.command_secs += other.command_secs;
    }

    /// With whole microseconds, which JSON gives back as they were.
    fn rounded(&self) -> Used {
        let round = |secs: f64| (secs * 1e6).round() / 1e6;
        Used {
            model_secs: round(self.model_secs),
            check_secs: round(self.check_secs),
            command_secs: round(self.command_secs),
            ..self.clone()
        }
    }
}

/// What a finding is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    MissingTest,
    FalseClaim,
    OutOfScope,
    Bug,
    Quality,
    /// This one counts against the architect, not the executor.
    DocWrong,
}

impl FindingKind {
    pub const ALL: [FindingKind; 6] = [
        FindingKind::MissingTest,
        FindingKind::FalseClaim,
        FindingKind::OutOfScope,
        FindingKind::Bug,
        FindingKind::Quality,
        FindingKind::DocWrong,
    ];

    /// As the reviewer submits it.
    pub fn name(self) -> &'static str {
        match self {
            FindingKind::MissingTest => "missing_test",
            FindingKind::FalseClaim => "false_claim",
            FindingKind::OutOfScope => "out_of_scope",
            FindingKind::Bug => "bug",
            FindingKind::Quality => "quality",
            FindingKind::DocWrong => "doc_wrong",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            FindingKind::MissingTest => "a missing test",
            FindingKind::FalseClaim => "a claim that is not true",
            FindingKind::OutOfScope => "outside the scope",
            FindingKind::Bug => "a bug",
            FindingKind::Quality => "quality",
            FindingKind::DocWrong => "the doc was wrong",
        }
    }

    /// What the next phase doc can do about it.
    pub fn advice(self) -> &'static str {
        match self {
            FindingKind::MissingTest => "give each behaviour a criterion that names its test",
            FindingKind::FalseClaim => {
                "give a criterion a check that shows it, not one for the reviewer"
            }
            FindingKind::OutOfScope => "say what the phase must leave as it is",
            FindingKind::Bug => "name the edge cases that the code has to get right",
            FindingKind::Quality => "point at code in the repository to follow",
            FindingKind::DocWrong => {
                "look up each path, name and claim of the doc in the code before you submit it"
            }
        }
    }
}

/// One finding of a review, as the ledger keeps it. Its text is in the phase
/// doc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub kind: FindingKind,
    pub severity: Severity,
}

impl Found {
    /// Whether it has to be put right before the phase is approved.
    pub fn is_grave(&self) -> bool {
        matches!(self.severity, Severity::Blocker | Severity::Major)
    }
}

/// How big a phase is: its files and lines without the phase doc, and the size
/// that its doc says.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhaseSize {
    pub files: usize,
    pub added: usize,
    pub removed: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}

/// Which rule ended a step that was stuck.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StallRule {
    SameCall,
    NoChange,
    SameFile,
    CutOff,
}

impl StallRule {
    fn words(self) -> &'static str {
        match self {
            StallRule::SameCall => "the same call",
            StallRule::NoChange => "no change",
            StallRule::SameFile => "the same file",
            StallRule::CutOff => "replies cut off",
        }
    }
}

/// How a step ended, in a few fixed words.
pub fn end_word(end: &StepEnd) -> String {
    let word = match end {
        StepEnd::Architect(ArchitectResult::Blocked { .. })
        | StepEnd::Escalation(EscalationResult::Blocked { .. })
        | StepEnd::Takeover(TakeoverResult::Blocked { .. })
        | StepEnd::Work(WorkResult::Blocked { .. })
        | StepEnd::Review(ReviewerResult::Blocked { .. }) => "blocked",
        StepEnd::Architect(_)
        | StepEnd::Escalation(_)
        | StepEnd::Takeover(_)
        | StepEnd::Work(_)
        | StepEnd::Review(_) => DONE,
        StepEnd::InvalidResult(_) => "invalid result",
        StepEnd::NoResult => "no result",
        StepEnd::Stuck(rule, _) => return format!("stuck: {}", rule.words()),
        StepEnd::Stopped => "stopped by a person",
        StepEnd::TurnBudget => "out of turns",
        StepEnd::CostCap { .. } => "cost cap",
        StepEnd::DailyCap(_) => "daily cost cap",
        StepEnd::Quota(_) => "quota",
        StepEnd::Infra(_) => "network or sandbox",
        StepEnd::Rejected(_) => "refused",
    };
    word.to_string()
}

/// What [`end_word`] says of a step that ended with its work done.
pub const DONE: &str = "done";

/// The facts of a step of `model` that ended as `ended`. `size` is the phase's,
/// for a review.
pub fn facts_of(model: &ModelEntry, ended: &StepReport, size: Option<PhaseSize>) -> StepFacts {
    let findings = match &ended.end {
        StepEnd::Review(ReviewerResult::Reviewed(review)) => review
            .findings
            .iter()
            .map(|f| Found {
                kind: f.kind,
                severity: f.severity,
            })
            .collect(),
        _ => Vec::new(),
    };
    StepFacts {
        model: model.model.clone(),
        thinking: model.reasoning_effort.map(|e| e.as_str().to_string()),
        ended: Some(end_word(&ended.end)),
        turns: ended.turns,
        used: ended.used.rounded(),
        findings,
        size,
    }
}

/// The size a phase doc gives itself: `size=m` in its `**Tags:**`.
pub fn size_tag(doc: &str) -> Option<String> {
    let tags = doc.lines().find_map(|l| l.strip_prefix("**Tags:**"))?;
    let size = tags
        .split([',', ' '])
        .find_map(|tag| tag.trim().strip_prefix("size="))?;
    let size: String = size
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(8)
        .collect();
    (!size.is_empty()).then_some(size)
}

/// The facts of a run of rexyMCP, which says less of it than our own executor.
pub fn rexymcp_facts(
    model: Option<&ModelEntry>,
    usage: Option<&TokenBreakdown>,
) -> Option<Box<StepFacts>> {
    let mut facts = StepFacts {
        model: format!("{} (rexyMCP)", model?.model),
        ..StepFacts::default()
    };
    if let Some(usage) = usage {
        facts.used.add_tokens(usage);
    }
    Some(Box::new(facts))
}
