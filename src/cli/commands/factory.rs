//! `daemoneye factory init <repo> [--preset <name>] [--yes]` — proposes a
//! repo's `.daemoneye/factory.toml`, asks before writing, then writes it.
//! The first `daemoneye factory` subcommand; `start`, `status`, `answer`
//! and `stop` arrive beside it in phase 06.

use std::path::{Path, PathBuf};

use clap::Subcommand;

use super::factory_overview::render_overview;
use super::factory_run::{Front, answer_word, project_or_repo, render_keys, render_runs};
use crate::cli::commands::skill::{confirm, stdin_is_terminal};
use crate::config::{
    RepoPreset, detect_preset, generate_factory_toml, import_rexymcp_toml, resolve_factory_repo,
};
use crate::factory::projects;
use crate::ipc::{Request, Response};

use super::ipc_client::request_once;

/// The `daemoneye factory` subcommands.
#[derive(Subcommand)]
pub enum FactoryCommands {
    /// Propose and write `<repo>/.daemoneye/factory.toml`.
    Init {
        /// The repository to initialise: a directory holding `.git`
        repo: String,
        /// The toolchain preset, one of rust, go, python, typescript,
        /// custom; detected from the repo's marker file when omitted
        #[arg(long, value_name = "NAME")]
        preset: Option<String>,
        /// The project's name; the directory's when omitted
        #[arg(long, value_name = "NAME")]
        name: Option<String>,
        /// Write without asking
        #[arg(long)]
        yes: bool,
    },
    /// Start a factory run for `<milestone>` in `<project>`.
    Start {
        /// The project's name, or the path to a repository
        #[arg(value_name = "PROJECT")]
        repo: String,
        /// The milestone to drive, e.g. `M2`, `M2-chat` or its path in the
        /// repository
        milestone: String,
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

/// A refusal: the message the caller prints before a non-zero exit.
pub(crate) type Refusal = Vec<String>;

/// `daemoneye factory <cmd>` — dispatch.
pub async fn run_factory(cmd: FactoryCommands) -> anyhow::Result<()> {
    match cmd {
        FactoryCommands::Init {
            repo,
            preset,
            name,
            yes,
        } => run_init(&repo, preset.as_deref(), name.as_deref(), yes),
        FactoryCommands::Start { repo, milestone } => run_start(&repo, &milestone).await,
        FactoryCommands::Check { repo } => run_check(repo.as_deref()).await,
        FactoryCommands::Status { run } => run_status(run.as_deref()).await,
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

/// `daemoneye factory start <repo> <milestone>`.
async fn run_start(repo: &str, milestone: &str) -> anyhow::Result<()> {
    let repo = project_or_repo(repo).map_err(|m| anyhow::anyhow!("{m}"))?;
    factory_request(
        "start",
        Request::FactoryStart {
            repo,
            milestone: milestone.to_string(),
        },
        |response| match response {
            Response::FactoryStarted { run, queued: true } => {
                Some(format!("queued {run} (waits for a free slot)\n"))
            }
            Response::FactoryStarted { run, queued: false } => Some(format!("started {run}\n")),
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

/// `daemoneye factory init <repo> [--preset <name>] [--name <name>] [--yes]`.
fn run_init(repo: &str, preset: Option<&str>, name: Option<&str>, yes: bool) -> anyhow::Result<()> {
    let root = crate::factory::factory_root();
    let project = projects::load(&root)
        .and_then(|known| projects::project_for(&known, Path::new(repo), name))
        .map_err(|e| anyhow::anyhow!("factory init refused: {e}"))?;
    let new_project_id = uuid::Uuid::new_v4().to_string();
    let plan = match plan_init(Path::new(repo), preset, &new_project_id) {
        Ok(plan) => plan,
        Err(refusal) => {
            for line in refusal {
                eprintln!("{line}");
            }
            anyhow::bail!("factory init refused");
        }
    };
    print!("{}", plan.render());
    println!("Project name: {}", project.name);
    if !yes {
        if !stdin_is_terminal() {
            eprintln!(
                "refusing to write off a terminal without --yes; pass --yes to skip the question"
            );
            anyhow::bail!("factory init refused");
        }
        if !confirm(&format!("Write {}? [y/N]", plan.path.display())) {
            println!("Nothing written.");
            return Ok(());
        }
    }
    match commit_init(&plan) {
        Ok(()) => println!("Wrote {}", plan.path.display()),
        Err(refusal) => {
            for line in refusal {
                eprintln!("{line}");
            }
            anyhow::bail!("factory init refused");
        }
    }
    let project = projects::register(&root, Path::new(repo), name)
        .map_err(|e| anyhow::anyhow!("the project is not registered: {e}"))?;
    println!("Registered the project {}", project.name);
    Ok(())
}

/// The plan `factory init` proposes: the target path, the file text and the
/// missing workflow docs, rendered for the approval prompt.
#[derive(Debug)]
pub(crate) struct InitPlan {
    /// The file `commit_init` writes.
    pub path: PathBuf,
    /// The proposed `factory.toml` text.
    pub text: String,
    /// The workflow docs the resolved docs root is missing; a later step
    /// seeds them, `init` does not create them.
    pub missing_docs: Vec<String>,
}

impl InitPlan {
    /// The prompt text: the target path, the proposed file and the
    /// missing-docs note.
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("target: {}\n", self.path.display()));
        out.push_str(&self.text);
        if self.missing_docs.is_empty() {
            out.push_str("workflow docs: all present\n");
        } else {
            out.push_str(
                "workflow docs missing (a later step seeds them; init does not create them):\n",
            );
            for doc in &self.missing_docs {
                out.push_str(&format!("  {doc}\n"));
            }
        }
        out
    }
}

/// Steps 1 to 7: validate the repo, refuse an overwrite, import any
/// `rexymcp.toml`, pick the preset, generate the text, resolve it and name
/// the missing workflow docs. No prompt, no write.
pub(crate) fn plan_init(
    repo: &Path,
    preset: Option<&str>,
    new_project_id: &str,
) -> Result<InitPlan, Refusal> {
    if !repo.join(".git").exists() {
        return Err(vec![format!("{}: not a git repository", repo.display())]);
    }
    let target = repo.join(".daemoneye").join("factory.toml");
    if target.exists() {
        return Err(vec![format!(
            "{} already exists — refusing to overwrite it",
            target.display()
        )]);
    }
    let imported = import_steps(repo)?;
    let chosen = choose_preset(repo, preset)?;
    let project_id = imported
        .as_ref()
        .and_then(|i| i.project_id.clone())
        .unwrap_or_else(|| new_project_id.to_string());
    let commands = imported.as_ref().and_then(|i| i.commands.clone());
    let text = generate_factory_toml(chosen, commands.as_ref(), Some(&project_id))?;
    let resolved = resolve_factory_repo(&text).map_err(|msgs| {
        let mut out = vec!["the proposed factory.toml does not resolve:".to_string()];
        out.extend(msgs);
        out
    })?;
    let missing_docs = missing_workflow_docs(repo, &resolved.docs_root);
    Ok(InitPlan {
        path: target,
        text,
        missing_docs,
    })
}

/// Step 3: the `rexymcp.toml` import, when the repo has one. A parse error
/// refuses.
fn import_steps(repo: &Path) -> Result<Option<crate::config::RexymcpImport>, Refusal> {
    let path = repo.join("rexymcp.toml");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(None);
    };
    import_rexymcp_toml(&text).map(Some)
}

/// Step 4: the preset — explicit `--preset` wins, else detection; either
/// may refuse.
fn choose_preset(repo: &Path, preset: Option<&str>) -> Result<RepoPreset, Refusal> {
    match preset {
        Some(name) => match name {
            "rust" => Ok(RepoPreset::Rust),
            "go" => Ok(RepoPreset::Go),
            "python" => Ok(RepoPreset::Python),
            "typescript" => Ok(RepoPreset::TypeScript),
            "custom" => Ok(RepoPreset::Custom),
            other => Err(vec![format!(
                "unknown preset `{other}` — one of rust, go, python, typescript, custom"
            )]),
        },
        None => detect_preset(repo).ok_or_else(|| {
            vec![format!(
                "{}: no toolchain detected — one of Cargo.toml, go.mod, \
                 pyproject.toml, package.json is needed, or pass --preset",
                repo.display()
            )]
        }),
    }
}

/// Step 7's note: the workflow docs missing under the resolved docs root.
fn missing_workflow_docs(repo: &Path, docs_root: &str) -> Vec<String> {
    let root = repo.join(docs_root);
    ["STANDARDS.md", "WORKFLOW.md", "NEXT.md", "milestones"]
        .iter()
        .filter(|name| !root.join(name).exists())
        .map(|name| root.join(name).to_string_lossy().into_owned())
        .collect()
}

/// Step 9: create `<repo>/.daemoneye/` and write the file atomically.
pub(crate) fn commit_init(plan: &InitPlan) -> Result<(), Refusal> {
    let dir = plan
        .path
        .parent()
        .ok_or_else(|| vec![format!("{} has no parent directory", plan.path.display())])?;
    std::fs::create_dir_all(dir).map_err(|e| vec![format!("{}: {e}", dir.display())])?;
    crate::config::atomic_write(&plan.path, &plan.text)
        .map_err(|e| vec![format!("{}: {e}", plan.path.display())])
}

#[cfg(test)]
#[path = "factory_tests.rs"]
mod tests;
