//! The install source. This phase: local directories only. `Source::parse`
//! is the one API git (04b) and archives (05) extend — the pipeline is
//! written against it.

use std::path::{Path, PathBuf};

use super::Outcome;

/// Where a skill comes from. The local variant carries the canonicalised
/// absolute path; the lock records the spec the user gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Local {
        /// The path exactly as the user gave it (the lock's `spec`).
        spec: String,
        /// The canonicalised absolute path.
        path: PathBuf,
    },
}

impl Source {
    /// Parse a source spec. Accepted here:
    /// - an absolute path;
    /// - a path starting `./`, `../` or `~/`, with `~` expanded from `HOME`;
    /// - any other string that names an existing directory.
    ///
    /// Anything else is refused: only local directories are supported so
    /// far.
    pub fn parse(spec: &str) -> Outcome<Source> {
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return Err(super::Refusal("the source is empty".to_string()));
        }
        let expanded = expand_home(trimmed);
        let path = Path::new(&expanded);
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else if looks_like_relative_path(trimmed) {
            return Err(super::Refusal(format!(
                "{spec:?} is not an existing directory (only local directories are supported so far)"
            )));
        } else if let Ok(cwd_relative) = std::env::current_dir().map(|d| d.join(path)) {
            if cwd_relative.is_dir() {
                cwd_relative
            } else {
                return Err(super::Refusal(format!(
                    "{spec:?} is not an existing directory (only local directories are supported so far)"
                )));
            }
        } else {
            return Err(super::Refusal(format!(
                "{spec:?} is not an existing directory (only local directories are supported so far)"
            )));
        };
        if !absolute.is_dir() {
            return Err(super::Refusal(format!(
                "{spec:?} is not a directory (only local directories are supported so far)"
            )));
        }
        let canonical = absolute
            .canonicalize()
            .map_err(|e| super::Refusal(format!("{spec:?} could not be resolved: {e}")))?;
        Ok(Source::Local {
            spec: trimmed.to_string(),
            path: canonical,
        })
    }

    /// The lock source kind. `Local` here; git/archive/url arrive later.
    pub fn kind(&self) -> crate::skills::lock::LockSourceKind {
        match self {
            Source::Local { .. } => crate::skills::lock::LockSourceKind::Local,
        }
    }

    /// The spec string the lock records.
    pub fn spec(&self) -> &str {
        match self {
            Source::Local { spec, .. } => spec,
        }
    }

    /// The canonicalised path to fetch from.
    pub fn spec_path(&self) -> &Path {
        match self {
            Source::Local { path, .. } => path,
        }
    }
}

/// `~/…` expands from `HOME`. A bare `~` is the home itself. Anything else
/// is returned unchanged.
fn expand_home(spec: &str) -> String {
    if let Some(rest) = spec.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        let home = PathBuf::from(home);
        return home.join(rest).to_string_lossy().into_owned();
    }
    if spec == "~"
        && let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        return home.to_string_lossy().into_owned();
    }
    spec.to_string()
}

/// A spec that names a relative path (`./x`, `../x`) rather than a
/// shorthand to try from the current directory.
fn looks_like_relative_path(spec: &str) -> bool {
    spec.starts_with("./") || spec.starts_with("../")
}

#[cfg(test)]
#[path = "source_tests.rs"]
mod tests;
