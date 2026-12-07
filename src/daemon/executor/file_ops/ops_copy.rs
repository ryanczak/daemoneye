//! File operation `copy`: approval prompt, then the local or remote run.

use super::*;

// ---------------------------------------------------------------------------
// operation = "copy"
// ---------------------------------------------------------------------------

pub(in super::super) async fn run_copy<C>(
    shells: &crate::shell::ShellRegistry,
    id: &str,
    src_path: &str,
    dest_path: Option<&str>,
    host: &crate::host::HostId,
    session_id: Option<&str>,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::super::super::client::ToolClient,
{
    let spawn = production_spawn_for(host);
    run_copy_with_spawn(
        shells, id, src_path, dest_path, host, session_id, client, spawn,
    )
    .await
}

/// The one dest-exists message, shared by the local check (before the
/// approval prompt) and the remote branch's handling of its `DE_ERROR:`
/// line (after it) — M31 finding #37.
pub(super) fn dest_exists_message(dest: &str) -> String {
    format!(
        "Error: destination already exists: {}. Remove it first or choose a different path.",
        dest
    )
}

/// `run_copy` with the spawn seam explicit — tests inject an in-process PTY
/// host here instead of the production ssh spawn.
#[allow(clippy::too_many_arguments)]
pub(super) async fn run_copy_with_spawn<C>(
    shells: &crate::shell::ShellRegistry,
    id: &str,
    src_path: &str,
    dest_path: Option<&str>,
    host: &crate::host::HostId,
    session_id: Option<&str>,
    client: &mut C,
    spawn: WriteSpawn,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::super::super::client::ToolClient,
{
    let dest = match dest_path {
        Some(d) if !d.is_empty() => d,
        _ => {
            return Ok(ToolCallOutcome::Result(
                "Error: dest_path is required for operation=\"copy\".".to_string(),
            ));
        }
    };

    if dest.contains("..") || !std::path::Path::new(dest).is_absolute() {
        return Ok(ToolCallOutcome::Result(
            "Error: dest_path must be an absolute path and must not contain '..'.".to_string(),
        ));
    }

    // ── Host resolution: `Local` is the daemon host, `Named` a remote ──────
    match host {
        crate::host::HostId::Local => {}
        crate::host::HostId::Named(name) => {
            return run_remote_copy(
                shells, id, src_path, dest, host, name, session_id, client, spawn,
            )
            .await;
        }
    }

    // ── Local path ────────────────────────────────────────────────────────
    let src_std = match std::fs::canonicalize(src_path) {
        Ok(p) => p,
        Err(e) => {
            return Ok(ToolCallOutcome::Result(format!(
                "Error: cannot resolve source path {}: {}",
                src_path, e
            )));
        }
    };

    // Block copying out of, or into, the daemoneye config dir (M36 S7: the
    // destination was unchecked, and the source compared against the raw path).
    let src_guarded = super::super::in_daemoneye_dir(src_path);
    let dest_guarded = super::super::in_daemoneye_dir(dest);
    if src_guarded || dest_guarded {
        return Ok(ToolCallOutcome::Result(
            "Error: edit_file cannot access the daemoneye configuration directory.".to_string(),
        ));
    }

    let dest_std = std::path::Path::new(dest);
    if dest_std.exists() {
        return Ok(ToolCallOutcome::Result(dest_exists_message(dest)));
    }

    let source_content = match super::super::read::read_text_capped(&src_std) {
        Ok(s) => s,
        Err(e) => {
            return Ok(ToolCallOutcome::Result(format!(
                "Error reading source {}: {}",
                src_path, e
            )));
        }
    };

    client
        .send(Response::EditFilePrompt {
            id: id.to_string(),
            path: src_path.to_string(),
            operation: "copy".to_string(),
            existing_content: None,
            new_content: Some(source_content.clone()),
            dest_path: Some(dest.to_string()),
            sudo: false,
            always_asked: false,
            takes_effect: None,
        })
        .await?;

    if let Err(outcome) = super::super::write::await_edit_file_response(id, client).await? {
        return Ok(outcome);
    }

    Ok(commit_local_copy(
        src_path,
        dest,
        dest_std,
        &source_content,
        session_id,
    ))
}

#[allow(clippy::too_many_arguments)]
async fn run_remote_copy<C>(
    shells: &crate::shell::ShellRegistry,
    id: &str,
    src_path: &str,
    dest: &str,
    host: &crate::host::HostId,
    name: &str,
    session_id: Option<&str>,
    client: &mut C,
    spawn: WriteSpawn,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::super::super::client::ToolClient,
{
    client
        .send(Response::EditFilePrompt {
            id: id.to_string(),
            path: format!("{} (remote via host {})", src_path, name),
            operation: "copy".to_string(),
            existing_content: None,
            new_content: None,
            dest_path: Some(format!("{} (remote via host {})", dest, name)),
            sudo: false,
            always_asked: false,
            takes_effect: None,
        })
        .await?;

    if let Err(outcome) = super::super::write::await_edit_file_response(id, client).await? {
        return Ok(outcome);
    }

    let safe_src = super::super::sq_escape(src_path);
    let safe_dst = super::super::sq_escape(dest);
    let cmd = format!(
        "if [ ! -e '{safe_src}' ]; then echo 'DE_ERROR: source not found: {safe_src}'; \
         elif [ -e '{safe_dst}' ]; then echo 'DE_ERROR: destination already exists: {safe_dst}'; \
         else cp -n -- '{safe_src}' '{safe_dst}' && echo 'DE_OK: Copied {safe_src} to {safe_dst}' \
         || echo 'DE_ERROR: cp failed'; fi; echo '__DE_DONE__'"
    );
    Ok(execute_remote_host_write(
        RemoteWriteSpec {
            shells,
            stat_label: format!("copy_file {} {}", src_path, dest),
            host,
            cmd,
            event_name: "file_copy",
            event_payload: serde_json::json!({
                "session": session_id.unwrap_or("-"),
                "src": src_path,
                "dest": dest,
                "remote_host": name,
            }),
            ok_msg: format!("Copied {} to {} on host {}.", src_path, dest, name),
            unclear_msg: format!(
                "Copy command completed but result was unclear. Check {} manually.",
                dest
            ),
        },
        spawn,
        |line| {
            if line.starts_with("DE_ERROR: destination already exists: ") {
                dest_exists_message(dest)
            } else {
                format!("Error copying {} to {}: {}", src_path, dest, line)
            }
        },
    )
    .await)
}

fn commit_local_copy(
    src_path: &str,
    dest: &str,
    dest_std: &std::path::Path,
    source_content: &str,
    session_id: Option<&str>,
) -> ToolCallOutcome {
    let cmd_id = crate::daemon::stats::start_command(
        &format!("copy_file {} {}", src_path, dest),
        "foreground",
    );

    if let Some(parent) = dest_std.parent()
        && !parent.as_os_str().is_empty()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        crate::daemon::stats::finish_command(cmd_id, 1);
        return ToolCallOutcome::Result(format!("Error creating destination directory: {}", e));
    }

    let (tmp_path, mut tmp_file) = match copy::exclusive_temp_file(dest_std) {
        Ok(opened) => opened,
        Err(msg) => {
            crate::daemon::stats::finish_command(cmd_id, 1);
            return ToolCallOutcome::Result(msg);
        }
    };
    if let Err(e) = std::io::Write::write_all(&mut tmp_file, source_content.as_bytes()) {
        let _ = std::fs::remove_file(&tmp_path);
        crate::daemon::stats::finish_command(cmd_id, 1);
        return ToolCallOutcome::Result(format!("Error writing temp file: {}", e));
    }
    if let Err(e) = std::fs::rename(&tmp_path, dest_std) {
        let _ = std::fs::remove_file(&tmp_path);
        crate::daemon::stats::finish_command(cmd_id, 1);
        return ToolCallOutcome::Result(format!("Error committing copy: {}", e));
    }

    crate::daemon::stats::finish_command(cmd_id, 0);
    crate::daemon::utils::log_event(
        "file_copy",
        serde_json::json!({ "session": session_id.unwrap_or("-"), "src": src_path, "dest": dest }),
    );
    let line_count = source_content.lines().count();
    ToolCallOutcome::Result(format!(
        "Copied {} to {}: {} line(s).",
        src_path, dest, line_count
    ))
}

/// Open a fresh temp file beside `dest`: the name comes from
/// [`copy_tmp_path`] (random, ending `.de_tmp`), and `create_new` is
/// `O_CREAT|O_EXCL`, so a planted symlink at any predictable name is
/// refused instead of followed. The mode is 0600 regardless of umask.
pub(super) fn exclusive_temp_file(
    dest: &std::path::Path,
) -> Result<(std::path::PathBuf, std::fs::File), String> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let tmp_path = copy_tmp_path(dest);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp_path)
        .map_err(|e| format!("Error creating temp file {}: {}", tmp_path.display(), e))?;
    Ok((tmp_path, file))
}

/// Write `content` through an exclusive temp and rename it over `dest`,
/// removing the temp on any failure after the open.
pub(super) fn write_via_exclusive_temp(
    dest: &std::path::Path,
    content: &str,
) -> Result<(), String> {
    let (tmp_path, mut file) = exclusive_temp_file(dest)?;
    let fail = |msg: String, tmp: &std::path::Path| -> Result<(), String> {
        let _ = std::fs::remove_file(tmp);
        Err(msg)
    };
    use std::io::Write as _;
    if let Err(e) = file.write_all(content.as_bytes()) {
        return fail(format!("Error writing temp file: {}", e), &tmp_path);
    }
    if let Err(e) = std::fs::rename(&tmp_path, dest) {
        return fail(format!("Error committing the file: {}", e), &tmp_path);
    }
    Ok(())
}

/// The temp file a local copy writes before renaming into `dest`. It lives
/// beside the destination — the rename must stay on one filesystem — and is
/// unique per call: the extension is not replaced, because two copies whose
/// destinations share a stem (`/d/b.txt` and `/d/b.md`) would otherwise share
/// one temp path and clobber each other's temp file (M31 finding #40).
pub(super) fn copy_tmp_path(dest: &std::path::Path) -> std::path::PathBuf {
    let stem = dest.file_name().and_then(|n| n.to_str()).unwrap_or("dest");
    let name = format!("{stem}.{}.de_tmp", uuid::Uuid::new_v4().simple());
    dest.with_file_name(name)
}
