//! The factory's DaemonEye roles: the architect and the reviewer. Each role
//! gets one result tool, submits a structured result through it, and starts
//! each step from a brief the driver builds.

use serde::{Deserialize, Serialize};

use crate::ai::DynamicTool;
use crate::factory::checks;
use crate::factory::escalation;
use crate::factory::execute;
use crate::factory::facts::FindingKind;
use crate::factory::ledger::{OutcomeResult, ParkGate, ReviewVerdict};
use crate::factory::scope;
use crate::factory::tasks;

#[cfg(test)]
#[path = "roles_tests.rs"]
mod tests;

/// The cap on the diff shown to the reviewer, in bytes.
pub const REVIEW_DIFF_CAP: usize = 200_000;

/// What one step asks of a DaemonEye agent. All but the last two are the
/// architect's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    Scope,
    Draft,
    Escalate,
    Takeover,
    Execute,
    Review,
}

impl Task {
    /// The agent the step's cost is recorded under.
    pub fn agent_name(self) -> &'static str {
        match self {
            Task::Scope | Task::Draft | Task::Escalate | Task::Takeover => "factory-architect",
            Task::Execute => "factory-executor",
            Task::Review => "factory-reviewer",
        }
    }

    /// The tool that ends the step.
    pub fn result_tool(self) -> &'static str {
        match self {
            Task::Scope => "submit_milestone",
            Task::Draft => "submit_phase_doc",
            Task::Escalate => "submit_escalation",
            Task::Takeover => "submit_takeover",
            Task::Execute => "submit_work",
            Task::Review => "submit_review",
        }
    }
}

/// The result the architect submits, ending its step.
#[derive(Debug, Clone, PartialEq)]
pub enum ArchitectResult {
    /// The milestone's README is written.
    Scoped,
    Drafted {
        path: String,
        phase_id: String,
    },
    MilestoneComplete,
    Blocked {
        blocker: String,
    },
}

/// One finding in a review.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub file: String,
    pub line: Option<u32>,
    pub summary: String,
    pub severity: Severity,
    pub kind: FindingKind,
}

/// How serious a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Blocker,
    Major,
    Minor,
    Nit,
}

/// The result the reviewer submits, ending its step.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewResult {
    pub verdict: ReviewVerdict,
    pub summary: String,
    pub findings: Vec<Finding>,
    pub checks_run: Vec<String>,
}

/// The result the reviewer submits, ending its step. `Reviewed` is the
/// normal end; `Blocked` says the review cannot be done at all, with why —
/// never a doubt about the work, which is a finding.
#[derive(Debug, Clone, PartialEq)]
pub enum ReviewerResult {
    Reviewed(ReviewResult),
    Blocked { blocker: String },
}

/// The input the architect brief carries: everything the role may see.
#[derive(Debug, Clone, PartialEq)]
pub struct ArchitectBrief {
    pub milestone_dir: String,
    pub readme: String,
    pub phases: Vec<PhaseLine>,
    pub next_phase: u32,
    pub note: Option<String>,
    /// The step goes on from the architect's earlier steps.
    pub continues: bool,
    /// What the project's reviews found most, and in how many phases.
    pub frequent: Vec<(FindingKind, usize)>,
}

/// One phase line in the architect's brief.
#[derive(Debug, Clone, PartialEq)]
pub struct PhaseLine {
    pub phase_id: String,
    pub doc: String,
    pub outcome: String,
}

/// The input the reviewer brief carries. No transcript: the reviewer never
/// sees the executor's transcript.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewerBrief {
    pub phase_doc: String,
    pub commit: String,
    pub diff: String,
    pub gates: String,
    /// The acceptance criteria that the driver did not check.
    pub unchecked: Vec<String>,
    /// The tests that the others name.
    pub tests: Vec<String>,
}

impl std::fmt::Display for Severity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Severity::Blocker => "blocker",
            Severity::Major => "major",
            Severity::Minor => "minor",
            Severity::Nit => "nit",
        };
        f.write_str(s)
    }
}

/// The tools one task renders.
pub fn result_tools(task: Task) -> Vec<DynamicTool> {
    let (description, schema) = match task {
        Task::Scope => scope::milestone_schema(),
        Task::Escalate => escalation::escalation_schema(),
        Task::Takeover => escalation::takeover_schema(),
        Task::Execute => execute::work_schema(),
        Task::Draft => (
            "Submit the outcome of this step: the phase doc you drafted, \
             that the milestone is complete, or that you are blocked. \
             This call ends the step; a refused result comes back as this \
             tool's error and can be corrected once.",
            serde_json::json!({
                "type": "object",
                "additionalProperties": false,
                "required": ["outcome"],
                "properties": {
                    "outcome": {
                        "type": "string",
                        "enum": ["drafted", "milestone_complete", "blocked"],
                        "description": "What this step produced."
                    },
                    "path": {
                        "type": "string",
                        "description": "The phase doc, repo-relative."
                    },
                    "phase_id": {
                        "type": "string",
                        "description": "The phase's short id, such as 07a."
                    },
                    "blocker": {
                        "type": "string",
                        "description": "Why the architect cannot go on."
                    }
                }
            }),
        ),
        Task::Review => (
            "Submit the review verdict for this step. This call ends the \
             step; a refused result comes back as this tool's error and can \
             be corrected once.",
            serde_json::json!({
                "type": "object",
                "additionalProperties": false,
                "required": ["verdict"],
                "properties": {
                    "verdict": {
                        "type": "string",
                        "enum": ["approved", "bounced", "blocked"],
                        "description": "Whether the commit passes, or the review cannot be done at all."
                    },
                    "blocker": {
                        "type": "string",
                        "description": "Why the review cannot be done. `blocked` only."
                    },
                    "summary": {
                        "type": "string",
                        "description": "A short paragraph on the review. `approved` and `bounced` only."
                    },
                    "findings": {
                        "type": "array",
                        "description": "What you found, empty when approved cleanly. `approved` and `bounced` only.",
                        "items": {
                            "type": "object",
                            "additionalProperties": false,
                            "required": ["file", "summary", "severity", "kind"],
                            "properties": {
                                "file": { "type": "string" },
                                "line": { "type": "integer" },
                                "summary": { "type": "string" },
                                "severity": {
                                    "type": "string",
                                    "enum": ["blocker", "major", "minor", "nit"]
                                },
                                "kind": {
                                    "type": "string",
                                    "enum": FindingKind::ALL.map(FindingKind::name),
                                    "description": "What it is about: `missing_test`, a \
                                        behaviour with no test, or a test that cannot fail. \
                                        `false_claim`, something the executor said that is not \
                                        so. `out_of_scope`, a change the phase doc does not ask \
                                        for. `bug`, code that does the wrong thing. `quality`, \
                                        code that works and should be better. `doc_wrong`, the \
                                        work follows the phase doc, and the doc is wrong."
                                }
                            }
                        }
                    },
                    "checks_run": {
                        "type": "array",
                        "description": "What you checked. `approved` and `bounced` only.",
                        "items": { "type": "string" }
                    }
                }
            }),
        ),
    };
    let mut tools = vec![DynamicTool {
        name: task.result_tool().to_string(),
        description: description.to_string(),
        input_schema: schema,
        group: "factory".to_string(),
        always: true,
    }];
    if task == Task::Execute {
        for (name, (description, schema)) in [
            (tasks::UPDATE_TASKS, tasks::update_tasks_schema()),
            (checks::RUN_CHECKS, checks::run_checks_schema()),
        ] {
            tools.push(DynamicTool {
                name: name.to_string(),
                description: description.to_string(),
                input_schema: schema,
                group: "factory".to_string(),
                always: true,
            });
        }
    }
    tools
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArchitectArgs {
    outcome: String,
    path: Option<String>,
    phase_id: Option<String>,
    blocker: Option<String>,
}

/// The reviewer's submitted arguments, in either shape. The schema requires
/// only `verdict`; the parser requires the rest as the verdict needs it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewerArgs {
    verdict: String,
    summary: Option<String>,
    findings: Option<Vec<Finding>>,
    checks_run: Option<Vec<String>>,
    blocker: Option<String>,
}

/// Check a submitted architect result against the schema rules.
pub fn parse_architect_result(
    args: &serde_json::Value,
    milestone_dir: &str,
) -> Result<ArchitectResult, String> {
    let args: ArchitectArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("invalid result: {e}"))?;
    match args.outcome.as_str() {
        "drafted" => {
            if args.blocker.is_some() {
                return Err("drafted refuses `blocker`; give `path` and `phase_id` only".into());
            }
            let path = args
                .path
                .ok_or("drafted needs `path`: the phase doc, repo-relative")?;
            let phase_id = args
                .phase_id
                .ok_or("drafted needs `phase_id`: the phase's short id")?;
            let path = tidy_path(&path);
            check_doc_path(&path, milestone_dir)?;
            check_phase_id(&phase_id)?;
            Ok(ArchitectResult::Drafted { path, phase_id })
        }
        "milestone_complete" => {
            if args.path.is_some() {
                return Err("milestone_complete refuses `path`".into());
            }
            if args.phase_id.is_some() {
                return Err("milestone_complete refuses `phase_id`".into());
            }
            if args.blocker.is_some() {
                return Err("milestone_complete refuses `blocker`".into());
            }
            Ok(ArchitectResult::MilestoneComplete)
        }
        "blocked" => {
            if args.path.is_some() {
                return Err("blocked refuses `path`".into());
            }
            if args.phase_id.is_some() {
                return Err("blocked refuses `phase_id`".into());
            }
            let blocker = args
                .blocker
                .ok_or("blocked needs `blocker`: why you cannot go on")?;
            if blocker.trim().is_empty() {
                return Err("blocked needs a non-empty `blocker`".into());
            }
            Ok(ArchitectResult::Blocked { blocker })
        }
        other => Err(format!(
            "unknown `outcome` {other:?}: expected \"drafted\", \"milestone_complete\" or \"blocked\""
        )),
    }
}

/// A repo-relative path as git names it: no `.` component and no doubled or
/// trailing slash. The repository itself is `.`.
pub fn tidy_path(path: &str) -> String {
    let tidy: std::path::PathBuf = std::path::Path::new(path)
        .components()
        .filter(|c| *c != std::path::Component::CurDir)
        .collect();
    if tidy.as_os_str().is_empty() {
        return ".".to_string();
    }
    tidy.to_string_lossy().into_owned()
}

/// The doc must sit directly inside `milestone_dir`, be a `.md` file, not the
/// milestone's README, and be repo-relative with no `..` component.
fn check_doc_path(path: &str, milestone_dir: &str) -> Result<(), String> {
    let bad = |why: &str| format!("bad `path` {path:?}: {why}");
    // The path stands outside every quoted block in the next brief, so it must
    // not be able to start a line of its own.
    if path
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return Err(bad("it holds a line break or another control character"));
    }
    let path_p = std::path::Path::new(path);
    if path_p.is_absolute() {
        return Err(bad("it is absolute; give a repo-relative path"));
    }
    if path_p
        .components()
        .any(|c| c == std::path::Component::ParentDir)
    {
        return Err(bad("it has a `..` component"));
    }
    let Some(parent) = path_p.parent() else {
        return Err(bad("it has no parent directory"));
    };
    if tidy_path(&parent.to_string_lossy()) != tidy_path(milestone_dir) {
        return Err(bad(&format!(
            "it must sit directly inside {milestone_dir:?}"
        )));
    }
    let file = path_p.file_name().unwrap_or_default();
    if !file.to_string_lossy().ends_with(".md") {
        return Err(bad("it must end in .md"));
    }
    if file == "README.md" {
        return Err(bad("it must not be the milestone's README.md"));
    }
    Ok(())
}

fn check_phase_id(phase_id: &str) -> Result<(), String> {
    let ok_len = (1..=16).contains(&phase_id.chars().count());
    let ok_chars = phase_id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok_len && ok_chars {
        Ok(())
    } else {
        Err(format!(
            "bad `phase_id` {phase_id:?}: 1 to 16 characters of [a-z0-9-]"
        ))
    }
}

/// Check a submitted `blocked` review: why it cannot be done, and nothing
/// that belongs to a review that was.
fn parse_blocked_review(args: ReviewerArgs) -> Result<ReviewerResult, String> {
    let blocker = args.blocker.unwrap_or_default();
    if blocker.trim().is_empty() {
        return Err("a `blocked` verdict needs a non-empty `blocker`".into());
    }
    if args.findings.is_some_and(|f| !f.is_empty()) {
        return Err(
            "a `blocked` verdict carries no `findings`: a doubt about the work is a finding, \
             not a block"
                .into(),
        );
    }
    if args.checks_run.is_some_and(|c| !c.is_empty()) {
        return Err("a `blocked` verdict carries no `checks_run`".into());
    }
    Ok(ReviewerResult::Blocked { blocker })
}

/// Check a submitted review result against the schema rules.
pub fn parse_review_result(args: &serde_json::Value) -> Result<ReviewerResult, String> {
    let args: ReviewerArgs =
        serde_json::from_value(args.clone()).map_err(|e| format!("invalid result: {e}"))?;
    let verdict = match args.verdict.as_str() {
        "approved" => ReviewVerdict::Approved,
        "bounced" => ReviewVerdict::Bounced,
        "blocked" => return parse_blocked_review(args),
        other => {
            return Err(format!(
                "unknown `verdict` {other:?}: expected \"approved\", \"bounced\" or \"blocked\""
            ));
        }
    };
    let Some(summary) = args.summary.as_deref() else {
        return Err("`summary` is required".into());
    };
    if summary.trim().is_empty() {
        return Err("`summary` must not be empty".into());
    }
    // An empty one is a model filling in every field, not a blocker.
    if args.blocker.is_some_and(|b| !b.trim().is_empty()) {
        return Err("an `approved` or `bounced` verdict carries no `blocker`".into());
    }
    let Some(findings) = args.findings else {
        return Err("`findings` is required".into());
    };
    for f in &findings {
        if f.file.trim().is_empty() {
            return Err("each finding's `file` must not be empty".into());
        }
        if f.summary.trim().is_empty() {
            return Err("each finding's `summary` must not be empty".into());
        }
    }
    let Some(checks_run) = args.checks_run else {
        return Err("`checks_run` is required".into());
    };
    if checks_run.is_empty() {
        return Err("`checks_run` must not be empty: name what you checked".into());
    }
    if checks_run.iter().any(|c| c.trim().is_empty()) {
        return Err("no `checks_run` entry may be empty".into());
    }
    let serious = findings
        .iter()
        .any(|f| matches!(f.severity, Severity::Blocker | Severity::Major));
    match verdict {
        ReviewVerdict::Bounced if !serious => {
            Err("a `bounced` verdict needs at least one `blocker` or `major` finding".into())
        }
        ReviewVerdict::Approved if serious => {
            Err("an `approved` verdict may carry only `minor` and `nit` findings".into())
        }
        _ => Ok(ReviewerResult::Reviewed(ReviewResult {
            verdict,
            summary: summary.to_string(),
            findings,
            checks_run,
        })),
    }
}

/// Map an architect result to the ledger.
pub fn architect_outcome(result: &ArchitectResult) -> OutcomeResult {
    match result {
        ArchitectResult::Scoped => OutcomeResult::Scoped,
        ArchitectResult::Drafted { path, phase_id } => OutcomeResult::Drafted {
            phase_id: phase_id.clone(),
            doc: path.clone(),
        },
        ArchitectResult::MilestoneComplete => OutcomeResult::MilestoneComplete,
        ArchitectResult::Blocked { blocker } => OutcomeResult::Park {
            gate: ParkGate::Blocker,
            detail: blocker.clone(),
        },
    }
}

/// Map a review result to the ledger. A blocked review parks on
/// `ParkGate::Blocker` with the blocker as its detail.
pub fn review_outcome(result: &ReviewerResult, commit: Option<String>) -> OutcomeResult {
    match result {
        ReviewerResult::Reviewed(review) => OutcomeResult::Reviewed {
            verdict: review.verdict,
            commit,
        },
        ReviewerResult::Blocked { blocker } => OutcomeResult::Park {
            gate: ParkGate::Blocker,
            detail: blocker.clone(),
        },
    }
}

/// Remove control characters, keeping `\n`.
pub(super) fn strip_controls(text: &str) -> String {
    text.chars()
        .filter(|&c| c == '\n' || !c.is_control())
        .collect()
}

/// One line per finding, each `\n` inside the summary joined onto one line.
fn finding_line(f: &Finding) -> String {
    let file = strip_controls(&f.file).replace('\n', " ");
    let location = match f.line {
        Some(line) => format!("{file}:{line}"),
        None => file,
    };
    let summary = strip_controls(&f.summary).replace('\n', " ");
    format!(
        "- **{}** ({}) `{location}`: {summary}",
        f.severity,
        f.kind.words()
    )
}

/// The person-readable part of a review, for the phase doc's Update Log.
pub fn review_log_entry(
    result: &ReviewResult,
    date: chrono::NaiveDate,
    reviewer_model: &str,
) -> String {
    let mut out = String::from("\n");
    out.push_str(&format!(
        "### Review — {date} (factory reviewer, {})\n",
        strip_controls(reviewer_model)
    ));
    out.push_str(&format!(
        "- **Verdict:** {}\n",
        match result.verdict {
            ReviewVerdict::Approved => "approved",
            ReviewVerdict::Bounced => "bounced",
        }
    ));
    out.push_str(&strip_controls(&result.summary));
    out.push('\n');
    if result.findings.is_empty() {
        out.push_str("**Findings:**\n- none\n");
    } else {
        out.push_str("**Findings:**\n");
        for f in &result.findings {
            out.push_str(&finding_line(f));
            out.push('\n');
        }
    }
    out.push_str("**Checks run:**\n");
    for c in &result.checks_run {
        out.push_str(&format!("- {}\n", strip_controls(c)));
    }
    out
}

/// One quoted block's opening line: `<<<QUOTED <n>`.
fn quote_open(n: usize) -> String {
    format!("<<<QUOTED {n}")
}

/// One quoted block's closing line: `QUOTED <n>>>>`.
fn quote_close(n: usize) -> String {
    format!("QUOTED {n}>>>")
}

/// Quote `text` in a block whose number cannot close itself: the smallest
/// number from 1 up for which neither the opening nor the closing line
/// occurs in the text. The same input gives the same block.
pub(crate) fn quote_block(text: &str) -> String {
    let mut n = 1usize;
    loop {
        let open = quote_open(n);
        let close = quote_close(n);
        if !text.contains(&open) && !text.contains(&close) {
            return format!("{open}\n{text}\n{close}\n");
        }
        n += 1;
    }
}

fn as_list(items: &[String]) -> String {
    items.iter().map(|item| format!("- {item}\n")).collect()
}

/// The brief the reviewer starts each step from.
pub fn reviewer_brief(brief: &ReviewerBrief) -> String {
    let mut out = String::new();
    out.push_str("## Phase doc\n\n");
    out.push_str(&quote_block(&brief.phase_doc));
    out.push('\n');
    out.push_str(&format!("## Commit\n\n{}\n\n", brief.commit));
    out.push_str("## Gate results (run by the driver)\n\n");
    out.push_str(&quote_block(&brief.gates));
    out.push('\n');
    if !brief.unchecked.is_empty() {
        out.push_str(
            "## Acceptance criteria that no check covered\n\n\
             Look at each of these yourself. The driver saw the others hold when the executor \
             ended its step.\n\n",
        );
        out.push_str(&quote_block(&as_list(&brief.unchecked)));
        out.push('\n');
    }
    if !brief.tests.is_empty() {
        out.push_str(
            "## Tests that the acceptance criteria name\n\n\
             The driver saw each of these pass when the executor ended its step. Of a test that \
             the test tool does not name in its output, it saw only that the code has the name. \
             Nobody looked yet whether they test what their criteria say.\n\n",
        );
        out.push_str(&quote_block(&as_list(&brief.tests)));
        out.push('\n');
    }
    out.push_str("## Diff\n\n");
    out.push_str(&quote_block(&cut_diff(&brief.diff)));
    out.push('\n');
    out.push_str(
        "## Your task\n\n\
         Review the commit against the phase doc and the gate results. Change no file. \
         End the step with `submit_review`.",
    );
    out
}

/// Cut the diff at [`REVIEW_DIFF_CAP`], keeping the head. Falls on a char
/// boundary.
fn cut_diff(diff: &str) -> String {
    if diff.len() <= REVIEW_DIFF_CAP {
        return diff.to_string();
    }
    let mut end = REVIEW_DIFF_CAP;
    while !diff.is_char_boundary(end) {
        end -= 1;
    }
    let mut head = String::from(&diff[..end]);
    head.push_str(&format!(
        "[diff cut: {} more bytes not shown]",
        diff.len() - end
    ));
    head
}

/// `brief`, after what the person wrote with the approvals the architect has
/// not worked with yet. It is the person's word, so it stands in no quoted
/// block: a role follows nothing in one. `over_reject` says that the last
/// note is newer than the reject the brief tells of.
pub fn with_approval_notes(brief: String, notes: &[String], over_reject: bool) -> String {
    if notes.is_empty() {
        return brief;
    }
    let mut out = String::from(
        "## What the person wrote\n\nThe run had stopped for the person. They approved that it \
         goes on, and wrote:\n\n",
    );
    for note in notes {
        out.push_str(&format!("- {}\n", note.trim().replace('\n', "\n  ")));
    }
    if over_reject {
        out.push_str("\nThe last of these is newer than the rejection below.\n");
    }
    out.push('\n');
    out.push_str(&brief);
    out
}

/// The brief the architect starts each step from.
pub fn architect_brief(brief: &ArchitectBrief) -> String {
    let mut out = String::new();
    out.push_str(&format!("## Milestone\n\n{}\n\n", brief.milestone_dir));
    out.push_str(&quote_block(&brief.readme));
    out.push('\n');
    out.push_str("## Phases so far\n\n");
    if brief.phases.is_empty() {
        out.push_str("none yet\n\n");
    } else {
        for p in &brief.phases {
            out.push_str(&format!("- {} ({}) — {}\n", p.phase_id, p.doc, p.outcome));
        }
        out.push('\n');
    }
    if let Some(note) = &brief.note {
        out.push_str(&format!(
            "## A person's note\n\nThe person rejected the last proposal: {note}\n\n"
        ));
    }
    if !brief.frequent.is_empty() {
        out.push_str("## What reviews of this project found most\n\n");
        for (kind, phases) in &brief.frequent {
            out.push_str(&format!(
                "- {}, in {phases} phases: {}.\n",
                kind.words(),
                kind.advice()
            ));
        }
        out.push('\n');
    }
    out.push_str("## Your task\n\n");
    if brief.continues {
        out.push_str(
            "The messages above are from your own earlier steps of this milestone. The \
             checkout may have changed since then: read a file again before you rely on it.\n\n",
        );
    }
    out.push_str(&format!(
        "Write phase {}'s doc inside the milestone directory \
         `{}`, or submit `milestone_complete` when every in-scope phase is \
         done. The step ends with `submit_phase_doc`.\n",
        brief.next_phase, brief.milestone_dir
    ));
    out
}
