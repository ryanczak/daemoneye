//! `StatusModel::from_chat_row` (M52 09b1): turn one daemon `ChatRow` into
//! the chat status bar's model, so phase 09c draws the top chats panel with
//! the bar's own `status_bar_line`. Every field the row does not carry keeps
//! its default: no alerts, no flash, no last-turn throughput.

use std::time::Instant;

use super::status_bar::{ChatState, StatusModel};
use crate::cli::status_glyphs::GlyphSet;
use crate::ipc::ChatRow;

impl StatusModel {
    /// The model one daemon `ChatRow` draws through. `now_unix` anchors the
    /// model's session start, the alert ages' reference point; `now` starts
    /// the monotonic clock the bar's elapsed and burn-rate slots read.
    pub fn from_chat_row(row: &ChatRow, glyphs: &'static GlyphSet, now: Instant) -> Self {
        StatusModel {
            session_id: row.session.clone(),
            model: row.model.clone(),
            turn: row.turn,
            prompt_tokens: row.prompt_tokens,
            context_window: row.context_window,
            cost_usd: row.cost_usd,
            has_untracked: row.has_untracked,
            session_start_unix: if row.started_unix == 0 {
                crate::shell::now_unix()
            } else {
                row.started_unix
            },
            state: if row.busy {
                ChatState::Working
            } else {
                ChatState::Idle
            },
            session_name: row.name.clone(),
            background: row.background,
            shells: row.shells,
            sandboxes: row.sandboxes,
            grants: super::status_bar::GrantSummary::from_state(&row.approvals),
            glyphs,
            session_started_at: now,
            ..StatusModel::default()
        }
    }
}

/// A from-scratch draw check: the row's facts reach the line.
#[cfg(test)]
mod tests {
    use super::super::status_bar::status_bar_line;
    use super::*;
    use crate::cli::palette::{ColorDepth, Palette};
    use crate::config::glyphs::glyph_set_by_name;

    fn palette() -> Palette {
        Palette::for_depth(ColorDepth::Truecolor)
    }

    fn row() -> ChatRow {
        ChatRow {
            session: "0123456789abcdef".to_string(),
            model: "glm-5".to_string(),
            turn: 7,
            name: None,
            prompt_tokens: 0,
            context_window: 0,
            cost_usd: 0.42,
            has_untracked: false,
            busy: false,
            attached: false,
            started_unix: 0,
            shells: 0,
            background: 0,
            sandboxes: 0,
            approvals: crate::ipc::ApprovalState::default(),
        }
    }

    fn glyphs(name: &str) -> &'static GlyphSet {
        glyph_set_by_name(name).expect("a shipped dialect")
    }

    #[test]
    fn a_chat_row_draws_through_the_status_bar() {
        let now = Instant::now();
        let model = StatusModel::from_chat_row(&row(), glyphs("emoji"), now);
        let line = status_bar_line(&model, now, &palette(), 120);
        let text: String = line.spans.iter().map(|s| s.content.clone()).collect();
        assert!(text.contains("glm-5"), "the model is named: {text:?}");
        assert!(text.contains("0.42"), "the cost is shown: {text:?}");
        assert!(text.contains("7"), "the turn is shown: {text:?}");
    }

    #[test]
    fn a_busy_row_draws_thinking() {
        let now = Instant::now();
        let mut busy = row();
        busy.busy = true;
        let model = StatusModel::from_chat_row(&busy, glyphs("emoji"), now);
        assert_eq!(model.state, ChatState::Working, "busy is the working state");
        let line = status_bar_line(&model, now, &palette(), 120);
        let text: String = line.spans.iter().map(|s| s.content.clone()).collect();
        assert!(
            text.to_lowercase().contains("thinking"),
            "a busy row's line says thinking: {text:?}"
        );
    }

    #[test]
    fn an_idle_row_draws_idle() {
        let now = Instant::now();
        let model = StatusModel::from_chat_row(&row(), glyphs("emoji"), now);
        assert_eq!(model.state, ChatState::Idle);
    }

    #[test]
    fn the_rows_defaults_carry_no_alerts_or_flash() {
        let now = Instant::now();
        let model = StatusModel::from_chat_row(&row(), glyphs("emoji"), now);
        assert!(model.alerts.is_empty(), "no alerts");
        assert!(model.resolved_flash.is_none(), "no flash");
        assert_eq!(model.last_turn_duration, None, "no last-turn throughput");
        assert_eq!(model.previous_prompt_tokens, None, "no growth baseline");
        assert!(!model.grants.is_default() == false, "default grants");
    }

    #[test]
    fn the_ascii_dialect_draws_the_same_facts() {
        let now = Instant::now();
        let model = StatusModel::from_chat_row(&row(), glyphs("ascii"), now);
        let line = status_bar_line(&model, now, &palette(), 120);
        let text: String = line.spans.iter().map(|s| s.content.clone()).collect();
        assert!(text.contains("glm-5"), "the model is named: {text:?}");
        assert!(text.contains("0.42"), "the cost is shown: {text:?}");
    }

    #[test]
    fn the_turn_counter_and_name_reach_the_model() {
        let now = Instant::now();
        let mut named = row();
        named.name = Some("deploy".to_string());
        named.turn = 12;
        let model = StatusModel::from_chat_row(&named, glyphs("emoji"), now);
        assert_eq!(model.turn, 12);
        assert_eq!(model.session_name.as_deref(), Some("deploy"));
        let line = status_bar_line(&model, now, &palette(), 160);
        let text: String = line.spans.iter().map(|s| s.content.clone()).collect();
        assert!(text.contains("deploy"), "the saved name is drawn: {text:?}");
    }

    #[test]
    fn the_session_anchor_comes_from_the_row() {
        let now = Instant::now();
        let mut stamped = row();
        stamped.started_unix = 1_700_000_000;
        let model = StatusModel::from_chat_row(&stamped, glyphs("emoji"), now);
        assert_eq!(model.session_start_unix, 1_700_000_000);
    }

    #[test]
    fn zero_started_unix_anchors_at_now() {
        let now = Instant::now();
        let model = StatusModel::from_chat_row(&row(), glyphs("emoji"), now);
        assert!(
            model.session_start_unix > 1_600_000_000,
            "a zero row start anchors at now, not the epoch"
        );
    }
}
