//! The factory's run registry: starts runs, drives them as tokio tasks,
//! resumes the eligible ones at startup, and stops every live run on
//! shutdown. A run parks, finishes or fails onto the notice bus.

pub mod cache;
pub mod control;
mod counts;
pub mod executor_box;
pub mod notices;
pub mod pool;
pub mod role_runner;
pub mod runner;
pub mod sandbox;
#[cfg(test)]
pub(crate) mod sandbox_fake;
pub mod work_box;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use crate::bus::Notice;
use crate::config::ConfigHandle;
use crate::cost::spend::SpendLedger;
use crate::daemon::executor::ghost_sandbox::SandboxState;
use crate::daemon::state::DaemonState;
use crate::factory::driver::{DriveControl, DriveEnd, RunFacts, StepRunner, drive, start_run_at};
use crate::factory::ledger::{FinishReason, LedgerRecord, append};
use crate::factory::projects;
use crate::factory::roles::tidy_path;
use crate::factory::scope::{milestone_name, tidy_goal};
use crate::factory::state::{Limits, RunState, auto_resume_delay, fold};
use crate::factory::workspace::{create_run_worktree, remove_worktree, run_worktree_path};
use crate::factory::{RunId, factory_root, ledger_path, read_ledger};
use crate::util::UnpoisonExt;

/// One live run's controls. The task handle is kept so the run's task
/// lives as long as its entry. `finish_on_stop` marks a person's stop:
/// the task then appends `run_finished`, so a restart never resumes the
/// run; a shutdown stop leaves it off, so the run stays resumable.
pub(crate) struct LiveRun {
    pub ctl: Arc<DriveControl>,
    pub finish_on_stop: Arc<AtomicBool>,
    _task: tokio::task::JoinHandle<()>,
}

/// How a `start` ended: the run task is live, or the run waits for a slot.
#[derive(Debug, Clone, PartialEq)]
pub enum StartOutcome {
    Running(RunId),
    Queued(RunId),
}

/// Every live run, the runner that drives them, and where the ledgers live.
pub struct FactoryRuns {
    root: PathBuf,
    runner: Arc<dyn StepRunner + Send + Sync>,
    live: Mutex<BTreeMap<String, LiveRun>>,
    /// Held from a start's last check to its record, so a repository never
    /// gets two runs.
    starting: Mutex<()>,
    /// Set by [`FactoryRuns::stop_all`]: the daemon is shutting down, so no
    /// run starts or resumes in this process again.
    shutting_down: AtomicBool,
    seen: counts::Seen,
}

impl Default for FactoryRuns {
    fn default() -> Self {
        Self::new(factory_root(), Arc::new(runner::UnavailableRunner))
    }
}

impl FactoryRuns {
    /// The daemon's registry, which runs the role steps for real.
    pub fn for_daemon(
        config: Arc<ConfigHandle>,
        spend: Arc<SpendLedger>,
        sandboxes: Arc<SandboxState>,
    ) -> Self {
        let root = factory_root();
        let checks = Arc::new(pool::RunSandboxes::new(sandboxes));
        let runner = role_runner::RoleRunner::new(root.clone(), config, spend, home_dir(), checks);
        Self::new(root, Arc::new(runner))
    }

    /// A registry over `root`, driving steps through `runner`.
    pub fn new(root: PathBuf, runner: Arc<dyn StepRunner + Send + Sync>) -> Self {
        FactoryRuns {
            root,
            runner,
            live: Mutex::new(BTreeMap::new()),
            starting: Mutex::new(()),
            shutting_down: AtomicBool::new(false),
            seen: counts::Seen::default(),
        }
    }

    /// The test seam: replace the ledger root and the runner.
    #[cfg(test)]
    pub fn replace(&mut self, root: PathBuf, runner: Arc<dyn StepRunner + Send + Sync>) {
        self.root = root;
        self.runner = runner;
    }

    /// Where the ledgers live.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Each role's model. See [`StepRunner::roles`].
    pub async fn roles(&self, repo: &Path) -> Vec<crate::ipc::FactoryKeyProbe> {
        self.runner.roles(repo).await
    }

    /// Tries each role's model. See [`StepRunner::probe`].
    pub async fn probe(&self, repo: Option<&Path>) -> Vec<crate::ipc::FactoryKeyProbe> {
        self.runner.probe(repo).await
    }

    /// The name of a run's project.
    fn project_of(&self, run: &str) -> Option<String> {
        let run = RunId::parse(run).ok()?;
        let records = read_ledger(&ledger_path(&self.root, &run)).ok()?;
        let LedgerRecord::RunStarted { repo, .. } = records.first()? else {
            return None;
        };
        let projects = projects::load(&self.root).ok()?;
        projects::of_repo(&projects, repo).map(|p| p.name.clone())
    }

    /// Whether a run id is live.
    pub fn is_live(&self, run: &str) -> bool {
        self.live.lock().unwrap_or_log().contains_key(run)
    }

    /// What a live run's step waits for. See [`StepRunner::waits`].
    pub fn waits(&self, run: &str) -> Option<&'static str> {
        self.is_live(run).then(|| self.runner.waits(run)).flatten()
    }

    /// How many runs are live.
    pub fn live_count(&self) -> usize {
        self.live.lock().unwrap_or_log().len()
    }

    /// Sets every live run's stop flag. The shutdown path calls this before
    /// the MCP shutdown; a step in flight is not awaited, the next startup
    /// reconciles it. The *finish on stop* flag stays off, so each run is
    /// resumable at the next startup.
    pub fn stop_all(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        for run in self.live.lock().unwrap_or_log().values() {
            run.ctl.stop();
        }
    }

    /// A person's stop: sets the run's stop flag and its *finish on stop*
    /// flag, so the task appends `run_finished` when the drive returns
    /// `Stopped` and a restart never resumes the run. Returns `false` when
    /// the run is not live.
    pub fn stop_run(&self, run: &str) -> bool {
        let mut live = self.live.lock().unwrap_or_log();
        match live.get_mut(run) {
            None => false,
            Some(entry) => {
                entry.finish_on_stop.store(true, Ordering::SeqCst);
                entry.ctl.stop();
                self.runner.stopping(run, true);
                true
            }
        }
    }

    /// The ledger root, for the control functions.
    pub(crate) fn ledger_root(&self) -> &Path {
        &self.root
    }

    /// Whether the daemon is shutting down: no run starts or resumes.
    pub fn shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst)
    }

    /// The live map's lock, for the control functions' rechecks. The guard
    /// must not be held across an `await`.
    pub(crate) fn live_lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, LiveRun>> {
        self.live.lock().unwrap_or_log()
    }

    /// Every run in the root whose ledger reads and folds, with its state.
    /// A directory whose ledger cannot be read or folded is skipped and
    /// logged at `warn`; a missing root holds no runs.
    pub(crate) fn scan(&self) -> Vec<(RunId, RunState)> {
        let entries = match std::fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
            Err(e) => {
                log::warn!("cannot read {}: {e}", self.root.display());
                return Vec::new();
            }
        };
        let mut runs = Vec::new();
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let Ok(run) = RunId::parse(&name) else {
                continue;
            };
            let ledger = ledger_path(&self.root, &run);
            let folded = read_ledger(&ledger)
                .map_err(|e| e.to_string())
                .and_then(|records| fold(&records));
            match folded {
                Ok(state) => runs.push((run, state)),
                Err(e) => log::warn!("factory ledger {} skipped: {e}", ledger.display()),
            }
        }
        runs.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        runs
    }
}

/// [`start`], once each role's model has answered a small call. The cheap
/// refusals come first, and once more after the calls.
pub async fn start_proven(
    state: &Arc<DaemonState>,
    repo: &Path,
    aim: Aim<'_>,
) -> Result<StartOutcome, String> {
    startable(state, repo, aim)?;
    prove(state, repo).await?;
    start(state, repo, aim)
}

/// Tries each role's model with one small call.
pub async fn prove(state: &Arc<DaemonState>, repo: &Path) -> Result<(), String> {
    let probes = state.factory.probe(Some(repo)).await;
    let failed: Vec<String> = probes
        .iter()
        .filter_map(|p| Some(format!("{} ({}): {}", p.role, p.model, p.error.as_ref()?)))
        .collect();
    if !failed.is_empty() {
        return Err(format!(
            "a role's model cannot be used, so no run was started: {}",
            failed.join("; ")
        ));
    }
    Ok(())
}

/// The milestone a person calls `word`: its path in the repository, its
/// directory's name, or that name's part before the first `-`.
fn milestone_called(repo: &Path, docs_root: &str, word: &str) -> Result<String, String> {
    let has_readme = |path: &str| repo.join(path).join("README.md").is_file();
    if has_readme(word) || word.is_empty() || word.contains('/') {
        return Ok(word.to_string());
    }
    let all = format!("{docs_root}/milestones");
    let whole = format!("{all}/{word}");
    if has_readme(&whole) {
        return Ok(whole);
    }
    let mut found: Vec<String> = std::fs::read_dir(repo.join(&all))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.split('-').next() == Some(word))
        .map(|name| format!("{all}/{name}"))
        .filter(|path| has_readme(path))
        .collect();
    found.sort();
    match found.as_slice() {
        [] => Ok(word.to_string()),
        [one] => Ok(one.clone()),
        many => Err(format!(
            "the milestone {word:?} can be any of {}",
            many.iter()
                .map(|path| format!("{path:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// What a run starts from.
#[derive(Debug, Clone, Copy)]
pub enum Aim<'a> {
    /// A milestone that is there, as a person calls it.
    Milestone(&'a str),
    /// A goal the architect makes a milestone from.
    Goal(&'a str),
}

impl<'a> From<&'a str> for Aim<'a> {
    fn from(milestone: &'a str) -> Aim<'a> {
        Aim::Milestone(milestone)
    }
}

impl<'a> Aim<'a> {
    /// The one of the two that is given.
    pub fn of(milestone: Option<&'a str>, goal: Option<&'a str>) -> Result<Aim<'a>, String> {
        match (milestone.filter(|word| !word.is_empty()), goal) {
            (Some(milestone), None) => Ok(Aim::Milestone(milestone)),
            (None, Some(goal)) => Ok(Aim::Goal(goal)),
            (None, None) => Err(
                "a run starts from a milestone or a goal: name one, or say what \
                                 you want with --goal \"<text>\""
                    .to_string(),
            ),
            _ => Err("a run starts from a milestone or a goal, not both".to_string()),
        }
    }
}

/// The path of the milestone called `word`, which must be in the newest commit.
fn milestone_at(repo: &Path, docs_root: &str, word: &str) -> Result<String, String> {
    let named = milestone_called(repo, docs_root, word)?;
    let milestone = named.as_str();
    let relative = Path::new(milestone);
    if relative.is_absolute()
        || relative
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(format!(
            "the milestone {milestone:?} must be a path inside the repo, with no `..`"
        ));
    }
    // It stands in the architect's brief as the driver's own words.
    if milestone
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return Err(format!(
            "the milestone {milestone:?} must be a name on one line"
        ));
    }
    let readme = repo.join(relative).join("README.md");
    if !readme.is_file() {
        return Err(format!("the milestone has no README: {}", readme.display()));
    }
    let named = format!("{}/README.md", tidy_path(milestone));
    if !in_newest_commit(repo, &named)? {
        return Err(format!(
            "{named} is not in the newest commit, which is what a run works from: commit it first"
        ));
    }
    match tidy_path(milestone) {
        path if path.is_empty() || path == "." => {
            Err("the repository itself is no milestone: name one in it".to_string())
        }
        path => Ok(path),
    }
}

/// The path of a new milestone for `goal`. Its number is after those in the
/// checkout and those of the repository's runs, which can be on a branch still.
fn milestone_for(repo: &Path, docs_root: &str, goal: &str, runs: &[(RunId, RunState)]) -> String {
    let all = format!("{docs_root}/milestones");
    let there = std::fs::read_dir(repo.join(&all))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok());
    let repo_text = repo.to_string_lossy();
    let planned = runs
        .iter()
        .filter_map(|(_, state)| state.facts.as_ref())
        .filter(|facts| facts.repo == repo_text)
        .filter_map(|facts| Some(facts.milestone.rsplit('/').next()?.to_string()));
    let taken: Vec<String> = there.chain(planned).collect();
    tidy_path(&format!("{all}/{}", milestone_name(goal, &taken)))
}

/// What a run that can start works on.
#[derive(Debug, Clone, PartialEq)]
pub struct Startable {
    /// The repository's real path.
    pub repo: PathBuf,
    /// The milestone's path in it.
    pub milestone: String,
    pub goal: Option<String>,
    /// Whether the code is written with no sandbox, on this host.
    pub on_host: bool,
}

/// What a start would work on, or why there can be none. Nothing is written.
pub fn startable(state: &Arc<DaemonState>, repo: &Path, aim: Aim<'_>) -> Result<Startable, String> {
    let on_host = crate::config::code_is_written_on_host(&state.config.current())?;
    let layout = crate::config::load_factory_repo(repo).map_err(|errors| errors.join("; "))?;
    let known = match aim {
        Aim::Milestone(word) => (milestone_at(repo, &layout.docs_root, word)?, None),
        Aim::Goal(goal) => (String::new(), Some(tidy_goal(goal)?)),
    };
    let canonical = std::fs::canonicalize(repo)
        .map_err(|e| format!("cannot resolve {}: {e}", repo.display()))?;
    let repo_text = canonical.to_string_lossy().into_owned();
    let runs = state.factory.scan();
    if let Some((run, _)) = runs
        .iter()
        .find(|(_, s)| !s.finished && s.facts.as_ref().is_some_and(|f| f.repo == repo_text))
    {
        return Err(format!(
            "{} already has an unfinished run: {}",
            canonical.display(),
            run.as_str()
        ));
    }
    let (milestone, goal) = match known {
        (_, Some(goal)) => {
            let milestone = milestone_for(&canonical, &layout.docs_root, &goal, &runs);
            (milestone, Some(goal))
        }
        known => known,
    };
    Ok(Startable {
        repo: canonical,
        milestone,
        goal,
        on_host,
    })
}

/// Starts a run for `aim` in `repo`, which becomes a project if it is
/// none. Each refusal writes nothing, except that a repository stays a project
/// when its worktree or its ledger cannot be made.
pub fn start<'a>(
    state: &Arc<DaemonState>,
    repo: &Path,
    aim: impl Into<Aim<'a>>,
) -> Result<StartOutcome, String> {
    let _starting = state.factory.starting.lock().unwrap_or_log();
    start_alone(state, repo, aim.into(), None)
}

/// [`start`] of what a person was shown, and of nothing else.
pub fn start_shown(
    state: &Arc<DaemonState>,
    shown: &Startable,
    aim: Aim<'_>,
) -> Result<StartOutcome, String> {
    let _starting = state.factory.starting.lock().unwrap_or_log();
    start_alone(state, &shown.repo, aim, Some(shown))
}

/// [`start`], by the holder of the `starting` lock.
fn start_alone(
    state: &Arc<DaemonState>,
    repo: &Path,
    aim: Aim<'_>,
    shown: Option<&Startable>,
) -> Result<StartOutcome, String> {
    let found = startable(state, repo, aim)?;
    if shown.is_some_and(|shown| *shown != found) {
        return Err("what the run would work on has changed since the question".to_string());
    }
    let Startable {
        repo: canonical,
        milestone,
        goal,
        ..
    } = found;
    let repo_text = canonical.to_string_lossy().into_owned();
    let config = state.config.current();
    let runs = &state.factory;
    let base = git_head(&canonical)?;
    projects::register(&runs.root, &canonical, None)?;
    let now = chrono::Utc::now();
    let suffix = uuid::Uuid::new_v4().simple().to_string()[..4].to_string();
    let run = RunId::new(now, &suffix);
    let branch = format!("factory/{}", run.as_str());
    let workspace_root = config.factory.workspace_root_against(&home_dir());
    let worktree = run_worktree_path(&workspace_root, &canonical, run.as_str());
    create_run_worktree(&canonical, &worktree, &branch, &base)?;
    let facts = RunFacts {
        repo: repo_text,
        milestone,
        branch,
        base_sha: base,
        goal,
    };
    if let Err(e) = start_run_at(&runs.root, &facts, now, &suffix) {
        let _ = remove_worktree(&canonical, &worktree);
        return Err(e);
    }
    publish(state, notices::started_notice(run.as_str(), &facts));
    if runs.live_count() >= config.factory.max_concurrent_runs {
        return Ok(StartOutcome::Queued(run));
    }
    spawn(state, run.clone());
    Ok(StartOutcome::Running(run))
}

/// Starts every run that is neither parked nor finished and not live,
/// oldest first, until `max_concurrent_runs` runs are live. Called at
/// daemon startup and after each run task ends.
pub fn resume_eligible(state: &Arc<DaemonState>) {
    let max = state.config.current().factory.max_concurrent_runs;
    let runs = &state.factory;
    for (run, folded) in runs.scan() {
        if folded.finished || folded.open_park.is_some() || runs.is_live(run.as_str()) {
            continue;
        }
        if runs.live_count() >= max {
            break;
        }
        spawn(state, run);
    }
}

fn limits(factory: &crate::config::FactoryConfig) -> Limits {
    Limits {
        max_assists: u32::try_from(factory.max_assists).unwrap_or(u32::MAX),
        cost_cap_usd: factory.cost_cap(),
    }
}

/// Spawns one run's drive task. The task parks, finishes or fails onto the
/// bus, removes itself from the live map, then calls [`resume_eligible`].
/// The live lock is held across the spawn, so the task cannot remove its
/// entry before it is inserted.
fn spawn(state: &Arc<DaemonState>, run: RunId) {
    let runs = &state.factory;
    let path = ledger_path(&runs.root, &run);
    let limits = limits(&state.config.current().factory);
    let runner = Arc::clone(&runs.runner);
    let ctl = Arc::new(DriveControl::new(chrono::Utc::now));
    let key = run.as_str().to_string();
    let task_state = Arc::clone(state);
    let task_ctl = Arc::clone(&ctl);
    let task_key = key.clone();
    let finish_on_stop = Arc::new(AtomicBool::new(false));
    let task_finish = Arc::clone(&finish_on_stop);
    let mut live = runs.live.lock().unwrap_or_log();
    // A run never starts while the daemon shuts down: a task ending under
    // `stop_all` must not resume its own run or a queued one.
    if live.contains_key(&key) || runs.shutting_down.load(Ordering::SeqCst) {
        return;
    }
    // A stop that came too late for the last drive is not for this one.
    runner.stopping(&key, false);
    let task = tokio::spawn(async move {
        let end = drive(&path, &limits, runner.as_ref(), &task_ctl).await;
        runner.release(&task_key).await;
        let mut arm = None;
        let notice =
            match end {
                Err(e) => Some(notices::error_notice(&task_key, &e)),
                Ok(DriveEnd::Parked { park, gate }) => {
                    let folded = match read_ledger(&path).and_then(|r| fold(&r)) {
                        Ok(folded) => Some(folded),
                        Err(e) => {
                            log::warn!("parked run {task_key}: no self-resume armed: {e}");
                            None
                        }
                    };
                    let open = folded.as_ref().and_then(|s| s.open_park.as_ref());
                    let detail = open.map_or_else(String::new, |p| p.detail.clone());
                    let delay = folded.as_ref().and_then(auto_resume_delay);
                    // Only the streak's first park reaches the chat; a later
                    // one is an informational retry notice.
                    let notice =
                        match (folded.as_ref(), delay.as_ref()) {
                            (Some(s), Some(d)) if s.auto_resumes > 0 => Some(
                                notices::retry_notice(&task_key, &park, gate, &detail, d.as_secs()),
                            ),
                            _ => Some(notices::park_notice(&task_key, &park, gate, &detail)),
                        };
                    if let (Some(d), Some(since)) = (delay, open.map(|p| p.since)) {
                        arm = Some((park.clone(), since, d));
                    }
                    notice
                }
                Ok(DriveEnd::Finished(reason)) => Some(notices::finished_notice(&task_key, reason)),
                Ok(DriveEnd::Stopped) => {
                    // A person's stop finishes the run, so a restart never
                    // resumes it; a shutdown stop leaves the ledger untouched.
                    if task_finish.load(Ordering::SeqCst) {
                        if let Err(e) = append(
                            &path,
                            &LedgerRecord::RunFinished {
                                ts: chrono::Utc::now(),
                                reason: FinishReason::Stopped,
                            },
                        ) {
                            log::warn!("cannot append run_finished to {}: {e}", path.display());
                            None
                        } else {
                            Some(notices::finished_notice(&task_key, FinishReason::Stopped))
                        }
                    } else {
                        None
                    }
                }
            };
        task_state
            .factory
            .live
            .lock()
            .unwrap_or_log()
            .remove(&task_key);
        if let Some(notice) = notice {
            publish(&task_state, notice);
        }
        if let Some((park, since, delay)) = arm {
            arm_resume_timer(&task_state, task_key, park, since, delay);
        }
        resume_eligible(&task_state);
    });
    live.insert(
        key,
        LiveRun {
            ctl,
            finish_on_stop,
            _task: task,
        },
    );
}

/// Publishes a run's notice under its project's name; callers hold no
/// registry lock.
fn publish(state: &DaemonState, notice: Notice) {
    let notice = match state.factory.project_of(&notice.source_id) {
        Some(project) => notices::for_project(notice, &project),
        None => notice,
    };
    state.bus.publish(notice);
}

/// Arms the self-resume timer for one parked run: at `since + delay` the
/// timer re-folds the ledger and, when the same park is still open and the
/// daemon is not shutting down, appends `resumed` and starts the run again.
fn arm_resume_timer(
    state: &Arc<DaemonState>,
    run: String,
    park: String,
    since: chrono::DateTime<chrono::Utc>,
    delay: std::time::Duration,
) {
    let state = Arc::clone(state);
    tokio::spawn(async move {
        let wake = since
            .signed_duration_since(chrono::Utc::now())
            .to_std()
            .unwrap_or_default()
            + delay;
        tokio::time::sleep(wake).await;
        fire_resume_timer(&state, &run, &park);
    });
}

/// The timer's body: fold the ledger again, and resume only when the same
/// park is still open. A person's answer or stop closes the park (or
/// replaces it with another id), and either wins over the timer.
fn fire_resume_timer(state: &Arc<DaemonState>, run: &str, park: &str) {
    let runs = &state.factory;
    if runs.shutting_down() || runs.is_live(run) {
        return;
    }
    let id = match RunId::parse(run) {
        Ok(id) => id,
        Err(_) => return,
    };
    let path = ledger_path(runs.ledger_root(), &id);
    let records = match read_ledger(&path) {
        Ok(records) => records,
        Err(e) => {
            log::warn!("run {run}: self-resume skipped: {e}");
            return;
        }
    };
    let folded = match fold(&records) {
        Ok(folded) => folded,
        Err(e) => {
            log::warn!(
                "run {run}: self-resume skipped, ledger {} does not fold: {e}",
                path.display()
            );
            return;
        }
    };
    match folded.open_park {
        Some(open) if open.park == park && auto_resume_delay(&folded).is_some() => {}
        _ => return,
    }
    if let Err(e) = append(
        &path,
        &LedgerRecord::Resumed {
            ts: chrono::Utc::now(),
            park: park.to_string(),
        },
    ) {
        log::warn!(
            "run {run}: self-resume skipped, cannot append resumed to {}: {e}",
            path.display()
        );
        return;
    }
    resume_eligible(state);
}

/// Arms a timer for every parked run whose delay is `Some`, at `park ts +
/// delay`. A time already past fires at once. Startup calls it right after
/// `resume_eligible`.
pub fn arm_parked(state: &Arc<DaemonState>) {
    for (id, folded) in state.factory.scan() {
        if let (Some(open), Some(delay)) = (&folded.open_park, auto_resume_delay(&folded)) {
            arm_resume_timer(
                state,
                id.as_str().to_string(),
                open.park.clone(),
                open.since,
                delay,
            );
        }
    }
}

fn git_head(repo: &Path) -> Result<String, String> {
    let out = crate::process::bounded_output_with(
        std::process::Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["rev-parse", "HEAD"])
            .env("GIT_TERMINAL_PROMPT", "0"),
        std::time::Duration::from_secs(30),
    )
    .map_err(|e| format!("cannot run git in {}: {e}", repo.display()))?;
    if !out.status.success() {
        return Err(format!(
            "git rev-parse HEAD failed in {}: {}",
            repo.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn in_newest_commit(repo: &Path, path: &str) -> Result<bool, String> {
    let out = crate::process::bounded_output_with(
        std::process::Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["cat-file", "-e", &format!("HEAD:./{path}")])
            // A fetch would run what the repository's own configuration names.
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_TERMINAL_PROMPT", "0"),
        std::time::Duration::from_secs(30),
    )
    .map_err(|e| format!("cannot run git in {}: {e}", repo.display()))?;
    Ok(out.status.success())
}

pub(in crate::daemon) fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

#[cfg(test)]
pub(crate) mod test_support {
    /// A git helper and a repo factory shared by the registry and control
    /// tests (06a and 06b).
    use std::path::{Path, PathBuf};

    pub(in crate::daemon) fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// A repo with one commit, a factory.toml and `milestones/M1/README.md`.
    pub(crate) fn repo(parent: &Path, name: &str, with_config: bool) -> PathBuf {
        let repo = parent.join(name);
        std::fs::create_dir_all(repo.join("milestones/M1")).expect("mkdir");
        std::fs::write(repo.join("milestones/M1/README.md"), "# M1\n").expect("readme");
        if with_config {
            std::fs::create_dir_all(repo.join(".daemoneye")).expect("mkdir");
            std::fs::write(
                repo.join(".daemoneye/factory.toml"),
                "preset = \"custom\"\n\n[gates]\nformat = \"true\"\nbuild = \"true\"\nlint = \"true\"\ntest = \"true\"\n",
            )
            .expect("factory.toml");
        }
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "first"]);
        repo
    }
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "resume_tests.rs"]
mod resume_tests;
