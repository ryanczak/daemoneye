//! The ratatui chat loop and its line reader: `run_chat_ratatui` drives a
//! chat session turn by turn, `read_input_line_inner_ratatui` reads one line.

use super::*;

#[path = "chat_turn.rs"]
mod chat_turn;
use chat_turn::{ChatTurn, ChatTurnIo, run_chat_turn};

fn redraw_chat(
    renderer: &mut RatatuiRendererStdout,
    input_state: &InputState,
    sb: &mut crate::cli::status_bar::StatusModel,
) {
    let _ = renderer.draw(input_state.current_line(), sb);
}

enum QueryDispatch {
    Exit,
    Handled,
    SendToModel,
    /// `/clear` or `/new`: the id, bar and transcript are already reset; the
    /// loop replaces the presence connection and commits the result lines.
    ResetSession,
    /// `/skill <name> [args]`: a model turn like typed text (echo, status
    /// bar, typeahead), carrying the invocation the daemon resolves.
    SendSkill(crate::ipc::SkillInvocation),
    /// A line to print with no turn (`/skill` with no name).
    Note(String),
}

/// The chat loop's decision for a `/skill` line, made before the slash
/// dispatcher: `None` when `query` is not one.
fn skill_dispatch(query: &str) -> Option<QueryDispatch> {
    slash::skill_line(query).map(|invocation| match invocation {
        Some(invocation) => QueryDispatch::SendSkill(invocation),
        None => QueryDispatch::Note(crate::slash_commands::usage(crate::slash_commands::row(
            crate::slash_commands::Command::Skill,
        ))),
    })
}

/// What the input wait does with a `PresencePush::Wake`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum WakeAction {
    /// The prompt is empty: end the wait and submit the wake's query as an
    /// automatic turn.
    Submit,
    /// The user is mid-typing: drop the wake and tell them a background
    /// result arrived — their next turn already has its notice in history.
    Defer,
}

fn wake_action(input_is_empty: bool) -> WakeAction {
    if input_is_empty {
        WakeAction::Submit
    } else {
        WakeAction::Defer
    }
}

/// Reset every per-session field of the status bar for a fresh session:
/// the new id, turn 0, zero tokens and cost, no previous prompt, no last
/// turn, a session start of now, and zeroed tool/background/shell counters
/// with no name and no dirty mark. The model, context window, grants, glyph
/// set, chat state, alerts, resolve flash and ghost count are daemon- or
/// user-wide and stay.
pub(crate) fn reset_status_bar_for_new_session(
    sb: &mut crate::cli::status_bar::StatusModel,
    session_id: &str,
) {
    sb.session_id = session_id.to_string();
    sb.turn = 0;
    sb.prompt_tokens = 0;
    sb.cost_usd = 0.0;
    sb.has_untracked = false;
    sb.previous_prompt_tokens = None;
    sb.last_output_tokens = 0;
    sb.last_turn_duration = None;
    sb.turn_started_at = None;
    sb.session_started_at = std::time::Instant::now();
    sb.session_start_unix = crate::shell::now_unix();
    sb.tools_total = 0;
    sb.background = 0;
    sb.shells = 0;
    sb.session_name = None;
    sb.session_dirty = false;
}

/// The reset `/clear` and `/new` run before the loop re-attaches presence:
/// the status bar's per-session fields for `session_id`, and an empty
/// transcript.
fn reset_for_new_session(
    sb: &mut crate::cli::status_bar::StatusModel,
    transcript: &mut crate::cli::transcript::Transcript,
    session_id: &str,
) {
    reset_status_bar_for_new_session(sb, session_id);
    transcript.clear();
}

/// `/clear` and `/new`'s presence step: attach the new session and park it,
/// committing a failure line or the catch-up brief, then the fresh-session
/// line. The caller assigns the
/// result over its old hold, which drops it, ending that connection and
/// stamping its detach daemon-side. A failed attach returns the detached
/// placeholder, and the chat continues.
async fn reattach_presence(
    session_id: &str,
    renderer: &mut RatatuiRendererStdout,
) -> super::chat_presence::ParkedPresence {
    let (brief, parked) = super::attach_and_park(session_id).await;
    if parked.is_none() {
        let _ = renderer.commit("  ✗ presence: attach failed — chat continues\n");
    }
    if let Some(b) = brief {
        let _ = renderer.commit(&format!("\n⚙ {b}\n"));
    }
    let _ = renderer.commit("  ✓ started a fresh session\n");
    super::chat_presence::chat_loop_setup(parked)
}

async fn handle_shell_open_slash(
    host: Option<&str>,
    stdin: &AsyncStdin,
    sigwinch: &mut tokio::signal::unix::Signal,
    renderer: &mut RatatuiRendererStdout,
) {
    let opened = super::ipc_client::request_once(crate::ipc::Request::ShellOpen {
        host: host.map(str::to_string),
    })
    .await;
    match opened {
        Ok(crate::ipc::Response::ShellOpened { id }) => {
            if let Err(e) = crate::cli::attach::run_attach(stdin, sigwinch, renderer, &id).await {
                let _ = renderer.commit(&format!("  ✗ attach {id}: {e}\n"));
            }
        }
        Ok(crate::ipc::Response::Error(msg)) => {
            let _ = renderer.commit(&format!("  ✗ shell: {msg}\n"));
        }
        Ok(other) => {
            let _ = renderer.commit(&format!("  ✗ shell: unexpected reply {}\n", other.kind()));
        }
        Err(e) => {
            let _ = renderer.commit(&format!("  ✗ shell: {e}\n"));
        }
    }
}

/// Attach to the shell id typed after `/attach`, or open the picker when
/// none was.
async fn attach_something(
    rest: &str,
    stdin: &AsyncStdin,
    sigwinch: &mut tokio::signal::unix::Signal,
    renderer: &mut RatatuiRendererStdout,
    sb: &mut crate::cli::status_bar::StatusModel,
) {
    if rest.is_empty() {
        run_agents_line(stdin, sigwinch, renderer, sb).await;
        return;
    }
    if let Err(e) = crate::cli::attach::run_attach(stdin, sigwinch, renderer, rest).await {
        let _ = renderer.commit(&format!("  ✗ attach {rest}: {e}\n"));
    }
}

/// `/agents`: the shell picker.
async fn run_agents_line(
    stdin: &AsyncStdin,
    sigwinch: &mut tokio::signal::unix::Signal,
    renderer: &mut RatatuiRendererStdout,
    sb: &mut crate::cli::status_bar::StatusModel,
) {
    if let Err(e) = super::agents::run_agents(stdin, sigwinch, renderer, sb).await {
        let _ = renderer.commit(&format!("  ✗ agents: {e}\n"));
    }
}

/// Commit one command's usage line from the table.
fn commit_usage(renderer: &mut RatatuiRendererStdout, row: &'static crate::slash_commands::Row) {
    let _ = renderer.commit(&format!("  {}\n", crate::slash_commands::usage(row)));
}

#[allow(clippy::too_many_arguments)]
async fn dispatch_local_or_slash(
    query: &str,
    stdin: &AsyncStdin,
    sigwinch: &mut tokio::signal::unix::Signal,
    renderer: &mut RatatuiRendererStdout,
    session_id: &mut String,
    model: &mut String,
    context_window: &mut u32,
    current_prompt: &mut Option<String>,
    transcript: &mut crate::cli::transcript::Transcript,
    sb: &mut crate::cli::status_bar::StatusModel,
) -> QueryDispatch {
    use crate::slash_commands::Command;
    // The table decides. A bare-word alias (`help`, `?`, `exit`, `quit`) is
    // the command only when it is the whole line, which the lookup already
    // enforces; a lookup miss is refused as an unknown command when it is
    // command-shaped, and goes to the model otherwise.
    let Some((row, rest)) = crate::slash_commands::lookup(query) else {
        if query.starts_with('/') {
            let first = query.split_whitespace().next().unwrap_or("");
            if slash::is_command_shaped(first) {
                let _ = renderer.commit(&format!("  ✗ unknown command: {first} (try /help)\n"));
                return QueryDispatch::Handled;
            }
        }
        return QueryDispatch::SendToModel;
    };
    match row.id {
        Command::Exit => QueryDispatch::Exit,
        Command::Clear => {
            *session_id = uuid::Uuid::new_v4().to_string();
            reset_for_new_session(sb, transcript, session_id);
            QueryDispatch::ResetSession
        }
        Command::Shell => {
            handle_shell_open_slash(
                if rest.is_empty() { None } else { Some(rest) },
                stdin,
                sigwinch,
                renderer,
            )
            .await;
            QueryDispatch::Handled
        }
        Command::Sandbox => {
            super::slash::sandbox::handle_sandbox_slash(
                query,
                slash::SlashCtx {
                    renderer,
                    session_id,
                    model,
                    context_window,
                    current_prompt,
                    transcript,
                    sb,
                },
                stdin,
                sigwinch,
            )
            .await;
            QueryDispatch::Handled
        }
        Command::Attach => {
            attach_something(rest, stdin, sigwinch, renderer, sb).await;
            QueryDispatch::Handled
        }
        Command::Agents => {
            run_agents_line(stdin, sigwinch, renderer, sb).await;
            QueryDispatch::Handled
        }
        Command::Log => {
            match if rest.is_empty() { None } else { Some(rest) } {
                Some(id) => {
                    if let Err(e) =
                        crate::cli::tail::run_log_viewer(stdin, sigwinch, renderer, id).await
                    {
                        let _ = renderer.commit(&format!("  ✗ log {id}: {e}\n"));
                    }
                }
                None => commit_usage(renderer, row),
            }
            QueryDispatch::Handled
        }
        Command::Tail => {
            match if rest.is_empty() { None } else { Some(rest) } {
                Some(id) => {
                    if let Err(e) =
                        crate::cli::tail::run_tail_viewer(stdin, sigwinch, renderer, id).await
                    {
                        let _ = renderer.commit(&format!("  ✗ tail {id}: {e}\n"));
                    }
                }
                None => commit_usage(renderer, row),
            }
            QueryDispatch::Handled
        }
        Command::Skill => {
            if let Some(dispatch) = skill_dispatch(query) {
                return dispatch;
            }
            QueryDispatch::SendToModel
        }
        Command::Help => {
            let width = crate::cli::render::terminal_width();
            let _ = renderer.commit_styled(&crate::cli::commands::help::help_lines(width));
            let _ = renderer.commit("\n");
            QueryDispatch::Handled
        }
        // The daemon round-trips and the client-side renders: the rest of the
        // line is theirs, but a command with no arguments that got some shows
        // its usage and does nothing.
        _other => {
            if crate::slash_commands::refuses_args(row, rest) {
                commit_usage(renderer, row);
                return QueryDispatch::Handled;
            }
            let outcome = slash::handle_slash(
                slash::SlashCtx {
                    renderer,
                    session_id,
                    model,
                    context_window,
                    current_prompt,
                    transcript,
                    sb,
                },
                query,
            )
            .await;
            match outcome {
                slash::SlashOutcome::Handled => QueryDispatch::Handled,
                slash::SlashOutcome::NotACommand => {
                    let _ = renderer
                        .commit(&format!("  ✗ unknown command: {} (try /help)\n", row.name));
                    QueryDispatch::Handled
                }
            }
        }
    }
}

fn init_chat_status_model(
    config: &Config,
    session_id: &str,
    turn_seed: usize,
) -> (String, u32, crate::cli::status_bar::StatusModel) {
    let resolved = config.resolve_model(None);
    let context_window = resolved.context_window();
    let model = resolved.model.clone();
    let glyphs = crate::cli::status_bar::glyph_set_for_locale(
        config.chat.glyph_set(),
        crate::cli::status_bar::locale_is_utf8(
            std::env::var("LANG").ok().as_deref(),
            std::env::var("LC_ALL").ok().as_deref(),
            std::env::var("LC_CTYPE").ok().as_deref(),
        ),
    );
    let sb = crate::cli::status_bar::StatusModel {
        session_id: session_id.to_string(),
        model: model.clone(),
        context_window,
        turn: turn_seed,
        glyphs,
        ..Default::default()
    };
    (model, context_window, sb)
}

#[allow(clippy::too_many_arguments)]
async fn run_greeting_turn(
    session_id: &str,
    current_prompt: Option<&str>,
    chat_width: usize,
    renderer: &mut RatatuiRendererStdout,
    stdin: &AsyncStdin,
    transcript: &mut crate::cli::transcript::Transcript,
    emit_status: &crate::cli::program_status_emit::Emitter,
    sb: &mut crate::cli::status_bar::StatusModel,
    queued_message: &mut Option<String>,
    input_state: &mut InputState,
) {
    let mut typeahead = Typeahead::default();
    match ask_with_session_ratatui(
        QueryArgs {
            query: "Hello!".to_string(),
            prompt_override: current_prompt,
            skill: None,
            auto: false,
        },
        Some(session_id),
        RatatuiQueryCtx {
            chat_width: Some(chat_width),
            renderer,
            stdin,
            transcript,
            typeahead: &mut typeahead,
            status: emit_status,
            sb,
        },
    )
    .await
    {
        Ok(()) => sb.set_daemon_up(true),
        Err(e) => {
            sb.set_daemon_up(false);
            eprintln!("\x1b[31m✗\x1b[0m Could not reach the daemon: {}", e);
            eprintln!("  Make sure it is running:  \x1b[1mdaemoneye daemon --console\x1b[0m");
            eprintln!("  \x1b[2mWaiting for your input…\x1b[0m");
        }
    }
    settle_typeahead(&typeahead, queued_message, input_state);
}
fn echo_user_turn(
    query: &str,
    user_host: &str,
    context_window: u32,
    renderer: &mut RatatuiRendererStdout,
    transcript: &mut crate::cli::transcript::Transcript,
    sb: &mut crate::cli::status_bar::StatusModel,
) {
    sb.turn += 1;
    sb.begin_turn(std::time::Instant::now());
    if should_echo(query) {
        let echo_body: Vec<String> = echo_body(query);
        let label = turn_budget_label(sb.turn, sb.prompt_tokens, context_window);
        let _ = renderer.commit_panel_labeled(user_host, &echo_body, false, Some(&label));
        transcript.push(crate::cli::transcript::Block::UserTurn {
            label: user_host.to_string(),
            text: query.to_string(),
        });
    }
}

// ── Ratatui chat loop ──────────────────────────────────────────────
pub(super) async fn run_chat_ratatui(ctx: RatatuiCtx<'_>) -> Result<()> {
    let RatatuiCtx {
        input_state,
        stdin,
        sigwinch,
        mut renderer,
        mut chat_width,
        mut session_id,
        mut current_prompt,
        turn_seed,
        yolo_panel,
        tmux_session,
        parked: parked_presence,
    } = ctx;
    let mut held_presence = super::chat_presence::chat_loop_setup(parked_presence);
    let mut last_ctrl_c: Option<std::time::Instant> = None;
    let mut transcript = crate::cli::transcript::Transcript::new();
    let config = Config::load().unwrap_or_default();
    let (mut model, mut context_window, mut sb) =
        init_chat_status_model(&config, &session_id, turn_seed);
    let mut queued_message: Option<String> = None;
    let emit_status = crate::cli::program_status_emit::Emitter::for_stdout();

    crate::cli::tmux_client::wait_for_tmux_attachment(tmux_session.as_deref()).await;
    redraw_chat(&mut renderer, input_state, &mut sb);
    let _ = renderer.commit_styled(&banner_lines(
        chat_width,
        &crate::cli::palette::Palette::from_env(),
    ));
    if let Some(shown) = yolo_panel {
        super::slash::show_approvals(&mut renderer, shown);
    }
    run_greeting_turn(
        &session_id,
        current_prompt.as_deref(),
        chat_width,
        &mut renderer,
        stdin,
        &mut transcript,
        &emit_status,
        &mut sb,
        &mut queued_message,
        input_state,
    )
    .await;
    redraw_chat(&mut renderer, input_state, &mut sb);
    let user_host = local_user_host();
    loop {
        let (query, is_auto) = if let Some(q) = queued_message.take() {
            (q, false)
        } else {
            let line_opt = read_input_line_inner_ratatui(RatatuiInputCtx {
                state: input_state,
                stdin,
                sigwinch,
                renderer: &mut renderer,
                chat_width: &mut chat_width,
                sb: &mut sb,
                last_ctrl_c: &mut last_ctrl_c,
                transcript: &transcript,
                pushes: held_presence.pushes(),
            })
            .await?;
            let Some(line) = line_opt else { break };
            match next_turn_from_submitted(line) {
                None => continue,
                Some(turn) => turn,
            }
        };
        if !is_auto {
            input_state.push_history(query.clone());
        }
        let skill = if is_auto {
            None
        } else {
            match dispatch_local_or_slash(
                &query,
                stdin,
                sigwinch,
                &mut renderer,
                &mut session_id,
                &mut model,
                &mut context_window,
                &mut current_prompt,
                &mut transcript,
                &mut sb,
            )
            .await
            {
                QueryDispatch::Exit => break,
                QueryDispatch::Handled => {
                    redraw_chat(&mut renderer, input_state, &mut sb);
                    continue;
                }
                QueryDispatch::ResetSession => {
                    held_presence = reattach_presence(&session_id, &mut renderer).await;
                    redraw_chat(&mut renderer, input_state, &mut sb);
                    continue;
                }
                QueryDispatch::Note(text) => {
                    let _ = renderer.commit(&format!("  {text}\n"));
                    redraw_chat(&mut renderer, input_state, &mut sb);
                    continue;
                }
                QueryDispatch::SendToModel => None,
                QueryDispatch::SendSkill(invocation) => Some(invocation),
            }
        };
        let turn = ChatTurn {
            query: &query,
            is_auto,
            user_host: &user_host,
            session_id: &session_id,
            prompt_override: current_prompt.as_deref(),
            skill,
            chat_width,
            context_window,
        };
        let io = ChatTurnIo {
            renderer: &mut renderer,
            stdin,
            emit_status: &emit_status,
            transcript: &mut transcript,
            sb: &mut sb,
            input_state,
            queued_message: &mut queued_message,
        };
        run_chat_turn(turn, io).await;
    }

    renderer.restore();
    println!("\n\x1b[2mGoodbye.\x1b[0m");
    println!("{}", super::resume_hint(&session_id));
    Ok(())
}

/// A submitted line becomes a turn: typed text is trimmed and an empty trim
/// is no turn at all; a wake's query runs as-is.
fn next_turn_from_submitted(line: SubmittedLine) -> Option<(String, bool)> {
    match line {
        SubmittedLine::Typed(typed) => {
            let q = typed.trim().to_string();
            if q.is_empty() { None } else { Some((q, false)) }
        }
        SubmittedLine::Auto(q) => Some((q, true)),
    }
}

// Read one line of input using the ratatui renderer for display.
struct RatatuiInputCtx<'a> {
    state: &'a mut InputState,
    stdin: &'a AsyncStdin,
    sigwinch: &'a mut tokio::signal::unix::Signal,
    renderer: &'a mut RatatuiRendererStdout,
    chat_width: &'a mut usize,
    sb: &'a mut crate::cli::status_bar::StatusModel,
    last_ctrl_c: &'a mut Option<std::time::Instant>,
    transcript: &'a crate::cli::transcript::Transcript,
    pushes: &'a mut super::chat_presence::PresenceReceiver,
}

#[allow(clippy::too_many_arguments)]
async fn handle_input_key(
    key: Key,
    state: &mut InputState,
    stdin: &AsyncStdin,
    sigwinch: &mut tokio::signal::unix::Signal,
    renderer: &mut RatatuiRendererStdout,
    sb: &mut crate::cli::status_bar::StatusModel,
    last_ctrl_c: &mut Option<std::time::Instant>,
    transcript: &crate::cli::transcript::Transcript,
) -> Option<Option<SubmittedLine>> {
    match key {
        Key::Enter => {
            return Some(Some(SubmittedLine::Typed(
                state.current_line().as_str().to_string(),
            )));
        }
        Key::CtrlJ => state.current_line_mut().insert_newline(),
        Key::CtrlD => {
            if state.current_line().as_str().is_empty() {
                return Some(None);
            }
            state.current_line_mut().delete();
        }
        Key::CtrlC => {
            if let Some(t) = last_ctrl_c.as_ref()
                && t.elapsed() < std::time::Duration::from_millis(1000)
            {
                return Some(None);
            }
            *last_ctrl_c = Some(std::time::Instant::now());
            *state.current_line_mut() = InputLine::new();
            state.clear_history_nav();
        }
        Key::Char(c) if c != '\0' => state.current_line_mut().insert(c),
        Key::Backspace => state.current_line_mut().backspace(),
        Key::Delete => state.current_line_mut().delete(),
        Key::Left => state.current_line_mut().move_left(),
        Key::Right => state.current_line_mut().move_right(),
        Key::Up => {
            let content_width = renderer.input_content_width();
            if state
                .current_line()
                .cursor_on_first_visual_row(content_width)
            {
                if state.has_history() {
                    state.history_up();
                }
            } else {
                state.current_line_mut().move_up(content_width);
            }
        }
        Key::Down => {
            let content_width = renderer.input_content_width();
            if state
                .current_line()
                .cursor_on_last_visual_row(content_width)
            {
                if state.has_history() {
                    state.history_down();
                }
            } else {
                state.current_line_mut().move_down(content_width);
            }
        }
        Key::FocusGained => {
            renderer.reanchor();
        }
        Key::FocusLost => {}
        Key::Home | Key::CtrlA => state.current_line_mut().move_home(),
        Key::End | Key::CtrlE => state.current_line_mut().move_end(),
        Key::CtrlK => state.current_line_mut().kill_to_end(),
        Key::CtrlU => state.current_line_mut().kill_to_start(),
        Key::Paste(text) => state.current_line_mut().insert_str(&text),
        Key::CtrlO => {
            if let Err(e) =
                crate::cli::viewer::run_transcript_viewer(stdin, sigwinch, renderer, transcript)
                    .await
            {
                eprintln!("\x1b[31m✗\x1b[0m viewer: {}", e);
            }
        }
        _ => {}
    }
    redraw_chat(renderer, state, sb);
    None
}

/// What the input wait ends with: a line the user typed, or an automatic
/// turn a wake submitted (M48 10b).
#[derive(Debug, PartialEq, Eq)]
enum SubmittedLine {
    Typed(String),
    Auto(String),
}

/// The chat loop's YOLO notice (M51 07c): one line, committed when a pushed
/// approval state turns YOLO on. `None` when it was already on or stays off.
pub(crate) fn yolo_notice(was_on: bool, state: &crate::ipc::ApprovalState) -> Option<String> {
    if !was_on && state.yolo {
        Some(format!(
            "⚠ {}",
            crate::daemon::approval::command::YOLO_NOTICE
        ))
    } else {
        None
    }
}

async fn read_input_line_inner_ratatui(
    ctx: RatatuiInputCtx<'_>,
) -> anyhow::Result<Option<SubmittedLine>> {
    let RatatuiInputCtx {
        state,
        stdin,
        sigwinch,
        renderer,
        chat_width,
        sb,
        last_ctrl_c,
        transcript,
        pushes,
    } = ctx;
    loop {
        tokio::select! {
            Some(push) = pushes.recv() => {
                match push {
                    super::chat_presence::PresencePush::Text(msg) => {
                        let _ = renderer.commit(&format!("\n⚙ {msg}\n"));
                        sb.presence_text(&msg);
                    }
                    super::chat_presence::PresencePush::Alerts(alerts) => {
                        sb.set_alerts(alerts, std::time::Instant::now());
                    }
                    super::chat_presence::PresencePush::Counters {
                        background,
                        ghosts,
                        shells,
                        sandboxes,
                    } => sb.set_session_counters(background, ghosts, shells, sandboxes),
                    super::chat_presence::PresencePush::Approvals(state) => {
                        if let Some(notice) = yolo_notice(sb.grants.yolo, &state) {
                            let _ = renderer.commit(&format!("\n{notice}\n"));
                        }
                        sb.grants = crate::cli::status_bar::GrantSummary::from_state(&state);
                    }
                    super::chat_presence::PresencePush::Wake(query) => {
                        let empty = state.current_line().as_str().is_empty();
                        match wake_action(empty) {
                            WakeAction::Submit => return Ok(Some(SubmittedLine::Auto(query))),
                            WakeAction::Defer => {
                                let _ = renderer.commit("\n⚙ a background result arrived — your next message will see it\n");
                            }
                        }
                    }
                }
                redraw_chat(renderer, state, sb);
            }
            _ = sigwinch.recv() => {
                *chat_width = terminal_width();
                renderer.reanchor();
                redraw_chat(renderer, state, sb);
            }
            _ = tokio::time::sleep_until(
                tokio::time::Instant::now() + std::time::Duration::from_secs(1),
            ), if sb.is_time_based(std::time::Instant::now()) => {
                redraw_chat(renderer, state, sb);
            }
            key = read_key(stdin) => {
                let Some(key) = key else {
                    return Ok(None);
                };
                if let Some(done) = handle_input_key(
                    key,
                    state,
                    stdin,
                    sigwinch,
                    renderer,
                    sb,
                    last_ctrl_c,
                    transcript,
                )
                .await
                {
                    return Ok(done);
                }
            }
        }
    }
}

/// The turn number a resumed chat's counter starts from: the daemon's count
/// when its reply carries one, 0 otherwise.
pub(super) fn resumed_turn(reply: anyhow::Result<crate::ipc::Response>) -> usize {
    match reply {
        Ok(crate::ipc::Response::LimitsInfo { turn_count, .. }) => turn_count,
        _ => 0,
    }
}

/// Settle a finished turn's typeahead (M32 #18): text the user kept while the
/// turn streamed is either submitted with Enter or pre-fills the input line.
fn settle_typeahead(typeahead: &Typeahead, queued: &mut Option<String>, input: &mut InputState) {
    if typeahead.text().is_empty() {
        return;
    }
    if typeahead.enter_pressed() {
        *queued = Some(typeahead.text().to_string());
    } else {
        input.current_line_mut().insert_str(typeahead.text());
    }
}

#[cfg(test)]
mod tests {
    use super::{
        QueryDispatch, WakeAction, resumed_turn, settle_typeahead, skill_dispatch, wake_action,
        yolo_notice,
    };
    use crate::cli::commands::stream::Typeahead;
    use crate::cli::input::{InputState, Key};
    use crate::ipc::{LimitsSummary, Response};

    /// The user is mid-typing: the wake is deferred, not submitted.
    #[test]
    fn wake_while_typing_is_deferred() {
        assert_eq!(
            wake_action(false),
            WakeAction::Defer,
            "a non-empty input line defers the wake"
        );
    }

    /// The prompt is empty: the wake becomes the automatic turn.
    #[test]
    fn wake_on_an_empty_prompt_submits() {
        assert_eq!(
            wake_action(true),
            WakeAction::Submit,
            "an empty input line submits the wake as an auto turn"
        );
    }

    /// `/skill` is decided before the slash dispatcher as a model turn, so
    /// it gets the echo, the status-bar turn and the typeahead of typed text.
    #[test]
    fn chat_dispatch_sends_a_skill_turn_as_a_model_turn() {
        let Some(QueryDispatch::SendSkill(invocation)) = skill_dispatch("/skill probe hello")
        else {
            panic!("`/skill probe hello` must be a model turn carrying the invocation");
        };
        assert_eq!(invocation.name, "probe");
        assert_eq!(invocation.arguments, "hello");
        let Some(QueryDispatch::SendSkill(invocation)) = skill_dispatch("/skill probe") else {
            panic!("`/skill probe` must be a model turn");
        };
        assert_eq!(
            (invocation.name.as_str(), invocation.arguments.as_str()),
            ("probe", "")
        );
        for bare in ["/skill", "/skill   "] {
            let dispatch = skill_dispatch(bare.trim());
            assert!(
                matches!(dispatch, Some(QueryDispatch::Note(text)) if text.contains("usage: /skill")),
                "a bare {bare:?} prints usage and is not sent"
            );
        }
        for other in ["/skills", "/skillset x", "hello /skill probe", "/session"] {
            assert!(
                skill_dispatch(other).is_none(),
                "{other:?} is not a /skill line"
            );
        }
    }

    #[test]
    fn new_session_resets_every_per_session_field() {
        let mut sb = crate::cli::status_bar::StatusModel {
            session_id: "oldid012345678".to_string(),
            model: "kept-model".to_string(),
            context_window: 123_456,
            turn: 7,
            prompt_tokens: 41_234,
            previous_prompt_tokens: Some(38_100),
            last_output_tokens: 1_140,
            last_turn_duration: Some(std::time::Duration::from_secs(30)),
            turn_started_at: Some(std::time::Instant::now()),
            session_started_at: std::time::Instant::now() - std::time::Duration::from_secs(3600),
            session_start_unix: 1_700_000_000,
            cost_usd: 0.42,
            has_untracked: true,
            alerts: vec![crate::ipc::AlertBadge {
                fingerprint: "fp".to_string(),
                name: "DiskFull".to_string(),
                severity: "warning".to_string(),
                first_seen_unix: 1_700_000_000,
                last_seen_unix: 1_700_000_000,
            }],
            resolved_flash: Some(crate::ipc::AlertBadge {
                fingerprint: "fp2".to_string(),
                name: "Gone".to_string(),
                severity: "info".to_string(),
                first_seen_unix: 1,
                last_seen_unix: 2,
            }),
            background: 2,
            ghosts: 3,
            tools_total: 7,
            shells: 1,
            session_name: Some("incident-42".to_string()),
            session_dirty: true,
            glyphs: &crate::cli::status_glyphs::SYMBOLS,
            ..Default::default()
        };
        super::reset_status_bar_for_new_session(&mut sb, "new-id");
        assert_eq!(sb.session_id, "new-id", "session_id must hold the new id");
        assert_eq!(sb.turn, 0, "turn must reset to 0");
        assert_eq!(sb.prompt_tokens, 0, "prompt_tokens must reset to 0");
        assert_eq!(sb.cost_usd, 0.0, "cost_usd must reset to 0");
        assert!(!sb.has_untracked, "has_untracked must reset to false");
        assert_eq!(
            sb.previous_prompt_tokens, None,
            "previous_prompt_tokens must reset to None"
        );
        assert_eq!(
            sb.last_output_tokens, 0,
            "last_output_tokens must reset to 0"
        );
        assert_eq!(
            sb.last_turn_duration, None,
            "last_turn_duration must reset to None"
        );
        assert_eq!(
            sb.turn_started_at, None,
            "turn_started_at must reset to None"
        );
        assert_eq!(sb.tools_total, 0, "tools_total must reset to 0");
        assert_eq!(sb.background, 0, "background must reset to 0");
        assert_eq!(sb.shells, 0, "shells must reset to 0");
        assert_eq!(sb.session_name, None, "session_name must reset to None");
        assert!(!sb.session_dirty, "session_dirty must reset to false");
        let fresh = crate::cli::status_bar::StatusModel::default();
        assert!(
            sb.session_started_at
                .duration_since(fresh.session_started_at)
                < std::time::Duration::from_secs(5),
            "session_started_at must reset to now"
        );
        assert!(
            sb.session_start_unix
                .saturating_sub(fresh.session_start_unix)
                < 5,
            "session_start_unix must reset to the current unix time"
        );
        assert_eq!(
            sb.model, "kept-model",
            "the model chosen with /model must stay"
        );
        assert_eq!(sb.context_window, 123_456, "the context window must stay");
        assert_eq!(sb.alerts.len(), 1, "daemon-wide alerts must stay");
        assert!(sb.resolved_flash.is_some(), "the resolve flash must stay");
        assert_eq!(sb.ghosts, 3, "daemon-wide ghost counts must stay");
        assert!(
            std::ptr::eq(sb.glyphs, &crate::cli::status_glyphs::SYMBOLS),
            "the glyph set must stay"
        );
    }

    #[test]
    fn new_session_clears_the_transcript() {
        let mut transcript = crate::cli::transcript::Transcript::new();
        transcript.push(crate::cli::transcript::Block::UserTurn {
            label: "you".to_string(),
            text: "first".to_string(),
        });
        transcript.push(crate::cli::transcript::Block::Assistant {
            text: "second".to_string(),
        });
        assert_eq!(transcript.len(), 2, "the fixture holds two blocks");
        let mut sb = crate::cli::status_bar::StatusModel::default();
        super::reset_for_new_session(&mut sb, &mut transcript, "new-id");
        assert_eq!(sb.session_id, "new-id", "the reset also sets the new id");
        assert!(
            transcript.is_empty(),
            "the reset step /clear and /new use must leave the transcript empty"
        );
    }

    #[test]
    fn a_resumed_chat_seeds_its_turn_from_the_daemon() {
        let limits = LimitsSummary::default();
        let ok = Ok(Response::LimitsInfo {
            limits,
            turn_count: 7,
            tool_calls_this_session: 0,
            history_len: 0,
        });
        assert_eq!(resumed_turn(ok), 7);
        assert_eq!(resumed_turn(Err(anyhow::anyhow!("connect failed"))), 0);
        assert_eq!(resumed_turn(Ok(Response::Error("no".to_string()))), 0);
    }

    #[test]
    fn settle_typeahead_queues_on_enter_and_prefills_otherwise() {
        let mut ta = Typeahead::default();
        for k in [Key::Char('h'), Key::Char('i'), Key::Enter] {
            ta.feed(&k);
        }
        let mut queued = None;
        let mut input = InputState::new();
        settle_typeahead(&ta, &mut queued, &mut input);
        assert_eq!(queued.as_deref(), Some("hi"), "Enter submits the kept text");
        assert!(
            input.current_line().as_str().is_empty(),
            "a queued message does not also pre-fill the line"
        );

        let mut ta = Typeahead::default();
        for k in [
            Key::Char('d'),
            Key::Char('r'),
            Key::Char('a'),
            Key::Char('f'),
            Key::Char('t'),
        ] {
            ta.feed(&k);
        }
        let mut queued = None;
        let mut input = InputState::new();
        settle_typeahead(&ta, &mut queued, &mut input);
        assert_eq!(queued, None, "without Enter nothing is queued");
        assert_eq!(
            input.current_line().as_str(),
            "draft",
            "without Enter the line is pre-filled"
        );

        let mut ta = Typeahead::default();
        ta.feed(&Key::Backspace);
        let mut queued = Some("already".to_string());
        let mut input = InputState::new();
        input.current_line_mut().insert_str("kept");
        settle_typeahead(&ta, &mut queued, &mut input);
        assert_eq!(
            queued.as_deref(),
            Some("already"),
            "an empty typeahead leaves the queue alone"
        );
        assert_eq!(
            input.current_line().as_str(),
            "kept",
            "an empty typeahead leaves the line alone"
        );
    }

    #[test]
    fn the_yolo_notice_fits_80_columns() {
        let on = crate::ipc::ApprovalState {
            yolo: true,
            ..crate::ipc::ApprovalState::default()
        };
        let notice = yolo_notice(false, &on).expect("(false, on) notices");
        assert!(
            notice.chars().count() <= 80,
            "the notice fits the chat width: {} chars: {notice:?}",
            notice.chars().count()
        );
        for needle in ["YOLO", "floor", "deny", "/approvals"] {
            assert!(
                notice.contains(needle),
                "the notice names {needle}: {notice:?}"
            );
        }
    }

    #[test]
    fn yolo_notice_fires_only_when_yolo_turns_on() {
        let on = crate::ipc::ApprovalState {
            yolo: true,
            ..crate::ipc::ApprovalState::default()
        };
        let off = crate::ipc::ApprovalState::default();
        let notice = yolo_notice(false, &on).expect("(false, on) notices");
        assert!(
            notice.contains("floor"),
            "the notice names the floor: {notice:?}"
        );
        assert_eq!(yolo_notice(true, &on), None, "(true, on) is silent");
        assert_eq!(yolo_notice(false, &off), None, "(false, off) is silent");
    }
}
