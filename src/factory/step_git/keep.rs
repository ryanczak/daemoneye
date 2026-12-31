//! What a step that writes code needs of its tree while it works: a state of
//! the files to go back to, and going on after the daemon was restarted.

use std::path::Path;

use super::{StepTree, full, remove};
use crate::factory::git_cmd::run;

impl StepTree<'_> {
    /// The tree of `commit`.
    pub fn tree_at(&self, commit: &str) -> Result<String, String> {
        self.tree_of(commit)
    }

    /// The text of the file `path` of `commit`.
    pub fn text_at(&self, commit: &str, path: &Path) -> Result<String, String> {
        let name = format!("{commit}:{}", path.display());
        let args = ["cat-file", "blob", &name];
        let bytes = run(self.own_git().args(args), &args)?;
        String::from_utf8(bytes).map_err(|_| format!("{} is no text", path.display()))
    }

    /// Makes the worktree's files those of `tree`, which
    /// [`files_now`](Self::files_now) gave. Files that git ignores stay.
    pub fn go_back(&self, start: &str, tree: &str) -> Result<(), String> {
        self.files_now(start)?;
        self.own(&["read-tree", "--reset", "-u", tree]).map(|_| ())
    }

    /// Removes the locks of a git that was cut off. The files, and what else it
    /// was at, stay.
    pub fn clear_locks(&self, branch: &str) -> Result<(), String> {
        [
            self.common.join(format!("{}.lock", full(branch))),
            self.admin.join("index.lock"),
            self.admin.join("HEAD.lock"),
        ]
        .iter()
        .try_for_each(|lock| remove(lock))
        .map_err(|e| format!("cannot remove a lock of the step's git: {e}"))
    }
}
