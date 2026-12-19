//! The approval panel's diff view, rendered from the unified-diff text the
//! daemon puts on the frame (M51 07d). Every row is the two-space indent
//! followed by the line, styled by its prefix — the styles are real
//! `Style`s, so `commit_styled` renders them as cell attributes, never
//! literal SGR bytes.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

/// The inline cap: the summary plus at most this many diff lines, then a
/// `ctrl+o` footer when lines were cut.
pub(crate) const DIFF_ROW_CAP: usize = 80;

/// The prompt's indent: two spaces before every diff row.
pub(crate) const INDENT: &str = "  ";

/// One diff view: the styled rows the approval panel commits inline.
///
/// `rows` holds the summary, at most [`DIFF_ROW_CAP`] diff lines and, when
/// lines were cut, one dim footer naming Ctrl+O; `full` is the same view
/// uncapped, for the Ctrl+O transcript viewer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiffView {
    pub rows: Vec<Line<'static>>,
    pub full: Vec<Line<'static>>,
}

/// Render a unified diff (the frame's `diff` text) into styled rows.
pub(crate) fn render_unified_text(diff: &str) -> DiffView {
    let mut full: Vec<Line<'static>> = vec![summary_row(added_lines(diff), removed_lines(diff))];
    let mut seen_hunk = false;
    for line in diff.lines() {
        if line.starts_with("@@") {
            seen_hunk = true;
        }
        full.push(diff_row(line, seen_hunk));
    }

    let cut = full.len().saturating_sub(1 + DIFF_ROW_CAP);
    let mut rows: Vec<Line<'static>> = full.iter().take(1 + DIFF_ROW_CAP).cloned().collect();
    if cut > 0 {
        rows.push(footer_row(cut));
    }
    DiffView { rows, full }
}

fn added_lines(diff: &str) -> usize {
    let mut seen_hunk = false;
    diff.lines()
        .filter(|l| {
            if l.starts_with("@@") {
                seen_hunk = true;
            }
            l.starts_with('+') && (seen_hunk || !l.starts_with("+++"))
        })
        .count()
}

fn removed_lines(diff: &str) -> usize {
    let mut seen_hunk = false;
    diff.lines()
        .filter(|l| {
            if l.starts_with("@@") {
                seen_hunk = true;
            }
            l.starts_with('-') && (seen_hunk || !l.starts_with("---"))
        })
        .count()
}

fn summary_row(added: usize, removed: usize) -> Line<'static> {
    Line::from(vec![
        Span::raw(INDENT),
        Span::styled(
            format!("changes: +{added} -{removed}"),
            Style::default().add_modifier(Modifier::BOLD),
        ),
    ])
}

fn diff_row(line: &str, seen_hunk: bool) -> Line<'static> {
    let header = (line.starts_with("---") || line.starts_with("+++")) && !seen_hunk;
    let style = if header {
        Style::default().add_modifier(Modifier::BOLD)
    } else if line.starts_with("@@") {
        Style::default().fg(Color::Cyan)
    } else if line.starts_with('+') {
        Style::default().fg(Color::Green)
    } else if line.starts_with('-') {
        Style::default().fg(Color::Red)
    } else {
        Style::default()
    };
    Line::from(vec![
        Span::raw(INDENT),
        Span::styled(line.to_string(), style),
    ])
}

fn footer_row(cut: usize) -> Line<'static> {
    Line::from(vec![
        Span::raw(INDENT),
        Span::styled(
            format!("… ({cut} more lines — ctrl+o to view all)"),
            Style::default().add_modifier(Modifier::DIM),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row_text(line: &Line<'static>) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    fn span_style(row: &Line<'static>, text: &str) -> Style {
        row.spans
            .iter()
            .find(|s| s.content.contains(text))
            .map(|s| s.style)
            .unwrap_or_else(Style::default)
    }

    #[test]
    fn the_diff_rows_are_styled_by_their_prefix() {
        let diff = "--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1,3 +1,3 @@\n-let a = 1;\n+let a = 2;\n context\n";
        let view = render_unified_text(diff);
        let minus = view
            .rows
            .iter()
            .find(|r| row_text(r).contains("-let a = 1;"))
            .expect("a `-` row");
        let plus = view
            .rows
            .iter()
            .find(|r| row_text(r).contains("+let a = 2;"))
            .expect("a `+` row");
        let hunk = view
            .rows
            .iter()
            .find(|r| row_text(r).contains("@@ -1,3"))
            .expect("an `@@` row");
        let context = view
            .rows
            .iter()
            .find(|r| row_text(r).contains(" context"))
            .expect("a context row");
        assert_eq!(
            span_style(plus, "+let a = 2;").fg,
            Some(Color::Green),
            "+ rows are green: {:?}",
            plus
        );
        assert_eq!(
            span_style(minus, "-let a = 1;").fg,
            Some(Color::Red),
            "- rows are red: {:?}",
            minus
        );
        assert_eq!(
            span_style(hunk, "@@ -1,3").fg,
            Some(Color::Cyan),
            "@@ rows are cyan: {:?}",
            hunk
        );
        assert_eq!(
            span_style(context, " context").fg,
            None,
            "context rows are unstyled: {:?}",
            context
        );
        for row in view.rows.iter().chain(view.full.iter()) {
            for span in &row.spans {
                assert!(
                    !span.content.contains('\x1b'),
                    "no span holds an escape byte: {:?}",
                    span.content
                );
            }
        }
    }

    #[test]
    fn the_summary_counts_added_and_removed_lines() {
        let diff = "--- a/x\n+++ b/x\n-one\n+two\n+three\n context\n";
        let view = render_unified_text(diff);
        let summary = row_text(&view.rows[0]);
        assert!(summary.contains("+2 -1"), "summary counts: {summary:?}");
        assert!(
            !summary.contains("+++"),
            "the +++ header is not counted as an added line: {summary:?}"
        );
    }

    #[test]
    fn a_long_diff_is_clipped_at_80_rows_with_a_ctrl_o_footer() {
        let mut diff = String::from("--- a/big\n+++ b/big\n");
        for i in 0..198 {
            diff.push_str(&format!("+line {i}\n"));
        }
        let view = render_unified_text(&diff);
        assert_eq!(
            view.rows.len(),
            1 + DIFF_ROW_CAP + 1,
            "summary + 80 rows + footer"
        );
        let footer = row_text(view.rows.last().unwrap());
        assert!(
            footer.contains("ctrl+o"),
            "the footer names the key: {footer:?}"
        );
        assert!(
            footer.contains("120 more lines"),
            "the exact cut count: {footer:?}"
        );
    }

    #[test]
    fn the_full_view_is_uncapped() {
        let mut diff = String::from("--- a/big\n+++ b/big\n");
        for i in 0..198 {
            diff.push_str(&format!("+line {i}\n"));
        }
        let view = render_unified_text(&diff);
        assert_eq!(view.full.len(), 1 + 200, "summary plus every diff line");
        assert!(
            view.full.iter().all(|r| !row_text(r).contains("ctrl+o")),
            "the full view has no footer"
        );
        assert!(
            row_text(&view.full[view.full.len() - 1]).contains("+line 197"),
            "the last line is present: {:?}",
            row_text(&view.full[view.full.len() - 1])
        );
    }

    #[test]
    fn a_short_diff_has_no_footer() {
        let diff = "--- a/x\n+++ b/x\n-one\n+two\n context\n";
        let view = render_unified_text(diff);
        assert!(
            view.rows.iter().all(|r| !row_text(r).contains("ctrl+o")),
            "a short diff has no footer: {:?}",
            view.rows.iter().map(row_text).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_content_line_starting_with_dashes_is_a_removed_line() {
        let diff = "--- a\n+++ a\n@@ -1,2 +1,2 @@\n--- comment\n+++ added\n ctx\n";
        let view = render_unified_text(diff);
        let removed = view
            .rows
            .iter()
            .find(|r| row_text(r).contains("--- comment"))
            .expect("a `--- comment` row");
        let added = view
            .rows
            .iter()
            .find(|r| row_text(r).contains("+++ added"))
            .expect("a `+++ added` row");
        let header = view
            .rows
            .iter()
            .find(|r| row_text(r).contains("--- a"))
            .expect("a `--- a` header row");
        assert_eq!(
            span_style(removed, "--- comment").fg,
            Some(Color::Red),
            "a `---` content line after the hunk is a removed row: {removed:?}"
        );
        assert_eq!(
            span_style(added, "+++ added").fg,
            Some(Color::Green),
            "a `+++` content line after the hunk is an added row: {added:?}"
        );
        assert_eq!(
            span_style(header, "--- a").add_modifier,
            Modifier::BOLD,
            "the `--- a` file header is still bold: {header:?}"
        );
        let summary = row_text(&view.rows[0]);
        assert!(summary.contains("+1 -1"), "summary counts: {summary:?}");
    }
}
