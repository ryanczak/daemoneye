//! One phase, built by the factory from a doc that is already there: the
//! dispatch, the gates and the review are the factory's own, and no architect
//! has a part in it. Opt-in, since it calls models:
//! `DAEMONEYE_COMPARE=1 cargo test --test factory_compare_live -- --ignored --nocapture`.
//!
//! `HOME` has the configuration and the agents to use. The phase is named by
//! `DAEMONEYE_COMPARE_REPO` (a clone with its `.daemoneye/factory.toml`),
//! `_START` (the commit to begin at) and `_DOC` (the phase doc in it). The run
//! is in `HOME`'s `var/factory`, where `daemoneye factory results` reads it.
//! After a restart `_RUN` names the run to go on with.

#![cfg(test)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use chrono::Utc;
use daemoneye::config::{Config, ConfigHandle};
use daemoneye::daemon::executor::ghost_sandbox::SandboxState;
use daemoneye::daemon::factory::pool::RunSandboxes;
use daemoneye::daemon::factory::role_runner::RoleRunner;
use daemoneye::factory::driver::{
    DriveControl, RunFacts, StepReport, StepRunner, drive, start_run,
};
use daemoneye::factory::ledger::{OutcomeResult, ParkGate, RunId, StepKind, ledger_path};
use daemoneye::factory::state::{Limits, RunState, StepRef};
use daemoneye::factory::workspace::{create_run_worktree, run_worktree_path};

/// The factory without its architect: the doc is there, and what would go back
/// to the architect ends the run.
struct OnePhase {
    runner: RoleRunner,
    doc: String,
}

#[async_trait]
impl StepRunner for OnePhase {
    async fn run(&self, state: &RunState, step: &StepRef, note: Option<&str>) -> StepReport {
        let stem = Path::new(&self.doc).file_stem().expect("a file");
        let result = match (step.kind, step.phase) {
            (StepKind::Draft, 1) => OutcomeResult::Drafted {
                phase_id: stem.to_string_lossy().into_owned(),
                doc: self.doc.clone(),
            },
            (StepKind::Dispatch | StepKind::Gates | StepKind::Review, _) => {
                return self.runner.run(state, step, note).await;
            }
            (StepKind::Draft, _) => OutcomeResult::MilestoneComplete,
            _ => OutcomeResult::Park {
                gate: ParkGate::Blocker,
                detail: "the phase would go to the architect".into(),
            },
        };
        StepReport::without_model(result)
    }

    async fn reconcile(&self, state: &RunState, step: &StepRef) -> Option<StepReport> {
        self.runner.reconcile(state, step).await
    }
}

fn var(name: &str) -> String {
    let name = format!("DAEMONEYE_COMPARE_{name}");
    std::env::var(&name).unwrap_or_else(|_| panic!("set {name}"))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn one_phase_from_its_doc() {
    if std::env::var("DAEMONEYE_COMPARE").as_deref() != Ok("1") {
        println!("skipped: set DAEMONEYE_COMPARE=1 to run it");
        return;
    }
    let home = PathBuf::from(std::env::var("HOME").expect("HOME"));
    let config = Config::load().expect("the config");
    let doc = var("DOC");
    let root = home.join(".daemoneye/var/factory");
    let run = match std::env::var("DAEMONEYE_COMPARE_RUN") {
        Ok(run) => RunId::parse(&run).expect("a run"),
        Err(_) => {
            let repo = PathBuf::from(var("REPO"));
            let base = var("START");
            let milestone = Path::new(&doc).parent().expect("a milestone");
            let facts = RunFacts {
                repo: repo.to_string_lossy().into_owned(),
                milestone: milestone.to_string_lossy().into_owned(),
                branch: format!("factory/compare-{}", Utc::now().timestamp()),
                base_sha: base.clone(),
                goal: None,
            };
            let run = start_run(&root, &facts, Utc::now()).expect("a run");
            let workspaces = config.factory.workspace_root_against(&home);
            let worktree = run_worktree_path(&workspaces, &repo, run.as_str());
            create_run_worktree(&repo, &worktree, &facts.branch, &base).expect("the worktree");
            run
        }
    };
    println!("run {run}");
    let limits = Limits {
        max_assists: 0,
        cost_cap_usd: config.factory.cost_cap(),
    };
    let checks = RunSandboxes::new(Arc::new(SandboxState::default()));
    let config = Arc::new(ConfigHandle::new(config));
    let runner = OnePhase {
        runner: RoleRunner::new(root.clone(), config, Arc::default(), home, Arc::new(checks)),
        doc,
    };
    let path = ledger_path(&root, &run);
    let end = drive(&path, &limits, &runner, &DriveControl::new(Utc::now)).await;
    println!(
        "{end:?}\n{}",
        std::fs::read_to_string(&path).expect("the ledger")
    );
    end.expect("the ledger can be written");
}
