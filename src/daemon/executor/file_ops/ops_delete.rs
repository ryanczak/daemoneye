//! File operation `delete`: approval prompt, then the local or remote run.

use super::*;

// ---------------------------------------------------------------------------
// operation = "delete"
// ---------------------------------------------------------------------------

pub(in super::super) async fn run_delete<C>(
    shells: &crate::shell::ShellRegistry,
    id: &str,
    path: &str,
    host: &crate::host::HostId,
    session_id: Option<&str>,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::super::super::client::ToolClient,
{
    let spawn = production_spawn_for(host);
    run_delete_with_spawn(shells, id, path, host, session_id, client, spawn).await
}

/// `run_delete` with the spawn seam explicit — tests inject an in-process
/// PTY host here instead of the production ssh spawn.
pub(super) async fn run_delete_with_spawn<C>(
    shells: &crate::shell::ShellRegistry,
    id: &str,
    path: &str,
    host: &crate::host::HostId,
    session_id: Option<&str>,
    client: &mut C,
    spawn: WriteSpawn,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::super::super::client::ToolClient,
{
    // ── Host resolution: `Local` is the daemon host, `Named` a remote ──────
    match host {
        crate::host::HostId::Local => {}
        crate::host::HostId::Named(name) => {
            // We can't read the remote file locally, so show the path only.
            client
                .send(Response::EditFilePrompt {
                    id: id.to_string(),
                    path: format!("{} (remote via host {})", path, name),
                    operation: "delete".to_string(),
                    existing_content: None,
                    new_content: None,
                    dest_path: None,
                    sudo: false,
                    always_asked: false,
                    takes_effect: None,
                })
                .await?;

            if let Err(outcome) = super::super::write::await_edit_file_response(id, client).await? {
                return Ok(outcome);
            }
            let safe_path = super::super::sq_escape(path);
            let cmd = format!(
                "if [ -e '{safe_path}' ]; then rm -- '{safe_path}' && echo 'DE_OK: Deleted {safe_path}'; \
                 else echo 'DE_ERROR: file not found: {safe_path}'; fi; echo '__DE_DONE__'"
            );
            return Ok(execute_remote_host_write(
                RemoteWriteSpec {
                    shells,
                    stat_label: format!("delete_file {}", path),
                    host,
                    cmd,
                    event_name: "file_delete",
                    event_payload: serde_json::json!({
                        "session": session_id.unwrap_or("-"),
                        "path": path,
                        "remote_host": name,
                    }),
                    ok_msg: format!("Deleted {} on host {}.", path, name),
                    unclear_msg: format!(
                        "Delete command completed but result was unclear. Check {} manually.",
                        path
                    ),
                },
                spawn,
                |line| format!("Error deleting {}: {}", path, line),
            )
            .await);
        }
    }

    // ── Local path ────────────────────────────────────────────────────────
    let std_path = match std::fs::canonicalize(path) {
        Ok(p) => p,
        Err(e) => {
            return Ok(ToolCallOutcome::Result(format!(
                "Error: cannot resolve path {}: {}",
                path, e
            )));
        }
    };
    let existing = match super::super::read::read_text_capped(&std_path) {
        Ok(s) => s,
        Err(e) => {
            return Ok(ToolCallOutcome::Result(format!(
                "Error reading {}: {}",
                path, e
            )));
        }
    };

    client
        .send(Response::EditFilePrompt {
            id: id.to_string(),
            path: path.to_string(),
            operation: "delete".to_string(),
            existing_content: Some(existing.clone()),
            new_content: None,
            dest_path: None,
            sudo: false,
            always_asked: false,
            takes_effect: None,
        })
        .await?;

    if let Err(outcome) = super::super::write::await_edit_file_response(id, client).await? {
        return Ok(outcome);
    }

    let cmd_id =
        crate::daemon::stats::start_command(&format!("delete_file {}", path), "foreground");

    if let Err(e) = std::fs::remove_file(&std_path) {
        crate::daemon::stats::finish_command(cmd_id, 1);
        return Ok(ToolCallOutcome::Result(format!(
            "Error deleting {}: {}",
            path, e
        )));
    }

    crate::daemon::stats::finish_command(cmd_id, 0);
    crate::daemon::utils::log_event(
        "file_delete",
        serde_json::json!({ "session": session_id.unwrap_or("-"), "path": path }),
    );
    let line_count = existing.lines().count();
    Ok(ToolCallOutcome::Result(format!(
        "Deleted {}: {} line(s) removed.",
        path, line_count
    )))
}
