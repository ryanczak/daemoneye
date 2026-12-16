//! `/sandbox <profile> [agent]`: open a PTY shell owned by the user inside a
//! fresh sandbox built from the named `[sandbox.profile.<name>]`. The caller
//! of every one is the **user**, so there is no approval panel — the same
//! rule `/shell` runs under. The refusals are the engine's own
//! (`sandbox_shell_refusal`), each decided before any `sbx` call.

use anyhow::Result;

use crate::daemon::utils::send_response_split;
use crate::ipc::Response;

/// Open a sandbox shell for the user: refuse through the engine's own gate,
/// then run the engine's open with `Owner::User`, the configured size
/// defaults and the per-owner cap, and the production spawn. Answers with
/// the new shell's id, or the refusal.
pub(crate) async fn handle_sandbox_open<W, F, Fut>(
    tx: &mut W,
    sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState,
    shells: &crate::shell::ShellRegistry,
    profile: &str,
    agent: Option<&str>,
    spawn: F,
) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
    F: FnOnce(crate::shell::ShellId, String) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    let cfg = crate::config::current();
    if let Some(refusal) =
        crate::daemon::executor::shell_sandbox::sandbox_shell_refusal(&cfg.sandbox, profile, agent)
    {
        send_response_split(tx, Response::Error(refusal)).await?;
        return Ok(());
    }
    let run = sandboxes.sbx_runner();
    let size = cfg.shells.size();
    let response = match crate::daemon::executor::shell_sandbox::open_sandbox_shell_with(
        sandboxes,
        &run,
        &cfg.sandbox,
        shells,
        crate::shell::Owner::User,
        cfg.shells.max_per_owner,
        profile,
        agent,
        size.0,
        size.1,
        spawn,
    )
    .await
    {
        Ok(opened) => Response::ShellOpened {
            id: opened.shell_id.as_str().to_string(),
        },
        Err(msg) => Response::Error(msg),
    };
    send_response_split(tx, response).await?;
    Ok(())
}

#[cfg(test)]
#[path = "sandbox_open_tests.rs"]
mod tests;
