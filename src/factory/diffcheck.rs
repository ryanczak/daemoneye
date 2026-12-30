//! The pure diff checks over a commit range's changed paths: each rule names
//! the park a step sits behind when it crossed a boundary.

use std::path::{Component, Path, PathBuf};

use crate::config::RepoConfig;
use crate::factory::ledger::{ParkGate, StepKind};

/// The first rule that matches decides: a reviewer step touching anything, an
/// architect step that writes no code (scope, draft or escalate) leaving the docs, a
/// protected path, a dependency manifest. `None` when nothing is crossed.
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
    if matches!(step, StepKind::Scope | StepKind::Draft | StepKind::Escalate) {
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
    if let Some(path) = paths
        .iter()
        .find(|p| config.protected.iter().any(|root| is_under(p, root)))
    {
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

fn under_docs_root(path: &str, config: &RepoConfig) -> bool {
    is_under(path, &config.docs_root)
}

/// Whether `path` is `root` or in it, by whole components: `docs/dev/p.md` is
/// under `docs/dev`, and `docs/devx/a.md` is not. `root` is as a person wrote
/// it, so it may start with `./`.
fn is_under(path: &str, root: &str) -> bool {
    let root: PathBuf = Path::new(root)
        .components()
        .filter(|c| *c != Component::CurDir)
        .collect();
    Path::new(path).starts_with(root)
}

fn is_manifest(path: &str, config: &RepoConfig) -> bool {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| config.manifests.iter().any(|m| m == name))
}

/// At most the first three names, then `and <n> more`.
pub fn name_up_to_three(paths: &[&str]) -> String {
    let shown = paths.iter().take(3).copied().collect::<Vec<_>>().join(", ");
    if paths.len() > 3 {
        format!("{shown} and {} more", paths.len() - 3)
    } else {
        shown
    }
}

#[cfg(test)]
#[path = "diffcheck_tests.rs"]
mod tests;
