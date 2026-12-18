//! `daemoneye ask` — one-shot query to the daemon. Two modes:
//!
//! * default: spinner + styled streaming output via the legacy streamer.
//! * `--raw`: plain-stdout streaming, auto-denies all interactive prompts.
//!   Intended for scripting and piping.

use anyhow::Result;
use tokio::io::BufReader;

use crate::cli::input::AsyncStdin;
use crate::cli::render::terminal_width;
use crate::config::Config;
use crate::ipc::{PROTOCOL_VERSION, Request, Response};

use super::approval::SessionApproval;
use super::ipc_client::{connect, recv, send_request};
use super::stream::{QueryArgs, RatatuiQueryCtx, Typeahead, ask_with_session_ratatui};

pub async fn run_ask(query: String, raw: bool) -> Result<()> {
    if raw {
        return run_ask_raw(query).await;
    }

    let stdin = AsyncStdin::new()?;
    let ask_config = Config::load().unwrap_or_default();
    let mut approval = SessionApproval::from_config(&ask_config.approvals);

    let mut renderer = match crate::cli::render_ratatui::RatatuiRendererStdout::new() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Failed to initialise ratatui renderer: {e}");
            return Err(e.into());
        }
    };
    let mut transcript = crate::cli::transcript::Transcript::new();
    // A one-shot ask has no next turn: a throwaway typeahead keeps the keys
    // from being dropped mid-turn without anywhere to submit them.
    let mut typeahead = Typeahead::default();
    // The OSC 7501 emitter: stdout, gated on being a terminal and `$TMUX`
    // (M36 21c). Its clear rides the renderer's terminal-restore guard.
    let emit_status = crate::cli::program_status_emit::Emitter::for_stdout();

    ask_with_session_ratatui(
        QueryArgs {
            query: query.clone(),
            prompt_override: None,
            skill: None,
            auto: false,
        },
        None,
        &mut approval,
        RatatuiQueryCtx {
            chat_width: Some(terminal_width()),
            renderer: &mut renderer,
            stdin: &stdin,
            transcript: &mut transcript,
            typeahead: &mut typeahead,
            status: &emit_status,
            sb: &mut Default::default(),
        },
    )
    .await
}

/// Build an automatic denial `Request` for any interactive prompt `Response`
/// arriving during `--raw` mode. Returns `None` for non-prompt responses.
fn auto_deny_raw_prompt(msg: &Response) -> Option<Request> {
    match msg {
        Response::ToolCallPrompt { id, .. } => Some(Request::ToolCallResponse {
            id: id.clone(),
            approved: false,
            user_message: None,
        }),
        // The panel needs a terminal to draw on; `--raw` has nobody to ask,
        // so an `ApprovalPrompt` is refused the way a stray `ToolCallResponse`
        // is.
        Response::ApprovalPrompt(frame) => Some(Request::ApprovalResponse {
            id: frame.id.clone(),
            answer: crate::ipc::ApprovalAnswer::Deny,
        }),
        Response::CredentialPrompt { id, .. } => Some(Request::CredentialResponse {
            id: id.clone(),
            credential: String::new().into(),
        }),
        Response::ScriptDeletePrompt { id, .. } => Some(Request::ScriptDeleteResponse {
            id: id.clone(),
            approved: false,
        }),
        Response::ScriptWritePrompt { id, .. } => Some(Request::ScriptWriteResponse {
            id: id.clone(),
            approved: false,
        }),
        Response::ScheduleWritePrompt { id, .. } => Some(Request::ScheduleWriteResponse {
            id: id.clone(),
            approved: false,
        }),
        Response::ScheduleRemovePrompt { id, .. } => Some(Request::ScheduleRemoveResponse {
            id: id.clone(),
            approved: false,
        }),
        Response::GhostSpawnPrompt { id, .. } => Some(Request::GhostSpawnResponse {
            id: id.clone(),
            approved: false,
        }),
        Response::RunbookWritePrompt { id, .. } => Some(Request::RunbookWriteResponse {
            id: id.clone(),
            approved: false,
        }),
        Response::EditFilePrompt { id, .. } => Some(Request::EditFileResponse {
            id: id.clone(),
            approved: false,
            user_message: None,
        }),
        Response::McpCallPrompt { id, .. } => Some(Request::McpCallResponse {
            id: id.clone(),
            approved: false,
            user_message: None,
        }),
        Response::RunbookDeletePrompt { id, .. } => Some(Request::RunbookDeleteResponse {
            id: id.clone(),
            approved: false,
        }),
        Response::RestartPrompt { id, .. } => Some(Request::RestartResponse {
            id: id.clone(),
            approved: false,
        }),
        Response::TrialPrompt { id, .. } => Some(Request::TrialResponse {
            id: id.clone(),
            approved: false,
        }),
        Response::ApplyFitPrompt { id, .. } => Some(Request::ApplyFitResponse {
            id: id.clone(),
            approved: false,
        }),
        Response::SandboxShellPrompt { id, .. } => Some(Request::SandboxShellResponse {
            id: id.clone(),
            approved: false,
            user_message: None,
        }),
        _ => None,
    }
}

pub(crate) fn raw_ask_request(query: String) -> Request {
    Request::Ask {
        query,
        session_id: None,
        prompt: None,
        chat_width: None,
        skill: None,
        protocol: PROTOCOL_VERSION,
        auto: false,
        unattended: true,
    }
}

/// Minimal ask: sends the query, prints only the agent's response tokens to stdout,
/// and auto-denies any tool calls or interactive prompts. No spinner, no decorations.
/// Intended for scripting and piping.
async fn run_ask_raw(query: String) -> Result<()> {
    use std::{io::Write as _, time::Duration};

    let stream = connect().await?;
    let (rx, mut tx) = stream.into_split();
    let mut rx = BufReader::new(rx);

    send_request(&mut tx, raw_ask_request(query)).await?;

    loop {
        let msg = tokio::time::timeout(Duration::from_secs(120), recv(&mut rx))
            .await
            .map_err(|_| anyhow::anyhow!("Daemon went silent for 120s (no data or keep-alive) — it appears hung. Try `daemoneye status`."))?
            .map_err(|e| anyhow::anyhow!("Connection error: {}", e))?;

        if let Some(reply) = auto_deny_raw_prompt(&msg) {
            send_request(&mut tx, reply).await?;
            continue;
        }

        match msg {
            Response::KeepAlive => continue,
            Response::Ok => {
                println!();
                break;
            }
            Response::Error(e) => {
                eprintln!("{}", e);
                anyhow::bail!("{}", e);
            }
            Response::Token(t) => {
                print!("{}", t);
                std::io::stdout().flush()?;
            }
            _ => {}
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_mode_denies_a_restart_prompt() {
        let reply = auto_deny_raw_prompt(&Response::RestartPrompt {
            id: "c9".to_string(),
            restart_required: vec!["sandbox.enabled".to_string()],
            cancel_runs: Vec::new(),
        });
        assert!(
            matches!(reply, Some(Request::RestartResponse { ref id, approved: false }) if id == "c9"),
            "raw mode denies a restart prompt: {reply:?}"
        );
    }

    #[test]
    fn raw_mode_denies_a_trial_prompt() {
        let reply = auto_deny_raw_prompt(&Response::TrialPrompt {
            id: "t9".to_string(),
            target: "job:a1".to_string(),
            grants: vec!["host: api.example.com:443".to_string()],
        });
        assert!(
            matches!(reply, Some(Request::TrialResponse { ref id, approved: false }) if id == "t9"),
            "raw mode denies a trial prompt: {reply:?}"
        );
    }

    #[test]
    fn raw_mode_denies_an_apply_fit_prompt() {
        let reply = auto_deny_raw_prompt(&Response::ApplyFitPrompt {
            id: "t9".to_string(),
            target: "job:a1".to_string(),
            lines: vec!["profile fit-job-a1: written to config.toml".to_string()],
        });
        assert!(
            matches!(reply, Some(Request::ApplyFitResponse { ref id, approved: false }) if id == "t9"),
            "raw mode denies an apply-fit prompt: {reply:?}"
        );
    }

    #[test]
    fn raw_mode_denies_a_sandbox_shell_prompt() {
        let reply = auto_deny_raw_prompt(&Response::SandboxShellPrompt {
            command: None,
            action: None,
            id: "s9".to_string(),
            profile: "default".to_string(),
            lines: vec!["profile: default".to_string()],
        });
        assert!(
            matches!(
                reply,
                Some(Request::SandboxShellResponse { ref id, approved: false, user_message: None })
                    if id == "s9"
            ),
            "raw mode denies a sandbox-shell prompt: {reply:?}"
        );
    }

    #[test]
    fn raw_mode_denies_an_mcp_call_prompt() {
        let reply = auto_deny_raw_prompt(&Response::McpCallPrompt {
            id: "mcp-7".to_string(),
            server: "srv".to_string(),
            tool: "echo".to_string(),
            arguments: "{}".to_string(),
            read_only_hint: None,
            destructive_hint: None,
        });
        let Some(Request::McpCallResponse {
            id,
            approved,
            user_message,
        }) = reply
        else {
            panic!("raw mode must answer an McpCallPrompt, got {reply:?}");
        };
        assert_eq!(id, "mcp-7", "the reply carries the prompt's id");
        assert!(!approved, "raw mode denies");
        assert!(user_message.is_none(), "no user_message");
    }
}
