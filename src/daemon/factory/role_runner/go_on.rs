//! An executor's step that a restart of the daemon cut off. It goes on with
//! its conversation, on the worktree as it is. When it cannot begin again, its
//! work is kept as that of any step that did not finish.

use super::escalate::PhaseWork;
use super::execute::first_tasks;
use super::{Place, RoleRunner, blocking, not_put_back, open_dir};
use super::{keep_result, keep_tasks, keep_transcript};
use crate::ai::filter::mask_sensitive;
use crate::config::ModelEntry;
use crate::factory::conversation::{SoFar, so_far};
use crate::factory::driver::StepReport;
use crate::factory::facts::{StepFacts, end_word};
use crate::factory::ledger::OutcomeResult;
use crate::factory::role_loop::StepEnd;
use crate::factory::roles::Task;
use crate::factory::run_facts::current_draft;
use crate::factory::session::Transcript;
use crate::factory::state::{RunState, StepRef};
use crate::factory::step_dir::{read_unsettled, start_of};
use crate::factory::step_git::StepTree;
use crate::factory::step_outcome::blocked;
use crate::factory::tasks::TaskList;

/// A step that said something and has no end.
pub(super) struct CutOff {
    /// The commit it started from.
    pub(super) start: String,
    pub(super) so_far: SoFar,
}

/// The step at `place`, when it was cut off and can go on. What cannot be read
/// begins anew, with its work in a patch.
pub(super) fn cut_off(place: &Place) -> Option<CutOff> {
    let read = || -> Result<Option<CutOff>, String> {
        if read_unsettled(&place.run_dir)
            .map_err(|e| e.to_string())?
            .is_some()
        {
            return Ok(None);
        }
        let dir = open_dir(place)?;
        // Its conversation stays when it ended.
        if dir.read_result().map_err(|e| e.to_string())?.is_some() {
            return Ok(None);
        }
        let start = start_of(&place.run_dir, &place.step).map_err(|e| e.to_string())?;
        let Some(start) = start else {
            return Ok(None);
        };
        let so_far = so_far(dir.path()).map_err(|e| e.to_string())?;
        Ok(so_far.map(|so_far| CutOff { start, so_far }))
    };
    read().unwrap_or_else(|e| {
        log::warn!("step {} does not go on where it was: {e}", place.step);
        None
    })
}

impl RoleRunner {
    /// The report of a step that did not get to its model, since `why`.
    pub(super) async fn not_begun(
        &self,
        task: Task,
        state: &RunState,
        step: &StepRef,
        why: String,
    ) -> StepReport {
        let nothing = StepReport::without_model(blocked(&why));
        let place = match self.place(&self.config.current(), state, step) {
            Ok(place) if task == Task::Execute => place,
            Ok(place) => return with_what_it_used(place, nothing.result).await,
            Err(_) => return nothing,
        };
        let (state, step) = (state.clone(), step.clone());
        let kept = blocking(move || keep_cut_off(&place, &state, &step, why)).await;
        kept.ok().flatten().unwrap_or(nothing)
    }
}

/// The report of a step that does not begin again after a restart, with what it
/// used until then.
pub(super) async fn with_what_it_used(place: Place, result: OutcomeResult) -> StepReport {
    let read = blocking(move || so_far(open_dir(&place).ok()?.path()).ok().flatten()).await;
    let Some(so_far) = read.ok().flatten() else {
        return StepReport::without_model(result);
    };
    StepReport {
        cost_usd: so_far.cost_usd,
        result,
        facts: Some(Box::new(facts_until(&so_far))),
    }
}

/// The model can be the reason that it does not go on, so it is not named.
fn facts_until(so_far: &SoFar) -> StepFacts {
    StepFacts {
        ended: Some(end_word(&StepEnd::Rejected(String::new()))),
        turns: so_far.turns,
        used: so_far.used.clone(),
        ..StepFacts::default()
    }
}

/// Commits what the step did before it was cut off. `None` when it did nothing.
fn keep_cut_off(
    place: &Place,
    state: &RunState,
    step: &StepRef,
    why: String,
) -> Option<StepReport> {
    let CutOff { start, so_far } = cut_off(place)?;
    let cost_usd = so_far.cost_usd;
    let facts = Some(Box::new(facts_until(&so_far)));
    let known = current_draft(state)
        .ok_or_else(|| "the run's record has no phase doc".to_string())
        .and_then(|draft| {
            let repo_config = crate::config::load_factory_repo(&place.repo);
            Ok((draft, repo_config.map_err(|e| e.join("; "))?))
        });
    let ((phase_id, doc), repo_config) = match known {
        Ok(known) => known,
        Err(e) => {
            let result = not_put_back(place, &start, &format!("{e}\n{why}"));
            return Some(StepReport {
                cost_usd,
                result,
                facts,
            });
        }
    };
    let tasks = open_dir(place).and_then(|dir| {
        let tree = StepTree::open(&place.repo, &place.worktree, &dir)?;
        tree.clear_locks(&place.branch)?;
        let text = mask_sensitive(&tree.text_at(&start, doc.as_ref())?);
        let first = first_tasks(state, step, &place.run_dir, &text);
        Ok::<TaskList, String>(first.after(&so_far.messages))
    });
    let end = StepEnd::Rejected(why);
    let model = ModelEntry::default();
    let work = PhaseWork::new(phase_id, doc.into(), &model, step.kind);
    let result = work.end(place, &start, &end, &repo_config);
    let transcript = Transcript::new("", &end, so_far.messages, &result);
    keep_transcript(place, &transcript);
    match tasks {
        Ok(tasks) if !work.is_lost() => keep_tasks(place, &tasks),
        Ok(_) => {}
        Err(e) => log::warn!("the task list of step {} is not kept: {e}", place.step),
    }
    keep_result(place, &result, cost_usd, facts.clone());
    Some(StepReport {
        cost_usd,
        result,
        facts,
    })
}
