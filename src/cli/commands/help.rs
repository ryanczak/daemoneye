//! What `/help` shows: pure functions from the slash-command table and a width
//! to styled lines, for `commit_styled`. No line is wider than the width.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use crate::cli::viewer::wrap_words;
use crate::slash_commands::{Group, Row, TABLE, resolve, synopsis, usage};

const FOOTER: [&str; 2] = [
    "/help <command> shows its usage · ctrl+o opens the full transcript · esc twice stops a turn",
    "At an approval prompt, type a message instead of an answer to redirect the agent.",
];

/// Columns before a command or a form.
const INDENT: usize = 4;
/// Columns between the widest command and the summaries.
const GAP: usize = 3;

/// What `/help <rest>` shows: every command, or the one `rest` names.
pub fn help_output(rest: &str, width: usize) -> Vec<Line<'static>> {
    let Some(word) = rest.split_whitespace().next() else {
        return help_lines(width);
    };
    match resolve(word) {
        Some(row) => command_help_lines(row, width),
        None => {
            let name = word.trim_start_matches('/');
            let text = format!("✗ no command: /{name} (try /help)");
            let mut lines = wrapped(&text, 2, Style::default(), width);
            lines.push(Line::default());
            lines
        }
    }
}

/// Every command, by group, then the two notes.
fn help_lines(width: usize) -> Vec<Line<'static>> {
    let entry = |r: &Row| (synopsis(r), r.summary);
    let column = summary_column(TABLE.iter().map(entry), width);
    let mut lines = Vec::new();
    for group in Group::ALL {
        lines.extend(wrapped(group.name(), 2, bold(), width));
        for r in TABLE.iter().filter(|r| r.group == group) {
            lines.extend(entry_lines(entry(r), column, width));
        }
    }
    lines.push(Line::default());
    for note in FOOTER {
        lines.extend(wrapped(note, 2, Style::default(), width));
    }
    lines.push(Line::default());
    lines
}

/// One command: its usage, its summary, its aliases and its forms.
pub fn command_help_lines(r: &Row, width: usize) -> Vec<Line<'static>> {
    let mut lines = wrapped(&usage(r), 2, bold(), width);
    lines.extend(wrapped(r.summary, 2, Style::default(), width));
    if !r.aliases.is_empty() {
        let aliases = format!("aliases: {}", r.aliases.join(" "));
        lines.extend(wrapped(&aliases, 2, Style::default(), width));
    }
    let entry = |f: &(&str, &'static str)| (f.0.to_string(), f.1);
    let column = summary_column(r.forms.iter().map(entry), width);
    for form in r.forms {
        lines.extend(entry_lines(entry(form), column, width));
    }
    lines.push(Line::default());
    lines
}

/// The column the summaries start at, or `None` when one of them would not fit
/// beside its command: then every summary goes under its command.
fn summary_column(
    entries: impl Iterator<Item = (String, &'static str)>,
    width: usize,
) -> Option<usize> {
    let (left, right) = entries.fold((0, 0), |(left, right), (name, summary)| {
        (
            left.max(name.chars().count()),
            right.max(summary.chars().count()),
        )
    });
    let column = INDENT + left + GAP;
    (column + right <= width).then_some(column)
}

fn entry_lines(
    (name, summary): (String, &'static str),
    column: Option<usize>,
    width: usize,
) -> Vec<Line<'static>> {
    let cyan = Style::default().fg(Color::Cyan);
    if let Some(column) = column {
        let cell = column - INDENT;
        return vec![Line::from(vec![
            Span::raw(" ".repeat(INDENT)),
            Span::styled(format!("{name:<cell$}"), cyan),
            Span::raw(summary),
        ])];
    }
    let mut lines = wrapped(&name, INDENT, cyan, width);
    lines.extend(wrapped(summary, INDENT + 2, Style::default(), width));
    lines
}

/// `text` in rows of at most `width` columns, each after `indent` spaces.
fn wrapped(text: &str, indent: usize, style: Style, width: usize) -> Vec<Line<'static>> {
    let width = width.saturating_sub(indent).max(1);
    let rows = if text.chars().count() <= width {
        vec![text.to_string()]
    } else {
        wrap_words(text, width)
    };
    rows.into_iter()
        .map(|row| {
            Line::from(vec![
                Span::raw(" ".repeat(indent)),
                Span::styled(row, style),
            ])
        })
        .collect()
}

fn bold() -> Style {
    Style::default().add_modifier(Modifier::BOLD)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(rest: &str, width: usize) -> Vec<String> {
        help_output(rest, width)
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    }

    #[test]
    fn help_lists_every_command_once() {
        let lines = help_output("", 79);
        let mut rows = lines.iter();
        for group in Group::ALL {
            let heading = rows.next().expect("a group heading");
            assert_eq!(heading.to_string(), format!("  {}", group.name()));
            assert_eq!(heading.spans[1].style, bold());
            for r in TABLE.iter().filter(|r| r.group == group) {
                let row = rows.next().expect("a command row");
                assert_eq!(
                    row.to_string(),
                    format!("    {:<29}{}", synopsis(r), r.summary)
                );
                assert_eq!(row.spans[1].style.fg, Some(Color::Cyan));
                assert_eq!(row.spans[2].style, Style::default());
            }
        }
        assert_eq!(
            rows.next(),
            Some(&Line::default()),
            "nothing else is listed"
        );
        let shown = text("", 79);
        assert_eq!(
            shown[1],
            "    /help [command]              show the commands, or one command's usage"
        );
        for name in ["/runs", "/run <run id>", "/stop <run id>"] {
            let row = format!("    {name:<29}");
            assert_eq!(shown.iter().filter(|l| l.starts_with(&row)).count(), 1);
        }
        let notes = shown[shown.iter().position(String::is_empty).unwrap_or(0)..].join(" ");
        let notes: Vec<&str> = notes.split_whitespace().collect();
        assert_eq!(notes.join(" "), FOOTER.join(" "));
    }

    #[test]
    fn help_fits_every_width() {
        let every: Vec<&str> = std::iter::once("")
            .chain(TABLE.iter().map(|r| r.name))
            .chain(["nope"])
            .collect();
        for width in 30..=160 {
            for rest in &every {
                for line in help_output(rest, width) {
                    assert!(
                        line.width() <= width,
                        "/help {rest} at {width}: {:?}",
                        line.to_string()
                    );
                }
            }
            // The summaries share one column, or each is under its command.
            let shown = text("", width);
            for r in &TABLE {
                let beside = format!("    {:<29}{}", synopsis(r), r.summary);
                let alone = format!("    {}", synopsis(r));
                let wanted = if width >= 78 { &beside } else { &alone };
                assert!(shown.contains(wanted), "at {width}: {wanted:?}: {shown:#?}");
            }
            let all = shown.join(" ");
            let all: Vec<&str> = all.split_whitespace().collect();
            for r in &TABLE {
                assert!(all.join(" ").contains(r.summary), "at {width}: {}", r.name);
            }
        }
    }

    #[test]
    fn help_for_one_command() {
        for rest in ["shells", "/shells", "shells x"] {
            assert_eq!(
                text(rest, 79),
                ["  usage: /shells", "  list the shells DaemonEye runs", ""]
            );
        }
        for rest in ["watch", "/watch", "tail"] {
            assert_eq!(
                text(rest, 79),
                [
                    "  usage: /tail <shell id>  (see /shells)",
                    "  watch a live shell, read-only",
                    "  aliases: /watch",
                    ""
                ]
            );
        }
        assert_eq!(
            text("approvals", 79),
            [
                "  usage: /approvals [action]",
                "  what the agent may do without asking",
                "  aliases: /approval",
                "    /approvals [list]              the gates, their modes and what is granted",
                "    /approvals <gate> on|ask|off   override one gate for this session",
                "    /approvals revoke <gate>       forget one gate's grants and override",
                "    /approvals revoke all          forget them all, and turn YOLO off",
                "    /approvals reset               the same as revoke all",
                "    /approvals yolo on|off         turn YOLO on or off",
                ""
            ]
        );
        for rest in ["nope", "/nope", "nope x"] {
            assert_eq!(text(rest, 79), ["  ✗ no command: /nope (try /help)", ""]);
        }
    }

    #[test]
    fn a_narrow_help_puts_the_form_above_what_it_does() {
        assert_eq!(
            text("session", 40)[3..8],
            [
                "  aliases: /sessions",
                "    /session list",
                "      the saved sessions",
                "    /session save <name> [description]",
                "    [--force]"
            ]
        );
    }
}
