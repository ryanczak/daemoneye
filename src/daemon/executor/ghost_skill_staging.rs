//! `stage_skill`: copy one activated skill directory into a sandboxed
//! ghost's sandbox at [`crate::shell::sbx::STAGED_SKILLS_DIR`]`/<name>/`,
//! as `stage_script` stages scripts into `/de/scripts/`. A child module of
//! `src/daemon/executor/mod.rs`.
//!
//! The `daemoneye` mixin creates `/de/skills` at create time; this module
//! makes the skill's own directory tree with one `mkdir -p`, then copies
//! each regular file with one `sbx cp`. It fails closed: any unsafe name,
//! any symlink in the directory, or any `sbx` call that exits non-zero
//! refuses the activation with a `skill staging failed for <name>:` reason
//! and nothing after the failed call runs.

use crate::shell::{SbxRunner, VmRun};

/// Walk `host_dir` (dot entries skipped, symlinks refused) and return the
/// subdirectory paths to create and the regular files to copy, as
/// `(absolute host path, relative path)` pairs in walk order.
fn inventory(
    root: &std::path::Path,
    dir: &std::path::Path,
    dirs: &mut Vec<String>,
    files: &mut Vec<(std::path::PathBuf, String)>,
) -> Result<(), String> {
    let read = std::fs::read_dir(dir).map_err(|e| format!("reading {}: {e}", dir.display()))?;
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            return Err(format!(
                "{} is a symlink; a skill with a symlink cannot be staged",
                rel.display()
            ));
        }
        if ft.is_dir() {
            dirs.push(rel.to_string_lossy().into_owned());
            inventory(root, &path, dirs, files)?;
        } else if ft.is_file() {
            let rel = rel.to_string_lossy().into_owned();
            files.push((path, rel));
        }
    }
    Ok(())
}

/// Copy the skill directory `host_dir` (the host directory of the skill
/// named `name`) into `sandbox` at `/de/skills/<name>/`. Dot entries are
/// skipped; a symlink anywhere refuses; one `mkdir -p` names the skill's
/// directory and every subdirectory before the first `cp`; in a cloud
/// sandbox each file with an execute bit is `chmod 700`ed after its copy
/// (a cloud `cp` drops the mode). Fails closed: `Err` is an operator-facing
/// reason starting `skill staging failed for <name>:`, and nothing after
/// the failed call runs.
pub async fn stage_skill(
    run: &SbxRunner,
    sandbox: &str,
    name: &str,
    host_dir: &std::path::Path,
) -> Result<(), String> {
    let fail = |detail: String| format!("skill staging failed for {name}: {detail}");
    if !crate::shell::sbx::script_name_is_safe(name) || name.contains("..") {
        return Err(fail(format!("`{name}` is not a stageable skill name")));
    }
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    inventory(host_dir, host_dir, &mut dirs, &mut files).map_err(fail)?;
    for (_, rel) in &files {
        if rel.split('/').any(|part| part == "..") {
            return Err(fail(format!("`{rel}` is not a stageable path")));
        }
    }
    let staged = format!("{}/{name}", crate::shell::sbx::STAGED_SKILLS_DIR);
    let cloud = crate::shell::sbx::is_cloud_sandbox(sandbox);
    let mut mkdir_args: Vec<&str> = vec!["mkdir", "-p", staged.as_str()];
    let dir_args: Vec<String> = dirs.iter().map(|d| format!("{staged}/{d}")).collect();
    for d in &dir_args {
        mkdir_args.push(d.as_str());
    }
    let out: VmRun = run(crate::shell::sbx::exec_args(sandbox, &mkdir_args)).await;
    if out.code != Some(0) {
        return Err(fail(out.stderr.trim().to_string()));
    }
    for (host_path, rel) in &files {
        let target = format!("{staged}/{rel}");
        let copy = run(crate::shell::sbx::stage_cp_args(
            &host_path.to_string_lossy(),
            sandbox,
            &target,
        ))
        .await;
        if copy.code != Some(0) {
            return Err(fail(copy.stderr.trim().to_string()));
        }
        if cloud && is_executable(host_path) {
            let chmod = run(crate::shell::sbx::exec_args(
                sandbox,
                &["chmod", "700", &target],
            ))
            .await;
            if chmod.code != Some(0) {
                return Err(fail(format!("chmod: {}", chmod.stderr.trim())));
            }
        }
    }
    Ok(())
}

/// Whether `path` carries any execute bit on the host.
#[cfg(unix)]
fn is_executable(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(_path: &std::path::Path) -> bool {
    false
}

#[cfg(test)]
#[path = "ghost_skill_staging_tests.rs"]
mod tests;
