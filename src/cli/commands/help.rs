//! The `/help` renderer: a pure function from the slash-command table and a
//! width to styled lines, and the `/help <command>` renderer. Committed with
//! `commit_styled`, so no line is wider than the pane.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use crate::slash_commands::{self, Group, Row};

/// The plain-text footer lines under the command list.
const FOOTER_NOTES: &[&str] = &[
    "/help <command> shows its usage · ctrl+o opens the full transcript · esc twice stops a turn",
    "At an approval prompt, type a message instead of an answer to redirect the agent.",
];

fn command_style() -> Style {
    Style::default().fg(Color::Cyan)
}

fn group_style() -> Style {
    Style::default().add_modifier(Modifier::BOLD)
}

/// The command column: name plus arguments, padded to one shared width.
fn command_cell(r: &Row) -> String {
    let mut cell = r.name.to_string();
    if !r.args.is_empty() {
        cell.push(' ');
        cell.push_str(r.args);
    }
    let width = slash_commands::cell_width();
    let pad = width.saturating_sub(cell.chars().count());
    cell.push_str(&" ".repeat(2 + pad));
    cell
}

/// One command row: the command cell in cyan, the summary in plain text.
/// When the row does not fit `width`, the summary moves to the next line,
/// indented; no line is wider than the pane.
fn command_line(r: &Row, width: usize) -> Vec<Line<'static>> {
    let cell = command_cell(r);
    let cell_width = cell.chars().count();
    let alias_text = if r.aliases.is_empty() {
        String::new()
    } else {
        format!("({}) ", r.aliases.join(" "))
    };
    let alias_width = alias_text.chars().count();
    if cell_width + alias_width + r.summary.chars().count() <= width {
        return vec![Line::from(vec![
            Span::styled(cell, command_style()),
            Span::styled(alias_text, Style::default().add_modifier(Modifier::DIM)),
            Span::raw(r.summary.to_string()),
        ])];
    }
    if cell_width + r.summary.chars().count() <= width {
        return vec![Line::from(vec![
            Span::styled(cell, command_style()),
            Span::raw(r.summary.to_string()),
        ])];
    }
    // Wrap the summary onto indented lines of at most `width` columns.
    let cont_indent = 4;
    let wrap_width = width.saturating_sub(cont_indent);
    let mut lines = vec![Line::from(vec![Span::styled(cell, command_style())])];
    let mut current = String::new();
    for word in r.summary.split(' ') {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        if candidate.chars().count() > wrap_width && !current.is_empty() {
            lines.push(Line::from(Span::raw(current)));
            current = word.to_string();
        } else {
            current = candidate;
        }
    }
    if !current.is_empty() {
        lines.push(Line::from(Span::raw(current)));
    }
    lines
        .into_iter()
        .enumerate()
        .map(|(i, mut line)| {
            if i > 0 {
                line.spans.insert(0, Span::raw(" ".repeat(cont_indent)));
            }
            line
        })
        .collect()
}
/// `/help` at `width` columns: the groups in order, each command once, then
/// the footer notes. Group names bold, commands cyan, the rest plain.
pub fn help_lines(width: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for group in Group::ALL {
        lines.push(Line::from(vec![
            Span::raw("  ".to_string()),
            Span::styled(group.name().to_string(), group_style()),
        ]));
        for r in slash_commands::TABLE.iter().filter(|r| r.group == group) {
            lines.extend(command_line(r, width));
        }
    }
    lines.push(Line::raw(String::new()));
    for note in FOOTER_NOTES {
        lines.extend(wrapped_note(note, width));
    }
    lines
}

/// One footer note, wrapped to `width` with a two-space indent.
fn wrapped_note(note: &str, width: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in note.split(' ') {
        let candidate = if current.is_empty() {
            format!("  {word}")
        } else {
            format!("{current} {word}")
        };
        if candidate.chars().count() > width && !current.is_empty() {
            lines.push(Line::from(Span::raw(current)));
            current = format!("  {word}");
        } else {
            current = candidate;
        }
    }
    if !current.is_empty() {
        lines.push(Line::from(Span::raw(current)));
    }
    lines
}

/// `/help <command>`: the usage line, the summary, the aliases and the forms.
/// `None` when no command is named — the caller prints `✗ no command: /foo
/// (try /help)`.
pub fn command_help_lines(token: &str) -> Option<Vec<Line<'static>>> {
    let r = slash_commands::resolve(token)?;
    let mut lines = vec![Line::from(vec![Span::styled(
        slash_commands::usage(r),
        Style::default().add_modifier(Modifier::BOLD),
    )])];
    lines.push(Line::raw(r.summary.to_string()));
    if !r.aliases.is_empty() {
        lines.push(Line::raw(format!("aliases: {}", r.aliases.join(" "))));
    }
    for (form, what) in r.forms {
        lines.push(Line::from(vec![
            Span::styled(format!("  {form}"), command_style()),
            Span::raw(format!("  {what}")),
        ]));
    }
    Some(lines)
}

/// The note line `/help <unknown>` prints.
pub fn unknown_command_note(token: &str) -> String {
    format!("✗ no command: {token} (try /help)")
}

#[cfg(test)]
mod tests {
    use super::{command_help_lines, help_lines, unknown_command_note};
    use crate::slash_commands::{Group, TABLE};

    fn plain(line: &ratatui::text::Line<'_>) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    /// The rendered `/help` up to the footer notes: the group headings and
    /// the command rows.
    fn command_rows(width: usize) -> Vec<String> {
        let all: Vec<String> = help_lines(width).iter().map(plain).collect();
        let end = all
            .iter()
            .position(|l| l.trim().is_empty())
            .unwrap_or(all.len());
        all[..end].to_vec()
    }

    /// Whether `line` names `word` as a whole word: `/skill` in a
    /// `/skills` row does not count.
    fn names_word(line: &str, word: &str) -> bool {
        line.match_indices(word).any(|(i, _)| {
            line[i + word.len()..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphanumeric())
        })
    }

    #[test]
    fn help_lists_every_command_once() {
        let text = command_rows(80);
        for r in TABLE {
            let name = text
                .iter()
                .enumerate()
                .filter(|(_, l)| names_word(l, r.name))
                .map(|(i, _)| i)
                .collect::<Vec<_>>();
            assert_eq!(
                name.len(),
                1,
                "{} must appear exactly once in /help: {name:?}",
                r.name
            );
            let line = &text[name[0]];
            let has_summary_here = line.contains(r.summary);
            let has_summary_next = text.get(name[0] + 1).is_some_and(|l| l.contains(r.summary));
            assert!(
                has_summary_here || has_summary_next,
                "{} must show its summary: {} / {}",
                r.name,
                line,
                text.get(name[0] + 1).map(String::as_str).unwrap_or("")
            );
            // Under its group: the group heading above it.
            let group_pos = text
                .iter()
                .position(|l| l.trim() == r.group.name())
                .expect("the group heading is present");
            assert!(
                name[0] > group_pos,
                "{} must be under group {}",
                r.name,
                r.group.name()
            );
            let next_group = text
                .iter()
                .skip(group_pos + 1)
                .position(|l| Group::ALL.iter().any(|g| l.trim() == g.name()));
            if let Some(next) = next_group {
                assert!(
                    name[0] < group_pos + 1 + next,
                    "{} must sit inside group {}",
                    r.name,
                    r.group.name()
                );
            }
        }
        for name in ["/runs", "/run", "/stop"] {
            assert!(
                text.iter().any(|l| names_word(l, name)),
                "/help must list {name}"
            );
        }
        // Footer notes render, wrapping allowed: join the wrapped lines on
        // whitespace before matching the phrase.
        let all: Vec<String> = help_lines(80).iter().map(plain).collect();
        let footer = all[all.iter().position(|l| l.trim().is_empty()).unwrap_or(0)..]
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            footer.contains("redirect the agent"),
            "the approval-prompt note renders (wrapping allowed): {footer:?}"
        );
    }

    #[test]
    fn help_fits_every_width() {
        for width in 30..=160 {
            let lines = help_lines(width);
            for line in &lines {
                let text = plain(line);
                assert!(
                    text.chars().count() <= width,
                    "at width {width}: {text:?} is {} wide",
                    text.chars().count()
                );
            }
        }
        for width in [80, 100, 120, 160] {
            let text: Vec<String> = help_lines(width).iter().map(plain).collect();
            for r in TABLE {
                let line = text
                    .iter()
                    .find(|l| names_word(l, r.name))
                    .expect("every command renders");
                assert!(
                    line.contains(r.summary),
                    "at width {width}, {} shows its summary on one line: {line:?}",
                    r.name
                );
            }
        }
    }

    #[test]
    fn help_for_one_command() {
        for token in ["shells", "/shells"] {
            let lines = command_help_lines(token).expect("shells resolves");
            let text: Vec<String> = lines.iter().map(plain).collect();
            assert_eq!(text[0], "usage: /shells", "{text:?}");
            assert!(
                text[1].contains("list the shells"),
                "the summary follows: {text:?}"
            );
        }
        let lines = command_help_lines("watch").expect("the alias resolves");
        let text: Vec<String> = lines.iter().map(plain).collect();
        assert_eq!(
            text[0], "usage: /tail <shell id>  (see /shells)",
            "{text:?}"
        );
        assert!(
            text.iter().any(|l| l.contains("aliases: /watch")),
            "the aliases are named: {text:?}"
        );
        let lines = command_help_lines("approvals").expect("approvals resolves");
        let text: Vec<String> = lines.iter().map(plain).collect();
        assert!(
            text.iter().any(|l| l.contains("yolo on|off")),
            "the forms are shown: {text:?}"
        );
        assert!(
            text.iter().any(|l| l.contains("<gate> on|ask|off")),
            "every form is shown: {text:?}"
        );
        assert!(command_help_lines("nope").is_none());
        assert_eq!(
            unknown_command_note("/foo"),
            "✗ no command: /foo (try /help)"
        );
    }
}
