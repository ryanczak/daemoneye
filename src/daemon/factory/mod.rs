//! The factory's run registry: starts runs, drives them as tokio tasks,
//! resumes the eligible ones at startup, and stops every live run on
//! shutdown. A run parks, finishes or fails onto the notice bus.

pub mod notices;
pub mod runner;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::bus::Notice;
use crate::daemon::state::DaemonState;
use crate::factory::driver::{DriveControl, DriveEnd, RunFacts, StepRunner, drive, start_run_at};
use crate::factory::state::{Limits, RunState, fold};
use crate::factory::workspace::{create_run_worktree, remove_worktree, run_worktree_path};
use crate::factory::{RunId, factory_root, ledger_path, read_ledger};
use crate::util::UnpoisonExt;

/// One live run's controls. The task handle is kept so the run's task
/// lives as long as its entry.
struct LiveRun {
    ctl: Arc<DriveControl>,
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
}

impl Default for FactoryRuns {
    fn default() -> Self {
        Self::new(factory_root(), Arc::new(runner::UnavailableRunner))
    }
}

impl FactoryRuns {
    /// A registry over `root`, driving steps through `runner`.
    pub fn new(root: PathBuf, runner: Arc<dyn StepRunner + Send + Sync>) -> Self {
        FactoryRuns {
            root,
            runner,
            live: Mutex::new(BTreeMap::new()),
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

    /// Whether a run id is live.
    pub fn is_live(&self, run: &str) -> bool {
        self.live.lock().unwrap_or_log().contains_key(run)
    }

    /// How many runs are live.
    pub fn live_count(&self) -> usize {
        self.live.lock().unwrap_or_log().len()
    }

    /// Sets every live run's stop flag. The shutdown path calls this before
    /// the MCP shutdown; a step in flight is not awaited, the next startup
    /// reconciles it.
    pub fn stop_all(&self) {
        for run in self.live.lock().unwrap_or_log().values() {
            run.ctl.stop();
        }
    }

    /// Every run in the root whose ledger reads and folds, with its state.
    /// A directory whose ledger cannot be read or folded is skipped and
    /// logged at `warn`; a missing root holds no runs.
    fn scan(&self) -> Vec<(RunId, RunState)> {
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

/// Starts a run for `milestone` in `repo`. Each refusal writes nothing.
pub fn start(
    state: &Arc<DaemonState>,
    repo: &Path,
    milestone: &str,
) -> Result<StartOutcome, String> {
    let config = state.config.current();
    crate::config::load_factory_repo(repo).map_err(|errors| errors.join("; "))?;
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
    let readme = repo.join(relative).join("README.md");
    if !readme.is_file() {
        return Err(format!("the milestone has no README: {}", readme.display()));
    }
    let canonical = std::fs::canonicalize(repo)
        .map_err(|e| format!("cannot resolve {}: {e}", repo.display()))?;
    let repo_text = canonical.to_string_lossy().into_owned();
    let runs = &state.factory;
    if let Some((run, _)) = runs
        .scan()
        .into_iter()
        .find(|(_, s)| !s.finished && s.facts.as_ref().is_some_and(|f| f.repo == repo_text))
    {
        return Err(format!(
            "{} already has an unfinished run: {}",
            canonical.display(),
            run.as_str()
        ));
    }
    let base = git_head(&canonical)?;
    let now = chrono::Utc::now();
    let suffix = uuid::Uuid::new_v4().simple().to_string()[..4].to_string();
    let run = RunId::new(now, &suffix);
    let branch = format!("factory/{}", run.as_str());
    let workspace_root = config.factory.workspace_root_against(&home_dir());
    let worktree = run_worktree_path(&workspace_root, &canonical, run.as_str());
    create_run_worktree(&canonical, &worktree, &branch, &base)?;
    let facts = RunFacts {
        repo: repo_text,
        milestone: milestone.to_string(),
        branch,
        base_sha: base,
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

/// Spawns one run's drive task. The task parks, finishes or fails onto the
/// bus, removes itself from the live map, then calls [`resume_eligible`].
/// The live lock is held across the spawn, so the task cannot remove its
/// entry before it is inserted.
fn spawn(state: &Arc<DaemonState>, run: RunId) {
    let runs = &state.factory;
    let path = ledger_path(&runs.root, &run);
    let factory = &state.config.current().factory;
    let limits = Limits {
        max_assists: u32::try_from(factory.max_assists).unwrap_or(u32::MAX),
        cost_cap_usd: factory.cost_cap_usd,
    };
    let runner = Arc::clone(&runs.runner);
    let ctl = Arc::new(DriveControl::new(chrono::Utc::now));
    let key = run.as_str().to_string();
    let task_state = Arc::clone(state);
    let task_ctl = Arc::clone(&ctl);
    let task_key = key.clone();
    let mut live = runs.live.lock().unwrap_or_log();
    if live.contains_key(&key) {
        return;
    }
    let task = tokio::spawn(async move {
        let end = drive(&path, &limits, runner.as_ref(), &task_ctl).await;
        let notice = match end {
            Err(e) => Some(notices::error_notice(&task_key, &e)),
            Ok(DriveEnd::Parked { park, gate }) => {
                let detail = open_park_detail(&path).unwrap_or_default();
                Some(notices::park_notice(&task_key, &park, gate, &detail))
            }
            Ok(DriveEnd::Finished(reason)) => Some(notices::finished_notice(&task_key, reason)),
            Ok(DriveEnd::Stopped) => None,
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
        resume_eligible(&task_state);
    });
    live.insert(key, LiveRun { ctl, _task: task });
}

/// Publishes a notice; callers hold no registry lock.
fn publish(state: &DaemonState, notice: Notice) {
    state.bus.publish(notice);
}

/// The detail of a ledger's open park, `None` when it has none.
fn open_park_detail(path: &Path) -> Option<String> {
    let records = read_ledger(path).ok()?;
    fold(&records).ok()?.open_park.map(|p| p.detail)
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

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
