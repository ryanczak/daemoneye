//! The gates' part of the runner: the repository's own checks, run by the
//! driver on the commit of the run's branch. No model has a say in it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{Place, RoleRunner, blocking, keep_result, open_dir};
use crate::config::{Config, RepoConfig};
use crate::daemon::factory::cache::{BuildCache, Part};
use crate::daemon::factory::pool::{CHECKOUT, NoSandbox, Wanted};
use crate::daemon::factory::sandbox::{FactorySandbox, run_sandbox_gates};
use crate::factory::driver::StepReport;
use crate::factory::gates::{GateOptions, GateOutcome, GateReport, run_gates};
use crate::factory::ledger::OutcomeResult;
use crate::factory::role_loop::StepEnd;
use crate::factory::state::{RunState, StepRef};
use crate::factory::step_git::StepTree;
use crate::factory::step_outcome::{blocked, step_outcome};
use crate::factory::workspace::remove_checkout;

/// Gates that can start, on a commit of the run's branch.
struct Ready {
    place: Place,
    repo_config: RepoConfig,
    commit: String,
    work: PathBuf,
}

impl RoleRunner {
    pub(super) async fn gates(&self, state: &RunState, step: &StepRef) -> StepReport {
        let config = self.config.current();
        let (runner, state, step) = (self.clone(), state.clone(), step.clone());
        let sandboxed = config.sandbox.enabled;
        let ready = blocking(move || runner.set_up_gates(&config, &state, &step)).await;
        let result = match ready.and_then(|ready| ready) {
            Err(e) => blocked(&e),
            Ok(ready) if sandboxed => self.gates_in_sandbox(ready).await,
            Ok(ready) => self.gates_on_host(ready).await,
        };
        StepReport {
            cost_usd: 0.0,
            result,
        }
    }

    fn set_up_gates(
        &self,
        config: &Config,
        state: &RunState,
        step: &StepRef,
    ) -> Result<Ready, String> {
        let place = self.place(config, state, step)?;
        let repo_config =
            crate::config::load_factory_repo(&place.repo).map_err(|e| e.join("; "))?;
        let dir = open_dir(&place)?;
        let commit = StepTree::open(&place.repo, &place.worktree, &dir)?.begin(&place.branch)?;
        let work = fresh_work(&place.repo, dir.path());
        Ok(Ready {
            place,
            repo_config,
            commit,
            work,
        })
    }

    async fn gates_on_host(&self, ready: Ready) -> OutcomeResult {
        let options = GateOptions {
            base_env: self.base_env.clone(),
            ..GateOptions::default()
        };
        blocking(move || {
            let (repo, config) = (&ready.place.repo, &ready.repo_config);
            match run_gates(repo, &ready.commit, config, &ready.work, &options) {
                Ok(report) => ready.end(&report),
                Err(e) => blocked(&format!("the gates have no checkout to run in: {e}")),
            }
        })
        .await
        .unwrap_or_else(|e| blocked(&e))
    }

    /// The gates in a sandbox. When they pass it is kept, for the reviewer.
    async fn gates_in_sandbox(&self, ready: Ready) -> OutcomeResult {
        let run = &ready.place.run;
        let sandbox = match self
            .sandbox_for(
                &ready.place,
                &ready.repo_config,
                &ready.commit,
                &ready.work,
                Part::Checks,
            )
            .await
        {
            Ok(sandbox) => sandbox,
            Err(end) => return step_outcome(&end, None),
        };
        let limit = GateOptions::default().timeout;
        let ran = run_sandbox_gates(&sandbox, CHECKOUT, &ready.repo_config, &ready.work, limit);
        let report = ran.await;
        if !report.as_ref().is_ok_and(|report| report.passed) {
            self.checks.release_checks(run).await;
        }
        match report {
            Ok(report) => blocking(move || ready.end(&report))
                .await
                .unwrap_or_else(|e| blocked(&e)),
            Err(e) => blocked(&format!("the gates cannot keep their logs: {e}")),
        }
    }

    /// The run's sandbox with a checkout of `commit`, or the end of a step
    /// that has none.
    pub(super) async fn sandbox_for(
        &self,
        place: &Place,
        repo_config: &RepoConfig,
        commit: &str,
        work: &Path,
        part: Part,
    ) -> Result<Arc<FactorySandbox>, StepEnd> {
        if let Err(e) = std::fs::create_dir_all(work) {
            let why = format!("cannot make {}: {e}", work.display());
            return Err(StepEnd::Rejected(why));
        }
        let wanted = Wanted {
            run: &place.run,
            repo: &place.repo,
            branch: &place.branch,
            commit,
            profile: repo_config.sandbox_profile.as_deref(),
            work,
            cache: BuildCache::of(&self.config.current(), &self.home, &place.repo, part),
        };
        self.checks
            .checkout(&self.config, &wanted)
            .await
            .map_err(|e| match e {
                NoSandbox::Blocked(why) => StepEnd::Rejected(why),
                NoSandbox::Failed(why) => StepEnd::Infra(why),
            })
    }
}

impl Ready {
    /// The outcome of gates that ran, kept for `reconcile`.
    fn end(&self, report: &GateReport) -> OutcomeResult {
        let summary = format!("commit {}\n{}", self.commit, report.summary());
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
        keep_result(&self.place, &outcome, 0.0);
        outcome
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
