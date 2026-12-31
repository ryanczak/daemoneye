//! DaemonEye's own executor: the step that writes a phase's code. Its brief is
//! made here. The step then runs as every role's does, and `escalate` commits
//! what it leaves, as it does a takeover's work.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;

use super::escalate::{PhaseWork, executor_words};
use super::go_on::{CutOff, cut_off};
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
use crate::factory::conversation::{Conversation, SoFar, so_far};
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
use crate::factory::step_dir::{StepDir, tasks_of};
use crate::factory::step_git::StepTree;
use crate::factory::tasks::{TaskList, WithTasks};

/// What the executor's step works through, from the phase doc.
pub(super) struct Work {
    pub(super) tasks: TaskList,
    pub(super) criteria: Vec<Criterion>,
    /// The doc's path in the repository.
    pub(super) doc: String,
    /// The branch that its work is taken from.
    branch: String,
    /// What it had said when a restart cut it off, and where it goes on.
    so_far: Option<SoFar>,
    log: Conversation,
}

/// What the step had said, and where its conversation goes. The step of another
/// role begins again after a restart: of what it did before, only the counts
/// are left.
pub(super) fn said(work: Option<&mut Work>, place: &Place) -> (Option<SoFar>, Conversation) {
    if let Some(work) = work {
        return (work.so_far.take(), std::mem::take(&mut work.log));
    }
    let mut before = None;
    let log = open_dir(place).and_then(|dir| {
        before = so_far(dir.path()).ok().flatten();
        Conversation::begin(dir.path()).map_err(|e| format!("cannot keep the conversation: {e}"))
    });
    let log = log.inspect_err(|e| log::warn!("nobody can follow step {}: {e}", place.step));
    let before = before.map(|so_far| SoFar {
        messages: Vec::new(),
        ..so_far
    });
    (before, log.unwrap_or_default())
}

/// What a step that was cut off is told when it goes on.
const RESTARTED: &str = "[The daemon was restarted here. The repository's files and your task list \
                         are as you left them. Commands run in a new place: files outside the \
                         repository, and what git ignores in it, can be gone.]";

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
        let (start, so_far) = match cut_off(&place) {
            Some(CutOff { start, so_far }) => {
                tree.clear_locks(&place.branch)?;
                (start, Some(so_far))
            }
            None => (tree.begin(&place.branch)?, None),
        };
        let goes_on = so_far.is_some();
        let base = phase_base(state, step.phase, &place.run_dir)?.unwrap_or_else(|| start.clone());
        let doc_path = PathBuf::from(&doc);
        // Of the start, not what the executor made of it since.
        let text = if goes_on {
            tree.text_at(&start, &doc_path)
        } else {
            check_plain_file(&place.worktree, &doc_path)
                .map_err(|e| e.to_string())
                .and_then(|()| read_checkout_file(&place.worktree, &doc_path))
        };
        let text = mask_sensitive(&text.map_err(|e| format!("the phase doc: {e}"))?);
        let mut tasks = first_tasks(state, step, &place.run_dir, &text);
        if let Some(so_far) = &so_far {
            tasks = tasks.after(&so_far.messages);
        }
        let log = match goes_on {
            true => Conversation::go_on(dir.path()),
            false => Conversation::begin(dir.path()),
        };
        let work = Work {
            tasks,
            criteria: criteria_of(&text),
            doc: doc.clone(),
            branch: place.branch.clone(),
            so_far,
            log: log.map_err(|e| format!("cannot keep the conversation: {e}"))?,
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
        if !goes_on {
            dir.write_brief(&brief)
                .map_err(|e| format!("cannot keep the brief: {e}"))?;
        }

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

/// The files of the worktree that the executor edits, by their git trees, and
/// the run's branch.
struct WorkFiles(Worktree, String);

#[async_trait]
impl Files for WorkFiles {
    async fn now(&self) -> Result<String, String> {
        self.0.on_tree(|tree, start| tree.files_now(start)).await
    }

    async fn changed(&self, from: &str, to: &str) -> Result<Vec<String>, String> {
        let (from, to) = (from.to_string(), to.to_string());
        self.0.on_tree(move |tree, _| tree.names(&from, &to)).await
    }

    async fn first(&self) -> Result<String, String> {
        self.0.on_tree(|tree, start| tree.tree_at(start)).await
    }

    async fn keep(&self, files: &str) -> Result<(), String> {
        let dir = StepDir::open(&self.0.run_dir, &self.0.step).map_err(|e| e.to_string())?;
        dir.write_good(files).map_err(|e| e.to_string())
    }

    async fn kept(&self) -> Result<Option<String>, String> {
        let dir = StepDir::open(&self.0.run_dir, &self.0.step).map_err(|e| e.to_string())?;
        dir.read_good().map_err(|e| e.to_string())
    }

    async fn go_back(&self, to: &str) -> Result<(), String> {
        let to = to.to_string();
        let go = move |tree: &StepTree<'_>, start: &str| tree.go_back(start, &to);
        self.0.on_tree(go).await
    }

    async fn misplaced(&self) -> Option<String> {
        let branch = self.1.clone();
        let on = move |tree: &StepTree<'_>, _: &str| tree.on_branch(&branch);
        let why = self.0.on_tree(on).await.err()?;
        Some(format!(
            "The driver cannot take the work: {why}. It takes it from the branch that the step \
             began on, and makes the commit itself. `git symbolic-ref HEAD refs/heads/{}` goes \
             back to that branch and leaves all files as they are. Do that, end a merge or rebase \
             that is open, and submit again.",
            self.1
        ))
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
    let files = WorkFiles(worktree, work.branch);
    let checks = WithChecks::new(repo_config, tools, tools, &files).that_need(work.criteria);
    let failed = checks.begin().await.map_or(String::new(), |said| {
        format!(
            "\n\nThe repository's setup failed before you began. When that is not from outside, \
             it is yours to put right:\n\n{}",
            quote_block(&said)
        )
    });
    match &mut step.run.so_far {
        Some(so_far) => so_far.go_on(&format!("{RESTARTED}{failed}"), &step.run.log),
        None => step.brief.push_str(&failed),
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

/// The task list a step begins with: that of the doc, as far as the earlier
/// tries got.
pub(super) fn first_tasks(
    state: &RunState,
    step: &StepRef,
    run_dir: &Path,
    text: &str,
) -> TaskList {
    let list = TaskList::from_doc(text);
    match earlier_tasks(state, step, run_dir) {
        Some(earlier) => list.going_on_from(&earlier),
        None => list,
    }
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
