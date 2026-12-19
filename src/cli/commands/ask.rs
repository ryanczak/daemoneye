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
        // The panel needs a terminal to draw on; `--raw` has nobody to ask,
        // so an `ApprovalPrompt` is refused outright.
        Response::ApprovalPrompt(frame) => Some(Request::ApprovalResponse {
            id: frame.id.clone(),
            answer: crate::ipc::ApprovalAnswer::Deny,
        }),
        Response::CredentialPrompt { id, .. } => Some(Request::CredentialResponse {
            id: id.clone(),
            credential: String::new().into(),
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
    fn raw_mode_denies_an_approval_prompt() {
        let reply =
            auto_deny_raw_prompt(&Response::ApprovalPrompt(crate::ipc::ApprovalPromptFrame {
                id: "ap-1".to_string(),
                ..Default::default()
            }));
        assert!(
            matches!(
                reply,
                Some(Request::ApprovalResponse {
                    ref id,
                    answer: crate::ipc::ApprovalAnswer::Deny
                }) if id == "ap-1"
            ),
            "raw mode denies an ApprovalPrompt with the frame's id: {reply:?}"
        );
    }

    #[test]
    fn raw_mode_denies_a_credential_prompt_with_an_empty_credential() {
        let reply = auto_deny_raw_prompt(&Response::CredentialPrompt {
            id: "cp-1".to_string(),
            prompt: "sudo password".to_string(),
        });
        let Some(Request::CredentialResponse { id, credential }) = reply else {
            panic!("raw mode must answer a CredentialPrompt, got {reply:?}");
        };
        assert_eq!(id, "cp-1");
        assert_eq!(credential, crate::ipc::Credential::from(String::new()));
    }

    #[test]
    fn raw_mode_ignores_non_prompt_frames() {
        assert!(
            auto_deny_raw_prompt(&Response::Token("hi".into())).is_none(),
            "a token gets no reply in raw mode"
        );
        assert!(
            auto_deny_raw_prompt(&Response::KeepAlive).is_none(),
            "a keep-alive gets no reply in raw mode"
        );
    }
}
