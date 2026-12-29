//! Setting up a project: a new repository, or what an existing one lacks. The
//! plan is made and shown first; nothing is written before it is carried out.

use std::io::Write;
use std::path::{Path, PathBuf};

use super::git_cmd::{base_git, bounded, nul_names, run};
use super::projects::{self, Project};
use super::roles::tidy_path;
use crate::config::{
    RepoPreset, detect_preset, generate_factory_toml, import_rexymcp_toml, load_factory_repo,
    resolve_factory_repo,
};

#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;

const CONFIG: &str = ".daemoneye/factory.toml";
const MESSAGE: &str = "chore: set up the DaemonEye factory";
const STANDARDS: &str = include_str!("../../assets/factory/STANDARDS.md");
const WORKFLOW: &str = include_str!("../../assets/factory/WORKFLOW.md");
const NEXT: &str = include_str!("../../assets/factory/NEXT.md");

/// What a person chose for a setup.
#[derive(Debug, Clone, Copy, Default)]
pub struct Choice<'a> {
    pub name: Option<&'a str>,
    pub preset: Option<&'a str>,
}

/// A setup that can be carried out.
#[derive(Debug)]
pub struct SetupPlan {
    pub repo: PathBuf,
    pub name: String,
    /// Whether the repository itself is made.
    pub new: bool,
    /// The files to be written, each with its text.
    files: Vec<(String, String)>,
    /// The files to be committed: a run works from the newest commit.
    commit: Vec<String>,
}

impl SetupPlan {
    /// The plan in words, as a person is asked about it.
    pub fn render(&self) -> String {
        let place = match self.new {
            true => "new repository",
            false => "repository",
        };
        let mut out = format!("{place}: {}\nproject: {}\n", self.repo.display(), self.name);
        match self.files.iter().find(|(path, _)| path == CONFIG) {
            Some((_, text)) => out.push_str(&format!("\n{text}\n")),
            None => out.push_str(&format!("{CONFIG} is there and is kept\n")),
        }
        let written: Vec<&str> = self.files.iter().map(|(path, _)| path.as_str()).collect();
        out.push_str(&listed("writes", &written));
        let commit: Vec<&str> = self.commit.iter().map(String::as_str).collect();
        out.push_str(&listed("commits", &commit));
        out
    }

    /// Whether carrying it out changes nothing in the repository.
    pub fn is_complete(&self) -> bool {
        self.files.is_empty() && self.commit.is_empty()
    }
}

fn listed(what: &str, paths: &[&str]) -> String {
    match paths {
        [] => format!("{what}: nothing\n"),
        paths => format!("{what}: {}\n", paths.join(", ")),
    }
}

/// The plan for a new project in `directory`, which is not there or is empty.
pub fn plan_new(root: &Path, directory: &Path, choice: Choice) -> Result<SetupPlan, String> {
    let repo = new_place(directory)?;
    let known = projects::load(root)?;
    let project = projects::project_at(&known, &repo, choice.name)?;
    let preset = match choice.preset {
        None => RepoPreset::Rust,
        Some(name) => preset_called(name)?,
    };
    let ignored = match preset {
        RepoPreset::Rust => "/target/\n",
        RepoPreset::Go => "/bin/\n",
        RepoPreset::Python => "__pycache__/\n.venv/\n.pytest_cache/\n.ruff_cache/\n",
        RepoPreset::TypeScript => "node_modules/\n/dist/\n",
        RepoPreset::Custom => {
            return Err("a new project has no gates for `custom`: name a toolchain".to_string());
        }
    };
    let text = config_text(preset, None, None)?;
    let mut files = vec![
        (CONFIG.to_string(), text.clone()),
        (".gitignore".to_string(), ignored.to_string()),
    ];
    files.extend(docs(&docs_root(&text)?));
    Ok(SetupPlan {
        repo,
        name: project.name,
        new: true,
        commit: files.iter().map(|(path, _)| path.clone()).collect(),
        files,
    })
}

/// The plan for an existing repository: only what it lacks.
pub fn plan_add(root: &Path, repo: &Path, choice: Choice) -> Result<SetupPlan, String> {
    let repo = std::fs::canonicalize(repo)
        .map_err(|e| format!("cannot resolve {}: {e}", repo.display()))?;
    if !repo.join(".git").exists() {
        return Err(format!("{}: not a git repository", repo.display()));
    }
    let known = projects::load(root)?;
    let project = projects::project_at(&known, &repo, choice.name)?;
    let mut files = Vec::new();
    let docs_root = if is_there(&repo, CONFIG) {
        if choice.preset.is_some() {
            return Err(format!(
                "{} is there and is kept, so a preset has no effect: change the file instead",
                repo.join(CONFIG).display()
            ));
        }
        load_factory_repo(&repo)
            .map_err(|e| e.join("; "))?
            .docs_root
    } else {
        let text = proposed_config(&repo, choice.preset)?;
        let docs_root = docs_root(&text)?;
        files.push((CONFIG.to_string(), text));
        docs_root
    };
    let docs = docs(&docs_root);
    let mut wanted = vec![CONFIG.to_string()];
    wanted.extend(docs.iter().map(|(path, _)| path.clone()));
    files.extend(docs.into_iter().filter(|(path, _)| !is_there(&repo, path)));
    // Milestones that are there need no placeholder beside them, but one that a
    // broken-off setup left is committed.
    let holder = tidy_path(&format!("{docs_root}/milestones/.gitkeep"));
    if is_there(&repo, &format!("{docs_root}/milestones")) && !is_there(&repo, &holder) {
        files.retain(|(path, _)| *path != holder);
        wanted.retain(|path| *path != holder);
    }
    // So is a `.gitignore` that waits for the repository's first commit.
    if !has_commit(&repo)? && is_there(&repo, ".gitignore") {
        wanted.push(".gitignore".to_string());
    }
    for path in &wanted {
        plain_way(&repo, path)?;
    }
    let committed = committed(&repo, &wanted)?;
    let commit: Vec<String> = wanted
        .into_iter()
        .filter(|path| !committed.contains(path))
        .collect();
    if let Some(path) = ignored(&repo, &commit)? {
        return Err(format!(
            "git ignores {path} in {}, and a run needs it committed: change the ignore rule",
            repo.display()
        ));
    }
    Ok(SetupPlan {
        repo,
        name: project.name,
        new: false,
        files,
        commit,
    })
}

/// Carries the plan out and registers the project. What fails half way can be
/// finished with `factory add`, which does what is left.
pub fn carry_out(root: &Path, plan: &SetupPlan) -> Result<Project, String> {
    if plan.new {
        // The directory may have been filled while the person was asked.
        new_place(&plan.repo)?;
        std::fs::create_dir_all(&plan.repo)
            .map_err(|e| format!("cannot make {}: {e}", plan.repo.display()))?;
    }
    finish(root, plan).map_err(|e| {
        format!(
            "{e}\nThe setup is not complete: `daemoneye factory add {}` does the rest",
            plan.repo.display()
        )
    })
}

fn finish(root: &Path, plan: &SetupPlan) -> Result<Project, String> {
    if plan.new {
        run(base_git(&plan.repo).args(["init", "-q"]), &["init"])?;
    }
    let project = projects::register(root, &plan.repo, Some(&plan.name))?;
    for (path, text) in &plan.files {
        plain_way(&plan.repo, path)?;
        write_new(&plan.repo.join(path), text)?;
    }
    if !plan.commit.is_empty() {
        let git = |args: &[&str]| {
            let mut cmd = base_git(&plan.repo);
            cmd.env("GIT_LITERAL_PATHSPECS", "1").args(args);
            run(cmd.arg("--").args(&plan.commit), args)
        };
        git(&["add"])?;
        git(&["commit", "-q", "-m", MESSAGE, "--only"])?;
    }
    Ok(project)
}

/// The real path of a new repository's directory: not there, or empty.
fn new_place(directory: &Path) -> Result<PathBuf, String> {
    let shown = directory.display();
    match std::fs::read_dir(directory) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Err(format!(
                    "{shown} is not empty: `daemoneye factory add` takes an existing repository"
                ));
            }
            std::fs::canonicalize(directory).map_err(|e| format!("cannot resolve {shown}: {e}"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let name = directory
                .file_name()
                .ok_or_else(|| format!("{shown} names no directory"))?;
            let parent = match directory.parent() {
                Some(parent) if !parent.as_os_str().is_empty() => parent,
                _ => Path::new("."),
            };
            let parent = std::fs::canonicalize(parent)
                .map_err(|e| format!("cannot resolve {}: {e}", parent.display()))?;
            Ok(parent.join(name))
        }
        Err(e) => Err(format!("cannot read {shown}: {e}")),
    }
}

fn preset_called(name: &str) -> Result<RepoPreset, String> {
    match name {
        "rust" => Ok(RepoPreset::Rust),
        "go" => Ok(RepoPreset::Go),
        "python" => Ok(RepoPreset::Python),
        "typescript" => Ok(RepoPreset::TypeScript),
        "custom" => Ok(RepoPreset::Custom),
        other => Err(format!(
            "unknown preset `{other}` — one of rust, go, python, typescript, custom"
        )),
    }
}

/// The configuration proposed for a repository that has none, with what its
/// `rexymcp.toml` says when it has one.
fn proposed_config(repo: &Path, preset: Option<&str>) -> Result<String, String> {
    let imported = match std::fs::read_to_string(repo.join("rexymcp.toml")) {
        Ok(text) => import_rexymcp_toml(&text).map_err(|e| e.join("; "))?,
        Err(_) => Default::default(),
    };
    let preset = match preset {
        Some(name) => preset_called(name)?,
        None => detect_preset(repo).ok_or_else(|| {
            format!(
                "{}: no toolchain detected — one of Cargo.toml, go.mod, pyproject.toml, \
                 package.json is needed, or pass --preset",
                repo.display()
            )
        })?,
    };
    config_text(
        preset,
        imported.commands.as_ref(),
        imported.project_id.as_deref(),
    )
}

fn config_text(
    preset: RepoPreset,
    commands: Option<&[String; 4]>,
    project_id: Option<&str>,
) -> Result<String, String> {
    let fresh = uuid::Uuid::new_v4().to_string();
    let id = project_id.unwrap_or(&fresh);
    generate_factory_toml(preset, commands, Some(id)).map_err(|e| e.join("; "))
}

fn docs_root(text: &str) -> Result<String, String> {
    resolve_factory_repo(text)
        .map(|config| config.docs_root)
        .map_err(|e| {
            format!(
                "the proposed factory.toml does not resolve: {}",
                e.join("; ")
            )
        })
}

/// The workflow docs under `docs_root`. Git holds no empty directory, so the
/// milestones' has a placeholder.
fn docs(docs_root: &str) -> Vec<(String, String)> {
    [
        ("STANDARDS.md", STANDARDS),
        ("WORKFLOW.md", WORKFLOW),
        ("NEXT.md", NEXT),
        ("milestones/.gitkeep", ""),
    ]
    .map(|(name, text)| (tidy_path(&format!("{docs_root}/{name}")), text.to_string()))
    .into()
}

fn is_there(repo: &Path, path: &str) -> bool {
    std::fs::symlink_metadata(repo.join(path)).is_ok()
}

/// Refuses a path whose way leads through a link, which can lead out of the
/// repository, or through something that is no directory.
fn plain_way(repo: &Path, path: &str) -> Result<(), String> {
    let parents = Path::new(path).ancestors().skip(1);
    for parent in parents.filter(|p| !p.as_os_str().is_empty()) {
        let at = repo.join(parent);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if !meta.is_dir() => {
                return Err(format!("{} is not a plain directory", at.display()));
            }
            _ => {}
        }
    }
    Ok(())
}

fn has_commit(repo: &Path) -> Result<bool, String> {
    let head = ["rev-parse", "-q", "--verify", "HEAD^{commit}"];
    Ok(bounded(base_git(repo).args(head))?.status.success())
}

/// Those of `paths` that the newest commit has.
fn committed(repo: &Path, paths: &[String]) -> Result<Vec<String>, String> {
    if !has_commit(repo)? {
        return Ok(Vec::new());
    }
    let list = ["ls-tree", "-z", "--name-only", "HEAD", "--"];
    let out = run(base_git(repo).args(list).args(paths), &list)?;
    let names = nul_names(&out).into_iter();
    Ok(names
        .filter_map(|name| String::from_utf8(name).ok())
        .collect())
}

/// The first of `paths` that git ignores.
fn ignored(repo: &Path, paths: &[String]) -> Result<Option<String>, String> {
    for path in paths {
        let args = ["check-ignore", "-q", "--", path.as_str()];
        if bounded(base_git(repo).args(args))?.status.success() {
            return Ok(Some(path.clone()));
        }
    }
    Ok(None)
}

/// Writes a file that must not be there yet. A half-written one is removed, so
/// that it does not pass for a kept one.
fn write_new(path: &Path, text: &str) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("cannot write {}: {e}", path.display());
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    let mut file = std::fs::File::create_new(path).map_err(failed)?;
    file.write_all(text.as_bytes()).map_err(|e| {
        let _ = std::fs::remove_file(path);
        failed(e)
    })
}
