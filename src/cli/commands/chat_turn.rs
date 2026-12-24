//! One chat turn on the client (M48 10b): `run_chat_turn` echoes the turn
//! (typed, or an automatic turn a wake submitted), streams it through the
//! daemon, and settles the type-ahead and the status bar; `start_auto_turn`
//! begins an automatic turn the way `echo_user_turn` begins a typed one.

use super::*;

/// Start an automatic turn: the status bar's turn begins as it does for a
/// typed turn (`echo_user_turn`), and the transcript records the turn.
/// Returns the one line shown in place of the user echo.
fn start_auto_turn(
    query: &str,
    transcript: &mut crate::cli::transcript::Transcript,
    sb: &mut crate::cli::status_bar::StatusModel,
) -> String {
    sb.turn += 1;
    sb.begin_turn(std::time::Instant::now());
    transcript.push(crate::cli::transcript::Block::UserTurn {
        label: "auto-turn".to_string(),
        text: query.to_string(),
    });
    format!("\n⚙ auto-turn — {query}\n")
}

/// One chat turn's arguments: what to send and how to label it.
pub(super) struct ChatTurn<'a> {
    pub(super) query: &'a str,
    pub(super) is_auto: bool,
    pub(super) user_host: &'a str,
    pub(super) session_id: &'a str,
    pub(super) prompt_override: Option<&'a str>,
    pub(super) skill: Option<crate::ipc::SkillInvocation>,
    pub(super) chat_width: usize,
    pub(super) context_window: u32,
}

/// What one chat turn draws on and updates.
pub(super) struct ChatTurnIo<'a> {
    pub(super) renderer: &'a mut RatatuiRendererStdout,
    pub(super) stdin: &'a AsyncStdin,
    pub(super) emit_status: &'a crate::cli::program_status_emit::Emitter,
    pub(super) transcript: &'a mut crate::cli::transcript::Transcript,
    pub(super) sb: &'a mut crate::cli::status_bar::StatusModel,
    pub(super) input_state: &'a mut InputState,
    pub(super) queued_message: &'a mut Option<String>,
    /// The chat's presence pushes, read during the turn (M52 09f1).
    pub(super) pushes: &'a mut super::chat_presence::PushQueue,
}

/// Echo the turn (auto or typed), run it through the daemon, then settle
/// typeahead and the status bar.
pub(super) async fn run_chat_turn(turn: ChatTurn<'_>, io: ChatTurnIo<'_>) {
    let ChatTurn {
        query,
        is_auto,
        user_host,
        session_id,
        prompt_override,
        skill,
        chat_width,
        context_window,
    } = turn;
    let ChatTurnIo {
        renderer,
        stdin,
        emit_status,
        transcript,
        sb,
        input_state,
        queued_message,
        pushes,
    } = io;
    if is_auto {
        let line = start_auto_turn(query, transcript, sb);
        let _ = renderer.commit(&line);
    } else {
        echo_user_turn(query, user_host, context_window, renderer, transcript, sb);
    }
    let mut typeahead = Typeahead::default();
    let result = ask_with_session_ratatui(
        QueryArgs {
            query: query.to_string(),
            prompt_override,
            skill,
            auto: is_auto,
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
            pushes: Some(pushes),
        },
    )
    .await;
    let reached_daemon = match result {
        Ok(()) => true,
        Err(e) => {
            eprintln!("\x1b[31m✗\x1b[0m {}", e);
            false
        }
    };

    settle_typeahead(&typeahead, queued_message, input_state);
    sb.end_turn(std::time::Instant::now(), reached_daemon);
    redraw_chat(renderer, input_state, sb);
}

#[cfg(test)]
mod tests {
    /// An auto turn starts the status bar's turn exactly as a typed one
    /// does (M48 10b, bug-10b-1), and leaves one transcript block.
    #[test]
    fn auto_turn_begins_the_status_bar_turn() {
        let mut sb = crate::cli::status_bar::StatusModel::default();
        let mut transcript = crate::cli::transcript::Transcript::new();
        let before = sb.turn;
        let line = super::start_auto_turn("[Auto-turn] watch: disk ok", &mut transcript, &mut sb);
        assert_eq!(
            sb.turn,
            before + 1,
            "the turn counter moves with the daemon's"
        );
        assert_eq!(sb.state, crate::cli::status_bar::ChatState::Working);
        assert!(sb.turn_started_at.is_some(), "the turn has a start instant");
        assert_eq!(
            transcript.len(),
            1,
            "the auto turn leaves one transcript block"
        );
        assert!(
            line.contains("auto-turn — [Auto-turn] watch: disk ok"),
            "the shown line names the query: {line}"
        );
    }
}
