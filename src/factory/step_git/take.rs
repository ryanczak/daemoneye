//! Bringing in what a step did in a sandbox.

use std::path::Path;

use super::{StepTree, nested_error};
use crate::factory::git_cmd::{nul_names, run};

/// The branch of a bundle that has a step's work.
pub const WORK_BRANCH: &str = "refs/heads/factory-out";

/// Where the driver's own git directory keeps the two commits.
const START: &str = "refs/factory/start";
const WORK: &str = "refs/factory/work";

impl StepTree<'_> {
    /// Makes the worktree's files, which are those of `start`, the ones of
    /// the work in `bundle`. Nothing is committed: what follows is the same
    /// as for a step that worked here.
    ///
    /// The bundle comes from code nobody has looked at. Git checks each object
    /// of it, and writes no file outside the worktree or into a `.git`.
    pub fn take(&self, bundle: &Path, start: &str) -> Result<(), String> {
        // Git wants what the bundle builds on to be on a ref.
        self.own(&["update-ref", START, start])?;
        let refs = format!("+{WORK_BRANCH}:{WORK}");
        let args = [
            "-c",
            "fetch.fsckObjects=true",
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-auto-maintenance",
            "--no-write-fetch-head",
        ];
        run(self.own_git().args(args).arg(bundle).arg(refs), &args[2..])?;
        let raw = [
            "diff-tree",
            "-r",
            "-z",
            "--raw",
            "--no-renames",
            START,
            WORK,
        ];
        let changes = nul_names(&run(self.own_git().args(raw), &raw)?);
        for change in changes.chunks_exact(2) {
            // `:<old mode> <new mode> …`, then the name.
            if change[0].split(|b| *b == b' ').nth(1) == Some(b"160000") {
                return Err(nested_error(&change[1]));
            }
        }
        self.fill_index(START, "-u")?;
        self.own(&["read-tree", "--reset", "-u", WORK]).map(|_| ())
    }
}
