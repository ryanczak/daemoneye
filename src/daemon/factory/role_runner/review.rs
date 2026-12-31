//! The reviewer's step: a fresh checkout of the commit to work in, and the
//! review as a commit of the driver's on the phase doc.

use std::path::{Path, PathBuf};

use super::{
    About, Place, Ready, RoleRunner, fresh_home, not_put_back, open_dir, put_back,
    with_what_was_said,
};
use crate::ai::filter::mask_sensitive;
use crate::config::{Config, RepoConfig};
use crate::factory::checkout_file::{append_checkout_file, check_plain_file, read_checkout_file};
use crate::factory::criteria::{Proof, criteria_of};
use crate::factory::diffcheck;
use crate::factory::facts::{PhaseSize, size_tag};
use crate::factory::gates::make_step_home;
use crate::factory::ledger::{OutcomeResult, ReviewVerdict, StepKind};
use crate::factory::role_loop::StepEnd;
use crate::factory::roles::{
    ReviewResult, ReviewerBrief, ReviewerResult, review_log_entry, reviewer_brief,
};
use crate::factory::run_facts::{current_draft, last_gates};
use crate::factory::state::{RunState, StepRef, step_id};
use crate::factory::step_dir::{StepDir, start_of, tasks_of};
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
    pub(super) size: PhaseSize,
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
        let base = phase_base(state, step.phase, &place.run_dir)?.ok_or(
            "there is no diff to review: none of the phase's dispatches kept a start commit",
        )?;

        let dir = open_dir(&place)?;
        let tree = StepTree::open(&place.repo, &place.worktree, &dir)?;
        let start = tree.begin(&place.branch)?;
        let doc = PathBuf::from(doc);
        check_plain_file(&place.worktree, &doc).map_err(|e| format!("the phase doc: {e}"))?;
        let text = mask_sensitive(&read_checkout_file(&place.worktree, &doc)?);
        let size = PhaseSize {
            tag: size_tag(&text),
            ..tree.size(&base, &start, &doc)?
        };
        let (unchecked, tests) = looked_at(state, step.phase, &place.run_dir, &text);
        let brief = reviewer_brief(&ReviewerBrief {
            unchecked,
            tests,
            phase_doc: text,
            commit: format!("{start}\n\nThe diff below is from {base}, where the phase began."),
            diff: mask_sensitive(&tree.diff(&base, &start)?),
            gates: format!("{}\n{gates}", if passed { "passed" } else { "failed" }),
        });
        let brief = with_what_was_said(brief, state, false);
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
            about: About::Review(Review {
                phase_id,
                doc,
                model: model.model.clone(),
                checkout,
                size,
            }),
            place,
            repo_config,
            agent,
            model,
            start,
            session: Vec::new(),
            brief,
            home,
            work: None,
        })
    }
}

/// The acceptance criteria of `doc` that nothing looked at when the work was
/// submitted, and the tests that the others name. That is said only of DaemonEye's own executor: nothing is
/// checked at the end of a takeover or by rexyMCP.
pub(super) fn looked_at(
    state: &RunState,
    phase: u32,
    run_dir: &Path,
    doc: &str,
) -> (Vec<String>, Vec<String>) {
    let is_of = |step: &str, kind| {
        let (all_of_kind, _) = step.rsplit_once('-').unwrap_or_default();
        step_id(phase, kind, 0)
            .rsplit_once('-')
            .is_some_and(|(kind, _)| kind == all_of_kind)
    };
    let wrote = |step: &&String| is_of(step, StepKind::Dispatch) || is_of(step, StepKind::Takeover);
    let last = state.finished_steps.iter().rev().find(wrote);
    // Only the own executor's step keeps a task list.
    let own = last.is_some_and(|step| {
        is_of(step, StepKind::Dispatch) && tasks_of(run_dir, step).is_ok_and(|t| t.is_some())
    });
    if !own {
        return Default::default();
    }
    let (mut unchecked, mut tests) = (Vec::new(), Vec::new());
    for criterion in criteria_of(doc) {
        match criterion.proof {
            None | Some(Proof::Reviewer) => unchecked.push(criterion.text),
            Some(Proof::Tests(names)) => tests.extend(names),
            Some(Proof::Command(_) | Proof::Gates) => {}
        }
    }
    (unchecked, tests)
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
            Err(e) => not_put_back(place, start, &e),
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
        // The reviewer could reach the run's worktree by its path.
        let stood = StepTree::open(&place.repo, &place.worktree, dir)
            .and_then(|tree| tree.stands_at(Some(&place.branch), start));
        // A restore that finds another file or state keeps it as a patch.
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
        if stood != Ok(true) {
            return blocked("the reviewer moved the run's branch or its worktree; it is put back");
        }
        let looked = StepTree::open(&place.repo, &self.checkout, dir)
            .and_then(|tree| Ok((tree.changed_files(start)?, tree.stands_at(None, start)?)));
        match looked {
            Err(e) => return blocked(&format!("cannot tell what the reviewer changed: {e}")),
            Ok((files, stood)) => {
                if let Some((_, why)) = diffcheck::check(StepKind::Review, &files, repo_config) {
                    return blocked(&why);
                }
                if !stood {
                    return blocked("the reviewer left its checkout at another commit or branch");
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

/// The commit the phase began at: the start of its first dispatch that did
/// start, so a later round still shows the whole phase. A dispatch that
/// parked before it began kept none.
pub(super) fn phase_base(
    state: &RunState,
    phase: u32,
    run_dir: &Path,
) -> Result<Option<String>, String> {
    let kind = StepKind::Dispatch;
    let tried = state.intents.get(&(phase, kind)).copied().unwrap_or(0);
    for n in 1..=tried {
        if let Some(base) =
            start_of(run_dir, &step_id(phase, kind, n)).map_err(|e| e.to_string())?
        {
            return Ok(Some(base));
        }
    }
    Ok(None)
}

fn word(verdict: ReviewVerdict) -> &'static str {
    match verdict {
        ReviewVerdict::Approved => "approved",
        ReviewVerdict::Bounced => "bounced",
    }
}
