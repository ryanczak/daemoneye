//! The pure diff checks over a commit range's changed paths: each rule names
//! the park a step sits behind when it crossed a boundary.

use std::io;
use std::path::Path;
use std::process::Command;

use crate::config::RepoConfig;
use crate::factory::ledger::{ParkGate, StepKind};

const GIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// The repo-relative paths a range changed, renames counted as both names.
pub fn changed_paths(repo: &Path, from: &str, to: &str) -> io::Result<Vec<String>> {
    let out = crate::process::bounded_output_with(
        Command::new("git")
            .arg("-C")
            .arg(repo)
            .arg("diff")
            .arg("--name-only")
            .arg("--no-renames")
            .arg(from)
            .arg(to)
            .env("GIT_TERMINAL_PROMPT", "0"),
        GIT_TIMEOUT,
    )?;
    if !out.status.success() {
        return Err(io::Error::other(git_stderr(&out)));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect())
}

/// The first rule that matches decides: a reviewer step touching anything, an
/// architect step (draft or escalate) leaving the docs, a protected path, a
/// dependency manifest. `None` when nothing is crossed.
pub fn check(step: StepKind, paths: &[String], config: &RepoConfig) -> Option<(ParkGate, String)> {
    if matches!(step, StepKind::Review) && !paths.is_empty() {
        return Some((
            ParkGate::Blocker,
            format!(
                "the reviewer changed {} file(s): {}",
                paths.len(),
                name_up_to_three(&paths.iter().map(String::as_str).collect::<Vec<_>>())
            ),
        ));
    }
    if matches!(step, StepKind::Draft | StepKind::Escalate) {
        let outside: Vec<&str> = paths
            .iter()
            .map(String::as_str)
            .filter(|p| !under_docs_root(p, config))
            .collect();
        if !outside.is_empty() {
            return Some((
                ParkGate::ContractDoc,
                format!("the step left the docs: {}", name_up_to_three(&outside)),
            ));
        }
    }
    if let Some(path) = paths.iter().find(|p| config.protected.contains(p)) {
        return Some((
            ParkGate::ContractDoc,
            format!("a protected path changed: {path}"),
        ));
    }
    if let Some(path) = paths.iter().find(|p| is_manifest(p, config)) {
        return Some((
            ParkGate::Dependency,
            format!("a dependency manifest changed: {path}"),
        ));
    }
    None
}

/// `docs/dev/p.md` is under `docs/dev`; `docs/devx/a.md` is not — the match
/// is on whole path components.
fn under_docs_root(path: &str, config: &RepoConfig) -> bool {
    Path::new(path).starts_with(Path::new(&config.docs_root))
}

fn is_manifest(path: &str, config: &RepoConfig) -> bool {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| config.manifests.iter().any(|m| m == name))
}

/// At most the first three names, then `and <n> more`.
fn name_up_to_three(paths: &[&str]) -> String {
    let shown = paths.iter().take(3).copied().collect::<Vec<_>>().join(", ");
    if paths.len() > 3 {
        format!("{shown} and {} more", paths.len() - 3)
    } else {
        shown
    }
}

fn git_stderr(out: &std::process::Output) -> String {
    let text = String::from_utf8_lossy(&out.stderr);
    let mut cut = text.len().min(2048);
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text[..cut].to_string()
}

#[cfg(test)]
#[path = "diffcheck_tests.rs"]
mod tests;
