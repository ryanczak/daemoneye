//! The run's worktree: a git worktree on `factory/<run>` under the workspace
//! root, made from the run's base commit, and its removal.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

const GIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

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
    let out = git(
        repo,
        &[
            "worktree",
            "add",
            "-b",
            branch,
            &path.to_string_lossy(),
            base,
        ],
    )
    .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("git worktree add failed: {}", stderr_of(&out)));
    }
    Ok(())
}

/// Remove a worktree and prune. A path already gone is not an error. The
/// branch is kept: its commits are the run's output.
pub fn remove_worktree(repo: &Path, path: &Path) -> Result<(), String> {
    // A path already gone still gets the prune, so git forgets the
    // worktree and a later create at that path is not refused.
    if path.exists() {
        let out = git(
            repo,
            &["worktree", "remove", "--force", &path.to_string_lossy()],
        )
        .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(format!("git worktree remove failed: {}", stderr_of(&out)));
        }
    }
    let pruned = git(repo, &["worktree", "prune"]).map_err(|e| e.to_string())?;
    if !pruned.status.success() {
        return Err(format!("git worktree prune failed: {}", stderr_of(&pruned)));
    }
    Ok(())
}

fn branch_exists(repo: &Path, branch: &str) -> bool {
    git(
        repo,
        &["rev-parse", "--verify", &format!("refs/heads/{branch}")],
    )
    .map(|o| o.status.success())
    .unwrap_or(false)
}

fn git(repo: &Path, args: &[&str]) -> io::Result<std::process::Output> {
    crate::process::bounded_output_with(
        Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0"),
        GIT_TIMEOUT,
    )
}

fn stderr_of(out: &std::process::Output) -> String {
    let text = String::from_utf8_lossy(&out.stderr);
    let mut cut = text.len().min(2048);
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text[..cut].to_string()
}

/// Remove a run's worktree, through [`remove_worktree`].
pub fn remove_run_workspace(repo: &Path, workspace_root: &Path, run: &str) -> Result<(), String> {
    remove_worktree(repo, &run_worktree_path(workspace_root, repo, run))
}

#[cfg(test)]
#[path = "workspace_tests.rs"]
mod tests;
