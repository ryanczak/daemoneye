//! `daemoneye factory`: `new` and `add` set a project up here, after asking;
//! the other subcommands ask the daemon.

use std::path::Path;

use clap::Subcommand;

use super::factory_log::run_log;
use super::factory_overview::render_overview;
use super::factory_page::render_page;
use super::factory_results::run_results;
use super::factory_run::{
    Front, answer_word, project_or_repo, render_keys, render_runs, started_text,
};
use crate::cli::commands::skill::{confirm, stdin_is_terminal};
use crate::factory::setup::{self, Choice, SetupPlan};
use crate::ipc::{Request, Response};
use crate::util::escape_controls;

use super::ipc_client::request_once;

/// What `new` and `add` both take.
#[derive(clap::Args)]
pub struct SetupArgs {
    /// The toolchain: rust, go, python, typescript or custom. `add` reads it
    /// from the repository when omitted; `new` takes rust
    #[arg(long, value_name = "NAME")]
    preset: Option<String>,
    /// The project's name; the directory's when omitted
    #[arg(long, value_name = "NAME")]
    name: Option<String>,
    /// Start a run from this goal once the project is set up
    #[arg(long, value_name = "TEXT")]
    goal: Option<String>,
    /// Write without asking
    #[arg(long)]
    yes: bool,
}

/// The `daemoneye factory` subcommands.
#[derive(Subcommand)]
pub enum FactoryCommands {
    /// Make a new project: a git repository with everything a run needs.
    New {
        /// The directory to make, or an empty one
        directory: String,
        #[command(flatten)]
        setup: SetupArgs,
    },
    /// Make an existing git repository a project: adds what a run needs and is
    /// missing, and overwrites nothing.
    #[command(alias = "init")]
    Add {
        /// The repository: a directory holding `.git`
        repo: String,
        #[command(flatten)]
        setup: SetupArgs,
    },
    /// Start a factory run in `<project>`, for a milestone or from a goal.
    Start {
        /// The project's name, or the path to a repository
        #[arg(value_name = "PROJECT")]
        repo: String,
        /// The milestone to drive, e.g. `M2`, `M2-chat` or its path in the
        /// repository
        milestone: Option<String>,
        /// What you want: the architect plans a milestone from it, and you
        /// approve its scope before any work starts
        #[arg(long, value_name = "TEXT", conflicts_with = "milestone")]
        goal: Option<String>,
    },
    /// Try each role's model with one small call, as a start does.
    Check {
        /// The project or repository whose `rexymcp.toml` names the executor's model,
        /// when `[factory.roles] executor_model` does not
        #[arg(value_name = "PROJECT")]
        repo: Option<String>,
    },
    /// Show every project by what it needs; with a name, that project's runs.
    Status {
        /// A project's name or a run's id
        #[arg(value_name = "PROJECT")]
        run: Option<String>,
    },
    /// Show one project's page: what it asks with the evidence and what each
    /// answer does, its phases, history and cost.
    Show {
        /// A project's name or a run's id
        #[arg(value_name = "PROJECT")]
        project: String,
    },
    /// Show what the model of a step said and did, and follow it while it works.
    Log {
        /// A project's name or a run's id
        #[arg(value_name = "PROJECT")]
        project: String,
        /// A step such as p01-dispatch-1; the newest when omitted
        #[arg(value_name = "STEP")]
        step: Option<String>,
        /// Long texts and the calls' arguments in full
        #[arg(long)]
        full: bool,
    },
    /// Show how the executor's models did: quality, failures, time, cost and size.
    Results {
        /// A project's name or a run's id; every run when omitted
        #[arg(value_name = "PROJECT")]
        project: Option<String>,
        /// Only the phases of models whose name holds this
        #[arg(long, value_name = "TEXT")]
        model: Option<String>,
    },
    /// Answer a parked run's open gate.
    Answer {
        /// The project's name or the parked run's id
        #[arg(value_name = "PROJECT")]
        run: String,
        /// `approve`, `reject` or `stop`
        answer: String,
        /// The park id the run's status line names (defaults to the open one)
        #[arg(long, value_name = "ID")]
        park: Option<String>,
        /// A note for the run's ledger
        #[arg(long, value_name = "TEXT")]
        note: Option<String>,
    },
    /// Stop a factory run.
    Stop {
        /// The project's name or the run's id
        #[arg(value_name = "PROJECT")]
        run: String,
    },
}

/// `daemoneye factory <cmd>` — dispatch.
pub async fn run_factory(cmd: FactoryCommands) -> anyhow::Result<()> {
    match cmd {
        FactoryCommands::New { directory, setup } => {
            run_setup(setup::plan_new, Path::new(&directory), &setup).await
        }
        FactoryCommands::Add { repo, setup } => {
            run_setup(setup::plan_add, Path::new(&repo), &setup).await
        }
        FactoryCommands::Start {
            repo,
            milestone,
            goal,
        } => run_start(&repo, milestone, goal).await,
        FactoryCommands::Check { repo } => run_check(repo.as_deref()).await,
        FactoryCommands::Status { run } => run_status(run.as_deref()).await,
        FactoryCommands::Show { project } => run_show(project).await,
        FactoryCommands::Log {
            project,
            step,
            full,
        } => run_log(&project, step.as_deref(), full).await,
        FactoryCommands::Results { project, model } => {
            run_results(project.as_deref(), model.as_deref())
        }
        FactoryCommands::Answer {
            run,
            answer,
            park,
            note,
        } => run_answer(&run, &answer, park.as_deref(), note.as_deref()).await,
        FactoryCommands::Stop { run } => run_stop(&run).await,
    }
}

/// One IPC request, printed; a daemon that cannot be reached prints the same
/// line `daemoneye mcp list` prints. `sub` names the subcommand in the
/// refusal line.
async fn factory_request<F>(sub: &str, request: Request, text: F) -> anyhow::Result<()>
where
    F: FnOnce(Response) -> Option<String>,
{
    match request_once(request).await {
        Ok(Response::Error(message)) => {
            eprintln!("factory {sub} refused: {message}");
            std::process::exit(1);
        }
        Ok(response) => {
            let kind = response.kind();
            match text(response) {
                Some(out) => print!("{out}"),
                None => {
                    eprintln!("unexpected reply from daemon ({kind})");
                    std::process::exit(1);
                }
            }
        }
        Err(_) => {
            eprintln!("daemon not running — start it with `daemoneye daemon`");
            std::process::exit(1);
        }
    }
    Ok(())
}

/// `daemoneye factory start <repo> <milestone>`, or with a goal.
async fn run_start(
    repo: &str,
    milestone: Option<String>,
    goal: Option<String>,
) -> anyhow::Result<()> {
    let milestone = milestone.unwrap_or_default();
    if milestone.trim().is_empty() && goal.is_none() {
        anyhow::bail!("name a milestone, or say what you want with --goal \"<text>\"");
    }
    let repo = project_or_repo(repo).map_err(|m| anyhow::anyhow!("{m}"))?;
    factory_request(
        "start",
        Request::FactoryStart {
            repo,
            milestone,
            goal,
        },
        |response| match response {
            Response::FactoryStarted { run, queued, note } => {
                Some(format!("{}\n", started_text(&run, queued, note)))
            }
            _ => None,
        },
    )
    .await
}

/// `daemoneye factory check [repo]`. It exits with 1 when a role fails.
async fn run_check(repo: Option<&str>) -> anyhow::Result<()> {
    let repo = repo.map(project_or_repo).transpose();
    let repo = repo.map_err(|m| anyhow::anyhow!("{m}"))?;
    let mut failed = false;
    let request = Request::FactoryCheck { repo };
    factory_request("check", request, |response| match response {
        Response::FactoryKeys { probes } => {
            failed = probes.iter().any(|p| p.error.is_some());
            Some(render_keys(&probes))
        }
        _ => None,
    })
    .await?;
    if failed {
        std::process::exit(1);
    }
    Ok(())
}

/// `daemoneye factory status [run]`.
async fn run_status(run: Option<&str>) -> anyhow::Result<()> {
    if run.is_none() {
        let now = chrono::Utc::now().timestamp();
        return factory_request("status", Request::FactoryProjects, |response| {
            let Response::FactoryProjects { projects } = response else {
                return None;
            };
            Some(render_overview(&projects, now, Front::Cli))
        })
        .await;
    }
    factory_request(
        "status",
        Request::FactoryStatus {
            run: run.map(str::to_string),
        },
        |response| match response {
            Response::FactoryRuns { runs } => Some(render_runs(&runs, Front::Cli)),
            _ => None,
        },
    )
    .await
}

/// `daemoneye factory show <project>`.
async fn run_show(project: String) -> anyhow::Result<()> {
    let now = chrono::Utc::now().timestamp();
    factory_request(
        "show",
        Request::FactoryView { project },
        |response| match response {
            Response::FactoryView { view } => {
                Some(render_page(&view, now, &chrono::Local, Front::Cli, None))
            }
            _ => None,
        },
    )
    .await
}

/// `daemoneye factory answer <run> <answer> [--park <id>] [--note <text>]`.
async fn run_answer(
    run: &str,
    answer: &str,
    park: Option<&str>,
    note: Option<&str>,
) -> anyhow::Result<()> {
    let word = answer_word(answer).map_err(|m| anyhow::anyhow!("{m}"))?;
    factory_request(
        "answer",
        Request::FactoryAnswer {
            run: run.to_string(),
            park: park.map(str::to_string),
            answer: word.to_string(),
            note: note.map(str::to_string),
        },
        |response| match response {
            Response::FactoryDone { message } => Some(format!("{message}\n")),
            _ => None,
        },
    )
    .await
}

/// `daemoneye factory stop <run>`.
async fn run_stop(run: &str) -> anyhow::Result<()> {
    factory_request(
        "stop",
        Request::FactoryStop {
            run: run.to_string(),
        },
        |response| match response {
            Response::FactoryDone { message } => Some(format!("{message}\n")),
            _ => None,
        },
    )
    .await
}

/// `daemoneye factory new` and `add`: the plan, the question, the work, and
/// the start of a run when a goal was given.
async fn run_setup(
    plan: impl Fn(&Path, &Path, Choice) -> Result<SetupPlan, String>,
    place: &Path,
    args: &SetupArgs,
) -> anyhow::Result<()> {
    let refused = |e: String| anyhow::anyhow!("factory setup refused: {}", escape_controls(&e));
    let root = crate::factory::factory_root();
    let choice = Choice {
        name: args.name.as_deref(),
        preset: args.preset.as_deref(),
    };
    let plan = plan(&root, place, choice).map_err(refused)?;
    print!("{}", escape_controls(&plan.render()));
    if !args.yes && !plan.is_complete() {
        if !stdin_is_terminal() {
            anyhow::bail!("nothing written: off a terminal, --yes is needed");
        }
        if !confirm("Go ahead? [y/N]") {
            println!("Nothing written.");
            return Ok(());
        }
    }
    let project = setup::carry_out(&root, &plan)
        .map_err(|e| anyhow::anyhow!("factory setup failed: {}", escape_controls(&e)))?;
    if args.goal.is_some() {
        println!("The project {} is ready", project.name);
        return run_start(&project.name, None, args.goal.clone()).await;
    }
    println!(
        "The project {} is ready: `daemoneye factory start {} --goal \"<what you want>\"` \
         starts a run, and so does a milestone's name in place of the goal",
        project.name, project.name
    );
    Ok(())
}
