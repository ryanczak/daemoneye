//! `execute_tool_call`'s arms for the shell readers and observers: `ListShells`, `ReadShell`, `ReadShellScreen`, `FindInShells`, `CloseShell`, `WatchShell`, `ListShellLogs`, `ReadShellLog`.
//! A child module of `src/daemon/executor/mod.rs`; its child `bg_reader` runs
//! the `background: true` reads.

use super::*;
use crate::ai::ShellCall;

#[path = "bg_reader.rs"]
mod bg_reader;

pub(super) async fn dispatch<C>(
    shells_call: &ShellCall,
    client: &mut C,
    session_id: Option<&str>,
    ctx: SessionCtx<'_>,
    is_ghost: bool,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    // The one owner rule: a ghost call's shells are owned by
    // `Owner::Ghost(<session id>)`, so list/find/close see the ghost's own
    // records and the end-of-run teardown closes what it opened.
    let owner = call_owner(is_ghost, session_id);
    let shells = ctx.shells;
    match shells_call {
        // `background: true` returns at once; the wait runs in a daemon task
        // (`bg_reader`). With `background` false the arms below run as ever.
        ShellCall::ReadShellScreen {
            background: true, ..
        }
        | ShellCall::WatchShell {
            background: true, ..
        } => Ok(ToolCallOutcome::Result(bg_reader::start(
            shells_call,
            shells,
            is_ghost,
            session_id,
            ctx.bus,
            ctx.sessions,
        ))),

        ShellCall::ListShells { scope } => Ok(ToolCallOutcome::Result(
            knowledge::list_shells(shells, scope.as_deref(), &owner, crate::shell::now_unix())
                .await,
        )),

        ShellCall::ReadShell {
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

        ShellCall::ReadShellScreen {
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
            super::client::with_keepalive_client(
                client,
                knowledge::read_shell_screen_in(
                    shells,
                    shell,
                    *lines,
                    *scrollback,
                    pattern.as_deref(),
                    *annotated,
                    wait_for.as_deref(),
                    *settle_ms,
                    *timeout_secs,
                    knowledge::SCREEN_TIMEOUT,
                ),
            )
            .await?,
        )),

        ShellCall::FindInShells { pattern, scope } => Ok(ToolCallOutcome::Result(
            knowledge::find_in_shells(shells, pattern, scope.as_deref(), &owner),
        )),

        ShellCall::CloseShell { shell } => Ok(ToolCallOutcome::Result(
            knowledge::close_shell_with(shells, shell, &owner, knowledge::SIGNAL_TIMEOUT).await,
        )),

        ShellCall::WatchShell {
            shell,
            pattern,
            timeout_secs,
            ..
        } => Ok(ToolCallOutcome::Result(
            super::client::with_keepalive_client(
                client,
                knowledge::watch_shell_with(
                    shells,
                    shell,
                    pattern.as_deref(),
                    *timeout_secs,
                    knowledge::WATCH_POLL,
                    knowledge::WATCH_START_GRACE,
                ),
            )
            .await?,
        )),

        ShellCall::ListShellLogs { since, limit } => Ok(ToolCallOutcome::Result(
            knowledge::list_shell_logs(*since, *limit),
        )),

        ShellCall::ReadShellLog {
            log,
            command_index,
            lines,
            filter,
        } => Ok(ToolCallOutcome::Result(knowledge::read_shell_log(
            log,
            *command_index,
            *lines,
            filter.as_deref(),
        ))),
    }
}
