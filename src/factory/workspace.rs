//! The run's worktree: a git worktree on `factory/<run>` under the workspace
//! root, made from the run's base commit, and its removal.

use std::path::{Path, PathBuf};

use crate::factory::git_cmd::{base_git, run};

/// `<workspace_root>/<repo-name>/<run>` — the repo name is the repo
/// directory's last component.
pub fn run_worktree_path(workspace_root: &Path, repo: &Path, run: &str) -> PathBuf {
    let repo_name = repo
        .file_name()
        .unwrap_or(repo.as_os_str())
        .to_string_lossy();
    workspace_root.join(repo_name.as_ref()).join(run)
}

/// Add a worktree on a new branch at `base`, failing closed: an existing path
/// or branch is refused, and any git failure carries git's stderr.
pub fn create_run_worktree(
    repo: &Path,
    path: &Path,
    branch: &str,
    base: &str,
) -> Result<(), String> {
    if path.exists() {
        return Err(format!(
            "the worktree path already exists: {}",
            path.display()
        ));
    }
    if branch_exists(repo, branch) {
        return Err(format!("the branch already exists: {branch}"));
    }
    let path = path.to_string_lossy();
    git(repo, &["worktree", "add", "-b", branch, &path, base])
}

/// Add a worktree at `path` on no branch, holding `commit`: the checkout a
/// gate run or a review works in.
pub fn add_checkout(repo: &Path, path: &Path, commit: &str) -> Result<(), String> {
    let path = path.to_string_lossy();
    git(repo, &["worktree", "add", "--detach", &path, commit])
}

/// Remove a checkout of [`add_checkout`], also one whose link to the
/// repository was broken by what ran in it.
pub fn remove_checkout(repo: &Path, path: &Path) -> Result<(), String> {
    remove_worktree(repo, path).or_else(|_| {
        std::fs::remove_dir_all(path)
            .map_err(|e| format!("cannot remove {}: {e}", path.display()))?;
        remove_worktree(repo, path)
    })
}

/// Remove a worktree and prune. A path already gone is not an error. The
/// branch is kept: its commits are the run's output.
pub fn remove_worktree(repo: &Path, path: &Path) -> Result<(), String> {
    // A path already gone still gets the prune, so git forgets the
    // worktree and a later create at that path is not refused.
    if path.exists() {
        let path = path.to_string_lossy();
        git(repo, &["worktree", "remove", "--force", &path])?;
    }
    git(repo, &["worktree", "prune"])
}

fn branch_exists(repo: &Path, branch: &str) -> bool {
    let branch = format!("refs/heads/{branch}");
    git(repo, &["rev-parse", "--verify", &branch]).is_ok()
}

/// A role can write the repository's config, so no hook of it runs and the
/// environment holds nothing of the daemon's.
fn git(repo: &Path, args: &[&str]) -> Result<(), String> {
    run(base_git(repo).args(args), args).map(|_| ())
}

/// Remove a run's worktree, through [`remove_worktree`].
pub fn remove_run_workspace(repo: &Path, workspace_root: &Path, run: &str) -> Result<(), String> {
    remove_worktree(repo, &run_worktree_path(workspace_root, repo, run))
}

#[cfg(test)]
#[path = "workspace_tests.rs"]
mod tests;
