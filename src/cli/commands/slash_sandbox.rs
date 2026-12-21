//! The `/sandbox` slash command: a bare `/sandbox` lists the live sandbox
//! shells and the configured profile names; `/sandbox <profile> [agent]`
//! opens a user-owned sandbox shell and attaches to it.

use super::*;

use crate::cli::input::AsyncStdin;
use crate::cli::render_ratatui::RatatuiRendererStdout;
use crate::ipc::{Request, Response, ShellInfo};

/// What a `/sandbox …` line asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SandboxCommand<'a> {
    /// A bare `/sandbox`: list the sandbox shells and the profiles.
    List,
    /// `/sandbox <profile> [agent]`: open and attach.
    Open {
        profile: &'a str,
        agent: Option<&'a str>,
    },
    /// Too many words: the usage line.
    Usage,
}

/// What the arguments of a `/sandbox` line ask for.
pub(crate) fn sandbox_command(rest: &str) -> SandboxCommand<'_> {
    let mut words = rest.split_whitespace();
    match (words.next(), words.next(), words.next()) {
        (None, _, _) => SandboxCommand::List,
        (Some(profile), agent, None) => SandboxCommand::Open { profile, agent },
        (Some(_), _, Some(_)) => SandboxCommand::Usage,
    }
}

/// `/sandbox`'s list body: only the sandbox shells, then the configured
/// profile names. Pure so it can be tested without a daemon.
pub(super) fn render_sandbox_list(
    shells: &[ShellInfo],
    session_id: &str,
    now_unix: u64,
) -> Vec<String> {
    let sandbox_shells: Vec<ShellInfo> = shells
        .iter()
        .filter(|s| s.sandbox.is_some())
        .cloned()
        .collect();
    let mut body = if sandbox_shells.is_empty() {
        vec!["no sandbox shells — /sandbox <profile> [agent] opens one".to_string()]
    } else {
        render_shell_list(&sandbox_shells, session_id, now_unix)
    };
    let mut profiles: Vec<String> = crate::config::current()
        .sandbox
        .profile
        .keys()
        .cloned()
        .collect();
    profiles.sort();
    if profiles.is_empty() {
        body.push("profiles: none configured".to_string());
    } else {
        body.push(format!("profiles: {}", profiles.join(", ")));
    }
    body
}

/// A bare `/sandbox`: list the live sandbox shells and the profile names,
/// committed as a `sandbox` panel the way `/shells` commits its panel.
async fn sandbox_list(ctx: SlashCtx<'_>) {
    match request_once(Request::ShellList).await {
        Ok(Response::ShellList { shells }) => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let body = render_sandbox_list(&shells, ctx.session_id, now);
            let _ = ctx.renderer.commit_panel("sandbox", &body, false);
        }
        Ok(other) => render_error(ctx.renderer, other),
        Err(e) => note(ctx.renderer, &format!("✗ {e}")),
    }
}

/// `/sandbox <profile> [agent]`: ask the daemon for the shell, then attach
/// to it — the same attach `/shell` hands back to.
async fn sandbox_open_and_attach(
    profile: &str,
    agent: Option<&str>,
    stdin: &AsyncStdin,
    sigwinch: &mut tokio::signal::unix::Signal,
    renderer: &mut RatatuiRendererStdout,
) {
    // The create takes several seconds; say so before the wait.
    let _ = renderer.commit(&format!(
        "  ⧉ opening a sandbox from profile {profile} — the create takes a few seconds\n"
    ));
    let opened = request_once(Request::SandboxOpen {
        profile: profile.to_string(),
        agent: agent.map(str::to_string),
    })
    .await;
    match opened {
        Ok(Response::ShellOpened { id }) => {
            if let Err(e) = crate::cli::attach::run_attach(stdin, sigwinch, renderer, &id).await {
                let _ = renderer.commit(&format!("  ✗ attach {id}: {e}\n"));
            }
        }
        Ok(Response::Error(msg)) => {
            let _ = renderer.commit(&format!("  ✗ sandbox: {msg}\n"));
        }
        Ok(other) => {
            let _ = renderer.commit(&format!("  ✗ sandbox: unexpected reply {}\n", other.kind()));
        }
        Err(e) => {
            let _ = renderer.commit(&format!("  ✗ sandbox: {e}\n"));
        }
    }
}

/// `/sandbox [profile] [agent]`.
pub(crate) async fn cmd_sandbox(
    rest: &str,
    ctx: SlashCtx<'_>,
    stdin: &AsyncStdin,
    sigwinch: &mut tokio::signal::unix::Signal,
) {
    match sandbox_command(rest) {
        SandboxCommand::List => sandbox_list(ctx).await,
        SandboxCommand::Usage => note(
            ctx.renderer,
            &crate::slash_commands::usage(row(Command::Sandbox)),
        ),
        SandboxCommand::Open { profile, agent } => {
            sandbox_open_and_attach(profile, agent, stdin, sigwinch, ctx.renderer).await;
        }
    }
}
