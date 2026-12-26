//! The chat's background-command lines (M52 phase 03d2, M53 phase 05b): one
//! dim line per running `wait: false` or handed-off command, drawn under the
//! spinner row until its completion arrives. Pure: every input is an
//! argument.

use crate::cli::status_bar::words::elapsed_str;
use crate::ipc::BackgroundRun;

/// How many background lines draw at most; further runs fold into a count.
pub(crate) const MAX_BACKGROUND_LINES: usize = 3;

/// One line per running command — `<mark> <user@host:sN> <command> <elapsed>`
/// — cut to `width` display columns (CJK counts double). `mark` is the
/// dialect's `background_line` glyph (`⛭`, or `bg:` in ascii). The mark,
/// the shell's label and the elapsed time always survive; only the command
/// is cut, with a `…`. A run from a daemon that sent no label shows its bare
/// shell id. More than three runs fold: the first two show, the third reads
/// `<mark> … N more running`.
pub(crate) fn background_lines(
    runs: &[BackgroundRun],
    mark: &str,
    now_unix: u64,
    width: usize,
) -> Vec<String> {
    if runs.is_empty() {
        return Vec::new();
    }
    let show = if runs.len() > MAX_BACKGROUND_LINES {
        MAX_BACKGROUND_LINES - 1
    } else {
        runs.len()
    };
    let mut lines: Vec<String> = runs[..show]
        .iter()
        .map(|run| one_line(run, mark, now_unix, width))
        .collect();
    let more = runs.len() - show;
    if more > 0 {
        lines.push(format!("{mark} … {more} more running"));
    }
    lines
}

/// How many lines `background_lines` gives for `runs`: the rows the live
/// region grows by.
pub(crate) fn line_count(runs: &[BackgroundRun]) -> u16 {
    runs.len().min(MAX_BACKGROUND_LINES) as u16
}

fn one_line(run: &BackgroundRun, mark: &str, now_unix: u64, width: usize) -> String {
    let elapsed = elapsed_str(now_unix.saturating_sub(run.started_unix));
    let label = if run.where_label.is_empty() {
        run.shell.as_str()
    } else {
        run.where_label.as_str()
    };
    let prefix = format!("{mark} {label} ");
    let suffix = format!(" {elapsed}");
    let budget = width.saturating_sub(
        unicode_width::UnicodeWidthStr::width(prefix.as_str())
            + unicode_width::UnicodeWidthStr::width(suffix.as_str()),
    );
    let command = crate::cli::render_ratatui::take_width(&run.command, budget);
    let cut = unicode_width::UnicodeWidthStr::width(command.as_str())
        < unicode_width::UnicodeWidthStr::width(run.command.as_str());
    let command = if cut && budget > 0 {
        // Re-cut so the `…` itself fits inside the budget.
        let kept = crate::cli::render_ratatui::take_width(&run.command, budget.saturating_sub(1));
        format!("{kept}…")
    } else {
        command
    };
    format!("{prefix}{command}{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const MARK: &str = "⛭";

    fn run_row(shell: &str, command: &str, started_unix: u64) -> BackgroundRun {
        BackgroundRun {
            shell: shell.to_string(),
            where_label: format!("matt@pinky:{shell}"),
            command: command.to_string(),
            started_unix,
        }
    }

    #[test]
    fn background_lines_show_label_command_and_elapsed() {
        let runs = vec![run_row("s5", "cargo build", 1_000_000_000 - 192)];
        assert_eq!(
            background_lines(&runs, MARK, 1_000_000_000, 80),
            vec!["⛭ matt@pinky:s5 cargo build 3m12s".to_string()],
            "one run shows the mark, its shell's label, command and elapsed clock"
        );
        assert!(
            background_lines(&[], MARK, 1_000_000_000, 80).is_empty(),
            "no runs, no lines"
        );
    }

    /// A run on a configured host reads with that host's label, and a run
    /// from a daemon that sent no label falls back to the bare shell id.
    #[test]
    fn a_remote_run_reads_its_host_and_an_unlabelled_run_its_shell() {
        let now = 1_000_000_000;
        let mut remote = run_row("s9", "hostname; sleep 180", now - 53);
        remote.where_label = "matt@bender:s9".to_string();
        let mut old = run_row("s4", "make", now - 10);
        old.where_label = String::new();
        assert_eq!(
            background_lines(&[remote, old], MARK, now, 80),
            vec![
                "⛭ matt@bender:s9 hostname; sleep 180 53s".to_string(),
                "⛭ s4 make 10s".to_string(),
            ]
        );
    }

    #[test]
    fn background_lines_cut_the_command_and_keep_the_label_and_elapsed() {
        let now = 1_000_000_000;
        let long = format!("{}x", "a".repeat(300));
        let cjk = "日".repeat(150);
        for (command, width) in [(&long, 30usize), (&long, 40), (&cjk, 30), (&cjk, 41)] {
            let runs = vec![run_row("s7", command, now - 214)];
            let lines = background_lines(&runs, MARK, now, width);
            assert_eq!(lines.len(), 1);
            let line = &lines[0];
            assert!(
                unicode_width::UnicodeWidthStr::width(line.as_str()) <= width,
                "line {line:?} must fit {width} columns"
            );
            assert!(
                line.starts_with("⛭ matt@pinky:s7 "),
                "line {line:?} keeps its mark and label"
            );
            assert!(
                line.ends_with(" 3m34s"),
                "line {line:?} keeps its elapsed time"
            );
            assert!(line.contains('…'), "line {line:?} cuts with …");
        }
    }

    #[test]
    fn more_than_three_runs_fold_into_a_count() {
        let now = 1_000_000_000;
        let runs: Vec<BackgroundRun> = (0..5)
            .map(|i| run_row(&format!("s{i}"), &format!("cmd {i}"), now - 10))
            .collect();
        let lines = background_lines(&runs, MARK, now, 80);
        assert_eq!(lines.len(), 3, "five runs fold to three lines: {lines:?}");
        assert_eq!(lines[0], "⛭ matt@pinky:s0 cmd 0 10s");
        assert_eq!(lines[1], "⛭ matt@pinky:s1 cmd 1 10s");
        assert_eq!(lines[2], "⛭ … 3 more running");
        let three: Vec<BackgroundRun> = (0..3)
            .map(|i| run_row(&format!("s{i}"), &format!("cmd {i}"), now - 10))
            .collect();
        assert_eq!(
            background_lines(&three, MARK, now, 80),
            vec![
                "⛭ matt@pinky:s0 cmd 0 10s".to_string(),
                "⛭ matt@pinky:s1 cmd 1 10s".to_string(),
                "⛭ matt@pinky:s2 cmd 2 10s".to_string(),
            ],
            "three runs each get a line, with no count"
        );
    }

    /// The ascii dialect leads with `bg:`, the other two with `⛭`.
    #[test]
    fn the_mark_follows_the_glyph_dialect() {
        use crate::cli::status_glyphs::{ASCII, EMOJI, SYMBOLS};
        assert_eq!(EMOJI.background_line, "⛭");
        assert_eq!(SYMBOLS.background_line, "⛭");
        assert_eq!(ASCII.background_line, "bg:");
        let runs = vec![run_row("s5", "make", 1_000_000_000 - 10)];
        assert_eq!(
            background_lines(&runs, ASCII.background_line, 1_000_000_000, 80),
            vec!["bg: matt@pinky:s5 make 10s".to_string()]
        );
    }

    /// The idle input wait redraws once a second only while the model is
    /// time-based: a running background command makes it so, as its elapsed
    /// clock ticks. (Here rather than in `status_bar_tests.rs`, which sits at
    /// its allowlisted size.)
    #[test]
    fn a_running_background_command_keeps_the_clock_ticking() {
        let now = std::time::Instant::now();
        let mut m = crate::cli::status_bar::StatusModel::default();
        assert!(
            !m.is_time_based(now),
            "an idle model with no runs needs no timer"
        );
        m.running = vec![run_row("s5", "cargo build", 1_700_000_000)];
        assert!(
            m.is_time_based(now),
            "a running background command's elapsed clock ticks"
        );
    }
}
