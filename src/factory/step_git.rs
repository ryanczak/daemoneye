//! The step's git: where a step starts, what it leaves behind, and putting
//! the worktree back when a step is run again. Every call is bounded in time
//! and runs no hook or config of the person's.

use std::path::Path;
use std::process::Command;

use crate::factory::step_dir::StepDir;

const GIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// The commit the step starts from. The first time, `HEAD` must be on
/// `branch` and the tree clean — an untracked file counts, an ignored one
/// does not — and the commit goes into `start.json`. When `start.json` is
/// already there the step was cut off by a crash: [`restore_step`] puts the
/// worktree back and the same commit is returned.
pub fn begin_step(worktree: &Path, branch: &str, dir: &StepDir) -> Result<String, String> {
    if let Some(start) = dir.read_start().map_err(|e| e.to_string())? {
        restore_step(worktree, branch, &start, dir)?;
        return Ok(start);
    }
    let head_head = rev_parse(worktree, "HEAD")?;
    let on_branch = head_branch(worktree)?;
    if on_branch.as_deref() != Some(branch) {
        return Err(match on_branch {
            Some(other) => {
                format!("HEAD is on {other}, not {branch}; the worktree was left as it was")
            }
            None => format!("HEAD is detached, not on {branch}; the worktree was left as it was"),
        });
    }
    let status = git(worktree, &["status", "--porcelain"])?;
    let dirty: Vec<&str> = status.lines().filter(|l| !l.is_empty()).collect();
    if !dirty.is_empty() {
        return Err(format!(
            "the worktree on {branch} is not clean: {}",
            name_up_to_three(&dirty)
        ));
    }
    dir.write_start(&head_head).map_err(|e| e.to_string())?;
    Ok(head_head)
}

/// Puts the worktree back on `branch` at `start`, with no tracked change and
/// no untracked file. Ignored files stay, since they are build caches.
/// Nothing is lost: whatever the worktree differs by is first written to the
/// step's directory as `dropped-<n>.patch`, which `git apply` in a checkout
/// of `start` brings back. When the patch cannot be written, nothing is
/// reset.
pub fn restore_step(
    worktree: &Path,
    branch: &str,
    start: &str,
    dir: &StepDir,
) -> Result<(), String> {
    let _patch = drop_patch(worktree, start, dir)?;
    // A role may have moved HEAD to another branch or detached it;
    // symbolic-ref puts it back without touching the tree.
    git(
        worktree,
        &["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")],
    )?;
    git(worktree, &["reset", "--hard", start])?;
    git(worktree, &["clean", "-ffd"])?;
    Ok(())
}

/// The commit everything the step left goes into: tracked and untracked, not
/// ignored. With nothing to commit it returns the current `HEAD`. It is an
/// error, and nothing is committed, when `HEAD` is not on `branch` or `start`
/// is not an ancestor of `HEAD`. The author is the person's own git identity;
/// without one, the error is git's.
pub fn commit_step(
    worktree: &Path,
    branch: &str,
    start: &str,
    message: &str,
) -> Result<String, String> {
    let on_branch = head_branch(worktree)?;
    if on_branch.as_deref() != Some(branch) {
        return Err(match on_branch {
            Some(other) => format!("HEAD is on {other}, not {branch}; nothing was committed"),
            None => format!("HEAD is detached, not on {branch}; nothing was committed"),
        });
    }
    let merge_base = git_text(worktree, &["merge-base", branch, start])?;
    if merge_base.trim() != start.trim() {
        return Err(format!(
            "{start} is not an ancestor of {branch}; nothing was committed"
        ));
    }
    git(worktree, &["add", "-A"])?;
    let staged = git_text(worktree, &["diff", "--cached", "--name-only"])?;
    if staged.trim().is_empty() {
        return rev_parse(worktree, "HEAD");
    }
    git(worktree, &["commit", "-m", message])?;
    rev_parse(worktree, "HEAD")
}

/// The tracked files that differ from `start`, in the commits since or in
/// the tree. Untracked files are left out: a reviewer's build may leave some.
/// A rename counts as both names.
pub fn changed_files(checkout: &Path, start: &str) -> Result<Vec<String>, String> {
    let out = git(
        checkout,
        &[
            "diff",
            "--name-only",
            "--no-ext-diff",
            "--no-textconv",
            start,
        ],
    )?;
    Ok(out
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect())
}

/// Writes the whole difference between the worktree and `start` to the
/// step's directory as `dropped-<n>.patch` and returns whether one was
/// written. Commits, tracked changes and untracked files all come back from
/// it: `git add -A` stages everything (not ignored), then `git diff --cached
/// --binary <start>` covers the committed part and the tree. `git apply`
/// needs `--binary` to bring back a binary file, and `--no-ext-diff
/// --no-textconv` and a fixed prefix so a person's diff settings cannot
/// break the patch. When the patch cannot be written, nothing is reset.
fn drop_patch(worktree: &Path, start: &str, dir: &StepDir) -> Result<bool, String> {
    git(worktree, &["add", "-A"])?;
    let patch = git_bytes(
        worktree,
        &[
            "-c",
            "diff.noprefix=false",
            "-c",
            "diff.mnemonicPrefix=false",
            "diff",
            "--cached",
            "--binary",
            "--no-ext-diff",
            "--no-textconv",
            start,
        ],
    )?;
    if patch.iter().all(|&b| b.is_ascii_whitespace()) {
        return Ok(false);
    }
    let n = dir.next_drop_number();
    let path = dir.drop_patch_path(n);
    // Write to a temporary file and rename, so a half-written patch is never
    // mistaken for a whole one.
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, &patch)
        .and_then(|()| std::fs::rename(&tmp, &path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("cannot write {}: {e}", path.display())
        })?;
    // The index was only staged for the patch; unstaging leaves the tree as
    // the step left it, and `reset --hard` below discards it anyway.
    Ok(true)
}

/// The `-c core.hooksPath=/dev/null …` every git call here carries: a role
/// can write hooks and config, and the driver must not run them.
fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    git_bytes(dir, args).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

fn git_bytes(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = bounded_git(dir, args)?;
    if !out.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args.first().copied().unwrap_or(""),
            stderr_of(&out)
        ));
    }
    Ok(out.stdout)
}

fn git_text(dir: &Path, args: &[&str]) -> Result<String, String> {
    git(dir, args)
}

fn bounded_git(dir: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    crate::process::bounded_output_with(
        Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(["-c", "core.fsmonitor=false"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0"),
        GIT_TIMEOUT,
    )
    .map_err(|e| format!("git {} failed: {e}", args.first().copied().unwrap_or("")))
}

fn rev_parse(dir: &Path, what: &str) -> Result<String, String> {
    Ok(git(dir, &["rev-parse", what])?.trim().to_string())
}

/// The branch `HEAD` names, or `None` when it is detached.
fn head_branch(dir: &Path) -> Result<Option<String>, String> {
    let out = bounded_git(dir, &["symbolic-ref", "--quiet", "HEAD"])?;
    if !out.status.success() {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text.trim().strip_prefix("refs/heads/").map(str::to_string))
}

fn stderr_of(out: &std::process::Output) -> String {
    let text = String::from_utf8_lossy(&out.stderr);
    let mut cut = text.len().min(2048);
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text[..cut].to_string()
}

fn name_up_to_three(items: &[&str]) -> String {
    let shown = items.iter().take(3).copied().collect::<Vec<_>>().join(", ");
    if items.len() > 3 {
        format!("{shown} and {} more", items.len() - 3)
    } else {
        shown
    }
}

#[cfg(test)]
#[path = "step_git_tests.rs"]
mod tests;
