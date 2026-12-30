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
                let place = background_place(&crate::config::current().sandbox, host.as_deref());
                match prompt_and_await_approval(
                    ApprovalRequest {
                        id,
                        cmd,
                        background: true,
                        host: None,
                        user_shell: None,
                        interactive: false,
                        shell_label: Some(background_gate_label(place)),
                        sudo: None,
                        is_send_input: false,
                        escape: place == BackgroundPlace::DaemonHost { escape: true },
                        session_id,
                    },
                    ghost_policy.as_ref(),
                    ctx.human,
                    sessions,
                    client,
                )
                .await?
                {
                    Err(outcome) => return Ok(outcome),
                    Ok(cmd_id) => {
                        let sandboxed = place == BackgroundPlace::ChatSandbox;
                        return start_approved(
                            id, cmd, cmd_id, session_id, sessions, shells, sandboxes, bus,
                            sandboxed, client,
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

/// Where a chat's `wait: false` command starts (M52 phase-11h).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BackgroundPlace {
    /// The session's chat sandbox.
    ChatSandbox,
    /// A plain dedicated shell on the daemon host; `escape` when it leaves
    /// the chat sandbox, so it is asked through `sandbox_escape`.
    DaemonHost { escape: bool },
}

/// The pure decision: with the chat sandbox off, the daemon host as always;
/// with it on, the chat sandbox unless the call's `host` is a local
/// spelling (`"localhost"`, `"local"`), which leaves it for this command.
fn background_place(cfg: &crate::config::SandboxConfig, host_arg: Option<&str>) -> BackgroundPlace {
    if !super::chat_sandbox::chat_sandbox_enabled(cfg) {
        return BackgroundPlace::DaemonHost { escape: false };
    }
    if host_arg.is_some_and(crate::host::HostId::is_local_spelling) {
        BackgroundPlace::DaemonHost { escape: true }
    } else {
        BackgroundPlace::ChatSandbox
    }
}

/// The label the background command's approval panel is titled with, sent on
/// the gate call so a `wait: false` command names where it will run: the
/// chat sandbox's label (`agent@sbx-<chat_profile>:new`) in the chat
/// sandbox, else the local label with `:new`. A chat `wait: false` never
/// runs on a configured host (`collect_terminal_tool_call` keeps only a
/// local spelling), so there is no host label.
fn background_gate_label(place: BackgroundPlace) -> String {
    let shell = Some("new");
    let cfg = crate::config::current().sandbox.clone();
    if place == BackgroundPlace::ChatSandbox {
        return super::shell_label::profile_sandbox_label(&cfg, &cfg.chat_profile, shell);
    }
    super::shell_label::shell_where_label(
        Some(&super::shell_label::local_username()),
        &crate::daemon::utils::daemon_hostname(),
        shell,
    )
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
    sandboxed: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let owner = chat_owner(session_id);
    let max_per_owner = crate::config::current().shells.max_per_owner;
    let started = if sandboxed {
        let r: anyhow::Result<(bg_shell::BackgroundStart, crate::shell::CommandHandle)> =
            super::client::with_keepalive_client(
                client,
                bg_shell::start_background_sandboxed(
                    sandboxes,
                    shells,
                    owner.clone(),
                    session_id.unwrap_or_default(),
                    cmd,
                    max_per_owner,
                ),
            )
            .await
            .and_then(std::convert::identity);
        r
    } else {
        let prompts = shell_exec::SudoPromptArgs {
            id: id.to_string(),
            client: &mut *client,
        };
        bg_shell::start_background(shells, owner.clone(), cmd, max_per_owner, prompts).await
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
            // A client that is gone does not stop the command, so the watcher
            // below must start before this error returns.
            let sent = client
                .send(Response::ToolResult {
                    tool_call_id: id.to_string(),
                    output: text.clone(),
                })
                .await;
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
            sent?;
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

#[cfg(test)]
mod tests {
    /// M52 phase-11h: a chat's `wait: false` with `host: "localhost"`
    /// leaves the chat sandbox for a plain host shell, asked as an escape;
    /// with `host` omitted it stays in the sandbox; with the chat sandbox
    /// off it is the daemon host with no escape either way.
    #[test]
    fn a_background_localhost_command_leaves_the_chat_sandbox() {
        use super::{BackgroundPlace, background_place};
        let on = crate::config::SandboxConfig {
            enabled: true,
            ..Default::default()
        };
        assert_eq!(
            background_place(&on, Some("localhost")),
            BackgroundPlace::DaemonHost { escape: true }
        );
        assert_eq!(background_place(&on, None), BackgroundPlace::ChatSandbox);
        let off = crate::config::SandboxConfig {
            chat: false,
            ..on.clone()
        };
        assert_eq!(
            background_place(&off, Some("localhost")),
            BackgroundPlace::DaemonHost { escape: false }
        );
        assert_eq!(
            background_place(&off, None),
            BackgroundPlace::DaemonHost { escape: false }
        );
    }

    use super::*;
    use crate::ai::types::CallKind;
    use crate::config::Config;
    use crate::daemon::executor::client::StreamClient;
    use crate::daemon::executor::ghost_sandbox::SandboxState;
    use crate::daemon::run::RunRegistry;
    use crate::daemon::session::{SessionEntry, SessionStore, with_sessions};
    use crate::ipc::{Request, Response};
    use crate::shell::ShellRegistry;
    use std::sync::Arc;

    /// Writes `etc/config.toml` under the test HOME, the way
    /// `dispatch_open_shell.rs`'s tests do: no handle is installed in tests,
    /// so `crate::config::current()` re-reads this file on every call and
    /// the gate sees what was written.
    fn write_config(text: &str) {
        Config::ensure_dirs().ok();
        std::fs::write(crate::config::etc_dir().join("config.toml"), text)
            .expect("write config.toml");
    }

    /// The reply the approval prompt reads: an approved `ApprovalResponse`.
    fn approved_reply() -> Vec<u8> {
        let mut line = serde_json::to_string(&Request::ApprovalResponse {
            id: "bg-ka".to_string(),
            answer: crate::ipc::ApprovalAnswer::Once,
        })
        .expect("ApprovalResponse serialises");
        line.push('\n');
        line.into_bytes()
    }

    /// A refusal of the `bg-ka` call: the gate frame is sent, nothing starts.
    fn denied_reply() -> Vec<u8> {
        let mut line = serde_json::to_string(&Request::ApprovalResponse {
            id: "bg-ka".to_string(),
            answer: crate::ipc::ApprovalAnswer::Deny,
        })
        .expect("ApprovalResponse serialises");
        line.push('\n');
        line.into_bytes()
    }

    #[tokio::test(start_paused = true)]
    async fn a_background_start_waiting_on_the_gate_sends_keepalives() {
        let (_home, _dir) = crate::test_home();
        // `commands` defaults to `allow`; this test waits on the gate, so it
        // asks.
        let _ask = crate::daemon::executor::command_gate::approvals_guard(
            crate::config::approvals::ApprovalsConfig {
                commands: crate::config::approvals::GateSetting::new(
                    crate::config::approvals::ApprovalMode::Ask,
                ),
                ..crate::config::approvals::ApprovalsConfig::default()
            },
        );
        write_config("[sandbox]\nenabled = true\n");
        let sandboxes = SandboxState::default();
        sandboxes.close_startup_gate();
        let sessions = SessionStore::new();
        with_sessions(&sessions, |store| {
            store.insert("bg-ka".to_string(), SessionEntry::new_interactive());
        });
        let shells = ShellRegistry::default();
        let bus = Arc::new(crate::bus::Bus::new());
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(approved_reply()));
        let mut out: Vec<u8> = Vec::new();
        let mut client = StreamClient::new(&mut out, &mut reader);
        let call = PendingCall {
            id: "bg-ka".to_string(),
            thought_signature: None,
            kind: CallKind::Background {
                cmd: "echo done".to_string(),
                host: None,
            },
        };
        let ctx = SessionCtx {
            session_id: Some("bg-ka"),
            sessions: &sessions,
            shells: &shells,
            bus: &bus,
            sandboxes: &sandboxes,
            mcp: &crate::mcp::McpSupervisor::new(),
            cancel: None,
            daemon: None,
            runs: &RunRegistry::default(),
            human: true,
        };
        let ghost_policy = Option::<GhostPolicy>::None;
        let outcome = dispatch(&call, &mut client, ctx, &ghost_policy, false)
            .await
            .expect("dispatch must not error");
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("expected a Result");
        };
        let frames: Vec<Response> = String::from_utf8_lossy(&out)
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("a Response frame"))
            .collect();
        let keepalives = frames
            .iter()
            .filter(|f| matches!(f, Response::KeepAlive))
            .count();
        assert!(
            keepalives >= 1,
            "the gate wait keeps the connection alive: {frames:?}"
        );
        let result = frames
            .iter()
            .find_map(|f| match f {
                Response::ToolResult { output, .. } => Some(output),
                _ => None,
            })
            .expect("the start-error reply lands");
        assert!(
            result.contains("startup sandbox sweep"),
            "the refusal names the sweep: {result}"
        );
        assert!(
            text.contains("startup sandbox sweep"),
            "the outcome is the start-error reply: {text}"
        );
        assert!(
            crate::shell::with_shells(&shells, |s| s.is_empty()),
            "no shell was opened: the gate wait comes before the preflight"
        );
    }

    /// The gate frame's `where_label` names where the command will run: the
    /// chat sandbox's label with the sandbox on (`[sandbox] chat` on), the
    /// local label with it off. A host's label with `:new` when one is
    /// named. The frames are read from what `dispatch` wrote.
    #[tokio::test(start_paused = true)]
    async fn a_background_command_panel_names_where_it_runs() {
        let label_of = |out: &[u8]| -> Option<String> {
            std::io::BufRead::lines(std::io::Cursor::new(out))
                .map_while(Result::ok)
                .find_map(|l| match serde_json::from_str::<Response>(&l).ok()? {
                    Response::ApprovalPrompt(frame) => frame.where_label,
                    _ => None,
                })
        };
        let (_home, _dir) = crate::test_home();
        let _ask = crate::daemon::executor::command_gate::approvals_guard(
            crate::config::approvals::ApprovalsConfig {
                commands: crate::config::approvals::GateSetting::new(
                    crate::config::approvals::ApprovalMode::Ask,
                ),
                ..crate::config::approvals::ApprovalsConfig::default()
            },
        );
        let sessions = SessionStore::new();
        with_sessions(&sessions, |store| {
            store.insert("bg-ka".to_string(), SessionEntry::new_interactive());
        });
        let shells = ShellRegistry::default();
        let bus = Arc::new(crate::bus::Bus::new());
        let sandboxes = SandboxState::default();
        sandboxes.close_startup_gate();
        let mcp = crate::mcp::McpSupervisor::new();
        let runs = RunRegistry::default();
        let ghost_policy = Option::<GhostPolicy>::None;
        let call_of = |host: Option<String>| PendingCall {
            id: "bg-ka".to_string(),
            thought_signature: None,
            kind: CallKind::Background {
                cmd: "echo done".to_string(),
                host,
            },
        };

        let run = async |cfg: &str| -> String {
            write_config(cfg);
            let call = call_of(None);
            let mut out: Vec<u8> = Vec::new();
            let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(denied_reply()));
            let mut client = StreamClient::new(&mut out, &mut reader);
            let ctx = SessionCtx {
                session_id: Some("bg-ka"),
                sessions: &sessions,
                shells: &shells,
                bus: &bus,
                sandboxes: &sandboxes,
                mcp: &mcp,
                cancel: None,
                daemon: None,
                runs: &runs,
                human: true,
            };
            let _ = dispatch(&call, &mut client, ctx, &ghost_policy, false).await;
            String::from_utf8(out).expect("frames are utf-8")
        };

        let label = label_of(run("[sandbox]\nenabled = true\n").await.as_bytes())
            .expect("the gate frame is sent");
        assert!(
            label.starts_with("agent@sbx-chat:new"),
            "the chat sandbox's label with `[sandbox] chat` on: {label}"
        );

        let label = label_of(
            run("[sandbox]\nenabled = true\n\n[sandbox.profile.chat]\nuser = \"dev\"\n")
                .await
                .as_bytes(),
        )
        .expect("the gate frame is sent");
        assert_eq!(
            label, "dev@sbx-chat:new",
            "the chat profile's user names the chat sandbox's label"
        );

        let label = label_of(
            run("[sandbox]\nenabled = true\nchat = false\n")
                .await
                .as_bytes(),
        )
        .expect("the gate frame is sent");
        assert!(
            label.ends_with(":new") && !label.contains("sbx-"),
            "the local label with `chat = false`: {label}"
        );
    }
}
