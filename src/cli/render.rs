use ratatui::buffer::CellWidth;
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

pub use crate::util::escape_controls;
use crate::util::visible_control;

/// `text` in pieces that a row of `width` columns can hold, each with the
/// cells that it is drawn in, as ratatui segments and measures it: a piece is
/// a grapheme. Neither the sum of the characters' widths nor the width of the
/// whole string is that: a selector widens its emoji, and some letters are
/// narrower as a pair. Of a grapheme wider than the row ratatui draws nothing,
/// so its characters are the pieces. The pieces joined are `text`.
pub(crate) fn drawn_pieces(text: &str, width: usize) -> Vec<(&str, usize)> {
    let mut pieces = Vec::new();
    let mut at = 0;
    for grapheme in Span::raw(text).styled_graphemes(ratatui::style::Style::default()) {
        let symbol = grapheme.symbol;
        // Control characters are left out there, as they are when drawn.
        let from = symbol.as_ptr() as usize - text.as_ptr() as usize;
        if from > at {
            pieces.push((&text[at..from], 0));
        }
        at = from + symbol.len();
        let cells = usize::from(symbol.cell_width());
        if cells <= width {
            pieces.push((&text[from..at], cells));
            continue;
        }
        for (offset, ch) in symbol.char_indices() {
            let one = &text[from + offset..from + offset + ch.len_utf8()];
            pieces.push((one, usize::from(one.cell_width())));
        }
    }
    if at < text.len() {
        pieces.push((&text[at..], 0));
    }
    pieces
}

/// Hard-wrap `text` at `width` display columns (measured as ratatui draws,
/// [`drawn_pieces`]), one row per hard line at least. A grapheme that does
/// not fit in the rest of the row starts the next row: a wide character is
/// never split across the edge and no character is dropped. Every control or
/// invisible format character except `\n` is shown in its visible escape form
/// (`visible_control`), which counts toward the row's width like any other
/// text. Only a grapheme or an escape form that is wider than a whole row is
/// split, between its characters. Joining the rows of a hard line gives back
/// that line with the escapes undone.
pub fn wrap_display(text: &str, width: usize) -> Vec<String> {
    let mut rows = Vec::new();
    for hard_line in text.split('\n') {
        let mut shown = String::with_capacity(hard_line.len());
        let mut escapes = Vec::new();
        for ch in hard_line.chars() {
            match visible_control(ch) {
                Some(escape) => {
                    escapes.push(shown.len()..shown.len() + escape.len());
                    shown.push_str(&escape);
                }
                None => shown.push(ch),
            }
        }

        // What stays together: where each piece starts, and its width.
        let mut pieces: Vec<(usize, usize)> = Vec::new();
        let mut escapes = escapes.into_iter().peekable();
        let mut at = 0;
        for (piece, cells) in drawn_pieces(&shown, width) {
            while escapes.next_if(|escape| escape.end <= at).is_some() {}
            let inside = escapes.peek().is_some_and(|escape| escape.start < at);
            match pieces.last_mut() {
                Some(last) if inside && last.1 + cells <= width => last.1 += cells,
                _ => pieces.push((at, cells)),
            }
            at += piece.len();
        }

        let (mut start, mut used) = (0, 0);
        for (at, cells) in pieces {
            if at > start && used + cells > width {
                rows.push(shown[start..at].to_string());
                (start, used) = (at, 0);
            }
            used += cells;
        }
        rows.push(shown[start..].to_string());
    }
    rows
}

/// The display width of `s` in terminal columns: the ANSI sequences the
/// renderer inserts itself are skipped, every other character counts what
/// `unicode-width` says (CJK 2, combining 0). Control characters count 0 —
/// they are measured only where a wrapper shows them in escape form.
pub fn visual_len(s: &str) -> usize {
    let mut count = 0usize;
    let mut in_esc = false;
    for ch in s.chars() {
        if in_esc {
            if ch.is_ascii_alphabetic() {
                in_esc = false;
            }
        } else if ch == '\x1b' {
            in_esc = true;
        } else {
            count += UnicodeWidthChar::width(ch).unwrap_or(0);
        }
    }
    count
}

/// Query the visible column width of the terminal on stdout.
/// Uses `ioctl(TIOCGWINSZ)` so the value is always live — pane resizes are
/// reflected automatically.  Falls back to `$COLUMNS`, then to 79.
pub fn terminal_width() -> usize {
    // SAFETY: `ioctl(TIOCGWINSZ)` has no safe Rust alternative for querying live
    // terminal dimensions. `ws` is zeroed before the call and only read after
    // a successful return.
    unsafe {
        let mut ws: libc::winsize = std::mem::zeroed();
        if libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) == 0 && ws.ws_col > 1 {
            // Leave a 1-char right margin so text never touches the very edge.
            return (ws.ws_col as usize) - 1;
        }
    }
    std::env::var("COLUMNS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .map(|w| w.saturating_sub(1))
        .unwrap_or(79)
}

/// Split a styled line into rows of at most `width` display columns, so the
/// markdown committer never returns a row wider than its width. Styles are
/// preserved row by row: a continuation row carries the style of the text it
/// holds (a heading's second row is still bold, a code row keeps its
/// highlighting). A wide character never splits across the edge and no
/// character is dropped. Width is what is drawn ([`drawn_pieces`]); spans are
/// already parsed, so the visible-escape rule of `wrap_display` does not
/// apply here.
pub fn wrap_line(line: Line<'static>, width: usize) -> Vec<Line<'static>> {
    let pieces = |span: &Span<'static>| -> Vec<(String, usize)> {
        let pieces = drawn_pieces(&span.content, width).into_iter();
        pieces
            .map(|(text, cells)| (text.to_string(), cells))
            .collect()
    };
    let pieces: Vec<_> = line.spans.iter().map(pieces).collect();
    let cells: usize = pieces.iter().flatten().map(|(_, cells)| cells).sum();
    if width == 0 || cells <= width {
        return vec![line];
    }
    let mut rows: Vec<Line<'static>> = Vec::new();
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut used = 0usize;
    for (span, pieces) in line.spans.iter().zip(pieces) {
        let mut current = String::new();
        for (text, cells) in pieces {
            if used > 0 && used + cells > width {
                if !current.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut current), span.style));
                }
                rows.push(Line::from(std::mem::take(&mut spans)));
                used = 0;
            }
            current.push_str(&text);
            used += cells;
        }
        if !current.is_empty() {
            spans.push(Span::styled(current, span.style));
        }
    }
    if !spans.is_empty() {
        rows.push(Line::from(spans));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_line_breaks_at_a_span_boundary() {
        let line = Line::from(vec![Span::raw("abc"), Span::raw("def")]);
        let rows = wrap_line(line, 3);
        let text: Vec<String> = rows
            .iter()
            .map(|r| r.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        assert_eq!(
            text,
            vec!["abc".to_string(), "def".to_string()],
            "spans abc+def at width 3 must break between the spans"
        );
    }

    #[test]
    fn wrap_line_rows_never_exceed_the_width() {
        let inputs = [
            vec!["ab", "cd", "ef"],
            vec!["日本", "語x"],
            vec!["a", "日本語"],
        ];
        for words in &inputs {
            for width in 1..=8 {
                let spans: Vec<Span<'static>> =
                    words.iter().map(|w| Span::raw(w.to_string())).collect();
                let rows = wrap_line(Line::from(spans), width);
                let mut joined = String::new();
                for row in &rows {
                    let w = row.width();
                    if w > width {
                        assert!(
                            row.spans.len() == 1 && row.spans[0].content.chars().count() == 1,
                            "buffer {:?} width {}: row {:?} is {} cells, wider than {} and not a single character",
                            words,
                            width,
                            row.spans,
                            w,
                            width
                        );
                    }
                    for span in &row.spans {
                        joined.push_str(&span.content);
                    }
                }
                let expected: String = words.concat();
                assert_eq!(
                    joined, expected,
                    "buffer {:?} width {}: rows must reproduce the input",
                    words, width
                );
            }
        }
    }
}
