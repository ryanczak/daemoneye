//! The step's directory: `<run dir>/steps/<step id>/`, outside the
//! repository, mode 0700. It holds the brief the role was given, the commit
//! the step started from, the step's result record, and the dropped-work
//! patches [`restore`](super::step_git::StepTree::restore) writes.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::factory::facts::StepFacts;
use crate::factory::ledger::OutcomeResult;
use crate::factory::session::Transcript;
use crate::factory::tasks::TaskList;

#[cfg(test)]
#[path = "step_dir_tests.rs"]
mod tests;

/// The conversation of a step that ended.
pub const TRANSCRIPT: &str = "transcript.json";

/// What a finished step produced, as the step directory stores it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StepRecord {
    pub outcome: OutcomeResult,
    pub cost_usd: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facts: Option<Box<StepFacts>>,
}

/// A step's directory under the run directory.
pub struct StepDir {
    path: PathBuf,
}

impl StepDir {
    /// Creates `<run dir>/steps/<step>/` or opens it again. A step id that is
    /// empty or holds a character outside `[a-z0-9-]` is an error.
    pub fn open(run_dir: &Path, step: &str) -> io::Result<StepDir> {
        if step.is_empty() {
            return Err(io::Error::other("step id is empty"));
        }
        if !step
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return Err(io::Error::other(format!(
                "step id {step:?} has characters outside [a-z0-9-]"
            )));
        }
        let path = run_dir.join("steps").join(step);
        std::fs::create_dir_all(&path)?;
        set_private(&path)?;
        Ok(StepDir { path })
    }

    /// The step directory's path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes `brief.md`, the text the role was given.
    pub fn write_brief(&self, text: &str) -> io::Result<()> {
        write_atomic(&self.path, "brief.md", text.as_bytes())
    }

    /// Reads `brief.md`. A file that is not there gives `None`.
    pub fn read_brief(&self) -> io::Result<Option<String>> {
        read_text(&self.path.join("brief.md"))
    }

    /// Writes `start.json`, the commit the step started from.
    pub fn write_start(&self, commit: &str) -> io::Result<()> {
        let bytes = serde_json::to_vec(commit).map_err(io::Error::other)?;
        write_atomic(&self.path, "start.json", &bytes)
    }

    /// Reads `start.json`. A file that is not there gives `None`; one that
    /// does not parse is an error naming the path.
    pub fn read_start(&self) -> io::Result<Option<String>> {
        read_json(&self.path.join("start.json"))
    }

    /// Writes `result.json`, the step's outcome and cost.
    pub fn write_result(&self, record: &StepRecord) -> io::Result<()> {
        let bytes = serde_json::to_vec(record).map_err(io::Error::other)?;
        write_atomic(&self.path, "result.json", &bytes)
    }

    /// Reads `result.json`. A file that is not there gives `None`; one that
    /// does not parse is an error naming the path.
    pub fn read_result(&self) -> io::Result<Option<StepRecord>> {
        read_json(&self.path.join("result.json"))
    }

    /// Writes `transcript.json`, the step's conversation.
    pub fn write_transcript(&self, transcript: &Transcript) -> io::Result<()> {
        let bytes = serde_json::to_vec(transcript).map_err(io::Error::other)?;
        write_atomic(&self.path, TRANSCRIPT, &bytes)
    }

    /// Writes `executor.json`, what the executor said of its run.
    pub fn write_executor(&self, result: &serde_json::Value) -> io::Result<()> {
        let bytes = serde_json::to_vec(result).map_err(io::Error::other)?;
        write_atomic(&self.path, "executor.json", &bytes)
    }

    /// Writes `tasks.json`, the executor's task list as its step left it.
    pub fn write_tasks(&self, tasks: &TaskList) -> io::Result<()> {
        let bytes = serde_json::to_vec(tasks).map_err(io::Error::other)?;
        write_atomic(&self.path, "tasks.json", &bytes)
    }

    /// Writes `good.json`, the tree of the files when the quick check last
    /// passed.
    pub fn write_good(&self, tree: &str) -> io::Result<()> {
        let bytes = serde_json::to_vec(tree).map_err(io::Error::other)?;
        write_atomic(&self.path, "good.json", &bytes)
    }

    /// Reads `good.json`. A file that is not there gives `None`.
    pub fn read_good(&self) -> io::Result<Option<String>> {
        read_json(&self.path.join("good.json"))
    }

    /// The first free `dropped-<n>.patch` number, from 1.
    pub fn next_drop_number(&self) -> usize {
        let mut n = 1;
        while self.drop_patch_path(n).exists() {
            n += 1;
        }
        n
    }

    /// `dropped-<n>.patch` inside the step directory.
    pub fn drop_patch_path(&self, n: usize) -> PathBuf {
        self.path.join(format!("dropped-{n}.patch"))
    }
}

/// The commit another step of the run started from, or `None` when it kept
/// none. Makes no directory for it.
pub fn start_of(run_dir: &Path, step: &str) -> io::Result<Option<String>> {
    read_json(&run_dir.join("steps").join(step).join("start.json"))
}

/// What the executor said of its run in another step, or `None` when it said
/// nothing.
pub fn executor_of(run_dir: &Path, step: &str) -> io::Result<Option<serde_json::Value>> {
    read_json(&run_dir.join("steps").join(step).join("executor.json"))
}

/// The task list that another step left, or `None` when it kept none.
pub fn tasks_of(run_dir: &Path, step: &str) -> io::Result<Option<TaskList>> {
    read_json(&run_dir.join("steps").join(step).join("tasks.json"))
}

/// The conversation of another step of the run, or `None` when it kept none.
pub fn transcript_of(run_dir: &Path, step: &str) -> io::Result<Option<Transcript>> {
    read_json(&run_dir.join("steps").join(step).join(TRANSCRIPT))
}

/// The rejected changes of a run that are undone, by the step that made each.
/// A change is undone once, so what a person commits afterwards stays.
pub fn read_undone(run_dir: &Path) -> io::Result<BTreeSet<String>> {
    Ok(read_json(&run_dir.join("undone.json"))?.unwrap_or_default())
}

/// Writes `undone.json`, which [`read_undone`] reads.
pub fn write_undone(run_dir: &Path, steps: &BTreeSet<String>) -> io::Result<()> {
    let bytes = serde_json::to_vec(steps).map_err(io::Error::other)?;
    write_atomic(run_dir, "undone.json", &bytes)
}

/// The commit the worktree has to be put back to before any step runs: a step
/// ended without that, and what it left on the branch was never checked.
pub fn read_unsettled(run_dir: &Path) -> io::Result<Option<String>> {
    read_json(&run_dir.join("unsettled.json"))
}

/// Writes what [`read_unsettled`] reads.
pub fn write_unsettled(run_dir: &Path, start: &str) -> io::Result<()> {
    let bytes = serde_json::to_vec(start).map_err(io::Error::other)?;
    write_atomic(run_dir, "unsettled.json", &bytes)
}

/// The worktree is put back.
pub fn clear_unsettled(run_dir: &Path) -> io::Result<()> {
    match std::fs::remove_file(run_dir.join("unsettled.json")) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn set_private(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(path)?.permissions();
        perms.set_mode(0o700);
        std::fs::set_permissions(path, perms)?;
    }
    Ok(())
}

/// Writes `bytes` to a temporary file in `dir`, then renames it into place,
/// so a reader never sees half a file.
fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, dir.join(name))
}

fn read_text(path: &Path) -> io::Result<Option<String>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|e| io::Error::other(format!("{}: not utf-8: {e}", path.display())))
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| io::Error::other(format!("{}: unparseable: {e}", path.display())))
}
