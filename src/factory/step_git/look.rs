//! What a step's git tells about a worktree without changing it.

use std::collections::BTreeSet;

use super::{StepTree, full};
use crate::factory::git_cmd::{lossy, run};

impl StepTree<'_> {
    /// What changed between two commits, for a reader. No attribute that a role
    /// wrote can make a text file count as a binary one.
    pub fn diff(&self, from: &str, to: &str) -> Result<String, String> {
        std::fs::write(self.own.join("info/attributes"), "* !diff\n")
            .map_err(|e| format!("cannot write the step's git attributes: {e}"))?;
        let args = [
            "diff-tree",
            "-r",
            "-p",
            "--no-renames",
            "--ignore-submodules=none",
            "--no-ext-diff",
            "--no-textconv",
            from,
            to,
        ];
        run(self.own_git().args(args), &args).map(|out| lossy(&out))
    }

    /// The tracked files that differ from `start`: in `HEAD`, in the index or in
    /// the tree. Untracked files are left out: a reviewer's build may leave
    /// some. A rename counts as both names, and a name is the one on disk.
    pub fn changed_files(&self, start: &str) -> Result<Vec<String>, String> {
        let head = self
            .commit_at("HEAD")?
            .ok_or_else(|| "HEAD names no commit".to_string())?;
        let tree = self.snapshot(start, "-u")?;
        let mut files = BTreeSet::new();
        files.extend(self.names(start, &head)?);
        files.extend(self.names(start, &tree)?);
        files.extend(self.index_names(start)?);
        Ok(files.into_iter().collect())
    }

    /// Whether `commit` has a file or directory `name` at its top.
    pub fn holds(&self, commit: &str, name: &str) -> Result<bool, String> {
        self.shared(&["ls-tree", "--name-only", commit, "--", name])
            .map(|found| !found.is_empty())
    }

    /// Whether the worktree still stands at `commit`: `HEAD` on `branch`, or on
    /// no branch when there is none, that very commit, and no tracked file
    /// changed. A new commit with the same files counts as a move.
    pub fn stands_at(&self, branch: Option<&str>, commit: &str) -> Result<bool, String> {
        Ok(self.symbolic("HEAD")? == branch.map(full)
            && self.commit_at("HEAD")?.as_deref() == Some(commit)
            && self.changed_files(commit)?.is_empty())
    }
}
