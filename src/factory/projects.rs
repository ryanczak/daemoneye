//! The registered projects: a short name for each repository the factory works
//! in. One file, `var/factory/projects.json`, written by the daemon and by
//! the command line.

use std::fs::File;
use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::RunId;

#[cfg(test)]
#[path = "projects_tests.rs"]
mod tests;

const FILE: &str = "projects.json";
const LOCK: &str = "projects.lock";
const MAX_NAME: usize = 40;

/// What follows `/factory` or `daemoneye factory`, and so names no project.
const COMMANDS: [&str; 14] = [
    "add", "answer", "check", "help", "init", "list", "log", "new", "remove", "results", "show",
    "start", "status", "stop",
];

/// One registered project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    /// The repository's real path.
    pub repo: String,
    pub added: DateTime<Utc>,
}

/// The projects under the factory's `root`. None yet is no error.
pub fn load(root: &Path) -> Result<Vec<Project>, String> {
    let file = root.join(FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("cannot read {}: {e}", file.display())),
    };
    serde_json::from_str(&text)
        .map_err(|e| format!("{} is not a list of projects: {e}", file.display()))
}

/// The project a person calls `word`.
pub fn find<'a>(projects: &'a [Project], word: &str) -> Option<&'a Project> {
    projects.iter().find(|p| p.name.eq_ignore_ascii_case(word))
}

/// The project of a repository.
pub fn of_repo<'a>(projects: &'a [Project], repo: &str) -> Option<&'a Project> {
    projects.iter().find(|p| p.repo == repo)
}

/// Registers `repo`, or finds it registered. Without a `name` it gets its
/// directory's, with a number after it when that one is taken.
pub fn register(root: &Path, repo: &Path, name: Option<&str>) -> Result<Project, String> {
    let _held = lock(root)?;
    let mut projects = load(root)?;
    let project = project_for(&projects, repo, name)?;
    if projects.contains(&project) {
        return Ok(project);
    }
    projects.push(project.clone());
    let file = root.join(FILE);
    serde_json::to_string_pretty(&projects)
        .map_err(std::io::Error::from)
        .and_then(|text| crate::config::atomic_write(&file, &text))
        .map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    Ok(project)
}

/// The project that [`register`] would make of `repo`, or finds. Nothing is
/// written.
pub fn project_for(
    projects: &[Project],
    repo: &Path,
    name: Option<&str>,
) -> Result<Project, String> {
    let real = std::fs::canonicalize(repo)
        .map_err(|e| format!("cannot resolve {}: {e}", repo.display()))?;
    project_at(projects, &real, name)
}

/// [`project_for`] of a real path, where nothing needs to be yet.
pub fn project_at(
    projects: &[Project],
    real: &Path,
    name: Option<&str>,
) -> Result<Project, String> {
    let path = real
        .to_str()
        .ok_or_else(|| format!("the path {} is not UTF-8", real.display()))?;
    if let Some(known) = of_repo(projects, path) {
        return match name {
            Some(name) if name != known.name => Err(format!(
                "{path} is already registered as the project {}",
                known.name
            )),
            _ => Ok(known.clone()),
        };
    }
    let name = match name {
        Some(name) => {
            check_name(name)?;
            if let Some(other) = find(projects, name) {
                return Err(format!("the project {name} is already {}", other.repo));
            }
            name.to_string()
        }
        None => free_name(projects, real),
    };
    Ok(Project {
        name,
        repo: path.to_string(),
        added: Utc::now(),
    })
}

/// The registry's lock, let go when the file is dropped.
fn lock(root: &Path) -> Result<File, String> {
    let path = root.join(LOCK);
    std::fs::create_dir_all(root)
        .and_then(|()| {
            File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&path)
        })
        .and_then(|file| file.lock().map(|()| file))
        .map_err(|e| format!("cannot lock {}: {e}", path.display()))
}

fn check_name(name: &str) -> Result<(), String> {
    let allowed = |c: char| matches!(c, 'a'..='z' | '0'..='9' | '.' | '_' | '-');
    let begins = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    if name.len() > MAX_NAME || !name.starts_with(begins) || !name.chars().all(allowed) {
        return Err(format!(
            "{name:?} cannot name a project: 1 to {MAX_NAME} of a-z, 0-9, `.`, `_` and `-`, \
             the first a letter or a digit"
        ));
    }
    if COMMANDS.contains(&name) || looks_like_a_run(name) {
        return Err(format!(
            "{name:?} cannot name a project: it means something else"
        ));
    }
    Ok(())
}

/// `r20261227-101500-ab12`, as [`RunId::new`] makes them.
fn looks_like_a_run(name: &str) -> bool {
    let day = name
        .strip_prefix('r')
        .and_then(|rest| rest.split('-').next());
    RunId::parse(name).is_ok()
        && day.is_some_and(|d| d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit()))
}

/// The directory's name, made to fit.
fn free_name(projects: &[Project], repo: &Path) -> String {
    let directory = repo.file_name().unwrap_or_default().to_string_lossy();
    let fitted: String = directory
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'a'..='z' | '0'..='9' | '.' | '_' | '-' => c,
            _ => '-',
        })
        .collect();
    // Room for a number after it.
    let fitted = fitted.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    let base = fitted.get(..MAX_NAME - 6).unwrap_or(fitted);
    let base = match base {
        "" => "project",
        run if looks_like_a_run(run) => "project",
        base => base,
    };
    let free = |name: &String| check_name(name).is_ok() && find(projects, name).is_none();
    std::iter::once(base.to_string())
        .chain((2..).map(|n: u32| format!("{base}-{n}")))
        .find(free)
        .unwrap_or_default()
}
