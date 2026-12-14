//! `execute_tool_call`'s `run_terminal_command` background arm
//! (`CallKind::Background`, `wait: false`), in two stages: the chat
//! gate, the approval and the ghost route (`dispatch`), and the approved
//! start (`start_approved`). A child module of `src/daemon/executor/mod.rs`.

use super::*;

pub(super) async fn dispatch<C>(
    call: &PendingCall,
    client: &mut C,
    ctx: SessionCtx<'_>,
    ghost_policy: &Option<GhostPolicy>,
    is_ghost: bool,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let SessionCtx {
        session_id,
        sessions,
        shells,
        bus,
        sandboxes,
        ..
    } = ctx;
    let id = &call.id;
    match &call.kind {
        CallKind::Background { cmd, host, .. } => {
            // The PTY shell substrate, the only substrate, for a **chat**
            // session's plain background command. A ghost session (no
            // substrate shell of its own and sandboxed away from the host)
            // falls through to the refusal, which names the missing route.
            if !is_ghost && session_id.is_some() {
                match prompt_and_await_approval(
                    ApprovalRequest {
                        id,
                        cmd,
                        background: true,
                        host: None,
                        user_shell: None,
                        interactive: false,
                        shell_label: None,
                        sudo: None,
                        session_id,
                    },
                    ghost_policy.as_ref(),
                    client,
                )
                .await?
                {
                    Err(outcome) => return Ok(outcome),
                    Ok(cmd_id) => {
                        return start_approved(
                            id, cmd, cmd_id, session_id, sessions, shells, sandboxes, bus, client,
                        )
                        .await;
                    }
                }
            }

            // The PTY shell substrate, the only substrate, for a **ghost**:
            // its remote-host, sandboxed and local PTY branches each live in
            // `ghost_exec::run_background`, and a ghost that fits none of
            // them gets the refusal tail naming the missing route.
            ghost_exec::run_background(
                id,
                cmd,
                host.as_deref(),
                ctx,
                GhostCtx {
                    policy: ghost_policy.as_ref(),
                    is_ghost,
                },
                client,
            )
            .await
        }
        _ => anyhow::bail!(
            "{} is not run_terminal_command's background arm",
            call.tool_name()
        ),
    }
}

/// The approved start: the owner, the chat sandbox or the plain dedicated
/// shell, then the dispatch reply and the completion watcher, or the
/// start-error reply.
#[allow(clippy::too_many_arguments)]
async fn start_approved<C>(
    id: &str,
    cmd: &str,
    cmd_id: usize,
    session_id: Option<&str>,
    sessions: &SessionStore,
    shells: &crate::shell::ShellRegistry,
    sandboxes: &super::ghost_sandbox::SandboxState,
    bus: &Arc<crate::bus::Bus>,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let owner = chat_owner(session_id);
    let max_per_owner = crate::config::current().shells.max_per_owner;
    let sandboxed = chat_sandbox::chat_sandbox_enabled(&crate::config::current().sandbox);
    let started = if sandboxed {
        bg_shell::start_background_sandboxed(
            sandboxes,
            shells,
            owner.clone(),
            session_id.unwrap_or_default(),
            cmd,
            max_per_owner,
        )
        .await
    } else {
        bg_shell::start_background(shells, owner.clone(), cmd, max_per_owner).await
    };
    match started {
        Ok((start, handle)) => {
            // The command was dispatched; its real exit code is
            // not known yet and the stats row is about
            // dispatch, not outcome.
            crate::daemon::stats::finish_command(cmd_id, 0);
            let text = format!(
                "Running in background on shell {} (run {}). The result is \
                                     not available yet — it will be delivered later as a \
                                     [Background Task Completed] message. Continue with other \
                                     work or end your turn; do not poll for it.",
                start.shell_id.as_str(),
                start.run_id
            );
            client
                .send(Response::ToolResult {
                    tool_call_id: id.to_string(),
                    output: text.clone(),
                })
                .await?;
            crate::daemon::utils::log_shell_command(
                session_id,
                start.shell_id.as_str(),
                false,
                cmd,
                "approved",
                None,
                &text,
            );
            let close_owner = owner.clone();
            let close_reg = shells.clone();
            let close_bus = bus.clone();
            if sandboxed {
                tokio::spawn(bg_shell::await_notify_and_close(
                    close_bus,
                    sessions.clone(),
                    session_id.map(|s| s.to_string()).unwrap_or_default(),
                    cmd.to_string(),
                    start,
                    handle,
                    move |id: crate::shell::ShellId| async move {
                        let closed = crate::daemon::executor::knowledge::close_shell_with(
                            &close_reg,
                            id.as_str(),
                            &close_owner,
                            std::time::Duration::from_secs(5),
                        )
                        .await;
                        log::debug!("background shell {id} close: {closed}");
                    },
                ));
            } else {
                let bg_bus = bus.clone();
                tokio::spawn(bg_shell::await_notify_and_close_when_done(
                    bg_bus,
                    sessions.clone(),
                    session_id.map(|s| s.to_string()).unwrap_or_default(),
                    cmd.to_string(),
                    start,
                    handle,
                    move |id: crate::shell::ShellId| async move {
                        let closed = crate::daemon::executor::knowledge::close_shell_with(
                            &close_reg,
                            id.as_str(),
                            &close_owner,
                            std::time::Duration::from_secs(5),
                        )
                        .await;
                        log::debug!("background shell {id} close: {closed}");
                    },
                ));
            }
            Ok(ToolCallOutcome::Result(text))
        }
        Err(e) => {
            let shell_id = crate::shell::registry_lookup(shells, &owner, |sid| sid.to_string())
                .unwrap_or_else(|| "s?".to_string());
            let msg = format!(
                "Error starting background command in shell {shell_id}: \
                                     {e:#}. Nothing was started, so retrying is safe."
            );
            crate::daemon::stats::finish_command(cmd_id, 1);
            client
                .send(Response::ToolResult {
                    tool_call_id: id.to_string(),
                    output: msg.clone(),
                })
                .await?;
            crate::daemon::utils::log_shell_command(
                session_id,
                &shell_id,
                false,
                cmd,
                "shell-error",
                Some(-1),
                &msg,
            );
            Ok(ToolCallOutcome::Result(msg))
        }
    }
}
