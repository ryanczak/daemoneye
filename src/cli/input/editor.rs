/// A multi-line editable text buffer with cursor support.
///
/// The buffer stores text as a flat `Vec<char>` with embedded `\n` characters.
/// The cursor is a character index into this flat buffer (0..=buf.len()).
///
/// For rendering, the buffer provides `visual_lines(width)` which word-wraps
/// the text into visual lines, and `cursor_visual_pos(width)` which maps the
/// cursor to a (visual_row, visual_col) pair within the wrapped display.
use unicode_width::UnicodeWidthChar;

#[derive(Default, Clone)]
pub struct InputLine {
    buf: Vec<char>,
    cursor: usize, // character index, 0 ..= buf.len()
}

impl InputLine {
    pub fn new() -> Self {
        Self::default()
    }

    fn from_str(s: &str) -> Self {
        let buf: Vec<char> = s.chars().collect();
        let cursor = buf.len();
        Self { buf, cursor }
    }

    /// Insert a character at the cursor position.
    pub fn insert(&mut self, c: char) {
        self.buf.insert(self.cursor, c);
        self.cursor += 1;
    }

    /// Replace the whole buffer with `s`, cursor at the end. Completion uses
    /// it to rewrite the line; history recall rebuilds from a saved string.
    pub fn replace_with(&mut self, s: &str) {
        *self = Self::from_str(s);
    }

    /// Insert a newline at the cursor position (does not submit).
    pub fn insert_newline(&mut self) {
        self.buf.insert(self.cursor, '\n');
        self.cursor += 1;
    }

    /// Insert a string at the cursor position (used for paste).
    pub fn insert_str(&mut self, s: &str) {
        let chars: Vec<char> = s.chars().collect();
        let start = self.cursor;
        self.buf.splice(start..start, chars.clone());
        self.cursor += chars.len();
    }

    /// Delete the character before the cursor.
    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            let idx = self.cursor - 1;
            self.buf.remove(idx);
            self.cursor -= 1;
        }
    }

    /// Delete the character at the cursor.
    pub fn delete(&mut self) {
        if self.cursor < self.buf.len() {
            self.buf.remove(self.cursor);
        }
    }

    /// Move cursor left by one character. If at start of a line, move to end
    /// of previous line.
    pub fn move_left(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
        }
    }

    /// Move cursor right by one character. If at end of a line, move to start
    /// of next line.
    pub fn move_right(&mut self) {
        if self.cursor < self.buf.len() {
            self.cursor += 1;
        }
    }

    #[cfg(test)]
    pub(crate) fn seek(&mut self, index: usize) {
        self.cursor = index.min(self.buf.len());
    }

    /// Move cursor to the beginning of the current visual line.
    pub fn move_home(&mut self) {
        // Find the start of the current logical line
        let mut idx = self.cursor;
        while idx > 0 && self.buf[idx - 1] != '\n' {
            idx -= 1;
        }
        self.cursor = idx;
    }

    /// Move cursor to the end of the current logical line (before '\n' or end).
    pub fn move_end(&mut self) {
        let mut idx = self.cursor;
        while idx < self.buf.len() && self.buf[idx] != '\n' {
            idx += 1;
        }
        self.cursor = idx;
    }

    /// Move cursor up one visual line.
    pub fn move_up(&mut self, width: usize) {
        if width == 0 {
            return;
        }
        let (row, col) = self.cursor_visual_pos(width);
        if row == 0 {
            // Already at top — move to start
            self.cursor = 0;
            return;
        }
        let target_row = row - 1;
        let new_pos = self.visual_pos_to_cursor(target_row, col, width);
        self.cursor = new_pos;
    }

    /// Move cursor down one visual line.
    pub fn move_down(&mut self, width: usize) {
        if width == 0 {
            return;
        }
        let (row, col) = self.cursor_visual_pos(width);
        let lines = self.visual_lines(width);
        if row >= lines.len() - 1 {
            // Already at bottom — move to end
            self.cursor = self.buf.len();
            return;
        }
        let target_row = row + 1;
        let new_pos = self.visual_pos_to_cursor(target_row, col, width);
        self.cursor = new_pos;
    }

    /// Whether the cursor is on the first visual row of the wrapped display.
    /// Used to decide whether Up should move within the buffer or recall history.
    pub fn cursor_on_first_visual_row(&self, width: usize) -> bool {
        self.cursor_visual_pos(width).0 == 0
    }

    /// Whether the cursor is on the last visual row of the wrapped display.
    /// Used to decide whether Down should move within the buffer or recall history.
    pub fn cursor_on_last_visual_row(&self, width: usize) -> bool {
        let (row, _) = self.cursor_visual_pos(width);
        row + 1 >= self.visual_lines(width).len()
    }

    /// Kill from cursor to end of line.
    pub fn kill_to_end(&mut self) {
        let mut end = self.cursor;
        while end < self.buf.len() && self.buf[end] != '\n' {
            end += 1;
        }
        self.buf.drain(self.cursor..end);
    }

    /// Kill from cursor to start of line.
    pub fn kill_to_start(&mut self) {
        let mut start = self.cursor;
        while start > 0 && self.buf[start - 1] != '\n' {
            start -= 1;
        }
        self.buf.drain(start..self.cursor);
        self.cursor = start;
    }

    /// Return the buffer contents as a String (with embedded newlines).
    pub fn as_str(&self) -> String {
        self.buf.iter().collect()
    }

    /// Empty the buffer and park the cursor at the start.
    pub fn clear(&mut self) {
        self.buf.clear();
        self.cursor = 0;
    }

    /// Return the cursor position as a character index (0..=buf.len()).
    pub fn cursor_pos(&self) -> usize {
        self.cursor
    }

    /// Whether the buffer is empty.
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Word-wrap the buffer into visual lines given a display width.
    /// Returns a Vec of visual lines, each a Vec<char>.
    /// The display width is the number of character cells available (not counting borders).
    ///
    /// This algorithm matches ratatui's `Wrap { trim: false }`: whitespace is preserved
    /// literally, words wrap at word boundaries, and words longer than the width are
    /// hard-broken at the width boundary. Widths are measured in display cells
    /// (`UnicodeWidthChar`); no character is ever dropped — whitespace that does not
    /// fit starts the next visual line, like a word.
    pub fn visual_lines(&self, width: usize) -> Vec<Vec<char>> {
        if width == 0 || self.buf.is_empty() {
            return vec![vec![]];
        }
        let cell = |ch: char| UnicodeWidthChar::width(ch).unwrap_or(0);
        let mut result: Vec<Vec<char>> = Vec::new();
        for logical in self.buf.split(|&ch| ch == '\n') {
            let mut line: Vec<char> = Vec::new();
            let mut line_width = 0usize;
            for token in logical.chunk_by(|a, b| a.is_whitespace() == b.is_whitespace()) {
                let token_width: usize = token.iter().map(|&ch| cell(ch)).sum();
                if line_width + token_width <= width {
                    line.extend_from_slice(token);
                    line_width += token_width;
                    continue;
                }
                // A word wraps whole to a new row: kept in one piece when it
                // fits a row, hard-broken from that row's start when not.
                if !token[0].is_whitespace() && line_width > 0 {
                    result.push(std::mem::take(&mut line));
                    line_width = 0;
                    if token_width <= width {
                        line.extend_from_slice(token);
                        line_width = token_width;
                        continue;
                    }
                }
                // Whitespace, or a word wider than a row: place it a
                // character at a time, starting a row whenever one is full.
                for &ch in token {
                    let w = cell(ch);
                    if line_width > 0 && line_width + w > width {
                        result.push(std::mem::take(&mut line));
                        line_width = 0;
                    }
                    line.push(ch);
                    line_width += w;
                }
            }
            result.push(line);
        }
        result
    }

    /// Map the cursor's character index to a (visual_row, visual_col) position
    /// within the word-wrapped display. The column is measured in display
    /// cells: the sum of the widths of the characters before the cursor on
    /// its visual line.
    pub fn cursor_visual_pos(&self, width: usize) -> (usize, usize) {
        if width == 0 {
            return (0, 0);
        }
        let lines = self.visual_lines(width);

        // The visual lines reproduce the buffer exactly, minus the '\n' at
        // each hard break. Walk them in order to find which visual line the
        // cursor falls on.
        let mut buf_idx = 0;
        for (row, line) in lines.iter().enumerate() {
            let line_cells: usize = line
                .iter()
                .map(|&ch| UnicodeWidthChar::width(ch).unwrap_or(0))
                .sum();
            let buf_end = buf_idx + line.len();
            let buf_end_with_newline = if buf_end < self.buf.len() && self.buf[buf_end] == '\n' {
                buf_end + 1
            } else {
                buf_end
            };

            if self.cursor < buf_end {
                let cells: usize = line[..self.cursor - buf_idx]
                    .iter()
                    .map(|&ch| UnicodeWidthChar::width(ch).unwrap_or(0))
                    .sum();
                return (row, cells);
            }
            if self.cursor == buf_end {
                // Cursor sits at the end of this visual line: right before a
                // '\n', right before a wrap, or at the end of the buffer. In
                // every case it is the end of this row; mapping back from
                // (row + 1, 0) would skip the '\n'.
                return (row, line_cells);
            }

            buf_idx = buf_end_with_newline;
        }

        let row = lines.len().saturating_sub(1);
        let col = lines
            .last()
            .map(|line| {
                line.iter()
                    .map(|&ch| UnicodeWidthChar::width(ch).unwrap_or(0))
                    .sum()
            })
            .unwrap_or(0);
        (row, col)
    }

    /// Map a (visual_row, visual_col) position, with the column in display
    /// cells, back to a cursor character index: the index of the first
    /// character whose cells start at or after `col`, clamped to the line's
    /// end.
    fn visual_pos_to_cursor(&self, target_row: usize, col: usize, width: usize) -> usize {
        let lines = self.visual_lines(width);
        if target_row >= lines.len() {
            return self.buf.len();
        }

        // Walk through visual lines, tracking buffer offset
        let mut buf_idx = 0;
        for line in &lines[..target_row] {
            buf_idx += line.len();
            // Skip the '\n' at the end of this logical line if present
            if buf_idx < self.buf.len() && self.buf[buf_idx] == '\n' {
                buf_idx += 1;
            }
        }

        let mut cells = 0usize;
        for (i, &ch) in lines[target_row].iter().enumerate() {
            if cells >= col {
                return buf_idx + i;
            }
            cells += UnicodeWidthChar::width(ch).unwrap_or(0);
        }
        buf_idx + lines[target_row].len()
    }
}

/// Session-wide input state: the current line plus the navigable history.
pub struct InputState {
    current: InputLine,
    history: Vec<String>,
    history_idx: Option<usize>,
    saved: String, // current line stashed while browsing history
}

impl Default for InputState {
    fn default() -> Self {
        Self {
            current: InputLine::new(),
            history: Vec::new(),
            history_idx: None,
            saved: String::new(),
        }
    }
}

impl InputState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Commit a query to history and reset the current line to empty.
    pub fn push_history(&mut self, s: String) {
        if !s.is_empty() && self.history.last().map(|l| l.as_str()) != Some(&s) {
            self.history.push(s);
        }
        self.history_idx = None;
        self.saved = String::new();
        self.current = InputLine::new();
    }

    pub fn current_line(&self) -> &InputLine {
        &self.current
    }

    pub fn current_line_mut(&mut self) -> &mut InputLine {
        &mut self.current
    }

    pub fn history_up(&mut self) {
        if self.history.is_empty() {
            return;
        }
        if self.history_idx.is_none() {
            self.saved = self.current.as_str();
            self.history_idx = Some(self.history.len() - 1);
        } else if let Some(idx) = self.history_idx
            && idx > 0
        {
            self.history_idx = Some(idx - 1);
        }
        if let Some(idx) = self.history_idx {
            self.current = InputLine::from_str(&self.history[idx]);
        }
    }

    pub fn history_down(&mut self) {
        if let Some(idx) = self.history_idx {
            if idx + 1 < self.history.len() {
                self.history_idx = Some(idx + 1);
                self.current = InputLine::from_str(&self.history[idx + 1]);
            } else {
                // Restore the saved line
                self.current = InputLine::from_str(&self.saved);
                self.history_idx = None;
            }
        }
    }

    pub fn clear_history_nav(&mut self) {
        self.history_idx = None;
        self.saved = String::new();
    }

    /// Whether the history has entries.
    pub fn has_history(&self) -> bool {
        !self.history.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_position_tracks_edits() {
        let mut line = InputLine::new();
        line.insert('h');
        line.insert('e');
        line.insert('l');
        assert_eq!(line.cursor_pos(), 3);

        line.move_left();
        assert_eq!(line.cursor_pos(), 2);
        line.insert('X');
        assert_eq!(line.cursor_pos(), 3);
        assert_eq!(line.as_str(), "heXl");

        line.move_home();
        assert_eq!(line.cursor_pos(), 0);
        line.move_end();
        assert_eq!(line.cursor_pos(), 4);
    }

    #[test]
    fn visual_lines_empty() {
        let line = InputLine::new();
        let v = line.visual_lines(40);
        assert_eq!(v, vec![Vec::<char>::new()]);
    }

    #[test]
    fn visual_lines_single_line_no_wrap() {
        let mut line = InputLine::new();
        line.insert_str("hello world");
        let v = line.visual_lines(40);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].iter().collect::<String>(), "hello world");
    }

    #[test]
    fn visual_lines_wraps_at_word_boundary() {
        let mut line = InputLine::new();
        line.insert_str("hello world foo bar");
        let v = line.visual_lines(11); // 11 chars wide
        assert!(v.len() >= 2);
        // First line should not end mid-word
        let first: String = v[0].iter().collect();
        assert!(!first.ends_with('o')); // "hello" not "hell"
    }

    #[test]
    fn visual_lines_hard_newline() {
        let mut line = InputLine::new();
        line.insert_str("line1\nline2");
        let v = line.visual_lines(40);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].iter().collect::<String>(), "line1");
        assert_eq!(v[1].iter().collect::<String>(), "line2");
    }

    #[test]
    fn cursor_visual_pos_tracks_cursor() {
        let mut line = InputLine::new();
        line.insert_str("hello");
        let (row, col) = line.cursor_visual_pos(40);
        assert_eq!(row, 0);
        assert_eq!(col, 5);

        line.move_home();
        let (row, col) = line.cursor_visual_pos(40);
        assert_eq!(row, 0);
        assert_eq!(col, 0);
    }

    #[test]
    fn cursor_visual_pos_wrapped() {
        let mut line = InputLine::new();
        line.insert_str("hello world foo bar");
        let v = line.visual_lines(11);
        // Cursor at end should be on last visual line
        let (row, col) = line.cursor_visual_pos(11);
        assert_eq!(row, v.len() - 1);
        assert_eq!(col, v.last().unwrap().len());
    }

    #[test]
    fn multiline_insert_newline() {
        let mut line = InputLine::new();
        line.insert_str("hello");
        line.insert_newline();
        line.insert_str("world");
        assert_eq!(line.as_str(), "hello\nworld");
    }

    #[test]
    fn multiline_paste_does_not_submit() {
        let mut line = InputLine::new();
        line.insert_str("first line\nsecond line\nthird line");
        let s = line.as_str();
        assert!(s.contains('\n'));
        assert_eq!(s, "first line\nsecond line\nthird line");
    }

    #[test]
    fn submit_preserves_newlines() {
        let mut line = InputLine::new();
        line.insert_str("hello\nworld\nfoo");
        let result = line.as_str();
        assert_eq!(result, "hello\nworld\nfoo");
        assert_eq!(result.matches('\n').count(), 2);
    }

    #[test]
    fn backspace_across_newline_joins_lines() {
        let mut line = InputLine::new();
        line.insert_str("ab\ncd");
        // cursor at 5 (end of "cd"), buf = ['a','b','\n','c','d']
        line.move_left(); // at 4 ('d')
        line.move_left(); // at 3 ('c')
        line.move_left(); // at 2 ('\n')
        line.move_left(); // at 1 ('b')
        line.backspace(); // removes 'a', cursor at 0
        assert_eq!(line.as_str(), "b\ncd");
    }

    #[test]
    fn delete_newline_joins_lines() {
        let mut line = InputLine::new();
        line.insert_str("ab\ncd");
        // buf = ['a','b','\n','c','d'], cursor at 5
        // move to position of '\n' (index 2)
        // move_home goes to start of current line (pos 3 since cursor is at 5 on line "cd")
        // so we need to move left first to get to the line with the newline
        line.move_left(); // at 4
        line.move_left(); // at 3
        line.move_left(); // at 2 ('\n')
        line.move_left(); // at 1 ('b')
        line.move_left(); // at 0 ('a')
        line.move_right(); // at 1
        line.move_right(); // at 2
        assert_eq!(line.cursor_pos(), 2);
        line.delete(); // removes '\n'
        assert_eq!(line.as_str(), "abcd");
    }

    #[test]
    fn visual_lines_preserves_whitespace() {
        let mut line = InputLine::new();
        line.insert_str("hello  world"); // double space
        let v = line.visual_lines(40);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].iter().collect::<String>(), "hello  world");
    }

    #[test]
    fn visual_lines_leading_whitespace() {
        let mut line = InputLine::new();
        line.insert_str("  hello");
        let v = line.visual_lines(40);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].iter().collect::<String>(), "  hello");
    }

    #[test]
    fn visual_lines_overlong_word() {
        let mut line = InputLine::new();
        line.insert_str("supercalifragilistic");
        let v = line.visual_lines(10);
        // "supercalifragilistic" (20 chars) with width 10 → 2 lines
        // But the word is 20 chars, and width is 10, so it should split
        // into "supercali" (9) + "fragilistic" (11) — wait, that's wrong.
        // With width=10, "supercalifragilistic" is a single word of 20 chars.
        // It exceeds width, so it gets hard-broken: first 10 chars on line 1,
        // remaining 10 on line 2.
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].iter().collect::<String>(), "supercalif");
        assert_eq!(v[1].iter().collect::<String>(), "ragilistic");
    }

    #[test]
    fn visual_lines_cursor_matches_wrap() {
        let mut line = InputLine::new();
        line.insert_str("hello  world"); // double space
        let v = line.visual_lines(40);
        let (row, col) = line.cursor_visual_pos(40);
        assert_eq!(row, 0);
        assert_eq!(col, v[0].len());
    }

    #[test]
    fn visual_lines_cursor_on_wrapped_overlong() {
        let mut line = InputLine::new();
        line.insert_str("supercalifragilistic");
        let v = line.visual_lines(10);
        let (row, col) = line.cursor_visual_pos(10);
        assert_eq!(row, v.len() - 1);
        assert_eq!(col, v.last().unwrap().len());
    }

    #[test]
    fn cursor_row_helpers_single_line() {
        let mut line = InputLine::new();
        line.insert_str("hello");
        // Single visual row: cursor is on both the first and last row.
        assert!(line.cursor_on_first_visual_row(40));
        assert!(line.cursor_on_last_visual_row(40));
    }

    #[test]
    fn cursor_row_helpers_multiline_middle() {
        let mut line = InputLine::new();
        line.insert_str("one\ntwo\nthree");
        // Cursor at end → last row, not first.
        assert!(!line.cursor_on_first_visual_row(40));
        assert!(line.cursor_on_last_visual_row(40));
        // Move to the very start → first row, not last.
        for _ in 0..line.cursor_pos() {
            line.move_left();
        }
        assert!(line.cursor_on_first_visual_row(40));
        assert!(!line.cursor_on_last_visual_row(40));
        // Move down one visual line → neither first nor last row.
        line.move_down(40);
        assert!(!line.cursor_on_first_visual_row(40));
        assert!(!line.cursor_on_last_visual_row(40));
    }

    #[test]
    fn push_history_clears_current_line() {
        let mut state = InputState::new();
        state.current_line_mut().insert_str("a query");
        state.push_history("a query".to_string());
        assert!(
            state.current_line().is_empty(),
            "current line should be empty after submit"
        );
        assert!(state.has_history());
    }

    #[test]
    fn cursor_visual_pos_double_space() {
        let mut line = InputLine::new();
        line.insert_str("a  b");
        // cursor at end = pos 4
        let (row, col) = line.cursor_visual_pos(40);
        assert_eq!(row, 0);
        assert_eq!(col, 4);
    }

    #[test]
    fn visual_lines_keep_whitespace_before_a_hard_break() {
        let mut line = InputLine::new();
        line.insert_str("ab  \ncd");
        let v = line.visual_lines(40);
        let text: Vec<String> = v.iter().map(|l| l.iter().collect()).collect();
        assert_eq!(
            text,
            vec!["ab  ".to_string(), "cd".to_string()],
            "buffer \"ab  \\ncd\" width 40: spaces before the newline must stay on the first line"
        );
    }

    #[test]
    fn visual_lines_keep_whitespace_that_does_not_fit() {
        let mut line = InputLine::new();
        line.insert_str("abcd  ");
        let v = line.visual_lines(4);
        let text: Vec<String> = v.iter().map(|l| l.iter().collect()).collect();
        assert_eq!(
            text,
            vec!["abcd".to_string(), "  ".to_string()],
            "buffer \"abcd  \" width 4: trailing spaces that do not fit must start the next line"
        );
    }

    #[test]
    fn visual_lines_measure_wide_chars_by_display_width() {
        let mut line = InputLine::new();
        line.insert_str("日本語日本語");
        let v = line.visual_lines(6);
        let text: Vec<String> = v.iter().map(|l| l.iter().collect()).collect();
        assert_eq!(
            text,
            vec!["日本語".to_string(), "日本語".to_string()],
            "buffer \"日本語日本語\" width 6: each row must hold 6 display cells, not 6 chars"
        );
    }

    #[test]
    fn cursor_visual_col_counts_display_cells() {
        let mut line = InputLine::new();
        line.insert_str("日本x");
        let pos = line.cursor_visual_pos(10);
        assert_eq!(
            pos,
            (0, 5),
            "buffer \"日本x\" width 10 cursor at end: column is display cells (2+2+1)"
        );
    }

    #[test]
    fn cursor_round_trips_through_visual_positions() {
        let buffers = [
            "ab  \ncd",
            "hello   world foo",
            "abcd  ",
            "日本語 テキスト",
            "a\n\nb",
        ];
        for s in buffers {
            for width in [3usize, 4, 6, 40] {
                for i in 0..=s.chars().count() {
                    let mut line = InputLine::new();
                    line.insert_str(s);
                    line.seek(i);
                    let (row, col) = line.cursor_visual_pos(width);
                    let back = line.visual_pos_to_cursor(row, col, width);
                    assert_eq!(
                        back, i,
                        "buffer {:?} width {} cursor index {}: round trip broken",
                        s, width, i
                    );
                }
            }
        }
    }

    #[test]
    fn visual_lines_rows_never_exceed_the_width() {
        let buffers = [
            "hello   world foo",
            "abc de\nfg",
            "ab  \ncd",
            "日本語日本語x y",
            "verylongwordhere and more words",
            "日 本 語 日本語日本語",
            "x  \n  y  ",
            "a          b",
        ];
        let cells = |row: &[char]| -> usize {
            row.iter()
                .map(|&c| UnicodeWidthChar::width(c).unwrap_or(0))
                .sum()
        };
        for buf in buffers {
            let mut line = InputLine::new();
            line.insert_str(buf);
            for width in (1..=10).chain([40]) {
                let rows = line.visual_lines(width);
                for row in &rows {
                    let text: String = row.iter().collect();
                    assert!(
                        cells(row) <= width || row.len() == 1,
                        "buffer {buf:?} width {width}: row {text:?} is {} cells",
                        cells(row)
                    );
                }
                let joined: String = rows.iter().flatten().collect();
                let expected: String = buf.chars().filter(|&c| c != '\n').collect();
                assert_eq!(
                    joined, expected,
                    "buffer {buf:?} width {width}: rows must keep every character in order"
                );
                assert!(
                    rows.len() > buf.matches('\n').count(),
                    "buffer {buf:?} width {width}: every hard break must start a row"
                );
            }
        }
    }
}
