//! The factory tools (M54 10c): `factory_status` reads; `factory_setup` and
//! `factory_start` ask a person every time, and a ghost is refused them. Every
//! refusal that needs no answer comes before the question. No tool answers a
//! park: that is the person's alone.
//! A child module of `src/daemon/executor/mod.rs`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::client::{ToolClient, with_keepalive_client};
use super::knowledge::artifact_gate::{self, Asker};
use super::{SessionCtx, ToolCallOutcome};
use crate::ai::mask_sensitive;
use crate::ai::types::FactoryCall;
use crate::config::WORKS_ON_HOST;
use crate::daemon::approval::gate::Gate;
use crate::daemon::factory::{
    Aim, StartOutcome, Startable, control, home_dir, prove, start_shown, startable,
};
use crate::daemon::state::DaemonState;
use crate::factory::projects;
use crate::factory::setup::{self, Choice, SetupPlan};
use crate::ipc::{FactoryProject, FactoryRunSummary};
use crate::util::{escape_controls, escape_line};

#[cfg(test)]
#[path = "dispatch_factory_tests.rs"]
mod tests;

/// The runs that one project's status shows, newest first.
const RUNS_SHOWN: usize = 5;

type Refused = Result<String, ToolCallOutcome>;

/// Runs one factory tool call. What it says can quote a repository or an
/// agent, so it is masked.
pub(super) async fn run<C: ToolClient>(
    call: &FactoryCall,
    id: &str,
    client: &mut C,
    ctx: SessionCtx<'_>,
    is_ghost: bool,
) -> anyhow::Result<ToolCallOutcome> {
    let Some(state) = ctx.daemon else {
        return Ok(error("the factory cannot be reached from here"));
    };
    let who = Asker {
        id,
        session_id: ctx.session_id,
        human: ctx.human,
    };
    let said = match call {
        FactoryCall::Status { project } => {
            status(state, project.as_deref(), chrono::Utc::now().timestamp()).map_err(error)
        }
        _ if is_ghost => Err(error(format!(
            "{} is not available to a Ghost Shell: only a chat, with a person to ask, sets up a \
             project or starts a run",
            call.tool_name()
        ))),
        FactoryCall::Setup {
            directory,
            new,
            name,
            preset,
        } => {
            let choice = OwnChoice {
                directory: directory.clone(),
                new: *new,
                name: name.clone(),
                preset: preset.clone(),
            };
            set_up(state, who, choice, ctx, client).await?
        }
        FactoryCall::Start {
            project,
            milestone,
            goal,
        } => {
            let aim = OwnAim {
                milestone: milestone.clone(),
                goal: goal.clone(),
            };
            start(state, who, project, aim, ctx, client).await?
        }
    };
    Ok(match said {
        Ok(text) => ToolCallOutcome::Result(shown(&text)),
        Err(outcome) => outcome,
    })
}

fn error(text: impl std::fmt::Display) -> ToolCallOutcome {
    ToolCallOutcome::Result(shown(&format!("Error: {text}")))
}

/// Masked before the control characters are made visible: one inside a secret
/// would hide it from the filter's patterns either way.
fn shown(text: &str) -> String {
    escape_controls(&mask_sensitive(text))
}

/// [`shown`], on one line of a panel: a line break in it would start another,
/// which looks like the tool's own.
fn one_line(text: &str) -> String {
    escape_line(&mask_sensitive(text))
}

// --- factory_status --------------------------------------------------------

fn status(state: &Arc<DaemonState>, word: Option<&str>, now: i64) -> Result<String, String> {
    match word.map(str::trim).filter(|word| !word.is_empty()) {
        None => Ok(overview_text(&control::overview(state)?, now)),
        Some(word) => {
            let known = projects::load(state.factory.ledger_root())?;
            let runs = match (
                control::status(state, Some(word)),
                projects::find(&known, word),
            ) {
                (Ok(runs), _) => runs,
                (Err(_), Some(project)) => return Ok(format!("{} has no run yet", project.name)),
                (Err(e), None) => return Err(e),
            };
            let mut out: Vec<String> = Vec::new();
            for run in runs.iter().take(RUNS_SHOWN) {
                out.push(run_text(state, run, now));
            }
            if runs.len() > RUNS_SHOWN {
                out.push(format!("… {} older runs", runs.len() - RUNS_SHOWN));
            }
            Ok(out.join("\n\n"))
        }
    }
}

fn overview_text(projects: &[FactoryProject], now: i64) -> String {
    if projects.is_empty() {
        return "There are no factory projects. factory_setup makes one.".to_string();
    }
    let mut out = String::new();
    for project in projects {
        let gone = match project.present {
            true => "",
            false => " (the repository is not there)",
        };
        let run = match &project.run {
            Some(run) => run_line(run, now),
            None => "no run yet".to_string(),
        };
        out.push_str(&format!(
            "{} — {}{gone}\n  {run}\n",
            project.name, project.repo
        ));
    }
    if projects.iter().any(|p| p.run.as_ref().is_some_and(waits)) {
        out.push_str(
            "factory_status with `project` shows what a parked run asks. Only the user can answer \
             it.\n",
        );
    }
    out.trim_end().to_string()
}

/// Whether the run stands still until somebody answers.
fn waits(run: &FactoryRunSummary) -> bool {
    run.park.is_some()
}

fn run_line(run: &FactoryRunSummary, now: i64) -> String {
    let mut parts = vec![format!("{} ({})", run.state_word, run.milestone)];
    if let Some(phase) = &run.phase_id {
        parts.push(phase.clone());
    }
    let since = run.since.map_or_else(String::new, |at| {
        let age = u64::try_from(now - at).unwrap_or(0);
        format!(" for {}", crate::shell::status::format_age(age))
    });
    match (&run.park_gate, &run.step) {
        (Some(gate), _) => parts.push(format!("waits at the gate {gate}{since}")),
        (None, Some(step)) => parts.push(format!("step {step}{since}")),
        (None, None) => {}
    }
    if let Some(at) = run.retry_at {
        let left = u64::try_from(at - now).unwrap_or(0);
        parts.push(format!(
            "goes on by itself in {}",
            crate::shell::status::format_age(left)
        ));
    }
    parts.push(format!("${:.2}", run.total_cost_usd));
    parts.push(format!("assists {}", run.assists));
    parts.join(" · ")
}

fn run_text(state: &Arc<DaemonState>, run: &FactoryRunSummary, now: i64) -> String {
    let mut out = format!(
        "run {}\n  repository: {}\n  branch: {}\n  {}\n",
        run.run,
        run.repo,
        run.branch,
        run_line(run, now)
    );
    for phase in control::phases(state, &run.run) {
        out.push_str(&format!(
            "  phase {}: {} ({})\n",
            phase.phase_id, phase.outcome, phase.doc
        ));
    }
    if waits(run) {
        let called = match run.project.as_str() {
            "" => &run.run,
            project => project,
        };
        out.push_str(&format!(
            "It asks:\n{}\nOnly the user can answer, with /factory answer {called} \
             approve|reject|stop [note]. Explain the question; do not answer it for them, in a \
             shell or otherwise.\n",
            run.park_detail.as_deref().unwrap_or_default()
        ));
    }
    out.trim_end().to_string()
}

// --- factory_setup ---------------------------------------------------------

struct OwnChoice {
    directory: String,
    new: bool,
    name: Option<String>,
    preset: Option<String>,
}

/// The directory a call names. A relative one would be the daemon's, which the
/// person cannot see.
fn place(directory: &str) -> Result<PathBuf, String> {
    if directory.chars().any(char::is_control) {
        return Err(format!("{directory:?} is not a name on one line"));
    }
    let path = match directory.strip_prefix("~/") {
        Some(rest) => home_dir().join(rest),
        None => PathBuf::from(directory),
    };
    match path.is_absolute() {
        true => Ok(path),
        false => Err(format!(
            "{directory:?} is relative: give an absolute path, or one that starts with ~/"
        )),
    }
}

fn plan(root: &Path, choice: &OwnChoice) -> Result<SetupPlan, String> {
    let place = place(&choice.directory)?;
    let own = Choice {
        name: choice.name.as_deref(),
        preset: choice.preset.as_deref(),
    };
    let plan = match choice.new {
        true => setup::plan_new(root, &place, own)?,
        false => setup::plan_add(root, &place, own)?,
    };
    let kept = crate::config::config_dir();
    let kept = std::fs::canonicalize(&kept).unwrap_or(kept);
    if plan.repo.starts_with(&kept) {
        return Err(format!(
            "{} is inside DaemonEye's own directory",
            plan.repo.display()
        ));
    }
    Ok(plan)
}

/// Git and the disk, off the runtime's threads.
async fn off_runtime<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|e| Err(format!("the work broke off: {e}")))
}

async fn set_up<C: ToolClient>(
    state: &Arc<DaemonState>,
    who: Asker<'_>,
    choice: OwnChoice,
    ctx: SessionCtx<'_>,
    client: &mut C,
) -> anyhow::Result<Refused> {
    let root = state.factory.ledger_root().to_path_buf();
    let at = root.clone();
    let plan = match with_keepalive_client(client, off_runtime(move || plan(&at, &choice))).await? {
        Ok(plan) => plan,
        Err(e) => return Ok(Err(error(e))),
    };
    let repo = plan.repo.display().to_string();
    let known = projects::load(&root).is_ok_and(|known| projects::of_repo(&known, &repo).is_some());
    if known && plan.is_complete() {
        return Ok(Ok(format!(
            "{repo} is set up already, as the project {}. Nothing was changed.",
            plan.name
        )));
    }
    let title = match plan.new {
        true => "New factory project",
        false => "Add factory project",
    };
    let mut call = artifact_gate::gate_call(
        who,
        "factory_setup",
        Gate::Factory,
        &plan.name,
        title,
        &plan.name,
        one_line(&repo),
    );
    call.lines = plan.render().lines().map(one_line).collect();
    if let Err(outcome) = artifact_gate::ask(&call, ctx.sessions, client).await? {
        return Ok(Err(outcome));
    }
    let new = plan.new;
    let work = off_runtime(move || setup::carry_out(&root, &plan));
    let project = match with_keepalive_client(client, work).await? {
        Ok(project) => project,
        Err(e) => return Ok(Err(error(e))),
    };
    crate::events::log_event(
        "factory_setup",
        serde_json::json!({
            "session": who.session_id.unwrap_or("-"),
            "project": project.name,
            "repo": project.repo,
            "new": new,
        }),
    );
    Ok(Ok(format!(
        "The project {} is ready in {}. factory_start with a goal, or with a milestone that is \
         committed there, starts a run.",
        project.name, project.repo
    )))
}

// --- factory_start ---------------------------------------------------------

/// [`Aim`], for the work off the runtime.
#[derive(Clone)]
struct OwnAim {
    milestone: Option<String>,
    goal: Option<String>,
}

impl OwnAim {
    fn aim(&self) -> Result<Aim<'_>, String> {
        // A model fills in every argument at times, and then with nothing.
        let given = |word: &&str| !word.trim().is_empty();
        let milestone = self.milestone.as_deref().filter(given);
        let goal = self.goal.as_deref();
        Aim::of(milestone, goal.filter(|g| milestone.is_none() || given(g)))
    }
}

/// What a start would do, and the panel that says so.
#[derive(PartialEq)]
struct Asked {
    planned: Startable,
    lines: Vec<String>,
}

/// Looks at everything that the person is asked about. Nothing is written, and
/// no model is called. The tool's own lines come first.
async fn look(state: &Arc<DaemonState>, repo: PathBuf, aim: OwnAim) -> Result<Asked, String> {
    let daemon = Arc::clone(state);
    let planned = off_runtime(move || startable(&daemon, &repo, aim.aim()?)).await?;
    let mut lines = vec![match &planned.goal {
        Some(_) => format!("milestone: {}, planned from the goal", planned.milestone),
        None => format!("milestone: {}", planned.milestone),
    }];
    for role in state.factory.roles(&planned.repo).await {
        if let Some(e) = role.error {
            return Err(format!("the {} has no usable model: {e}", role.role));
        }
        lines.push(format!("{}: {}", role.role, role.model));
    }
    if planned.on_host {
        lines.push(format!("no sandbox: {WORKS_ON_HOST}"));
    }
    lines.push(match state.config.current().factory.cost_cap() {
        Some(cap) => format!("cost: up to ${cap:.2}, then it asks"),
        None => "cost: no cap (factory.cost_cap_usd is 0)".to_string(),
    });
    let mut lines: Vec<String> = lines.iter().map(|line| one_line(line)).collect();
    if let Some(goal) = &planned.goal {
        lines.push("goal:".to_string());
        lines.extend(
            setup::barred(&mask_sensitive(goal))
                .lines()
                .map(str::to_string),
        );
    }
    Ok(Asked { planned, lines })
}

/// Starts what was asked about. When any of it is not so any more, nothing
/// starts: the yes was for what the panel showed.
async fn start_asked(
    state: &Arc<DaemonState>,
    asked: &Asked,
    aim: &OwnAim,
) -> Result<StartOutcome, String> {
    prove(state, &asked.planned.repo).await?;
    let now = look(state, asked.planned.repo.clone(), aim.clone()).await?;
    if now != *asked {
        let place = one_line(&now.planned.repo.display().to_string());
        let mut new: Vec<&str> = (now.lines.iter())
            .filter(|line| !asked.lines.contains(line))
            .map(String::as_str)
            .collect();
        if new.is_empty() {
            new.push(&place);
        }
        return Err(format!(
            "something has changed since the question, so no run was started. It is now: {}",
            new.join("; ")
        ));
    }
    start_shown(state, &asked.planned, aim.aim()?)
}

async fn start<C: ToolClient>(
    state: &Arc<DaemonState>,
    who: Asker<'_>,
    project: &str,
    aim: OwnAim,
    ctx: SessionCtx<'_>,
    client: &mut C,
) -> anyhow::Result<Refused> {
    if let Err(e) = aim.aim() {
        return Ok(Err(error(e)));
    }
    let repo = match control::repo_called(state, project) {
        Ok(repo) => repo,
        Err(e) => return Ok(Err(error(e))),
    };
    let asked = match with_keepalive_client(client, look(state, repo, aim.clone())).await? {
        Ok(asked) => asked,
        Err(e) => return Ok(Err(error(e))),
    };
    let project = one_line(project);
    let mut call = artifact_gate::gate_call(
        who,
        "factory_start",
        Gate::Factory,
        &project,
        "Start factory run",
        &project,
        one_line(&asked.planned.repo.display().to_string()),
    );
    call.lines = asked.lines.clone();
    if let Err(outcome) = artifact_gate::ask(&call, ctx.sessions, client).await? {
        return Ok(Err(outcome));
    }
    let started = with_keepalive_client(client, start_asked(state, &asked, &aim)).await?;
    Ok(match started {
        Ok(StartOutcome::Running(run)) => Ok(format!(
            "The run {} has started. The chat is told when it stops for the user, so do not wait \
             for it. factory_status shows how it stands.",
            run.as_str()
        )),
        Ok(StartOutcome::Queued(run)) => Ok(format!(
            "The run {} is queued: it starts when another run stops. The chat is told when it \
             stops for the user.",
            run.as_str()
        )),
        Err(e) => Err(error(e)),
    })
}
