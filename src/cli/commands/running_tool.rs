//! What one in-flight tool call shows (M52 02b): its panel in scrollback
//! once anything of the call draws, and its live line in the spinner row
//! while it runs. Pure functions over the call's facts; `stream_ask`'s
//! `apply_frame` feeds them and owns the timing.

use std::time::Instant;

/// The hint a terminal command's running line shows (M53 03b): Ctrl-B hands
/// the running command off at once. Inside tmux with Ctrl-B as its prefix the
/// key takes a double press, which tmux's default `send-prefix` passes
/// through (05a).
fn handoff_hint() -> &'static str {
    handoff_hint_for(crate::cli::tmux_client::ctrl_b_is_prefix())
}

/// [`handoff_hint`] over its one input. Pure.
fn handoff_hint_for(ctrl_b_is_tmux_prefix: bool) -> &'static str {
    if ctrl_b_is_tmux_prefix {
        "ctrl+b ctrl+b background"
    } else {
        "ctrl+b background"
    }
}

/// One tool call between `ToolStarted` and `ToolFinished`.
#[derive(Debug)]
pub(super) struct RunningTool {
    /// The call's id on the wire; only frames with this id touch the call.
    pub(super) id: String,
    /// The tool's name, e.g. `watch_shell`.
    pub(super) tool: String,
    /// The daemon's argument summary, e.g. `s3 60s`.
    pub(super) summary: String,
    /// Where the call applies (`user@host:s0`, a path), from the approval
    /// frame or `ToolApproved`.
    pub(super) where_label: Option<String>,
    /// Body lines from the approval frame or `ToolApproved` — the command
    /// the call runs.
    pub(super) lines: Vec<String>,
    /// Which gate allowed the call without asking (`safe`, `session`,
    /// `config`, `yolo`); `None` when a person was asked or no approval
    /// frame arrived.
    pub(super) approved_by: Option<String>,
    /// Whether an approval prompt went out for the call; such a call is
    /// never drawn a panel twice — its own panel was the prompt.
    pub(super) asked: bool,
    /// When the call's clock started, restarted once the user answered.
    pub(super) started_at: Instant,
    /// Whether the panel has been committed to scrollback already.
    pub(super) drawn: bool,
}

impl RunningTool {
    pub(super) fn new(id: String, tool: String, summary: String) -> Self {
        Self {
            id,
            tool,
            summary,
            where_label: None,
            lines: Vec::new(),
            approved_by: None,
            asked: false,
            started_at: Instant::now(),
            drawn: false,
        }
    }

    /// The user has answered this call's prompt: the time they took is not
    /// the tool's, so the clock starts here.
    pub(super) fn restart_clock(&mut self, now: Instant) {
        self.started_at = now;
    }

    /// The panel's title: the where-label when there is one, else the tool.
    fn title(&self) -> String {
        self.where_label
            .clone()
            .unwrap_or_else(|| self.tool.clone())
    }

    /// The panel's body: the approval's lines when there are any, else
    /// `▸ <summary>`; with no summary, `▸ <tool>`.
    fn body(&self) -> Vec<String> {
        if !self.lines.is_empty() {
            self.lines.clone()
        } else if !self.summary.is_empty() {
            vec![format!("▸ {}", self.summary)]
        } else {
            vec![format!("▸ {}", self.tool)]
        }
    }

    /// The panel's bottom label: `auto-approved: <source>` joined with the
    /// runtime label when both are known.
    fn label(&self, runtime: Option<String>) -> Option<String> {
        let auto = self
            .approved_by
            .as_ref()
            .map(|source| format!("auto-approved: {source}"));
        match (auto, runtime) {
            (Some(auto), Some(runtime)) => Some(format!("{auto} · {runtime}")),
            (auto, runtime) => auto.or(runtime),
        }
    }

    /// Commit the call's panel once: into scrollback above the inline
    /// viewport and into the transcript, before anything else the call
    /// draws. Never for a call the user was asked about — the approval
    /// panel was that call's panel.
    pub(super) fn commit_panel<B: ratatui::backend::Backend>(
        &mut self,
        renderer: &mut crate::cli::render_ratatui::RatatuiRenderer<B>,
        transcript: &mut crate::cli::transcript::Transcript,
        runtime: Option<String>,
    ) {
        if self.drawn || self.asked {
            return;
        }
        self.drawn = true;
        let title = self.title();
        let body = self.body();
        let label = self.label(runtime);
        let _ = renderer.commit_panel_labeled(&title, &body, false, label.as_deref());
        transcript.push(crate::cli::transcript::Block::ToolPanel {
            tool: title,
            summary: body.join("\n"),
            label,
        });
    }

    /// The live region's spinner-row text while the call runs:
    /// `<tool> (<elapsed>)` — the tool's name and the time since the call's
    /// clock started, for example `run_terminal_command (3m12s)`. Cut to
    /// `width` with `…` on the name; the bracketed time is never cut.
    /// A terminal command adds ` · ctrl+b background` (M53 03b) when the
    /// line is wide enough — the hint drops before the name is cut.
    /// The tests read the text; the spinner row draws [`Self::live_styled`].
    #[cfg(test)]
    pub(super) fn live_line(&self, now: Instant, width: usize) -> String {
        let hint = self.handoff_hint_width(now, width);
        let (head, elapsed) = self.live_parts(now, width.saturating_sub(hint));
        let base = format!("{head} ({elapsed})");
        if hint > 0 {
            format!("{base} · {}", handoff_hint())
        } else {
            base
        }
    }

    /// [`Self::live_line`] styled for the spinner row: the name and the
    /// brackets in the blood red, the elapsed time white. A
    /// `run_terminal_command` also shows the hand-off hint (M53 03b) dim,
    /// after the elapsed time, when the line is wide enough for it — the
    /// hint drops before the name is cut.
    pub(super) fn live_styled(
        &self,
        now: Instant,
        width: usize,
        palette: &crate::cli::palette::Palette,
    ) -> ratatui::text::Line<'static> {
        use ratatui::style::{Color, Modifier, Style};
        use ratatui::text::{Line, Span};
        let hint = self.handoff_hint_width(now, width);
        let name_width = width.saturating_sub(hint);
        let (head, elapsed) = self.live_parts(now, name_width);
        let red = Style::default()
            .fg(palette.red())
            .add_modifier(Modifier::BOLD);
        let dim = Style::default().add_modifier(Modifier::DIM);
        let mut spans = vec![
            Span::styled(head, red),
            Span::styled(" (", red),
            Span::styled(elapsed, Style::default().fg(Color::White)),
            Span::styled(")", red),
        ];
        if hint > 0 {
            spans.push(Span::styled(format!(" · {}", handoff_hint()), dim));
        }
        Line::from(spans)
    }

    /// The width the hand-off hint takes on the running line: its own
    /// width when the tool is a terminal command and the whole line — name,
    /// elapsed time and hint — fits `width`, else 0 (the hint drops before
    /// the name is cut).
    fn handoff_hint_width(&self, now: Instant, width: usize) -> usize {
        use crate::cli::render_ratatui::display_width;
        if self.tool != "run_terminal_command" {
            return 0;
        }
        let ran = now.saturating_duration_since(self.started_at);
        let elapsed = crate::cli::status_bar::words::elapsed_str(ran.as_secs());
        let hint = display_width(&format!(" · {}", handoff_hint()));
        // "<tool> (<elapsed>)" then the hint.
        if display_width(&self.tool) + display_width(&elapsed) + 3 + hint <= width {
            hint
        } else {
            0
        }
    }

    /// The running line's name (cut with `…` when the line would not fit
    /// `width`) and its elapsed time, which is never cut.
    fn live_parts(&self, now: Instant, width: usize) -> (String, String) {
        let ran = now.saturating_duration_since(self.started_at);
        let elapsed = crate::cli::status_bar::words::elapsed_str(ran.as_secs());
        // " (" and ")" around the time.
        let tail = crate::cli::render_ratatui::display_width(&elapsed) + 3;
        if crate::cli::render_ratatui::display_width(&self.tool) + tail <= width {
            return (self.tool.clone(), elapsed);
        }
        let head_width = width.saturating_sub(tail + 1).max(1);
        let head = crate::cli::render_ratatui::take_width(&self.tool, head_width);
        (format!("{head}…"), elapsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live-close finding 7: under a tmux whose prefix is Ctrl-B the hint
    /// names the double press.
    #[test]
    fn the_hint_names_the_double_press_under_a_ctrl_b_prefix() {
        assert_eq!(handoff_hint_for(false), "ctrl+b background");
        assert_eq!(handoff_hint_for(true), "ctrl+b ctrl+b background");
    }

    fn running() -> RunningTool {
        RunningTool::new(
            "tc1".to_string(),
            "read_file".to_string(),
            "path=/etc/hostname".to_string(),
        )
    }

    /// A terminal command's running line names the hand-off key (M53 03b)
    /// at a normal width; other tools' lines do not.
    #[test]
    fn the_running_line_of_a_terminal_command_names_ctrl_b() {
        let term = RunningTool::new(
            "tc1".to_string(),
            "run_terminal_command".to_string(),
            "make install".to_string(),
        );
        let other = running();

        let now = term.started_at + std::time::Duration::from_secs(12);
        let line = term.live_line(now, 80);
        assert!(
            line.contains("ctrl+b background"),
            "the terminal command's line names the key: {line:?}"
        );
        let plain = other.live_line(now, 80);
        assert!(
            !plain.contains("ctrl+b background"),
            "read_file's line has no hint: {plain:?}"
        );

        // Styled: same content, with the hint's span dim.
        let palette =
            crate::cli::palette::Palette::for_depth(crate::cli::palette::ColorDepth::Truecolor);
        let styled = term.live_styled(now, 80, &palette);
        let text: String = styled.spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(
            text, line,
            "the styled line's text is the plain line's: {text:?}"
        );
        let hint_span = styled
            .spans
            .iter()
            .find(|s| s.content.contains("ctrl+b background"))
            .expect("a span carries the hint");
        assert!(
            hint_span
                .style
                .add_modifier
                .contains(ratatui::style::Modifier::DIM),
            "the hint is dim: {hint_span:?}"
        );
        let other_styled = other.live_styled(now, 80, &palette);
        let other_text: String = other_styled
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert!(
            !other_text.contains("ctrl+b background"),
            "read_file's styled line has no hint: {other_text:?}"
        );

        // A width too short for the hint: the whole tool name and the
        // elapsed time stay, the hint drops.
        let now = term.started_at + std::time::Duration::from_secs(192);
        let line = term.live_line(now, 28);
        assert!(
            line.starts_with("run_terminal_command ("),
            "the whole name stays: {line:?}"
        );
        assert!(
            line.ends_with("(3m12s)"),
            "the elapsed time stays: {line:?}"
        );
        assert!(
            !line.contains("ctrl+b background"),
            "the hint drops on a short line: {line:?}"
        );
        let styled = term.live_styled(now, 28, &palette);
        let text: String = styled.spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(
            text, line,
            "the styled short line's text is the plain one's: {text:?}"
        );
    }

    #[test]
    fn title_prefers_the_where_label_over_the_tool() {
        let mut t = running();
        assert_eq!(t.title(), "read_file");
        t.where_label = Some("matt@pinky:s0".to_string());
        assert_eq!(t.title(), "matt@pinky:s0");
    }

    #[test]
    fn body_prefers_approval_lines_over_the_summary() {
        let mut t = running();
        assert_eq!(t.body(), vec!["▸ path=/etc/hostname"]);
        t.lines = vec!["df -h".to_string()];
        assert_eq!(t.body(), vec!["df -h"]);
        t.summary = String::new();
        t.lines.clear();
        assert_eq!(t.body(), vec!["▸ read_file"]);
    }

    #[test]
    fn label_joins_auto_approved_with_the_runtime() {
        let mut t = running();
        t.approved_by = Some("safe".to_string());
        assert_eq!(t.label(None).as_deref(), Some("auto-approved: safe"));
        assert_eq!(
            t.label(Some("✓ 1.0s".to_string())).as_deref(),
            Some("auto-approved: safe · ✓ 1.0s")
        );
        t.approved_by = None;
        assert_eq!(
            t.label(Some("✓ 0.0s".to_string())).as_deref(),
            Some("✓ 0.0s")
        );
        assert_eq!(t.label(None), None);
    }

    #[test]
    fn the_running_line_is_the_tool_and_its_elapsed_time() {
        let mut t = RunningTool::new(
            "tc1".to_string(),
            "read_file".to_string(),
            "make install".to_string(),
        );
        t.lines = vec!["make install".to_string(), "[sudo] password:".to_string()];
        for (secs, want) in [(12, "read_file (12s)"), (192, "read_file (3m12s)")] {
            let now = t.started_at + std::time::Duration::from_secs(secs);
            let line = t.live_line(now, 80);
            assert_eq!(line, want, "{secs}s after the start: {line}");
            assert!(!line.contains("make"), "{line}");
            assert!(!line.contains('·'), "{line}");
        }
    }

    #[test]
    fn a_narrow_running_line_keeps_the_elapsed_time_whole() {
        let t = RunningTool::new("tc1".to_string(), "read_file".to_string(), String::new());
        for width in [10usize, 12, 20] {
            let now = t.started_at + std::time::Duration::from_secs(3900);
            let line = t.live_line(now, width);
            let w = crate::cli::render_ratatui::display_width(&line);
            assert!(w <= width, "width {width}: the line is {w} wide: {line:?}");
            assert!(
                line.ends_with(" (1h05m)"),
                "width {width}: it ends with the elapsed time: {line:?}"
            );
            assert!(
                line.contains('…') || width >= 17,
                "width {width}: the name is cut when it must be: {line:?}"
            );
            assert!(
                !line.contains("ctrl+b"),
                "width {width}: no hint on a short line: {line:?}"
            );
        }
    }

    #[test]
    fn live_line_colours_the_duration_white_in_red_brackets() {
        use ratatui::style::Color;
        let palette =
            crate::cli::palette::Palette::for_depth(crate::cli::palette::ColorDepth::Truecolor);
        let t = RunningTool::new("tc1".to_string(), "read_file".to_string(), String::new());
        let now = t.started_at + std::time::Duration::from_secs(192);
        let line = t.live_styled(now, 80, &palette);
        let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, "read_file (3m12s)");
        let colour = |content: &str| {
            line.spans
                .iter()
                .find(|s| s.content == content)
                .and_then(|s| s.style.fg)
        };
        assert_eq!(colour("read_file"), Some(palette.red()), "the name");
        assert_eq!(colour(" ("), Some(palette.red()), "the open bracket");
        assert_eq!(colour("3m12s"), Some(Color::White), "the elapsed time");
        assert_eq!(colour(")"), Some(palette.red()), "the close bracket");

        let narrow = t.live_styled(now, 14, &palette);
        let text: String = narrow.spans.iter().map(|s| s.content.as_ref()).collect();
        assert!(text.ends_with("(3m12s)"), "{text:?}");
        assert!(text.contains('…'), "{text:?}");
        assert!(
            crate::cli::render_ratatui::display_width(&text) <= 14,
            "{text:?}"
        );
    }
}
