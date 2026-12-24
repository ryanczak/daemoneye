//! `StatusModel::from_chat_row` (M52 09b1): turn one daemon `ChatRow` into
//! the chat status bar's model, so phase 09c draws the top chats panel with
//! the bar's own `status_bar_line`. Every field the row does not carry keeps
//! its default: no alerts, no flash, no last-turn throughput.

use std::time::{Duration, Instant};

use super::status_bar::{ChatState, StatusModel};
use crate::cli::status_glyphs::GlyphSet;
use crate::ipc::ChatRow;

impl StatusModel {
    /// The model one daemon `ChatRow` draws through. `now` and `now_unix`
    /// are the same moment on the two clocks. The session's monotonic start
    /// is placed as far before `now` as the row's start is before
    /// `now_unix`, so the bar's burn rate (cost over the session's hours) and
    /// its wall clock (`session_start_unix` plus the time since) both read
    /// true. A row with no start anchors at `now`; a start older than the
    /// monotonic clock can reach anchors at `now` too, which only hides the
    /// rate.
    pub fn from_chat_row(
        row: &ChatRow,
        glyphs: &'static GlyphSet,
        now: Instant,
        now_unix: u64,
    ) -> Self {
        let start_unix = if row.started_unix == 0 {
            now_unix
        } else {
            row.started_unix
        };
        let session_started_at = now
            .checked_sub(Duration::from_secs(now_unix.saturating_sub(start_unix)))
            .unwrap_or(now);
        StatusModel {
            session_id: row.session.clone(),
            model: row.model.clone(),
            turn: row.turn,
            prompt_tokens: row.prompt_tokens,
            context_window: row.context_window,
            cost_usd: row.cost_usd,
            has_untracked: row.has_untracked,
            session_start_unix: start_unix,
            state: if row.busy {
                ChatState::Working
            } else if row.attached {
                ChatState::Idle
            } else {
                ChatState::Detached
            },
            session_name: row.name.clone(),
            background: row.background,
            shells: row.shells,
            sandboxes: row.sandboxes,
            grants: super::status_bar::GrantSummary::from_state(&row.approvals),
            glyphs,
            session_started_at,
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

    /// The wall clock the tests' rows are measured against.
    const NOW_UNIX: u64 = 1_800_000_000;

    fn palette() -> Palette {
        Palette::for_depth(ColorDepth::Truecolor)
    }

    fn row() -> ChatRow {
        ChatRow {
            session: "abcdefabcdefabcd".to_string(),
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
        let model = StatusModel::from_chat_row(&row(), glyphs("emoji"), now, NOW_UNIX);
        let line = status_bar_line(&model, now, &palette(), 120);
        let text: String = line.spans.iter().map(|s| s.content.clone()).collect();
        assert!(text.contains("glm-5"), "the model is named: {text:?}");
        assert!(text.contains("0.42"), "the cost is shown: {text:?}");
        // No other fact of this row holds a 7 (the session id is letters
        // only), so the digit is the turn part.
        assert!(text.contains('7'), "the turn is shown: {text:?}");
    }

    #[test]
    fn a_busy_row_draws_thinking() {
        let now = Instant::now();
        let mut busy = row();
        busy.busy = true;
        let model = StatusModel::from_chat_row(&busy, glyphs("emoji"), now, NOW_UNIX);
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
        let mut attached = row();
        attached.attached = true;
        let model = StatusModel::from_chat_row(&attached, glyphs("emoji"), now, NOW_UNIX);
        assert_eq!(model.state, ChatState::Idle);
    }

    /// A session no client is attached to reads `detached`, not `idle`:
    /// the live close saw an exited chat's row look live.
    #[test]
    fn a_detached_row_draws_detached() {
        let now = Instant::now();
        let model = StatusModel::from_chat_row(&row(), glyphs("emoji"), now, NOW_UNIX);
        assert_eq!(model.state, ChatState::Detached);
        let line = status_bar_line(&model, now, &palette(), 120);
        let text: String = line.spans.iter().map(|s| s.content.clone()).collect();
        assert!(text.contains("detached"), "the row says detached: {text:?}");
        assert!(!text.contains("idle"), "and not idle: {text:?}");
    }

    #[test]
    fn the_rows_defaults_carry_no_alerts_or_flash() {
        let now = Instant::now();
        let model = StatusModel::from_chat_row(&row(), glyphs("emoji"), now, NOW_UNIX);
        assert!(model.alerts.is_empty(), "no alerts");
        assert!(model.resolved_flash.is_none(), "no flash");
        assert_eq!(model.last_turn_duration, None, "no last-turn throughput");
        assert_eq!(model.previous_prompt_tokens, None, "no growth baseline");
        assert!(model.grants.is_default(), "default grants");
    }

    #[test]
    fn the_ascii_dialect_draws_the_same_facts() {
        let now = Instant::now();
        let model = StatusModel::from_chat_row(&row(), glyphs("ascii"), now, NOW_UNIX);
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
        let model = StatusModel::from_chat_row(&named, glyphs("emoji"), now, NOW_UNIX);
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
        let model = StatusModel::from_chat_row(&stamped, glyphs("emoji"), now, NOW_UNIX);
        assert_eq!(model.session_start_unix, 1_700_000_000);
    }

    #[test]
    fn zero_started_unix_anchors_at_now() {
        let now = Instant::now();
        let model = StatusModel::from_chat_row(&row(), glyphs("emoji"), now, NOW_UNIX);
        assert_eq!(
            model.session_start_unix, NOW_UNIX,
            "a zero row start anchors at now, not the epoch"
        );
        assert_eq!(model.session_started_at, now);
    }

    /// The burn rate is the session's cost over its hours since its start:
    /// a row started an hour ago that spent $0.42 draws `0.4/h`. (`now` is
    /// an hour ahead of the real clock, so the hour always fits before it.)
    #[test]
    fn a_row_started_an_hour_ago_draws_its_burn_rate() {
        let now = Instant::now() + Duration::from_secs(3600);
        let mut hour_old = row();
        hour_old.started_unix = NOW_UNIX - 3600;
        let model = StatusModel::from_chat_row(&hour_old, glyphs("emoji"), now, NOW_UNIX);
        assert_eq!(
            now.duration_since(model.session_started_at),
            Duration::from_secs(3600),
            "the monotonic start is an hour before now"
        );
        let line = status_bar_line(&model, now, &palette(), 200);
        let text: String = line.spans.iter().map(|s| s.content.clone()).collect();
        assert!(text.contains("0.4/h"), "the hourly rate is drawn: {text:?}");
    }
}
