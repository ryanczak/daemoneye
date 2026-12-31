//! DaemonEye's own executor: the step that writes a phase's code. Its brief is
//! made here. The step then runs as every role's does, and `escalate` commits
//! what it leaves, as it does a takeover's work.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;

use super::escalate::{PhaseWork, executor_words};
use super::review::phase_base;
use super::{About, Place, Ready, RoleRunner, fresh_home, open_dir, with_what_was_said};
use crate::ai::AiClient;
use crate::ai::filter::mask_sensitive;
use crate::config::{Config, RepoConfig};
use crate::daemon::factory::cache::{BuildCache, Part};
use crate::daemon::factory::pool::{CHECKOUT, ForExecutor, NoSandbox};
use crate::daemon::factory::sandbox::FactorySandbox;
use crate::daemon::factory::work_box::Worktree;
use crate::factory::checkout_file::{check_plain_file, read_checkout_file};
use crate::factory::checks::{Files, WithChecks};
use crate::factory::criteria::{Criterion, criteria_of};
use crate::factory::escalation::PhaseInHand;
use crate::factory::execute::{Standards, execute_brief};
use crate::factory::gates::make_step_home;
use crate::factory::ledger::StepKind;
use crate::factory::role_loop::{RoleCost, RoleStep, StepEnd, StepReport, run_role_step};
use crate::factory::role_tools::HostTools;
use crate::factory::roles::quote_block;
use crate::factory::run_facts::{before, current_draft, last_gates, was_undone};
use crate::factory::stall::WithRules;
use crate::factory::state::{RunState, StepRef, step_id};
use crate::factory::step_dir::tasks_of;
use crate::factory::step_git::StepTree;
use crate::factory::tasks::{TaskList, WithTasks};

/// What the executor's step works through, from the phase doc.
pub(super) struct Work {
    pub(super) tasks: TaskList,
    pub(super) criteria: Vec<Criterion>,
    /// The doc's path in the repository.
    pub(super) doc: String,
}

impl RoleRunner {
    /// All the executor needs before its model is called. An error says what a
    /// person has to put right.
    pub(super) fn set_up_execute(
        &self,
        config: &Config,
        state: &RunState,
        step: &StepRef,
    ) -> Result<Ready, String> {
        let place = self.place(config, state, step)?;
        let repo_config =
            crate::config::load_factory_repo(&place.repo).map_err(|e| e.join("; "))?;
        let (agent, model) = self.agent(config, &config.factory.roles.executor)?;
        let (phase_id, doc) =
            current_draft(state).ok_or("the run's record has no phase doc to work from")?;

        let dir = open_dir(&place)?;
        let tree = StepTree::open(&place.repo, &place.worktree, &dir)?;
        let start = tree.begin(&place.branch)?;
        let base = phase_base(state, step.phase, &place.run_dir)?.unwrap_or_else(|| start.clone());
        let doc_path = PathBuf::from(&doc);
        check_plain_file(&place.worktree, &doc_path).map_err(|e| format!("the phase doc: {e}"))?;
        let text = mask_sensitive(&read_checkout_file(&place.worktree, &doc_path)?);
        let tasks = match earlier_tasks(state, step, &place.run_dir) {
            Some(earlier) => TaskList::from_doc(&text).going_on_from(&earlier),
            None => TaskList::from_doc(&text),
        };
        let work = Work {
            tasks,
            criteria: criteria_of(&text),
            doc: doc.clone(),
        };
        let phase = PhaseInHand {
            phase_id: phase_id.clone(),
            doc,
            text,
            changed: tree.changed_files(&base)?,
            base,
            executor: executor_words(state, step.phase, &place.run_dir),
            gates: last_gates(state),
            continues: false,
        };
        let brief = execute_brief(
            &phase,
            &work.tasks,
            &repo_config,
            standards(&place.worktree, &repo_config)?.as_ref(),
            before(state),
        );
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
            session: Vec::new(),
            brief,
            home,
            work: Some(work),
        })
    }

    /// The sandbox that the executor's commands run in, with a checkout of
    /// `start` in it. The run has it until the end of its last phase, unless
    /// another step needs the place.
    pub(super) async fn sandbox_to_write_in(
        &self,
        place: &Place,
        repo_config: &RepoConfig,
        start: &str,
        work: &Path,
    ) -> Result<Arc<FactorySandbox>, StepEnd> {
        std::fs::create_dir_all(work)
            .map_err(|e| StepEnd::Rejected(format!("{}: {e}", work.display())))?;
        let wanted = ForExecutor {
            run: &place.run,
            profile: repo_config.sandbox_profile.as_deref(),
            cache: BuildCache::of(
                &self.config.current(),
                &self.home,
                &place.repo,
                Part::Executor,
            ),
            model: None,
        };
        let mut tries = 0;
        loop {
            tries += 1;
            let sandbox = self.checks.executor(&self.config, &wanted).await;
            let sandbox = sandbox.map_err(|e| match e {
                NoSandbox::Blocked(why) => StepEnd::Rejected(why),
                NoSandbox::Failed(why) => StepEnd::Infra(why),
            })?;
            let put = sandbox.put_commit(&place.repo, &place.branch, start, CHECKOUT, work);
            let Err(e) = put.await else {
                return Ok(sandbox);
            };
            self.checks.release_executor(&place.run).await;
            // One that was kept can be gone or full; a new one is not.
            if tries == 2 {
                return Err(StepEnd::Infra(e));
            }
            log::warn!("run {} gets a new executor sandbox: {e}", place.run);
        }
    }
}

/// The files of the worktree that the executor edits, by their git trees.
struct WorkFiles(Worktree);

#[async_trait]
impl Files for WorkFiles {
    async fn now(&self) -> Result<String, String> {
        self.0.on_tree(|tree, start| tree.files_now(start)).await
    }

    async fn changed(&self, from: &str, to: &str) -> Result<Vec<String>, String> {
        let (from, to) = (from.to_string(), to.to_string());
        self.0.on_tree(move |tree, _| tree.names(&from, &to)).await
    }
}

/// The executor's conversation, with its task list and the repository's checks
/// over `tools`. Gives the list as it left it.
pub(super) async fn run_execute(
    client: &dyn AiClient,
    tools: &HostTools,
    mut step: RoleStep,
    cost: &RoleCost<'_>,
    repo_config: &RepoConfig,
    worktree: Worktree,
    work: Work,
) -> (StepReport, TaskList) {
    let files = WorkFiles(worktree);
    let checks = WithChecks::new(repo_config, tools, tools, &files).that_need(work.criteria);
    if let Some(said) = checks.begin().await {
        step.brief.push_str(&format!(
            "\n\nThe repository's setup failed before you began. When that is not from outside, \
             it is yours to put right:\n\n{}",
            quote_block(&said)
        ));
    }
    let tasks = WithTasks::new(work.tasks, &checks);
    let most = cost.config.factory.executor.stall_replies;
    let rules = WithRules::begin(&tasks, &checks, &files, repo_config, work.doc, most).await;
    let ended = run_role_step(client, &rules, &step, cost).await;
    (ended, tasks.list())
}

/// The repository's standards doc in the run's worktree, when it has one.
fn standards(worktree: &Path, config: &RepoConfig) -> Result<Option<Standards>, String> {
    let path = Path::new(&config.docs_root).join("STANDARDS.md");
    if worktree.join(&path).symlink_metadata().is_err() {
        return Ok(None);
    }
    let text = check_plain_file(worktree, &path)
        .map_err(|e| e.to_string())
        .and_then(|()| read_checkout_file(worktree, &path))
        .map_err(|e| format!("the standards doc: {e}"))?;
    Ok(Some(Standards {
        path: path.to_string_lossy().into_owned(),
        text: mask_sensitive(&text),
    }))
}

/// The task list that the phase's newest earlier try left, of those whose work
/// is still there. Without it the
/// executor starts with a new one.
fn earlier_tasks(state: &RunState, step: &StepRef, run_dir: &Path) -> Option<TaskList> {
    let (_, tried) = step.step.rsplit_once('-')?;
    let tried: u32 = tried.parse().ok()?;
    (1..tried).rev().find_map(|n| {
        let step = step_id(step.phase, StepKind::Dispatch, n);
        if was_undone(state, &step) {
            return None;
        }
        tasks_of(run_dir, &step).unwrap_or_else(|e| {
            log::warn!("the executor goes on without an earlier task list: {e}");
            None
        })
    })
}
