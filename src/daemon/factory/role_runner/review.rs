//! The reviewer's step: a fresh checkout of the commit to work in, and the
//! review as a commit of the driver's on the phase doc.

use std::path::{Path, PathBuf};

use super::{Place, Ready, RoleRunner, fresh_home, open_dir, put_back};
use crate::ai::filter::mask_sensitive;
use crate::config::{Config, RepoConfig};
use crate::factory::checkout_file::{append_checkout_file, check_plain_file, read_checkout_file};
use crate::factory::diffcheck;
use crate::factory::gates::make_step_home;
use crate::factory::ledger::{OutcomeResult, ReviewVerdict, StepKind};
use crate::factory::role_loop::StepEnd;
use crate::factory::roles::{
    ReviewResult, ReviewerBrief, ReviewerResult, review_log_entry, reviewer_brief,
};
use crate::factory::run_facts::{current_draft, last_gates};
use crate::factory::state::{RunState, StepRef, step_id};
use crate::factory::step_dir::{StepDir, start_of};
use crate::factory::step_git::StepTree;
use crate::factory::step_outcome::{blocked, step_outcome};
use crate::factory::workspace::{add_checkout, remove_checkout};

/// What a review is about, and where the reviewer works.
pub(super) struct Review {
    phase_id: String,
    doc: PathBuf,
    /// The reviewer's model, for the entry in the phase doc.
    model: String,
    checkout: PathBuf,
}

impl RoleRunner {
    /// All a review needs before its model is called. An error says what a
    /// person has to put right.
    pub(super) fn set_up_review(
        &self,
        config: &Config,
        state: &RunState,
        step: &StepRef,
    ) -> Result<Ready, String> {
        let place = self.place(config, state, step)?;
        let repo_config =
            crate::config::load_factory_repo(&place.repo).map_err(|e| e.join("; "))?;
        let (agent, model) = self.agent(config, &config.factory.roles.reviewer)?;
        let (phase_id, doc) =
            current_draft(state).ok_or("the run's record has no phase doc to review")?;
        let (passed, gates) =
            last_gates(state).ok_or("the run's record has no gate results for this phase")?;
        // The whole phase, also when this is not its first round.
        let dispatch = step_id(step.phase, StepKind::Dispatch, 1);
        let base = start_of(&place.run_dir, &dispatch)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| {
                format!("there is no diff to review: step {dispatch} kept no start commit")
            })?;

        let dir = open_dir(&place)?;
        let tree = StepTree::open(&place.repo, &place.worktree, &dir)?;
        let start = tree.begin(&place.branch)?;
        let doc = PathBuf::from(doc);
        check_plain_file(&place.worktree, &doc).map_err(|e| format!("the phase doc: {e}"))?;
        let brief = reviewer_brief(&ReviewerBrief {
            phase_doc: mask_sensitive(&read_checkout_file(&place.worktree, &doc)?),
            commit: start.clone(),
            diff: mask_sensitive(&tree.diff(&base, &start)?),
            gates: format!("{}\n{gates}", if passed { "passed" } else { "failed" }),
        });
        dir.write_brief(&brief)
            .map_err(|e| format!("cannot keep the brief: {e}"))?;

        let home = fresh_home(dir.path());
        make_step_home(&home, &self.base_env)
            .map_err(|e| format!("cannot make the step's home {}: {e}", home.display()))?;
        let checkout = dir.path().join("checkout");
        remove_checkout(&place.repo, &checkout)
            .and_then(|()| add_checkout(&place.repo, &checkout, &start))
            .map_err(|e| format!("cannot make the reviewer's checkout: {e}"))?;
        Ok(Ready {
            root: checkout.clone(),
            review: Some(Review {
                phase_id,
                doc,
                model: model.model.clone(),
                checkout,
            }),
            place,
            repo_config,
            agent,
            model,
            start,
            brief,
            home,
        })
    }
}

impl Review {
    /// The outcome of a review that ended as `end`. The run's worktree is at
    /// `start` afterwards, or one commit on with the review in the phase doc.
    pub(super) fn end(
        &self,
        place: &Place,
        start: &str,
        end: &StepEnd,
        repo_config: &RepoConfig,
    ) -> OutcomeResult {
        let outcome = match open_dir(place) {
            Ok(dir) => self.outcome(place, &dir, start, end, repo_config),
            Err(e) => blocked(&e),
        };
        if let Err(e) = remove_checkout(&place.repo, &self.checkout) {
            log::warn!("the reviewer's checkout stays: {e}");
        }
        outcome
    }

    fn outcome(
        &self,
        place: &Place,
        dir: &StepDir,
        start: &str,
        end: &StepEnd,
        repo_config: &RepoConfig,
    ) -> OutcomeResult {
        // The reviewer could reach the run's worktree by its path. A restore
        // that finds a difference keeps it as a patch.
        let patch = dir.next_drop_number();
        let ended = put_back(place, dir, start, step_outcome(end, None));
        let StepEnd::Review(ReviewerResult::Reviewed(review)) = end else {
            return ended;
        };
        if !matches!(ended, OutcomeResult::Reviewed { .. }) {
            return ended;
        }
        if dir.next_drop_number() != patch {
            return blocked(&format!(
                "the reviewer changed the run's worktree; the change is undone and kept in {}",
                dir.drop_patch_path(patch).display()
            ));
        }
        let changed = StepTree::open(&place.repo, &self.checkout, dir)
            .and_then(|tree| tree.changed_files(start));
        match changed {
            Err(e) => return blocked(&format!("cannot tell what the reviewer changed: {e}")),
            Ok(files) => {
                if let Some((_, why)) = diffcheck::check(StepKind::Review, &files, repo_config) {
                    return blocked(&why);
                }
            }
        }
        match self.keep(place, dir, start, review) {
            Ok(commit) => step_outcome(end, Some(commit)),
            Err(e) => {
                let why = format!(
                    "the review ({}) cannot be written into the phase doc: {e}",
                    word(review.verdict)
                );
                put_back(place, dir, start, blocked(&why))
            }
        }
    }

    /// Writes the review into the phase doc and commits it.
    fn keep(
        &self,
        place: &Place,
        dir: &StepDir,
        start: &str,
        review: &ReviewResult,
    ) -> Result<String, String> {
        let today = chrono::Local::now().date_naive();
        let entry = mask_sensitive(&review_log_entry(review, today, &self.model));
        append_checkout_file(&place.worktree, Path::new(&self.doc), &entry)?;
        let message = format!(
            "docs: review phase {}: {}",
            self.phase_id,
            word(review.verdict)
        );
        StepTree::open(&place.repo, &place.worktree, dir)?.commit(&place.branch, start, &message)
    }
}

fn word(verdict: ReviewVerdict) -> &'static str {
    match verdict {
        ReviewVerdict::Approved => "approved",
        ReviewVerdict::Bounced => "bounced",
    }
}
