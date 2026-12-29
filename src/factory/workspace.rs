//! The run's worktree: a git worktree on `factory/<run>` under the workspace
//! root, made from the run's base commit, and its removal.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::factory::git_cmd::{base_git, nul_names, run};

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

/// Write the branch, with all its history and nothing else of the repository,
/// into the git bundle `file`.
pub fn bundle_branch(repo: &Path, branch: &str, file: &Path) -> Result<(), String> {
    let name = file.to_string_lossy();
    // In full: a tag may have the branch's name.
    let branch = format!("refs/heads/{branch}");
    git(repo, &["bundle", "create", "-q", &name, &branch])
}

/// Remove a checkout of [`add_checkout`], whatever became of it: its link to
/// the repository broken by what ran in it, or its entry still locked by a
/// git that was killed while it made it.
pub fn remove_checkout(repo: &Path, path: &Path) -> Result<(), String> {
    let name = path.to_string_lossy();
    let forget = ["worktree", "remove", "--force", "--force", &name];
    if is_worktree(repo, path)? && git(repo, &forget).is_ok() {
        return Ok(());
    }
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(format!("cannot remove {name}: {e}"));
        }
        _ => {}
    }
    if is_worktree(repo, path)? {
        git(repo, &forget)?;
    }
    Ok(())
}

/// Remove a worktree. A path already gone is not an error: git then forgets
/// the entry, so a later create there is not refused. No other worktree is
/// touched, as `git worktree prune` would. The branch is kept: its commits are
/// the run's output.
pub fn remove_worktree(repo: &Path, path: &Path) -> Result<(), String> {
    if !path.exists() && !is_worktree(repo, path)? {
        return Ok(());
    }
    let path = path.to_string_lossy();
    git(repo, &["worktree", "remove", "--force", &path])
}

/// Whether the repository has a worktree at `path`, also one whose directory
/// is gone.
fn is_worktree(repo: &Path, path: &Path) -> Result<bool, String> {
    // Git keeps the real path, and the last part may not exist.
    let real = match (path.parent().map(std::fs::canonicalize), path.file_name()) {
        (Some(Ok(parent)), Some(name)) => parent.join(name),
        _ => path.to_path_buf(),
    };
    let args = ["worktree", "list", "--porcelain", "-z"];
    let list = run(base_git(repo).args(args), &args)?;
    Ok(nul_names(&list).iter().any(|line| {
        line.strip_prefix(b"worktree ")
            .is_some_and(|at| Path::new(OsStr::from_bytes(at)) == real)
    }))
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
