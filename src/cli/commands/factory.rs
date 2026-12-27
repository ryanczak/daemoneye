//! `daemoneye factory init <repo> [--preset <name>] [--yes]` — proposes a
//! repo's `.daemoneye/factory.toml`, asks before writing, then writes it.
//! The first `daemoneye factory` subcommand; `start`, `status`, `answer`
//! and `stop` arrive beside it in phase 06.

use std::path::{Path, PathBuf};

use clap::Subcommand;

use crate::cli::commands::skill::{confirm, stdin_is_terminal};
use crate::config::{
    RepoPreset, detect_preset, generate_factory_toml, import_rexymcp_toml, resolve_factory_repo,
};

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
        /// Write without asking
        #[arg(long)]
        yes: bool,
    },
}

/// A refusal: the message the caller prints before a non-zero exit.
pub(crate) type Refusal = Vec<String>;

/// `daemoneye factory <cmd>` — dispatch.
pub fn run_factory(cmd: FactoryCommands) -> anyhow::Result<()> {
    match cmd {
        FactoryCommands::Init { repo, preset, yes } => run_init(&repo, preset.as_deref(), yes),
    }
}

/// `daemoneye factory init <repo> [--preset <name>] [--yes]`.
fn run_init(repo: &str, preset: Option<&str>, yes: bool) -> anyhow::Result<()> {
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
