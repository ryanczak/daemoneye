//! `execute_tool_call`'s arms for the shell readers and observers: `ListShells`, `ReadShell`, `ReadShellScreen`, `FindInShells`, `CloseShell`, `WatchShell`, `ListShellLogs`, `ReadShellLog`.
//! A child module of `src/daemon/executor/mod.rs`.

use super::*;

pub(super) async fn dispatch<W>(
    call: &PendingCall,
    tx: &mut W,
    session_id: Option<&str>,
    shells: &crate::shell::ShellRegistry,
    is_ghost: bool,
) -> anyhow::Result<ToolCallOutcome>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    // The one owner rule: a ghost call's shells are owned by
    // `Owner::Ghost(<session id>)`, so list/find/close see the ghost's own
    // records and the end-of-run teardown closes what it opened.
    let owner = call_owner(is_ghost, session_id);
    match &call.kind {
        CallKind::ListShells { scope, .. } => Ok(ToolCallOutcome::Result(
            knowledge::list_shells(shells, scope.as_deref(), &owner, crate::shell::now_unix())
                .await,
        )),

        CallKind::ReadShell {
            shell,
            lines,
            since_command,
            filter,
            ..
        } => Ok(ToolCallOutcome::Result(knowledge::read_shell(
            shells,
            shell,
            *lines,
            *since_command,
            filter.as_deref(),
        ))),

        CallKind::ReadShellScreen {
            shell,
            lines,
            scrollback,
            pattern,
            annotated,
            wait_for,
            settle_ms,
            timeout_secs,
            ..
        } => Ok(ToolCallOutcome::Result(
            crate::daemon::utils::with_keepalive(
                tx,
                knowledge::read_shell_screen(
                    shell,
                    *lines,
                    *scrollback,
                    pattern.as_deref(),
                    *annotated,
                    wait_for.as_deref(),
                    *settle_ms,
                    *timeout_secs,
                ),
            )
            .await?,
        )),

        CallKind::FindInShells { pattern, scope, .. } => Ok(ToolCallOutcome::Result(
            knowledge::find_in_shells(shells, pattern, scope.as_deref(), &owner),
        )),

        CallKind::CloseShell { shell, .. } => Ok(ToolCallOutcome::Result(
            knowledge::close_shell(shell, &owner).await,
        )),

        CallKind::WatchShell {
            shell,
            pattern,
            timeout_secs,
            ..
        } => Ok(ToolCallOutcome::Result(
            crate::daemon::utils::with_keepalive(
                tx,
                knowledge::watch_shell(shell, pattern.as_deref(), *timeout_secs),
            )
            .await?,
        )),

        CallKind::ListShellLogs { since, limit, .. } => Ok(ToolCallOutcome::Result(
            knowledge::list_shell_logs(*since, *limit),
        )),

        CallKind::ReadShellLog {
            log,
            command_index,
            lines,
            filter,
            ..
        } => Ok(ToolCallOutcome::Result(knowledge::read_shell_log(
            log,
            *command_index,
            *lines,
            filter.as_deref(),
        ))),

        _ => anyhow::bail!(
            "{} is not one of the shell readers and observers",
            call.tool_name()
        ),
    }
}
