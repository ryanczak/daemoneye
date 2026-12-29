//! The gates' part of the runner: the repository's own checks, run by the
//! driver on the commit of the run's branch. No model has a say in it.

use std::path::{Path, PathBuf};

use super::{RoleRunner, blocking, keep_result, open_dir};
use crate::config::Config;
use crate::factory::driver::StepReport;
use crate::factory::gates::{GateOptions, GateOutcome, run_gates};
use crate::factory::ledger::OutcomeResult;
use crate::factory::role_loop::StepEnd;
use crate::factory::state::{RunState, StepRef};
use crate::factory::step_git::StepTree;
use crate::factory::step_outcome::{blocked, step_outcome};
use crate::factory::workspace::remove_checkout;

impl RoleRunner {
    pub(super) async fn gates(&self, state: &RunState, step: &StepRef) -> StepReport {
        let config = self.config.current();
        let (runner, state, step) = (self.clone(), state.clone(), step.clone());
        let ran = blocking(move || runner.check_commit(&config, &state, &step)).await;
        StepReport {
            cost_usd: 0.0,
            result: ran.and_then(|ran| ran).unwrap_or_else(|e| blocked(&e)),
        }
    }

    fn check_commit(
        &self,
        config: &Config,
        state: &RunState,
        step: &StepRef,
    ) -> Result<OutcomeResult, String> {
        let place = self.place(config, state, step)?;
        let repo_config =
            crate::config::load_factory_repo(&place.repo).map_err(|e| e.join("; "))?;
        let dir = open_dir(&place)?;
        let commit = StepTree::open(&place.repo, &place.worktree, &dir)?.begin(&place.branch)?;
        let work = fresh_work(&place.repo, dir.path());
        let options = GateOptions {
            base_env: self.base_env.clone(),
            ..GateOptions::default()
        };
        let report = run_gates(&place.repo, &commit, &repo_config, &work, &options)
            .map_err(|e| format!("the gates have no checkout to run in: {e}"))?;
        let summary = format!("commit {commit}\n{}", report.summary());
        let not_run = report
            .gates
            .iter()
            .any(|gate| matches!(gate.outcome, GateOutcome::SpawnError(_)));
        let outcome = if not_run {
            let why = format!("a gate could not be started: {summary}");
            step_outcome(&StepEnd::Infra(why), None)
        } else {
            OutcomeResult::Gates {
                passed: report.passed,
                summary,
            }
        };
        keep_result(&place, &outcome, 0.0);
        Ok(outcome)
    }
}

/// A directory for one try of the gates. An earlier one is from a try that a
/// crash cut off: its checkout is removed and its logs stay.
fn fresh_work(repo: &Path, dir: &Path) -> PathBuf {
    let mut n = 1;
    loop {
        let work = dir.join(format!("gates-{n}"));
        if work.symlink_metadata().is_err() {
            return work;
        }
        if let Err(e) = remove_checkout(repo, &work.join("checkout")) {
            log::warn!("cannot remove the checkout in {}: {e}", work.display());
        }
        let _ = std::fs::remove_dir_all(work.join("home"));
        n += 1;
    }
}
