//! The runner of the role steps. The architect agent drafts in the run's
//! worktree, and what it leaves is committed, proposed to a person, or
//! undone. A phase that came back is in `escalate`, the reviewer's part in
//! `review`, the executor's in `execute`, or in `dispatch` while that is
//! rexyMCP, and the gates' in `gates`. A step's outcome is kept in its
//! directory, so a step that ended before a crash is not run again.
//!
//! What only a person can put right parks as a blocker, since an infra park
//! retries itself. A sandbox or an executor that does not start can work
//! later, so it parks as infra.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;

use crate::agents::AgentConfig;
use crate::ai::filter::mask_sensitive;
use crate::ai::{AiClient, Message};
use crate::config::{Config, ConfigHandle, ModelEntry, RepoConfig, code_is_written_on_host};
use crate::cost::spend::SpendLedger;
use crate::daemon::factory::cache::Part;
use crate::daemon::factory::pool::{InCheckout, RunSandboxes};
use crate::daemon::factory::work_box::{FollowsWorktree, Worktree};
use crate::factory::checkout_file::read_checkout_file;
use crate::factory::driver::{StepReport, StepRunner};
use crate::factory::gates::{make_step_home, text_env};
use crate::factory::ledger::{OutcomeResult, ParkGate, StepKind};
use crate::factory::role_loop::{self, RoleCost, RoleStep, StepEnd, run_role_step};
use crate::factory::role_prompt::{RolePlace, role_system_prompt, role_tool_names};
use crate::factory::role_tools::{CommandPlace, EditScope, HostTools};
use crate::factory::roles::{
    ArchitectBrief, ArchitectResult, Task, architect_brief, with_approval_notes,
};
use crate::factory::run_facts::phase_lines;
use crate::factory::scope::{ScopeBrief, scope_brief};
use crate::factory::session::{SESSION_CAP, Transcript, carried};
use crate::factory::setup::quoted;
use crate::factory::state::{RunState, StepRef};
use crate::factory::step_dir::{
    StepDir, StepRecord, clear_unsettled, read_undone, read_unsettled, start_of, transcript_of,
    write_undone, write_unsettled,
};
use crate::factory::step_git::StepTree;
use crate::factory::step_outcome::{NOT_PUT_BACK, blocked, proposed, step_outcome};
use crate::factory::tasks::TaskList;
use crate::factory::workspace::run_worktree_path;
use crate::factory::{RunId, diffcheck, run_dir};
use crate::ipc::FactoryKeyProbe;

mod dispatch;
pub(super) mod escalate;
mod execute;
mod gates;
pub mod probe;
mod review;

use execute::run_execute;

pub use dispatch::{ConnectExecutor, ExecutorLink, LinkError};

#[cfg(test)]
#[path = "role_runner_tests.rs"]
mod tests;

/// Loads an agent by its name.
pub type LoadAgent = dyn Fn(&str) -> Result<AgentConfig, String> + Send + Sync;
/// Makes the client that talks to a model.
pub type MakeClient = dyn Fn(&ModelEntry) -> Box<dyn AiClient> + Send + Sync;

/// Runs every step of a factory run. With the sandbox on, the
/// executor, the gates and the roles' commands run in one. The model calls and
/// the edits of a role are on the host.
#[derive(Clone)]
pub struct RoleRunner {
    /// Where the runs' directories are.
    root: PathBuf,
    config: Arc<ConfigHandle>,
    spend: Arc<SpendLedger>,
    /// The person's home, which `workspace_root` can start at.
    home: PathBuf,
    /// What a step's commands take their environment from.
    base_env: Vec<(String, String)>,
    load_agent: Arc<LoadAgent>,
    make_client: Arc<MakeClient>,
    connect_executor: Arc<ConnectExecutor>,
    /// Where the gates and the roles' commands run with the sandbox on.
    checks: Arc<RunSandboxes>,
}

/// The places and names of one step.
#[derive(Clone)]
struct Place {
    run: String,
    step: String,
    run_dir: PathBuf,
    repo: PathBuf,
    worktree: PathBuf,
    branch: String,
    milestone: String,
}

/// What a step works on, for its end.
enum About {
    Draft,
    /// A phase in the hands of the executor or, when it came back, the
    /// architect.
    Phase(escalate::PhaseWork),
    Review(review::Review),
}

/// A step that can start: the worktree is at `start` and the brief is kept.
struct Ready {
    /// Where the role works.
    root: PathBuf,
    about: About,
    place: Place,
    repo_config: RepoConfig,
    agent: AgentConfig,
    model: ModelEntry,
    start: String,
    /// What the architect said in its earlier steps.
    session: Vec<Message>,
    brief: String,
    /// The step's own throwaway home.
    home: PathBuf,
    /// The executor's.
    work: Option<execute::Work>,
}

impl Ready {
    /// The worktree, for what follows its files during the step.
    fn worktree(&self) -> Worktree {
        Worktree {
            repo: self.place.repo.clone(),
            path: self.place.worktree.clone(),
            start: self.start.clone(),
            run_dir: self.place.run_dir.clone(),
            step: self.place.step.clone(),
            work: self.home.join("sandbox"),
        }
    }
}

impl RoleRunner {
    /// The daemon's runner, over the real agents and providers.
    pub fn new(
        root: PathBuf,
        config: Arc<ConfigHandle>,
        spend: Arc<SpendLedger>,
        home: PathBuf,
        checks: Arc<RunSandboxes>,
    ) -> RoleRunner {
        RoleRunner {
            root,
            config,
            spend,
            home,
            base_env: text_env(std::env::vars_os()),
            load_agent: Arc::new(|name| {
                crate::agents::load_agent(name).map_err(|e| format!("{e:#}"))
            }),
            make_client: Arc::new(|entry| {
                crate::ai::make_client(
                    entry.provider.name(),
                    entry.resolve_api_key(),
                    entry.model.clone(),
                    entry.effective_base_url(),
                    entry.effective_max_tokens(),
                    entry.reasoning_effort,
                )
            }),
            connect_executor: Arc::new(dispatch::connect_rexymcp),
            checks,
        }
    }

    /// A runner that is only asked about its roles, with `path` as its PATH.
    #[cfg(test)]
    pub(in crate::daemon) fn for_roles(config: Arc<ConfigHandle>, path: &Path) -> RoleRunner {
        let checks = Arc::new(RunSandboxes::new(Arc::default()));
        let home = PathBuf::new();
        let mut runner = RoleRunner::new(home.clone(), config, Arc::default(), home, checks);
        runner.base_env = vec![("PATH".into(), path.to_string_lossy().into_owned())];
        runner
    }

    async fn step(
        &self,
        task: Task,
        state: &RunState,
        step: &StepRef,
        note: Option<&str>,
    ) -> StepReport {
        let config = self.config.current();
        if matches!(task, Task::Takeover | Task::Execute)
            && let Err(e) = code_is_written_on_host(&config)
        {
            return StepReport {
                cost_usd: 0.0,
                result: blocked(&e),
            };
        }
        let setup = {
            let (runner, config) = (self.clone(), Arc::clone(&config));
            let (state, step) = (state.clone(), step.clone());
            let note = note.map(str::to_string);
            blocking(move || match task {
                Task::Scope | Task::Draft => runner.set_up_draft(&config, &state, &step, note),
                Task::Escalate | Task::Takeover => {
                    runner.set_up_phase_work(&config, &state, &step, task)
                }
                Task::Execute => runner.set_up_execute(&config, &state, &step),
                Task::Review => runner.set_up_review(&config, &state, &step),
            })
            .await
        };
        let ready = match setup.and_then(|ready| ready) {
            Ok(ready) => ready,
            Err(e) => {
                return StepReport {
                    cost_usd: 0.0,
                    result: blocked(&e),
                };
            }
        };

        let sandbox = if config.sandbox.enabled {
            Some(self.commands_place(task, &ready).await)
        } else {
            None
        };
        let max_turns = max_turns(&config, task, &ready.agent);
        let worktree = ready.worktree();
        let role_step = RoleStep {
            task,
            system_prompt: role_system_prompt(
                &ready.agent.prompt,
                &RolePlace {
                    task,
                    root: ready.root.clone(),
                    docs_root: ready.repo_config.docs_root.clone(),
                    protected: ready.repo_config.protected.clone(),
                    manifests: ready.repo_config.manifests.clone(),
                    sandboxed: sandbox.is_some(),
                    max_turns,
                },
            ),
            session: ready.session,
            brief: ready.brief,
            tools: role_tool_names(task, ready.agent.tools.as_ref()),
            max_turns,
            cost_left_usd: cost_left(
                config.factory.cost_cap(),
                state.cap_approvals,
                state.total_cost,
            ),
            milestone_dir: ready.place.milestone.clone(),
        };
        let tools = HostTools::new(
            ready.root.clone(),
            ready.home.clone(),
            (task != Task::Review).then(|| EditScope {
                root: match task {
                    Task::Takeover | Task::Execute => ".".to_string(),
                    _ => ready.repo_config.docs_root.clone(),
                },
                protected: ready.repo_config.protected.clone(),
            }),
            self.base_env.clone(),
        );
        let cost = RoleCost {
            model_entry: &ready.model,
            spend: &self.spend,
            config: &config,
            run_id: &ready.place.run,
        };
        let client = (self.make_client)(&ready.model);
        let (tools, no_sandbox) = match sandbox {
            None => (tools, None),
            Some(Ok(place)) => (tools.with_commands_in(place), None),
            Some(Err(end)) => (tools, Some(end)),
        };
        let client = client.as_ref();
        let (ended, tasks) = match (no_sandbox, ready.work) {
            (Some(end), work) => {
                let ended = role_loop::StepReport {
                    end,
                    turns: 0,
                    cost_usd: 0.0,
                    messages: Vec::new(),
                };
                (ended, work.map(|work| work.tasks))
            }
            (None, Some(work)) => {
                let repo = &ready.repo_config;
                let (ended, list) =
                    run_execute(client, &tools, role_step, &cost, repo, worktree, work).await;
                (ended, Some(list))
            }
            (None, None) => (run_role_step(client, &tools, &role_step, &cost).await, None),
        };
        if task == Task::Execute {
            self.checks.executor_rests(&ready.place.run);
        } else if task == Task::Review || config.sandbox.enabled {
            // A review ends the use of the gates' sandbox, whoever made it.
            self.checks.release_checks(&ready.place.run).await;
        }

        let cost_usd = ended.cost_usd;
        let (place, repo_config) = (ready.place, ready.repo_config);
        let (start, home, about) = (ready.start, ready.home, ready.about);
        let model = ready.model.model;
        let finished = blocking(move || {
            let outcome = match &about {
                About::Draft => end_draft(&place, &start, &ended.end, &repo_config),
                About::Phase(work) => work.end(&place, &start, &ended.end, &repo_config),
                About::Review(review) => review.end(&place, &start, &ended.end, &repo_config),
            };
            let transcript = Transcript::new(&model, &ended.end, ended.messages, &outcome);
            keep_transcript(&place, &transcript);
            let is_lost = matches!(&about, About::Phase(work) if work.is_lost());
            if let Some(tasks) = tasks.filter(|_| !is_lost) {
                keep_tasks(&place, &tasks);
            }
            keep_result(&place, &outcome, cost_usd);
            if let Err(e) = std::fs::remove_dir_all(&home) {
                log::warn!("cannot remove the step's home {}: {e}", home.display());
            }
            outcome
        })
        .await;
        StepReport {
            cost_usd,
            result: finished.unwrap_or_else(|e| blocked(&e)),
        }
    }

    /// Where the step's commands run, in the run's sandbox. The reviewer has
    /// the checkout to itself; the architect's follows the worktree it edits.
    async fn commands_place(
        &self,
        task: Task,
        ready: &Ready,
    ) -> Result<Arc<dyn CommandPlace>, StepEnd> {
        let work = ready.home.join("sandbox");
        let (place, repo_config) = (&ready.place, &ready.repo_config);
        let start = &ready.start;
        let sandbox = match task {
            Task::Execute => {
                self.sandbox_to_write_in(place, repo_config, start, &work)
                    .await
            }
            Task::Review => {
                self.sandbox_for(place, repo_config, start, &work, Part::Checks)
                    .await
            }
            _ => {
                self.sandbox_for(place, repo_config, start, &work, Part::Architect)
                    .await
            }
        }?;
        if task == Task::Review {
            return Ok(Arc::new(InCheckout(sandbox)));
        }
        let worktree = ready.worktree();
        let comes_back = matches!(task, Task::Takeover | Task::Execute);
        Ok(Arc::new(FollowsWorktree::new(
            sandbox, worktree, comes_back,
        )))
    }

    /// All a draft of a phase or a milestone needs before its model is called.
    /// An error says what a person has to put right.
    fn set_up_draft(
        &self,
        config: &Config,
        state: &RunState,
        step: &StepRef,
        note: Option<String>,
    ) -> Result<Ready, String> {
        let place = self.place(config, state, step)?;
        // From the person's repository: a role can write the worktree's.
        let repo_config =
            crate::config::load_factory_repo(&place.repo).map_err(|e| e.join("; "))?;
        let (agent, model) = self.agent(config, &config.factory.roles.architect)?;

        let dir = open_dir(&place)?;
        let tree = StepTree::open(&place.repo, &place.worktree, &dir)?;
        undo_rejected(&place, state, &tree)?;
        let start = tree.begin(&place.branch)?;

        let session = earlier_session(state, &place.run_dir, &model.model);
        let rejected = note.is_some();
        let (note, continues) = (note.as_deref().map(mask_sensitive), !session.is_empty());
        let brief = if step.kind == StepKind::Scope {
            let goal = state.facts.as_ref().and_then(|f| f.goal.clone());
            scope_brief(&ScopeBrief {
                goal: goal.ok_or("the run's record has no goal to plan a milestone from")?,
                milestone_dir: place.milestone.clone(),
                note,
                continues,
            })
        } else {
            let readme = Path::new(&place.milestone).join("README.md");
            architect_brief(&ArchitectBrief {
                milestone_dir: place.milestone.clone(),
                readme: mask_sensitive(
                    &read_checkout_file(&place.worktree, &readme)
                        .map_err(|e| format!("the milestone's README: {e}"))?,
                ),
                phases: phase_lines(state),
                next_phase: step.phase,
                note,
                continues,
            })
        };
        let brief = with_what_was_said(brief, state, rejected);
        dir.write_brief(&brief)
            .map_err(|e| format!("cannot keep the brief: {e}"))?;
        let home = fresh_home(dir.path());
        make_step_home(&home, &self.base_env)
            .map_err(|e| format!("cannot make the step's home {}: {e}", home.display()))?;
        Ok(Ready {
            root: place.worktree.clone(),
            about: About::Draft,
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

    fn place(&self, config: &Config, state: &RunState, step: &StepRef) -> Result<Place, String> {
        let facts = state
            .facts
            .as_ref()
            .ok_or("the run's record does not say which repository it works in")?;
        let repo = PathBuf::from(&facts.repo);
        let workspace_root = config.factory.workspace_root_against(&self.home);
        Ok(Place {
            run: facts.run.clone(),
            step: step.step.clone(),
            run_dir: run_dir(&self.root, &RunId::parse(&facts.run)?),
            worktree: run_worktree_path(&workspace_root, &repo, &facts.run),
            repo,
            branch: facts.branch.clone(),
            milestone: facts.milestone.clone(),
        })
    }

    fn agent(&self, config: &Config, name: &str) -> Result<(AgentConfig, ModelEntry), String> {
        probe::agent_model(config, self.load_agent.as_ref(), name)
    }
}

/// `brief` with the person's approval notes, their secrets masked. `rejected`:
/// the brief tells of a reject.
fn with_what_was_said(brief: String, state: &RunState, rejected: bool) -> String {
    let notes: Vec<String> = state
        .approval_notes
        .iter()
        .map(|note| mask_sensitive(note))
        .collect();
    with_approval_notes(brief, &notes, rejected && state.approval_is_newer)
}

#[async_trait]
impl StepRunner for RoleRunner {
    async fn run(&self, state: &RunState, step: &StepRef, note: Option<&str>) -> StepReport {
        if let Ok(place) = self.place(&self.config.current(), state, step)
            && let Err(outcome) = blocking(move || recover(&place))
                .await
                .unwrap_or_else(|e| Err(blocked(&e)))
        {
            return StepReport {
                cost_usd: 0.0,
                result: outcome,
            };
        }
        match step.kind {
            StepKind::Scope => self.step(Task::Scope, state, step, note).await,
            StepKind::Draft => self.step(Task::Draft, state, step, note).await,
            StepKind::Review => self.step(Task::Review, state, step, note).await,
            StepKind::Dispatch => match self.config.current().factory.executor.native {
                true => self.step(Task::Execute, state, step, note).await,
                false => self.dispatch(state, step).await,
            },
            StepKind::Gates => self.gates(state, step).await,
            StepKind::Escalate => self.step(Task::Escalate, state, step, note).await,
            StepKind::Takeover => self.step(Task::Takeover, state, step, note).await,
        }
    }

    async fn roles(&self, repo: &Path) -> Vec<FactoryKeyProbe> {
        self.named_roles(repo).await
    }

    async fn probe(&self, repo: Option<&Path>) -> Vec<FactoryKeyProbe> {
        self.probe_roles(repo).await
    }

    fn waits(&self, run: &str) -> Option<&'static str> {
        self.checks.waits(run)
    }

    fn stopping(&self, run: &str, yes: bool) {
        self.checks.stopping(run, yes);
    }

    async fn release(&self, run: &str) {
        self.checks.release(run).await;
    }

    async fn reconcile(&self, state: &RunState, step: &StepRef) -> Option<StepReport> {
        let place = self.place(&self.config.current(), state, step).ok()?;
        let read = blocking(move || {
            let dir = open_dir(&place)?;
            dir.read_result().map_err(|e| e.to_string())
        })
        .await;
        match read.and_then(|read| read) {
            Ok(record) => record.map(|record| StepReport {
                cost_usd: record.cost_usd,
                result: record.outcome,
            }),
            Err(e) => {
                log::warn!("step {} runs again: {e}", step.step);
                None
            }
        }
    }
}

/// Runs `work` where it can block: git can take minutes.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| format!("the step's file work did not finish: {e}"))
}

/// Undoes what an earlier try left, before anything can end this step: a try
/// of the same step that a crash cut off, or another step that could not put
/// the worktree back. No later step would know that this work was never
/// checked. A step that finds neither leaves the worktree as it is.
fn recover(place: &Place) -> Result<(), OutcomeResult> {
    dispatch::forget_key(place);
    let cannot_tell = |e: io::Error| blocked(&format!("cannot tell what an earlier try left: {e}"));
    let unsettled = read_unsettled(&place.run_dir).map_err(cannot_tell)?;
    let own = start_of(&place.run_dir, &place.step).map_err(cannot_tell)?;
    let Some(start) = unsettled.or(own) else {
        return Ok(());
    };
    let put_back = || {
        let dir = open_dir(place)?;
        let tree = StepTree::open(&place.repo, &place.worktree, &dir)?;
        if !tree.holds(&start, dispatch::REXY_DIR)? {
            dispatch::set_log_aside(&place.worktree, &dir)?;
        }
        tree.restore(&place.branch, &start)?;
        clear_unsettled(&place.run_dir).map_err(|e| e.to_string())
    };
    put_back().map_err(|e: String| not_put_back(place, &start, &e))
}

/// The park of a step whose work is still in the worktree or on the branch.
/// The next step undoes it before it does anything else.
fn not_put_back(place: &Place, start: &str, why: &str) -> OutcomeResult {
    if let Err(e) = write_unsettled(&place.run_dir, start) {
        log::error!(
            "run {}: cannot keep that its worktree is not put back: {e}",
            place.run
        );
    }
    blocked(&format!(
        "{NOT_PUT_BACK}: {why}\nThe next step undoes to {start} before it starts."
    ))
}

fn open_dir(place: &Place) -> Result<StepDir, String> {
    StepDir::open(&place.run_dir, &place.step)
        .map_err(|e| format!("cannot open the directory of step {}: {e}", place.step))
}

/// Undoes the change a person rejected, unless an earlier step did. The undo
/// is kept only once it is done, so one that a crash cut off runs again.
fn undo_rejected(place: &Place, state: &RunState, tree: &StepTree<'_>) -> Result<(), String> {
    if state.undo_to.is_none() {
        return Ok(());
    }
    let undone = read_undone(&place.run_dir)
        .map_err(|e| format!("cannot tell which changes are undone: {e}"))?;
    let Some(undo_to) = state.undo_due(&undone) else {
        return Ok(());
    };
    tree.restore(&place.branch, undo_to)
        .map_err(|e| format!("the rejected change could not be undone: {e}"))?;
    write_undone(&place.run_dir, &state.rejected())
        .map_err(|e| format!("cannot keep that the change is undone: {e}"))
}

/// A home nothing was in. What a crash left is removed, or passed over when
/// it cannot be: a tool can leave directories it made read-only.
fn fresh_home(dir: &Path) -> PathBuf {
    (1..100)
        .map(|n| dir.join(format!("home-{n}")))
        .find(|home| match std::fs::remove_dir_all(home) {
            Ok(()) => true,
            Err(e) => e.kind() == io::ErrorKind::NotFound,
        })
        .unwrap_or_else(|| dir.join("home"))
}

fn max_turns(config: &Config, task: Task, agent: &AgentConfig) -> usize {
    let most = match task {
        Task::Execute => config.factory.executor.max_turns,
        _ => config.factory.max_step_turns,
    };
    match agent.max_turns {
        Some(own) if own > 0 => most.min(own as usize),
        _ => most,
    }
}

/// What the run's cap leaves for the next step. Each approval of the cap
/// allows its amount once more.
pub(crate) fn cost_left(cap: Option<f64>, approvals: u32, spent: f64) -> Option<f64> {
    cap.map(|cap| (cap * (1.0 + f64::from(approvals)) - spent).max(0.0))
}

/// The outcome of a draft that ended as `end`. Its work is on the branch
/// afterwards, or the worktree is back at `start` with the work in a patch.
fn end_draft(place: &Place, start: &str, end: &StepEnd, repo_config: &RepoConfig) -> OutcomeResult {
    let dir = match open_dir(place) {
        Ok(dir) => dir,
        Err(e) => return not_put_back(place, start, &e),
    };
    let dropped = match commit_draft(place, &dir, start, end, repo_config) {
        Ok(outcome) => return outcome,
        Err(outcome) => outcome,
    };
    put_back(place, &dir, start, dropped)
}

/// Restores the worktree to `start`, then gives `dropped`, the outcome of a
/// step whose work does not stay.
fn put_back(place: &Place, dir: &StepDir, start: &str, dropped: OutcomeResult) -> OutcomeResult {
    let restored = StepTree::open(&place.repo, &place.worktree, dir)
        .and_then(|tree| tree.restore(&place.branch, start));
    match restored {
        Ok(()) => dropped,
        Err(e) => {
            let why = match &dropped {
                OutcomeResult::Park { detail, .. } => detail.as_str(),
                _ => "the step was not kept",
            };
            not_put_back(place, start, &format!("{e}\nThe step had ended: {why}"))
        }
    }
}

/// Commits what a finished draft left. The error is the outcome of a step
/// whose work must not stay.
fn commit_draft(
    place: &Place,
    dir: &StepDir,
    start: &str,
    end: &StepEnd,
    repo_config: &RepoConfig,
) -> Result<OutcomeResult, OutcomeResult> {
    let (doc, message) = match end {
        StepEnd::Architect(ArchitectResult::Scoped) => (
            Some(format!("{}/README.md", place.milestone)),
            "docs: plan the milestone".to_string(),
        ),
        StepEnd::Architect(ArchitectResult::Drafted { path, phase_id }) => {
            (Some(path.clone()), format!("docs: draft phase {phase_id}"))
        }
        StepEnd::Architect(ArchitectResult::MilestoneComplete) => {
            (None, "docs: close the milestone".to_string())
        }
        _ => return Err(step_outcome(end, None)),
    };
    let or_blocked = |e: String| blocked(&format!("the step's work cannot be kept: {e}"));
    let tree = StepTree::open(&place.repo, &place.worktree, dir).map_err(or_blocked)?;
    tree.commit(&place.branch, start, &message)
        .map_err(or_blocked)?;
    let changed = tree.changed_files(start).map_err(or_blocked)?;
    if let Some(doc) = &doc {
        let written = changed.iter().any(|c| Path::new(c) == Path::new(doc))
            && std::fs::symlink_metadata(place.worktree.join(doc))
                .is_ok_and(|m| m.is_file() && m.len() > 0);
        if !written {
            return Err(blocked(&format!(
                "the step submitted {doc}, but its commit has no such change: \
                 the file was not written, is empty, is as before, or is ignored by git"
            )));
        }
    }
    let outcome = step_outcome(end, None);
    if let (OutcomeResult::Scoped, Some(readme)) = (&outcome, &doc) {
        let detail = scope_detail(place, readme, &changed, repo_config);
        return Ok(proposed(outcome, ParkGate::Boundary, &detail, start));
    }
    Ok(
        match diffcheck::check(StepKind::Draft, &changed, repo_config) {
            None => outcome,
            Some((gate, detail)) => proposed(outcome, gate, &detail, start),
        },
    )
}

/// What a person is asked about a planned milestone, whose README is `readme`:
/// one answer covers all the step changed.
fn scope_detail(
    place: &Place,
    readme: &str,
    changed: &[String],
    repo_config: &RepoConfig,
) -> String {
    let mut detail = format!(
        "approve the scope in {readme}\nread it: git -C {} show {}",
        quoted(&place.repo),
        quoted(Path::new(&format!("{}:{readme}", place.branch))),
    );
    let others: Vec<&str> = changed
        .iter()
        .map(String::as_str)
        .filter(|path| *path != readme)
        .collect();
    if !others.is_empty() {
        let others = diffcheck::name_up_to_three(&others);
        detail.push_str(&format!("\nthe step also changed {others}"));
    }
    if let Some((_, crossed)) = diffcheck::check(StepKind::Scope, changed, repo_config) {
        detail.push_str(&format!("\n{crossed}"));
    }
    detail
}

/// What the architect said in the run's earlier steps. A transcript that is not
/// there or cannot be read is left out: the docs alone are enough to go on.
fn earlier_session(state: &RunState, run_dir: &Path, model: &str) -> Vec<Message> {
    let earlier = state
        .architect_steps
        .iter()
        .filter_map(|step| {
            let read = transcript_of(run_dir, step).unwrap_or_else(|e| {
                log::warn!("the architect goes on without step {step}: {e}");
                None
            });
            let mut transcript = read?;
            transcript.settle(state.outcomes.get(step)?);
            Some(transcript)
        })
        .collect();
    carried(earlier, model, SESSION_CAP)
}

/// Keeps the step's conversation, for a person and for the architect's next
/// step.
fn keep_transcript(place: &Place, transcript: &Transcript) {
    let kept =
        open_dir(place).and_then(|dir| dir.write_transcript(transcript).map_err(|e| e.to_string()));
    if let Err(e) = kept {
        log::warn!("the transcript of step {} is not kept: {e}", place.step);
    }
}

/// Keeps the executor's task list for the phase's next try.
fn keep_tasks(place: &Place, tasks: &TaskList) {
    let kept = open_dir(place).and_then(|dir| dir.write_tasks(tasks).map_err(|e| e.to_string()));
    if let Err(e) = kept {
        log::warn!("the task list of step {} is not kept: {e}", place.step);
    }
}

/// Keeps the outcome for `reconcile`. Without it a crash runs the step again.
fn keep_result(place: &Place, outcome: &OutcomeResult, cost_usd: f64) {
    let record = StepRecord {
        outcome: outcome.clone(),
        cost_usd,
    };
    let kept = open_dir(place).and_then(|dir| dir.write_result(&record).map_err(|e| e.to_string()));
    if let Err(e) = kept {
        log::warn!("the result of step {} is not kept: {e}", place.step);
    }
}
