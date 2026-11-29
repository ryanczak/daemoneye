//! `execute_tool_call`'s arms for the terminal-context tool: `GetShellContext`.
//! A child module of `src/daemon/executor/mod.rs`.

use super::*;

pub(super) fn dispatch(
    call: &PendingCall,
    session_id: Option<&str>,
    shells: &crate::shell::ShellRegistry,
    is_ghost: bool,
) -> anyhow::Result<ToolCallOutcome> {
    // The one owner rule: the ambient block lists the ghost's own shells, so
    // the context it reads matches what list_shells shows it.
    let owner = call_owner(is_ghost, session_id);
    match call {
        PendingCall::GetShellContext { .. } => Ok(ToolCallOutcome::Result(
            knowledge::shells_only_context(shells, &owner),
        )),

        other => anyhow::bail!(
            "{} is not one of the terminal-context tool",
            other.tool_name()
        ),
    }
}
