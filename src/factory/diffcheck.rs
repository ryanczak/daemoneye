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

/// [`check`] for work that is to stay. A new manifest is no question for a
/// person when it names no dependency: `brings_none` tells.
pub fn check_work(
    step: StepKind,
    paths: &[String],
    config: &RepoConfig,
    brings_none: impl Fn(&str) -> bool,
) -> Option<(ParkGate, String)> {
    let crossed = check(step, paths, config)?;
    if crossed.0 != ParkGate::Dependency {
        return Some(crossed);
    }
    let asks = |path: &&String| !(is_manifest(path, config) && brings_none(path));
    let rest: Vec<String> = paths.iter().filter(asks).cloned().collect();
    check(step, &rest, config)
}

/// Whether the text of a manifest called `name` surely names no dependency.
/// Only Cargo's are read; of any other, and of one that does not parse, a
/// person is asked.
pub fn names_no_dependency(name: &str, text: &str) -> bool {
    let Ok(manifest) = text.parse::<toml::Table>() else {
        return false;
    };
    match name {
        // A package of the workspace itself has no source.
        "Cargo.lock" => match manifest.get("package") {
            None => true,
            Some(toml::Value::Array(packages)) => packages
                .iter()
                .all(|p| p.is_table() && p.get("source").is_none()),
            Some(_) => false,
        },
        "Cargo.toml" => {
            !["patch", "replace"]
                .iter()
                .any(|key| manifest.contains_key(*key))
                && !has_dependencies(&manifest)
                && !manifest.values().any(leads_outside)
        }
        _ => false,
    }
}

/// Whether a value has a path that leads out of where the manifest is, as a
/// workspace's member or a library's source can.
fn leads_outside(value: &toml::Value) -> bool {
    match value {
        toml::Value::String(text) => text.starts_with('/') || text.split('/').any(|p| p == ".."),
        toml::Value::Array(values) => values.iter().any(leads_outside),
        toml::Value::Table(table) => table.values().any(leads_outside),
        _ => false,
    }
}

/// Whether a table that lists dependencies, wherever it stands, has an entry.
fn has_dependencies(table: &toml::Table) -> bool {
    table.iter().any(|(key, value)| {
        let lists = key == "dependencies" || key.ends_with("-dependencies")
            // The old spelling, which cargo still reads.
            || key.ends_with("_dependencies");
        match value {
            toml::Value::Table(inner) => (lists && !inner.is_empty()) || has_dependencies(inner),
            _ => lists,
        }
    })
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
