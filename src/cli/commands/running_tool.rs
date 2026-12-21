//! What one in-flight tool call shows (M52 02b): its panel in scrollback
//! once anything of the call draws, and its live line in the spinner row
//! while it runs. Pure functions over the call's facts; `stream_ask`'s
//! `apply_frame` feeds them and owns the timing.

use std::time::Instant;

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
    /// The live tail the daemon streams while the call runs (`ToolOutput`);
    /// the newest line last. Cleared by the call's `ToolResult`.
    pub(super) output_lines: Vec<String>,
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
            output_lines: Vec::new(),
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
    /// `<tool> <subject> · <age>`, where the subject is the command when the
    /// user approved it (`approved_command_display`), else the first
    /// approval line or the summary; of a multi-line one, its first line and
    /// `…`. Cut to `width` with `…`; the age is never the part that is cut.
    pub(super) fn live_line(&self, now: Instant, width: usize) -> String {
        let subject = if self.asked {
            approved_command_display(&self.lines)
        } else {
            first_line(self.lines.first().unwrap_or(&self.summary))
        };
        let ran = now.saturating_duration_since(self.started_at);
        let age = crate::shell::status::format_age(ran.as_secs());
        let full = if subject.is_empty() {
            format!("{} · {}", self.tool, age)
        } else {
            format!("{} {} · {}", self.tool, subject, age)
        };
        let full_width = crate::cli::render_ratatui::display_width(&full);
        if full_width <= width {
            return full;
        }
        let age_width = crate::cli::render_ratatui::display_width(&age);
        let head_width = width.saturating_sub(age_width + 4).max(1);
        let head = crate::cli::render_ratatui::take_width(
            &format!("{} {}", self.tool, subject),
            head_width,
        );
        format!("{head}… · {age}")
    }
}

/// The command text the spinner row shows for an approved call, as typed:
/// quoted, the way `PendingCall::summary` writes a foreground command's
/// argument summary, and cut to 40 display columns with `…` when longer. A
/// multi-line command shows its first line.
pub(super) fn approved_command_display(lines: &[String]) -> String {
    let command = lines.first().map(String::as_str).unwrap_or("");
    let command = first_line(command);
    let quoted = format!("\"{command}\"");
    crate::cli::render_ratatui::truncate_with_ellipsis(&quoted, 40)
}

/// The first line of `text`, marked with `…` when more follow.
fn first_line(text: &str) -> String {
    match text.trim().split_once('\n') {
        Some((first, _)) => format!("{} …", first.trim_end()),
        None => text.trim().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running() -> RunningTool {
        RunningTool::new(
            "tc1".to_string(),
            "read_file".to_string(),
            "path=/etc/hostname".to_string(),
        )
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
    fn live_line_names_the_tool_its_subject_and_the_age() {
        let t = running();
        let line = t.live_line(Instant::now(), 80);
        assert!(line.contains("read_file"), "{line}");
        assert!(line.contains("path=/etc/hostname"), "{line}");
        assert!(line.ends_with(" · 0s"), "{line}");
    }

    #[test]
    fn the_live_age_counts_from_the_start() {
        let t = running();
        for (secs, want) in [(0, " · 0s"), (12, " · 12s"), (75, " · 1m")] {
            let now = t.started_at + std::time::Duration::from_secs(secs);
            let line = t.live_line(now, 80);
            assert!(line.ends_with(want), "{secs}s after the start: {line}");
        }
    }

    #[test]
    fn live_line_uses_the_first_approval_line_as_subject() {
        let mut t = running();
        t.lines = vec!["df -h".to_string()];
        let line = t.live_line(Instant::now(), 80);
        assert!(line.contains("df -h"), "{line}");
        assert!(!line.contains("path="), "{line}");
    }

    #[test]
    fn live_line_with_no_summary_names_only_the_tool_and_age() {
        let t = RunningTool::new("tc1".to_string(), "watch_shell".to_string(), String::new());
        let line = t.live_line(Instant::now(), 80);
        assert_eq!(line, format!("watch_shell · 0s"));
    }

    #[test]
    fn live_line_cuts_the_head_and_keeps_the_age_whole() {
        let mut t = running();
        t.summary = "x".repeat(300);
        let line = t.live_line(Instant::now(), 40);
        let age = line.rsplit(" · ").next().unwrap().to_string();
        assert_eq!(age, "0s", "the age survives the cut: {line}");
        assert!(line.contains('…'), "the head is cut: {line}");
        assert!(
            crate::cli::render_ratatui::display_width(&line) <= 40,
            "the line fits the row: {line}"
        );
    }
}
