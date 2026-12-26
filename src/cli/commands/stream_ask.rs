//! `ask_with_session_ratatui`: one chat turn streamed through the ratatui
//! renderer, from the request to the final token.

use super::prompts_approval::prompt_approval_ratatui;
use super::*;
use crate::cli::render_ratatui::{RatatuiRenderer, RatatuiRendererStdout};
use tokio::net::unix::OwnedWriteHalf;

const SPINNER: &[&str] = &["(─)", "(○)", "(◎)", "(◉)", "(◎)", "(○)"];
const VERBS: &[&str] = &[
    "scrying",
    "peering",
    "gazing",
    "surveying",
    "scanning",
    "beholding",
    "watching",
    "glimpsing",
    "piercing",
    "discerning",
];
const TICKS_PER_VERB: usize = 62;

fn draw_spinner_tick<B: crate::cli::render_ratatui::Rebuild>(
    renderer: &mut RatatuiRenderer<B>,
    spin: &mut usize,
    typeahead_text: &str,
    sb: &mut crate::cli::status_bar::StatusModel,
    running: Option<&running_tool::RunningTool>,
) {
    renderer.set_extra_rows(crate::cli::background_lines::line_count(&sb.running));
    let s = *spin;
    let verb = VERBS[(s / TICKS_PER_VERB) % VERBS.len()];
    let dot_period = 18;
    let pos = (s % TICKS_PER_VERB) % dot_period;
    let dot_count = if pos < 10 {
        pos + 1
    } else {
        dot_period - pos + 1
    };
    let frame = SPINNER[s % SPINNER.len()];
    match running {
        Some(tool) => {
            // The spinner and a space come first in the row.
            let prefix = crate::cli::render_ratatui::display_width(frame) + 1;
            let width = renderer.width().saturating_sub(prefix);
            let line = tool.live_styled(std::time::Instant::now(), width, &renderer.palette());
            let _ = renderer.draw_spinner_line(frame, line, typeahead_text, sb);
        }
        None => {
            let _ = renderer.draw_spinner(frame, verb, dot_count, typeahead_text, sb);
        }
    }
    *spin = s.wrapping_add(1);
}

#[path = "running_tool.rs"]
mod running_tool;

#[allow(clippy::too_many_arguments)]
async fn handle_tool_or_cred_prompt(
    msg: Response,
    tx: &mut OwnedWriteHalf,
    renderer: &mut RatatuiRendererStdout,
    stdin: &AsyncStdin,
    sb: &mut crate::cli::status_bar::StatusModel,
    status: &crate::cli::program_status_emit::Emitter,
) -> Result<()> {
    status.blocked(crate::shell::program_status::Kind::Permission);
    sb.prompt_opened();
    match msg {
        Response::ApprovalPrompt(frame) => {
            let answer = prompt_approval_ratatui(renderer, stdin, sb, &frame).await;
            send_request(
                tx,
                Request::ApprovalResponse {
                    id: frame.id,
                    answer,
                },
            )
            .await?;
        }
        Response::CredentialPrompt { id, prompt } => {
            let credential = prompt_credential_ratatui(renderer, stdin, sb, &prompt).await;
            send_request(
                tx,
                Request::CredentialResponse {
                    id,
                    credential: credential.into(),
                },
            )
            .await?;
        }
        _ => {}
    }
    status.reply();
    sb.prompt_answered();
    Ok(())
}

fn handle_tool_feedback_frame<B: ratatui::backend::Backend>(
    msg: Response,
    renderer: &mut RatatuiRenderer<B>,
    transcript: &mut crate::cli::transcript::Transcript,
    running: &mut Option<running_tool::RunningTool>,
) {
    match msg {
        Response::ToolStarted { id, tool, summary } => {
            *running = Some(running_tool::RunningTool::new(id, tool, summary));
        }
        Response::ToolFinished {
            id, ok, elapsed_ms, ..
        } => {
            let label = tool_runtime_label(ok, elapsed_ms);
            match running {
                Some(tool) if tool.id == id => {
                    tool.commit_panel(renderer, transcript, Some(label));
                    *running = None;
                }
                _ if running.is_none() => {
                    let _ = renderer.commit_panel_labeled(
                        "result",
                        std::slice::from_ref(&label),
                        true,
                        None,
                    );
                    transcript.push(crate::cli::transcript::Block::ToolPanel {
                        tool: "result".to_string(),
                        summary: label.clone(),
                        label: None,
                    });
                }
                _ => {}
            }
        }
        Response::ToolResult {
            tool_call_id,
            output,
        } => {
            if let Some(tool) = running
                && tool.id == tool_call_id
            {
                tool.commit_panel(renderer, transcript, None);
            }
            let lines: Vec<String> = output.lines().map(|l| l.to_string()).collect();
            let total = lines.len();
            const MAX_LINES: usize = 10;
            let shown = if total > MAX_LINES {
                MAX_LINES - 1
            } else {
                total
            };
            let mut body: Vec<String> = lines[..shown].to_vec();
            if total > MAX_LINES {
                body.push(output_footer(total, shown));
            } else if body.is_empty() {
                body.push("(no output)".to_string());
            }
            let _ = renderer.commit_panel("output", &body, true);
            transcript.push(crate::cli::transcript::Block::Output {
                tool_call_id,
                full: output,
                shown,
            });
        }
        // A live tail from the daemon (or an older one): nothing on screen,
        // nothing in the transcript — the running tool names itself and its
        // elapsed time, and the result commits when the call finishes.
        Response::ToolOutput { .. } => {}
        _ => {}
    }
}

/// Commit what the markdown renderer held back, and nothing when it held
/// nothing. Called before anything draws — a panel, a prompt, the end of the
/// turn — so the model's text is on screen before the thing it introduces.
fn flush_held_text<B: ratatui::backend::Backend>(
    md: &mut MarkdownRenderer,
    renderer: &mut RatatuiRenderer<B>,
    width: usize,
) {
    let remaining = md.flush_to_lines(width);
    if !remaining.is_empty()
        && let Err(e) = renderer.commit_styled(&remaining)
    {
        eprintln!("\x1b[31m✗\x1b[0m commit: {}", e);
    }
}

/// Commit a running tool's panel once, after the held text and before
/// whatever this exit draws. `stream_ask_tests` drives the same function the
/// interrupt, connection-error and deadline exits use.
fn commit_running_tool_panel<B: ratatui::backend::Backend>(
    running: &mut Option<running_tool::RunningTool>,
    renderer: &mut RatatuiRenderer<B>,
    transcript: &mut crate::cli::transcript::Transcript,
) {
    if let Some(tool) = running {
        tool.commit_panel(renderer, transcript, None);
    }
}

/// The user answered the prompt a running call was waiting on.
fn prompt_answered(running: &mut Option<running_tool::RunningTool>, now: std::time::Instant) {
    if let Some(tool) = running {
        tool.restart_clock(now);
    }
}

/// What the frame loop does next after one stream frame.
#[derive(Debug)]
enum FrameOutcome {
    Continue,
    EndTurn,
    OpenPrompt(Box<Response>),
}

/// Apply one stream frame to the renderer. Pure rendering and state: no
/// socket, no stdin, no spinner — the caller opens a returned prompt with
/// `handle_tool_or_cred_prompt` and drives the spinner itself.
#[allow(clippy::too_many_arguments)]
fn apply_frame<B: ratatui::backend::Backend>(
    msg: Response,
    renderer: &mut RatatuiRenderer<B>,
    transcript: &mut crate::cli::transcript::Transcript,
    sb: &mut crate::cli::status_bar::StatusModel,
    md: &mut MarkdownRenderer,
    render_width: usize,
    response_started: &mut bool,
    running: &mut Option<running_tool::RunningTool>,
) -> FrameOutcome {
    match msg {
        Response::KeepAlive => FrameOutcome::Continue,
        Response::Ok => {
            flush_held_text(md, renderer, render_width);
            commit_running_tool_panel(running, renderer, transcript);
            FrameOutcome::EndTurn
        }
        Response::Error(e) => {
            flush_held_text(md, renderer, render_width);
            commit_running_tool_panel(running, renderer, transcript);
            let _ = renderer.commit(&format!("\n✗ {}\n", e));
            FrameOutcome::EndTurn
        }
        Response::Token(t) => {
            *response_started = true;
            transcript.append_assistant(&t);
            let lines = md.feed_to_lines(&t, render_width);
            if !lines.is_empty()
                && let Err(e) = renderer.commit_styled(&lines)
            {
                eprintln!("\x1b[31m✗\x1b[0m commit: {}", e);
            }
            FrameOutcome::Continue
        }
        Response::SessionInfo {
            turn_count,
            session_cost_usd,
            has_untracked_cost,
            ..
        } => {
            // The daemon counts every ask, the greeting included, and the
            // `top` chats row shows its count: the bar takes the same
            // number. An older daemon sends 0, and the bar keeps its own.
            if turn_count > 0 {
                sb.turn = turn_count;
            }
            sb.cost_usd = session_cost_usd;
            sb.has_untracked = has_untracked_cost;
            FrameOutcome::Continue
        }
        Response::UsageUpdate {
            prompt_tokens: pt,
            output_tokens,
        } => {
            sb.prompt_tokens = pt;
            sb.last_output_tokens = output_tokens;
            FrameOutcome::Continue
        }
        Response::SystemMsg(msg) => {
            *response_started = true;
            flush_held_text(md, renderer, render_width);
            commit_running_tool_panel(running, renderer, transcript);
            let _ = renderer.commit(&format!("\n⚙ {}\n", msg));
            transcript.push(crate::cli::transcript::Block::System { text: msg });
            FrameOutcome::Continue
        }
        Response::ToolStarted { .. } => {
            flush_held_text(md, renderer, render_width);
            handle_tool_feedback_frame(msg, renderer, transcript, running);
            FrameOutcome::Continue
        }
        Response::ToolFinished { .. } => {
            flush_held_text(md, renderer, render_width);
            handle_tool_feedback_frame(msg, renderer, transcript, running);
            FrameOutcome::Continue
        }
        Response::ToolResult { .. } => {
            flush_held_text(md, renderer, render_width);
            handle_tool_feedback_frame(msg, renderer, transcript, running);
            FrameOutcome::Continue
        }
        Response::ToolOutput { .. } => {
            handle_tool_feedback_frame(msg, renderer, transcript, running);
            FrameOutcome::Continue
        }
        Response::ToolApproved {
            id,
            source,
            where_label,
            lines,
        } => {
            flush_held_text(md, renderer, render_width);
            if let Some(tool) = running
                && tool.id == id
            {
                tool.approved_by = Some(source);
                tool.where_label = where_label.or(tool.where_label.take());
                tool.lines = lines;
            }
            FrameOutcome::Continue
        }
        Response::ApprovalPrompt(ref frame) => {
            flush_held_text(md, renderer, render_width);
            if let Some(tool) = running
                && tool.id == frame.id
            {
                tool.asked = true;
                tool.where_label = frame.where_label.clone();
                // The spinner row names what runs by the first line. Only a
                // command's first line is that; an edit's or an MCP call's
                // is a remark, and its summary says more.
                if frame.tool == "run_terminal_command" {
                    tool.lines = frame.lines.clone();
                }
            }
            FrameOutcome::OpenPrompt(Box::new(msg))
        }
        Response::CredentialPrompt { .. } => {
            flush_held_text(md, renderer, render_width);
            commit_running_tool_panel(running, renderer, transcript);
            FrameOutcome::OpenPrompt(Box::new(msg))
        }
        _ => FrameOutcome::Continue,
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_stream_frame(
    msg: Response,
    tx: &mut OwnedWriteHalf,
    renderer: &mut RatatuiRendererStdout,
    stdin: &AsyncStdin,
    transcript: &mut crate::cli::transcript::Transcript,
    typeahead: &Typeahead,
    status: &crate::cli::program_status_emit::Emitter,
    sb: &mut crate::cli::status_bar::StatusModel,
    md: &mut MarkdownRenderer,
    render_width: usize,
    spin: &mut usize,
    response_started: &mut bool,
    running: &mut Option<running_tool::RunningTool>,
) -> Result<bool> {
    status.frame(&msg);
    match msg {
        Response::KeepAlive => {
            draw_spinner_tick(renderer, spin, typeahead.text(), sb, running.as_ref());
            Ok(false)
        }
        _ => {
            let outcome = apply_frame(
                msg,
                renderer,
                transcript,
                sb,
                md,
                render_width,
                response_started,
                running,
            );
            match outcome {
                FrameOutcome::Continue => Ok(false),
                FrameOutcome::EndTurn => Ok(true),
                FrameOutcome::OpenPrompt(msg) => {
                    handle_tool_or_cred_prompt(*msg, tx, renderer, stdin, sb, status).await?;
                    prompt_answered(running, std::time::Instant::now());
                    Ok(false)
                }
            }
        }
    }
}

fn deadline_error(response_started: bool) -> anyhow::Error {
    let msg = if !response_started {
        format!(
            "No response from the daemon for {PHASE1_SILENCE_TIMEOUT_SECS}s — \
             it appears hung (a healthy daemon signals liveness every 15s \
             even while the AI is thinking). Try `daemoneye status`, or check \
             ~/.daemoneye/var/log/daemon.log."
        )
    } else {
        format!(
            "Daemon went silent mid-response (no data or keep-alive for \
             {PHASE2_SILENCE_TIMEOUT_SECS}s). Abandoning the connection; the \
             daemon may still be running — check `daemoneye status`."
        )
    };
    anyhow::anyhow!("Connection error: {}", msg)
}

/// The `Request::Ask` a chat turn opens with, built from the turn's
/// arguments. Pure, so the auto flag's wiring is testable without a socket.
fn initial_ask_request(
    qa: &QueryArgs<'_>,
    session_id: Option<&str>,
    chat_width: Option<usize>,
) -> Request {
    Request::Ask {
        query: qa.query.clone(),
        session_id: session_id.map(|s| s.to_string()),
        prompt: qa.prompt_override.map(|s| s.to_string()),
        chat_width,
        skill: qa.skill.clone(),
        protocol: crate::ipc::PROTOCOL_VERSION,
        auto: qa.auto,
        unattended: false,
    }
}

async fn send_initial_ask_request(
    tx: &mut OwnedWriteHalf,
    qa: QueryArgs<'_>,
    session_id: Option<&str>,
    chat_width: Option<usize>,
) -> Result<()> {
    let request = initial_ask_request(&qa, session_id, chat_width);
    send_request(tx, request).await
}

/// Stream the AI response through the ratatui renderer.
pub(in super::super) async fn ask_with_session_ratatui(
    qa: QueryArgs<'_>,
    session_id: Option<&str>,
    ctx: RatatuiQueryCtx<'_>,
) -> Result<()> {
    let RatatuiQueryCtx {
        chat_width,
        renderer,
        stdin,
        transcript,
        typeahead,
        status,
        sb,
        mut pushes,
        ..
    } = ctx;

    let stream = connect().await?;
    let (rx, mut tx) = stream.into_split();
    let mut rx = BufReader::new(rx);

    status.working();
    let _idle_guard = status.idle_on_drop();
    send_initial_ask_request(&mut tx, qa, session_id, chat_width).await?;

    let verb_offset = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos() as usize)
        % VERBS.len();
    let mut spin = verb_offset * TICKS_PER_VERB;
    let mut response_started = false;
    let mut running: Option<running_tool::RunningTool> = None;
    let mut interrupt_state = InterruptState::new();
    let mut md = MarkdownRenderer::new();
    let render_width = chat_width.map(|w| w - 2).unwrap_or(80).max(20);
    let mut line_buf: Vec<u8> = Vec::new();
    let mut last_msg_at = std::time::Instant::now();
    let mut sigwinch =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::window_change())?;

    loop {
        if let Some(queue) = pushes.as_deref_mut() {
            queue.drain_in_turn(sb);
        }
        let budget = silence_budget(response_started);
        let outcome = select_stream(
            stdin,
            &mut rx,
            &mut line_buf,
            &mut interrupt_state,
            typeahead,
            std::time::Duration::from_millis(80),
            Some(budget.saturating_sub(last_msg_at.elapsed())),
            &mut sigwinch,
        )
        .await;

        let msg = match outcome {
            StreamOutcome::Interrupted => {
                if let Some(sid) = session_id {
                    send_cancel(sid).await;
                }
                flush_held_text(&mut md, renderer, render_width);
                commit_running_tool_panel(&mut running, renderer, transcript);
                let _ = renderer.commit_panel("result", &["⊘ interrupted".to_string()], true);
                interrupt_state.reset();
                break;
            }
            StreamOutcome::Error(e) => {
                flush_held_text(&mut md, renderer, render_width);
                commit_running_tool_panel(&mut running, renderer, transcript);
                return Err(anyhow::anyhow!("Connection error: {}", e));
            }
            StreamOutcome::Deadline => {
                flush_held_text(&mut md, renderer, render_width);
                commit_running_tool_panel(&mut running, renderer, transcript);
                return Err(deadline_error(response_started));
            }
            StreamOutcome::Tick => {
                draw_spinner_tick(renderer, &mut spin, typeahead.text(), sb, running.as_ref());
                continue;
            }
            StreamOutcome::Reanchor => {
                renderer.reanchor();
                continue;
            }
            StreamOutcome::HandOffNow => {
                if let Some(sid) = session_id {
                    send_handoff(sid).await;
                }
                continue;
            }
            StreamOutcome::OpenViewer => {
                if let Err(e) = crate::cli::viewer::run_transcript_viewer(
                    stdin,
                    &mut sigwinch,
                    renderer,
                    transcript,
                )
                .await
                {
                    eprintln!("\x1b[31m✗\x1b[0m viewer: {}", e);
                }
                renderer.reanchor();
                continue;
            }
            StreamOutcome::Warn => {
                let _ = renderer.draw_spinner("⚡", "interrupt?", 0, typeahead.text(), sb);
                continue;
            }
            StreamOutcome::Msg(m) => *m,
        };

        last_msg_at = std::time::Instant::now();
        if handle_stream_frame(
            msg,
            &mut tx,
            renderer,
            stdin,
            transcript,
            typeahead,
            status,
            sb,
            &mut md,
            render_width,
            &mut spin,
            &mut response_started,
            &mut running,
        )
        .await?
        {
            break;
        }
    }

    commit_running_tool_panel(&mut running, renderer, transcript);

    interrupt_state.reset();
    Ok(())
}

#[cfg(test)]
#[path = "stream_ask_tests.rs"]
mod stream_ask_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::commands::ask::raw_ask_request;

    /// An auto turn's request carries `auto: true` on the wire (M48 10b).
    #[test]
    fn auto_turn_request_carries_the_auto_flag() {
        let qa = QueryArgs {
            query: "[Auto-turn] watch: disk ok".to_string(),
            prompt_override: None,
            skill: None,
            auto: true,
        };
        let request = initial_ask_request(&qa, Some("sess-1"), Some(80));
        let Request::Ask { query, auto, .. } = request else {
            panic!("an Ask request");
        };
        assert!(auto, "the auto flag reaches Request::Ask");
        assert_eq!(query, "[Auto-turn] watch: disk ok");
    }

    /// A typed turn's request is not auto (M48 10b): every path a human
    /// drives keeps `auto: false`.
    #[test]
    fn typed_turn_request_is_not_auto() {
        let qa = QueryArgs {
            query: "check the disk".to_string(),
            prompt_override: None,
            skill: None,
            auto: false,
        };
        let request = initial_ask_request(&qa, Some("sess-1"), Some(80));
        let Request::Ask { auto, .. } = request else {
            panic!("an Ask request");
        };
        assert!(!auto, "a typed turn keeps auto: false");
    }
    /// `daemoneye ask --raw` marks its turn unattended; a chat turn (typed
    /// or auto) marks it attended (phase 05a2).
    #[test]
    fn raw_ask_is_unattended() {
        let Request::Ask { unattended, .. } = raw_ask_request("q".to_string()) else {
            panic!("an Ask request");
        };
        assert!(unattended, "raw ask sends unattended: true");

        for auto in [false, true] {
            let qa = QueryArgs {
                query: "check the disk".to_string(),
                prompt_override: None,
                skill: None,
                auto,
            };
            let Request::Ask {
                unattended,
                auto: a,
                ..
            } = initial_ask_request(&qa, None, None)
            else {
                panic!("an Ask request");
            };
            assert!(!unattended, "chat sends unattended: false (auto: {a})");
            assert_eq!(a, auto);
        }
    }
}
