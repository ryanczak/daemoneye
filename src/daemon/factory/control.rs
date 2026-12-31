//! Run control: `status`, `answer` and `stop`, the three controls a person
//! uses on a factory run. Each takes the daemon state, refuses what it
//! cannot do with an `Err(String)` naming what failed, and writes nothing
//! on a refusal.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{FactoryRuns, home_dir, notices, publish, resume_eligible};
use crate::ai::mask_sensitive;
use crate::daemon::state::DaemonState;
use crate::factory::at_work::at_work;
use crate::factory::evidence::evidence;
use crate::factory::ledger::{AnswerKind, FinishReason, LedgerRecord, append, ledger_path};
use crate::factory::projects::{self, Project};
use crate::factory::roles::PhaseLine;
use crate::factory::run_facts::phase_lines;
use crate::factory::state::{RunState, auto_resume_delay};
use crate::factory::view;
use crate::factory::workspace::run_worktree_path;
use crate::factory::{RunId, StepKind};
use crate::ipc::{FactoryAsk, FactoryProject, FactoryRunSummary, FactoryView};

/// One summary per run whose ledger reads and folds (the registry's scan),
/// newest first. With `Some(word)`, only the run of that id or the runs of
/// the project of that name; a word that is neither is refused.
pub fn status(
    state: &Arc<DaemonState>,
    word: Option<&str>,
) -> Result<Vec<FactoryRunSummary>, String> {
    let factory = &state.factory;
    let projects = projects::load(factory.ledger_root())?;
    let mut scanned = factory.scan();
    scanned.reverse();
    let is_run = word.is_some_and(|w| scanned.iter().any(|(id, _)| id.as_str() == w));
    let repo = match word {
        Some(word) if !is_run => {
            let project = projects::find(&projects, word).ok_or_else(|| unknown(word))?;
            Some(project.repo.as_str())
        }
        _ => None,
    };
    let summaries: Vec<FactoryRunSummary> = scanned
        .iter()
        .filter(|(id, _)| !is_run || word == Some(id.as_str()))
        .filter(|(_, folded)| repo.is_none_or(|repo| repo_of(folded) == repo))
        .map(|(id, folded)| summary(factory, &projects, id, folded))
        .collect();
    match word {
        Some(word) if summaries.is_empty() => Err(format!("the project {word} has no run yet")),
        _ => Ok(summaries),
    }
}

/// Every project by name, each with its unfinished run or else its newest.
/// A repository that is not registered goes by its newest run's id, which
/// does for a name.
pub fn overview(state: &Arc<DaemonState>) -> Result<Vec<FactoryProject>, String> {
    let factory = &state.factory;
    let mut projects = projects::load(factory.ledger_root())?;
    let mut scanned = factory.scan();
    scanned.reverse();
    for (run, folded) in &scanned {
        let repo = repo_of(folded);
        if !repo.is_empty() && projects::of_repo(&projects, repo).is_none() {
            projects.push(Project {
                name: run.as_str().to_string(),
                repo: repo.to_string(),
                added: folded.started.unwrap_or_default(),
            });
        }
    }
    projects.sort_by(|a, b| a.name.cmp(&b.name));
    let shown = projects.iter().map(|project| {
        let own = || scanned.iter().filter(|(_, s)| repo_of(s) == project.repo);
        let run = own().find(|(_, s)| !s.finished).or_else(|| own().next());
        FactoryProject {
            name: project.name.clone(),
            repo: project.repo.clone(),
            present: Path::new(&project.repo).is_dir(),
            run: run.map(|(id, folded)| summary(factory, &projects, id, folded)),
        }
    });
    Ok(shown.collect())
}

/// How many steps and other runs a page has at most: an answer to a client is
/// one bounded message.
const MOST_STEPS: usize = 200;
const MOST_OTHERS: usize = 20;

/// The page of the project of that name, with its run as [`overview`] shows
/// it; or of that very run, by its id.
pub fn view(state: &Arc<DaemonState>, word: &str) -> Result<FactoryView, String> {
    let factory = &state.factory;
    let mut runs = status(state, None)?;
    let mut projects = overview(state)?;
    let named = |p: &FactoryProject| p.name.eq_ignore_ascii_case(word);
    let project = match projects.iter().position(named) {
        Some(at) => projects.swap_remove(at),
        None => {
            let run = runs.iter().find(|run| run.run == word);
            let run = run.ok_or_else(|| unknown(word))?.clone();
            let mut own = projects.into_iter();
            let own = own
                .find(|p| p.repo == run.repo)
                .ok_or_else(|| unknown(word))?;
            FactoryProject {
                run: Some(run),
                ..own
            }
        }
    };
    let Some(run) = project.run.as_ref().map(|run| run.run.clone()) else {
        return Ok(FactoryView {
            project,
            goal: None,
            worktree: None,
            phases: Vec::new(),
            history: Vec::new(),
            ask: None,
            others: Vec::new(),
        });
    };
    let records = ledger_records(factory, &run)?;
    let folded = crate::factory::state::fold(&records)?;
    let limits = super::limits(&state.config.current().factory);
    let dir = factory.ledger_root().join(&run);
    let undone = crate::factory::step_dir::read_undone(&dir)
        .inspect_err(|e| log::warn!("run {run}: cannot tell which changes are undone: {e}"))
        .ok();
    let effect = |answer| view::effect(&records, &limits, undone.as_ref(), answer);
    // A live run has its answer already.
    let ask = match (factory.is_live(&run), effect(AnswerKind::Approve)) {
        (false, Some(approve)) => {
            let said = super::role_runner::escalate::executor_words(&folded, folded.phase, &dir);
            Some(FactoryAsk {
                evidence: evidence(&folded, said),
                approve,
                reject: effect(AnswerKind::Reject).unwrap_or_default(),
                stop: effect(AnswerKind::Stop).unwrap_or_default(),
            })
        }
        _ => None,
    };
    let mut history = view::history(&records);
    let worktree = worktree_of(state, &project.repo, &run);
    let first = history.len().saturating_sub(MOST_STEPS);
    history.drain(..first);
    // A person's own words, which may hold what they have masked elsewhere.
    for step in &mut history {
        step.end = step.end.take().map(|end| mask_sensitive(&end));
    }
    runs.retain(|other| other.repo == project.repo && other.run != run);
    runs.truncate(MOST_OTHERS);
    Ok(FactoryView {
        goal: folded
            .facts
            .as_ref()
            .and_then(|facts| facts.goal.as_deref())
            .map(mask_sensitive),
        worktree,
        phases: view::phases(&records, &folded),
        history,
        ask,
        others: runs,
        project,
    })
}

/// The run's worktree, while it is there.
fn worktree_of(state: &DaemonState, repo: &str, run: &str) -> Option<String> {
    let config = state.config.current();
    let root = config.factory.workspace_root_against(&home_dir());
    let path = run_worktree_path(&root, Path::new(repo), run);
    path.is_dir().then(|| path.display().to_string())
}

fn repo_of(folded: &RunState) -> &str {
    folded.facts.as_ref().map_or("", |f| f.repo.as_str())
}

fn unknown(word: &str) -> String {
    format!("no factory run or project {word:?} exists")
}

/// The run a person means by `word`: a run's id, or the project whose
/// unfinished run it is.
fn run_called(state: &Arc<DaemonState>, word: &str) -> Result<String, String> {
    let factory = &state.factory;
    let root = factory.ledger_root();
    if RunId::parse(word).is_ok_and(|id| ledger_path(root, &id).is_file()) {
        return Ok(word.to_string());
    }
    let projects = projects::load(root)?;
    let project = projects::find(&projects, word).ok_or_else(|| unknown(word))?;
    let open = |(_, s): &(RunId, RunState)| !s.finished && repo_of(s) == project.repo;
    let found = factory.scan().into_iter().find(open);
    found
        .map(|(id, _)| id.as_str().to_string())
        .ok_or_else(|| format!("the project {} has no unfinished run", project.name))
}

/// The phases of a run so far. None when its ledger does not read.
pub fn phases(state: &Arc<DaemonState>, run: &str) -> Vec<PhaseLine> {
    let records = ledger_records(&state.factory, run).unwrap_or_default();
    let folded = crate::factory::state::fold(&records);
    folded.map_or_else(|_| Vec::new(), |folded| phase_lines(&folded))
}

/// The repository a person means by `word`: a project's name or an absolute
/// path. A relative path would be the daemon's.
pub fn repo_called(state: &Arc<DaemonState>, word: &str) -> Result<PathBuf, String> {
    if Path::new(word).is_absolute() {
        return Ok(PathBuf::from(word));
    }
    let projects = projects::load(state.factory.ledger_root())?;
    projects::find(&projects, word)
        .map(|p| PathBuf::from(&p.repo))
        .ok_or_else(|| format!("{word:?} is neither a factory project nor an absolute path"))
}

fn step_word(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Scope => "scope",
        StepKind::Draft => "draft",
        StepKind::Dispatch => "dispatch",
        StepKind::Gates => "gates",
        StepKind::Review => "review",
        StepKind::Escalate => "escalate",
        StepKind::Takeover => "takeover",
    }
}

fn summary(
    factory: &FactoryRuns,
    projects: &[Project],
    run: &RunId,
    folded: &RunState,
) -> FactoryRunSummary {
    let facts = folded.facts.as_ref();
    let state_word = if factory.is_live(run.as_str()) {
        "running"
    } else if folded.finished {
        "finished"
    } else if folded.open_park.is_some() {
        "parked"
    } else {
        "queued"
    };
    let (park, park_gate, park_detail) = match &folded.open_park {
        None => (None, None, None),
        Some(p) => {
            let gate = serde_json::to_value(p.gate)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string));
            (Some(p.park.clone()), gate, Some(p.detail.clone()))
        }
    };
    let open_step = folded.open_step.as_ref();
    let since = match &folded.open_park {
        Some(park) => Some(park.since),
        None => open_step.and(folded.step_started),
    };
    let retry_at = auto_resume_delay(folded)
        .and_then(|delay| Some(since?.timestamp() + i64::try_from(delay.as_secs()).ok()?));
    FactoryRunSummary {
        run: run.as_str().to_string(),
        repo: facts.map_or_else(String::new, |f| f.repo.clone()),
        milestone: facts.map_or_else(String::new, |f| f.milestone.clone()),
        branch: facts.map_or_else(String::new, |f| f.branch.clone()),
        state_word: state_word.to_string(),
        phase: folded.phase,
        phase_id: folded.phase_id.clone(),
        total_cost_usd: folded.total_cost,
        assists: folded.assists,
        park,
        park_gate,
        park_detail,
        project: projects::of_repo(projects, repo_of(folded))
            .map_or_else(String::new, |p| p.name.clone()),
        step: open_step.map(|s| step_word(s.kind).to_string()),
        since: since.map(|at| at.timestamp()),
        retry_at,
        waits_for: factory.waits(run.as_str()).map(str::to_string),
        at_work: open_step.and_then(|step| {
            let steps = factory.ledger_root().join(run.as_str()).join("steps");
            at_work(&steps.join(&step.step))
        }),
    }
}

/// Answers a run's open park: appends `Answered`, then resumes the run if
/// the answer redrives it. A refusal writes nothing.
pub fn answer(
    state: &Arc<DaemonState>,
    run: &str,
    park: Option<&str>,
    answer_kind: AnswerKind,
    note: Option<String>,
) -> Result<String, String> {
    let factory = &state.factory;
    let run = run_called(state, run)?;
    let run = run.as_str();
    let records = ledger_records(factory, run)?;
    let folded = crate::factory::state::fold(&records)?;
    if factory.is_live(run) {
        return Err(format!("run {run} is live; wait for it to park"));
    }
    let open = folded
        .open_park
        .as_ref()
        .ok_or_else(|| format!("run {run} has no open park"))?;
    if let Some(named) = park
        && named != open.park
    {
        return Err(format!(
            "park {named:?} is not run {run}'s open park ({})",
            open.park
        ));
    }
    let note = note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    if note.as_ref().is_some_and(|n| n.chars().count() > 2000) {
        return Err("the note is over 2000 characters".to_string());
    }
    let id = RunId::parse(run)?;
    append(
        &ledger_path(factory.ledger_root(), &id),
        &LedgerRecord::Answered {
            ts: chrono::Utc::now(),
            park: open.park.clone(),
            answer: answer_kind,
            note,
        },
    )
    .map_err(|e| format!("cannot append the answer: {e}"))?;
    resume_eligible(state);
    let verb = match answer_kind {
        AnswerKind::Approve => "approved",
        AnswerKind::Reject => "rejected",
        AnswerKind::Stop => "stopped",
    };
    let then = match answer_kind {
        AnswerKind::Stop => "ends".to_string(),
        _ => format!("is {}", waiting_word(state, run)),
    };
    Ok(format!(
        "park {} of run {run} {verb}; the run {then}",
        open.park
    ))
}

/// Stops a run. A live run stops in its step, which keeps what it wrote; a parked run's
/// park is answered with `Stop`; a queued run finishes at once. A person's
/// stop finishes the run, so a restart never resumes it.
pub fn stop(state: &Arc<DaemonState>, run: &str) -> Result<String, String> {
    let factory = &state.factory;
    let run = run_called(state, run)?;
    let run = run.as_str();
    let records = ledger_records(factory, run)?;
    let folded = crate::factory::state::fold(&records)?;
    if folded.finished {
        return Err(format!("run {run} is already finished"));
    }
    if factory.is_live(run) {
        if !factory.stop_run(run) {
            return Err(format!("run {run} just left the live set; try again"));
        }
        return Ok(format!(
            "run {run} stops now and will not resume; what an executor or a takeover wrote so far is \
             kept on the run's branch. A gate that runs goes to its end first"
        ));
    }
    if let Some(open) = folded.open_park {
        return answer(state, run, Some(&open.park), AnswerKind::Stop, None);
    }
    // A queued run: under the live lock, recheck it is not live, then write
    // the finish. The lock also keeps a concurrent resume from driving the
    // run between the recheck and the write.
    let id = RunId::parse(run)?;
    let path = ledger_path(factory.ledger_root(), &id);
    let wrote = {
        let live = factory.live_lock();
        if live.contains_key(run) {
            false
        } else {
            match append(
                &path,
                &LedgerRecord::RunFinished {
                    ts: chrono::Utc::now(),
                    reason: FinishReason::Stopped,
                },
            ) {
                Ok(()) => true,
                Err(e) => {
                    log::warn!("cannot append run_finished to {}: {e}", path.display());
                    false
                }
            }
        }
    };
    if !wrote {
        return Err(format!("run {run} just went live; try again"));
    }
    publish(state, notices::finished_notice(run, FinishReason::Stopped));
    Ok(format!(
        "run {run} is finished; it will not resume at the next startup"
    ))
}

fn waiting_word(state: &Arc<DaemonState>, run: &str) -> &'static str {
    if state.factory.is_live(run) {
        "running"
    } else {
        "queued"
    }
}

/// The run's ledger records, refused when the run is unknown.
fn ledger_records(factory: &FactoryRuns, run: &str) -> Result<Vec<LedgerRecord>, String> {
    let id = RunId::parse(run)?;
    crate::factory::read_ledger(&ledger_path(factory.ledger_root(), &id))
        .map_err(|e| format!("no factory run {run:?} exists ({e})"))
}

#[cfg(test)]
#[path = "control_tests.rs"]
mod tests;
