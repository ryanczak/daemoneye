//! The chat's background-command lines (M52 phase 03d2): one dim line per
//! running `wait: false` command, drawn just above the prompt until its
//! completion arrives. Pure: every input is an argument.

use crate::cli::status_bar::words::elapsed_str;
use crate::ipc::BackgroundRun;

/// How many background lines draw at most; further runs fold into a count.
pub(crate) const MAX_BACKGROUND_LINES: usize = 3;

/// One line per running command — `bg: <shell> <command> <elapsed>` — cut to
/// `width` display columns (CJK counts double): the `bg: ` prefix, the shell
/// id and the elapsed time always survive, the command takes a `…` when cut.
/// More than three runs fold: the first two show, the third reads
/// `bg: … N more running`.
pub(crate) fn background_lines(runs: &[BackgroundRun], now_unix: u64, width: usize) -> Vec<String> {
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
        .map(|run| one_line(run, now_unix, width))
        .collect();
    let more = runs.len() - show;
    if more > 0 {
        lines.push(format!("bg: … {more} more running"));
    }
    lines
}

/// How many lines `background_lines` gives for `runs`: the rows the live
/// region grows by.
pub(crate) fn line_count(runs: &[BackgroundRun]) -> u16 {
    runs.len().min(MAX_BACKGROUND_LINES) as u16
}

fn one_line(run: &BackgroundRun, now_unix: u64, width: usize) -> String {
    let elapsed = elapsed_str(now_unix.saturating_sub(run.started_unix));
    let prefix = format!("bg: {} ", run.shell);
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

    fn run_row(shell: &str, command: &str, started_unix: u64) -> BackgroundRun {
        BackgroundRun {
            shell: shell.to_string(),
            command: command.to_string(),
            started_unix,
        }
    }

    #[test]
    fn background_lines_show_shell_command_and_elapsed() {
        let runs = vec![run_row("s5", "cargo build", 1_000_000_000 - 192)];
        assert_eq!(
            background_lines(&runs, 1_000_000_000, 80),
            vec!["bg: s5 cargo build 3m12s".to_string()],
            "one run shows its shell, command and elapsed clock"
        );
        assert!(
            background_lines(&[], 1_000_000_000, 80).is_empty(),
            "no runs, no lines"
        );
    }

    #[test]
    fn background_lines_cut_the_command_and_keep_the_elapsed() {
        let now = 1_000_000_000;
        let long = format!("{}x", "a".repeat(300));
        let cjk = "日".repeat(150);
        for (command, width) in [(&long, 20usize), (&long, 40), (&cjk, 20), (&cjk, 40)] {
            let runs = vec![run_row("s7", command, now - 192)];
            let lines = background_lines(&runs, now, width);
            assert_eq!(lines.len(), 1);
            let line = &lines[0];
            assert!(
                unicode_width::UnicodeWidthStr::width(line.as_str()) <= width,
                "line {line:?} must fit {width} columns"
            );
            assert!(
                line.starts_with("bg: s7 "),
                "line {line:?} keeps its prefix and shell id"
            );
            assert!(
                line.ends_with(" 3m12s"),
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
        let lines = background_lines(&runs, now, 80);
        assert_eq!(lines.len(), 3, "five runs fold to three lines: {lines:?}");
        assert_eq!(lines[0], "bg: s0 cmd 0 10s");
        assert_eq!(lines[1], "bg: s1 cmd 1 10s");
        assert_eq!(lines[2], "bg: … 3 more running");
        let three: Vec<BackgroundRun> = (0..3)
            .map(|i| run_row(&format!("s{i}"), &format!("cmd {i}"), now - 10))
            .collect();
        assert_eq!(
            background_lines(&three, now, 80),
            vec![
                "bg: s0 cmd 0 10s".to_string(),
                "bg: s1 cmd 1 10s".to_string(),
                "bg: s2 cmd 2 10s".to_string(),
            ],
            "three runs each get a line, with no count"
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

    /// The `bg: ` prefix names the lines as background commands, and it
    /// survives every cut: the prefix, the shell id and the elapsed time are
    /// never cut, only the command is. Five runs fold to three lines, each
    /// starting `bg: `, the last the overflow count.
    #[test]
    fn background_lines_start_with_bg() {
        let now = 1_000_000_000;
        let runs = vec![run_row("s5", "cargo build", now - 192)];
        assert_eq!(
            background_lines(&runs, now, 80),
            vec!["bg: s5 cargo build 3m12s".to_string()],
            "one run reads `bg: s5 cargo build 3m12s`"
        );
        let five: Vec<BackgroundRun> = (0..5)
            .map(|i| run_row(&format!("s{i}"), &format!("cmd {i}"), now - 10))
            .collect();
        let lines = background_lines(&five, now, 80);
        assert_eq!(lines.len(), 3, "five runs fold to three lines: {lines:?}");
        for line in &lines {
            assert!(
                line.starts_with("bg: "),
                "every line starts `bg: `: {line:?}"
            );
        }
        assert_eq!(lines[2], "bg: … 3 more running");
        let long = format!("{}x", "a".repeat(300));
        for width in [20usize, 40] {
            let runs = vec![run_row("s7", &long, now - 192)];
            let lines = background_lines(&runs, now, width);
            assert_eq!(lines.len(), 1);
            let line = &lines[0];
            assert!(
                line.starts_with("bg: s7 "),
                "line {line:?} keeps `bg: ` and the shell id at width {width}"
            );
            assert!(line.ends_with(" 3m12s"), "line {line:?} keeps the elapsed");
            assert!(
                unicode_width::UnicodeWidthStr::width(line.as_str()) <= width,
                "line {line:?} fits {width} columns"
            );
            assert!(line.contains('…'), "line {line:?} cuts the command with …");
        }
    }
}
