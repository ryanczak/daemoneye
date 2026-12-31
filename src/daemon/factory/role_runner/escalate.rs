//! A phase that came back, in the architect's hands: the step that decides
//! what to do with it, and the takeover. The driver writes what the architect
//! says into the phase doc and commits it with the work, and so it does with
//! the executor's.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::{About, Place, Ready, RoleRunner, earlier_session, fresh_home};
use super::{not_put_back, open_dir, put_back, with_what_was_said};
use crate::ai::filter::{mask_json_value, mask_sensitive};
use crate::config::{Config, ModelEntry, RepoConfig};
use crate::factory::checkout_file::{
    append_checkout_file, check_plain_file, read_checkout_file, write_checkout_file,
};
use crate::factory::criteria::criteria_of;
use crate::factory::diffcheck;
use crate::factory::escalation::{
    EscalationResult, PhaseInHand, TakeoverResult, escalation_brief, escalation_log_entry,
    takeover_brief, takeover_log_entry, without_new_entries, work_log_entry,
};
use crate::factory::execute::WorkResult;
use crate::factory::gates::make_step_home;
use crate::factory::ledger::{DispatchStatus, OutcomeResult, StepKind};
use crate::factory::role_loop::StepEnd;
use crate::factory::roles::Task;
use crate::factory::run_facts::{current_draft, last_gates, taken_over_since, was_undone};
use crate::factory::state::{RunState, StepRef, assists_with, step_id};
use crate::factory::step_dir::{StepDir, executor_of};
use crate::factory::step_git::StepTree;
use crate::factory::step_outcome::{blocked, proposed, step_outcome, with_work_kept};

use super::review::phase_base;

/// The most bytes of the executor's own words a brief carries.
const EXECUTOR_CAP: usize = 20_000;

/// The phase that the architect or the executor has in hand.
pub(super) struct PhaseWork {
    phase_id: String,
    doc: PathBuf,
    /// The step's model, for the entry in the phase doc.
    model: String,
    kind: StepKind,
    /// The step's work was taken back.
    is_lost: AtomicBool,
}

/// What a step leaves: its entry for the phase doc, its commit's message and
/// its outcome.
struct Leaves {
    entry: Option<String>,
    message: String,
    outcome: OutcomeResult,
}

impl RoleRunner {
    /// All an escalation or a takeover needs before its model is called. An
    /// error says what a person has to put right.
    pub(super) fn set_up_phase_work(
        &self,
        config: &Config,
        state: &RunState,
        step: &StepRef,
        task: Task,
    ) -> Result<Ready, String> {
        let place = self.place(config, state, step)?;
        let repo_config =
            crate::config::load_factory_repo(&place.repo).map_err(|e| e.join("; "))?;
        let (agent, model) = self.agent(config, &config.factory.roles.architect)?;
        let (phase_id, doc) =
            current_draft(state).ok_or("the run's record has no phase doc for this phase")?;
        let base = phase_base(state, step.phase, &place.run_dir)?
            .ok_or("none of the phase's dispatches kept a start commit")?;

        let dir = open_dir(&place)?;
        let tree = StepTree::open(&place.repo, &place.worktree, &dir)?;
        let start = tree.begin(&place.branch)?;
        let doc_path = PathBuf::from(&doc);
        check_plain_file(&place.worktree, &doc_path).map_err(|e| format!("the phase doc: {e}"))?;
        let session = earlier_session(state, &place.run_dir, &model.model);
        let phase = PhaseInHand {
            phase_id: phase_id.clone(),
            doc,
            text: mask_sensitive(&read_checkout_file(&place.worktree, &doc_path)?),
            changed: tree.changed_files(&base)?,
            base,
            executor: executor_words(state, step.phase, &place.run_dir),
            gates: last_gates(state),
            continues: !session.is_empty(),
        };
        let gates = repo_config.gates();
        let brief = match task {
            Task::Takeover => takeover_brief(&phase, &gates),
            _ => {
                let most = u32::try_from(config.factory.max_assists).unwrap_or(u32::MAX);
                escalation_brief(&phase, &gates, assists_with(state, step), most)
            }
        };
        let brief = with_what_was_said(brief, state, false);
        dir.write_brief(&brief)
            .map_err(|e| format!("cannot keep the brief: {e}"))?;

        let home = fresh_home(dir.path());
        make_step_home(&home, &self.base_env)
            .map_err(|e| format!("cannot make the step's home {}: {e}", home.display()))?;
        Ok(Ready {
            root: place.worktree.clone(),
            about: About::Phase(PhaseWork::new(phase_id, doc_path, &model, step.kind)),
            place,
            repo_config,
            agent,
            model,
            start,
            session,
            brief,
            home,
            work: None,
        })
    }
}

/// What the executor said of its newest run in the phase, when that run failed
/// and no takeover was finished since. Without it the brief says less.
pub(in crate::daemon::factory) fn executor_words(
    state: &RunState,
    phase: u32,
    run_dir: &Path,
) -> Option<String> {
    let tried = state.intents.get(&(phase, StepKind::Dispatch)).copied();
    let (step, mut said) = (1..=tried.unwrap_or(0)).rev().find_map(|n| {
        let step = step_id(phase, StepKind::Dispatch, n);
        if was_undone(state, &step) {
            return None;
        }
        let said = executor_of(run_dir, &step).unwrap_or_else(|e| {
            log::warn!("the architect goes on without the executor's words: {e}");
            None
        })?;
        Some((step, said))
    })?;
    if said["status"] == "complete" || taken_over_since(state, &step) {
        return None;
    }
    // The rest of a result is long, and is about its telemetry.
    if let Some(fields) = said.as_object_mut() {
        fields.retain(|name, _| ["status", "briefing", "stopped_by_driver"].contains(&&**name));
    }
    mask_json_value(&mut said);
    let mut text = serde_json::to_string_pretty(&said).ok()?;
    if text.len() > EXECUTOR_CAP {
        let cut = (0..=EXECUTOR_CAP).rev().find(|n| text.is_char_boundary(*n));
        text.truncate(cut.unwrap_or(0));
        text.push_str("\n[cut]");
    }
    Some(text)
}

/// How a step of the executor counts, and what the architect is told of one
/// that failed. `None` for an end that says nothing of the work: the step is
/// done again.
fn dispatch_end(end: &StepEnd) -> Option<(DispatchStatus, String)> {
    let failed = |why: &str| Some((DispatchStatus::HardFail, why.to_string()));
    match end {
        StepEnd::Work(WorkResult::Done { .. }) => Some((DispatchStatus::Complete, String::new())),
        StepEnd::Work(WorkResult::Blocked { blocker }) => failed(blocker),
        StepEnd::InvalidResult(e) => {
            failed(&format!("it submitted an invalid result two times: {e}"))
        }
        StepEnd::Stuck(_, why) => failed(&format!("it was stuck, and ended: {why}")),
        StepEnd::NoResult => failed("it made two replies in a row with no tool call"),
        StepEnd::TurnBudget => Some((
            DispatchStatus::BudgetExceeded,
            "it used all the turns that a step has without a result".to_string(),
        )),
        _ => None,
    }
}

impl PhaseWork {
    pub(super) fn new(phase_id: String, doc: PathBuf, model: &ModelEntry, kind: StepKind) -> Self {
        PhaseWork {
            phase_id,
            doc,
            model: model.model.clone(),
            kind,
            is_lost: AtomicBool::new(false),
        }
    }

    pub(super) fn is_lost(&self) -> bool {
        self.is_lost.load(Ordering::Relaxed)
    }

    /// The outcome of a step that ended as `end`. What stays of its work is on
    /// the branch afterwards, and the rest is in a patch.
    pub(super) fn end(
        &self,
        place: &Place,
        start: &str,
        end: &StepEnd,
        repo_config: &RepoConfig,
    ) -> OutcomeResult {
        let dir = match open_dir(place) {
            Ok(dir) => dir,
            Err(e) => return not_put_back(place, start, &e),
        };
        let mut outcome = step_outcome(end, None);
        if self.kind == StepKind::Dispatch
            && let Some((status, why)) = dispatch_end(end)
        {
            outcome = OutcomeResult::Dispatched { status };
            let said = serde_json::json!({ "status": status, "briefing": why });
            if let Err(e) = dir.write_executor(&said) {
                log::warn!("the executor's result is not kept: {e}");
            }
        }
        let dropped = match self.leaves(end, outcome) {
            None => step_outcome(end, None),
            Some(leaves) => match self.commit(place, &dir, start, leaves, repo_config) {
                Ok(outcome) => return outcome,
                Err(e) => {
                    self.is_lost.store(true, Ordering::Relaxed);
                    blocked(&format!("the step's work cannot be kept: {e}"))
                }
            },
        };
        put_back(place, &dir, start, dropped)
    }

    /// `None` for an escalation without a decision, of which nothing stays. The
    /// work of the executor and of a takeover stays however the step ended: the
    /// next try goes on from it.
    fn leaves(&self, end: &StepEnd, outcome: OutcomeResult) -> Option<Leaves> {
        let today = chrono::Local::now().date_naive();
        let id = &self.phase_id;
        let (entry, message) = match end {
            StepEnd::Escalation(decision) => {
                let word = match decision {
                    EscalationResult::Refine { .. } => "refine",
                    _ => "take over",
                };
                let entry = escalation_log_entry(decision, today, &self.model)?;
                (Some(entry), format!("docs: escalate phase {id}: {word}"))
            }
            StepEnd::Takeover(TakeoverResult::Done { summary }) => (
                Some(takeover_log_entry(summary, today, &self.model)),
                format!("feat: phase {id}"),
            ),
            StepEnd::Work(WorkResult::Done { summary, notes }) => {
                let entry = work_log_entry(summary, notes.as_deref(), today, &self.model);
                (Some(entry), format!("feat: phase {id}"))
            }
            _ if matches!(self.kind, StepKind::Takeover | StepKind::Dispatch) => {
                (None, format!("wip: phase {id}"))
            }
            _ => return None,
        };
        Some(Leaves {
            entry,
            message,
            outcome,
        })
    }

    /// The next try and the reviewer go by the doc's criteria, which are not the
    /// executor's to change.
    fn keep_criteria(&self, tree: &StepTree<'_>, place: &Place, start: &str) -> Result<(), String> {
        let asked = criteria_of(&tree.text_at(start, &self.doc)?);
        let now = read_checkout_file(&place.worktree, &self.doc);
        if now.is_ok_and(|now| criteria_of(&now) == asked) {
            return Ok(());
        }
        log::warn!(
            "step {}: the executor changed the acceptance criteria, so {} is as before",
            place.step,
            self.doc.display()
        );
        // It is written as a new file.
        let there = place.worktree.join(&self.doc);
        if there.symlink_metadata().is_ok() {
            std::fs::remove_file(&there)
                .map_err(|e| format!("cannot replace {}: {e}", self.doc.display()))?;
        }
        tree.bring_back(start, &self.doc)
    }

    /// Takes back what a commit of this very step wrote that a crash cut off
    /// from its record.
    fn drop_own_entry(
        &self,
        tree: &StepTree<'_>,
        place: &Place,
        start: &str,
    ) -> Result<(), String> {
        let before = tree.text_at(start, &self.doc)?;
        let now = read_checkout_file(&place.worktree, &self.doc)?;
        match without_new_entries(&before, &now) {
            None => Ok(()),
            Some(text) => write_checkout_file(&place.worktree, &self.doc, &text),
        }
    }

    fn commit(
        &self,
        place: &Place,
        dir: &StepDir,
        start: &str,
        leaves: Leaves,
        repo_config: &RepoConfig,
    ) -> Result<OutcomeResult, String> {
        let tree = StepTree::open(&place.repo, &place.worktree, dir)?;
        // The next step needs the doc, and hours of work are not lost for one
        // that was moved.
        if place.worktree.join(&self.doc).symlink_metadata().is_err() {
            tree.bring_back(start, &self.doc)?;
        }
        if self.kind == StepKind::Dispatch {
            self.keep_criteria(&tree, place, start)?;
            self.drop_own_entry(&tree, place, start)?;
        }
        if let Some(entry) = &leaves.entry {
            append_checkout_file(&place.worktree, &self.doc, &mask_sensitive(entry))
                .map_err(|e| format!("the phase doc: {e}"))?;
        }
        tree.commit(&place.branch, start, &leaves.message)?;
        let changed = tree.changed_files(start)?;
        let outcome = if changed.is_empty() {
            leaves.outcome
        } else {
            with_work_kept(leaves.outcome)
        };
        let brings_none = |path: &str| tree.is_first_without_dependency(start, path);
        let crossed = diffcheck::check_work(self.kind, &changed, repo_config, brings_none);
        Ok(match crossed {
            None => outcome,
            Some((gate, detail)) => proposed(outcome, gate, &detail, start),
        })
    }
}
