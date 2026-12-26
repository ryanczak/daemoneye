use super::tests::{approval_test_status, default_status, make_test_renderer, test_renderer};
use super::*;
use ratatui::backend::TestBackend;

// ── Helpers for spinner-row tests ──────────────────────────

/// The y of the input box's top rule — the first row whose rule glyphs are
/// `─` or a box-drawing corner (`╭`/`╮`), i.e. any full-width rule row.
/// Committed panels never produce a *live-region* rule row above the box, so
/// the first such row is the box's top rule. (The box now carries corners on
/// its rules, phase 10.)
pub(super) fn corner_row(buf: &ratatui::buffer::Buffer) -> u16 {
    let cols = buf.area.width;
    let is_rule = |y: u16| {
        (0..cols).all(|x| {
            let sym = buf[(x, y)].symbol();
            sym == "─" || sym == "╭" || sym == "╮" || sym == "╰" || sym == "╯"
        })
    };
    for y in 0..buf.area.height {
        if is_rule(y) {
            return y;
        }
    }
    panic!("no full-width rule row found in buffer");
}

/// Collect an entire row's symbols into a single String.
pub(super) fn row_text(buf: &ratatui::buffer::Buffer, y: u16) -> String {
    let cols = buf.area.width;
    let mut s = String::new();
    for x in 0..cols {
        s.push_str(buf[(x, y)].symbol());
    }
    s
}

/// Locate the input box in a rendered buffer: the y of its top rule, the y of
/// its bottom rule, and the rows strictly between them. A rule row is a row
/// of `─` with optional `╭`/`╮` (top) or `╰`/`╯` (bottom) corners; the box's
/// rules are the only such rows in the live region.
pub(super) fn box_rules(buf: &ratatui::buffer::Buffer) -> (u16, u16, Vec<u16>) {
    let cols = buf.area.width;
    let is_rule = |y: u16| {
        (0..cols).all(|x| {
            let sym = buf[(x, y)].symbol();
            sym == "─" || sym == "╭" || sym == "╮" || sym == "╰" || sym == "╯"
        })
    };
    let rules: Vec<u16> = (0..buf.area.height).filter(|y| is_rule(*y)).collect();
    let Some(top) = rules.first().copied() else {
        panic!("no full-width rule row found in buffer");
    };
    let Some(bottom) = rules.into_iter().find(|y| *y > top) else {
        panic!("no second full-width rule row found in buffer");
    };
    let content_rows: Vec<u16> = (top + 1..bottom).collect();
    (top, bottom, content_rows)
}

#[test]
fn spinner_renders_above_input_box_not_inside_it() {
    let mut renderer = make_test_renderer();

    let status = default_status();

    renderer
        .draw_spinner("(◉)", "scrying", 3, "", &status)
        .unwrap();

    let buf = renderer.terminal.backend().buffer();
    let corner = corner_row(buf);

    // The spinner row is at corner_row - 1.
    let spinner_row = corner - 1;
    let spinner_text = row_text(buf, spinner_row);
    assert!(
        spinner_text.contains("scrying"),
        "spinner row should contain verb 'scrying', got: {:?}",
        spinner_text
    );
    assert!(
        spinner_text.contains("..."),
        "spinner row should contain dots '...', got: {:?}",
        spinner_text
    );
    assert!(
        spinner_text.contains('◉'),
        "spinner row should contain frame glyph '◉', got: {:?}",
        spinner_text
    );

    // Negative: the rows at and below the box corner must NOT contain
    // the verb — the spinner is outside the box.
    for y in corner..buf.area.height {
        let r = row_text(buf, y);
        assert!(
            !r.contains("scrying"),
            "row {} (at or below box) must not contain 'scrying', got: {:?}",
            y,
            r
        );
    }
}

#[test]
fn spinner_glyph_renders_at_column_zero() {
    let mut renderer = make_test_renderer();

    let status = default_status();

    renderer
        .draw_spinner("(◉)", "scrying", 3, "", &status)
        .unwrap();

    let buf = renderer.terminal.backend().buffer();
    let corner = corner_row(buf);
    let spinner_row = corner - 1;

    // The spinner glyph must start at column 0, not indented.
    let first_cell = &buf[(0, spinner_row)];
    assert_eq!(
        first_cell.symbol(),
        "(",
        "spinner glyph '(' must be at column 0, got: {:?}",
        first_cell.symbol()
    );
}

#[test]
fn input_box_row_is_stable_across_draw_modes() {
    let mut renderer = make_test_renderer();

    let status = default_status();

    let mut input = InputLine::new();
    input.insert('H');
    input.insert('i');

    // Draw in normal mode.
    renderer.draw(&input, &status).unwrap();
    let buf1 = renderer.terminal.backend().buffer();
    let corner_draw = corner_row(buf1);

    // Draw in spinner mode.
    renderer
        .draw_spinner("(◉)", "scrying", 1, "", &status)
        .unwrap();
    let buf2 = renderer.terminal.backend().buffer();
    let corner_spinner = corner_row(buf2);

    // Draw in prompt mode.
    renderer.draw_prompt("password:", &input, &status).unwrap();
    let buf3 = renderer.terminal.backend().buffer();
    let corner_prompt = corner_row(buf3);

    assert_eq!(
        corner_draw, corner_spinner,
        "box corner row must be the same in draw and spinner modes"
    );
    assert_eq!(
        corner_draw, corner_prompt,
        "box corner row must be the same in draw and prompt modes"
    );
}

#[test]
fn spinner_row_is_blank_when_idle() {
    let mut renderer = make_test_renderer();

    let mut input = InputLine::new();
    input.insert('H');
    input.insert('e');
    input.insert('l');
    input.insert('l');
    input.insert('o');

    let status = default_status();

    renderer.draw(&input, &status).unwrap();

    let buf = renderer.terminal.backend().buffer();
    let corner = corner_row(buf);
    let spinner_row = corner - 1;
    let text = row_text(buf, spinner_row);

    assert!(
        text.chars().all(|c| c.is_whitespace()),
        "spinner row above box should be all whitespace when idle, got: {:?}",
        text
    );
}

#[test]
fn short_region_collapses_spinner_row() {
    // Build a renderer with a viewport shorter than MIN_HEIGHT_FOR_SPINNER_ROW.
    let mut renderer = test_renderer(60, 10, 4, crate::cli::palette::ColorDepth::Truecolor);

    let status = default_status();

    let input = InputLine::new();

    // Neither call should panic.
    renderer.draw(&input, &status).unwrap();
    renderer
        .draw_spinner("(◉)", "scrying", 1, "", &status)
        .unwrap();

    // A box border should still be present: the top rule is a row made
    // entirely of ─.
    let buf = renderer.terminal.backend().buffer();
    let all_text: String = buf
        .content
        .iter()
        .flat_map(|c| c.symbol().chars())
        .collect();
    assert!(
        all_text.contains('─'),
        "short region should still render the input box rule, got: {}",
        all_text
    );
}

/// Bug-01-2 regression test: at region height 4, the spinner row collapses
/// to zero height, so the prompt must be rendered into a one-row strip
/// carved from the top of the body instead.
#[test]
fn prompt_region_at_height_four_does_not_lose_prompt() {
    // Build a renderer with a viewport shorter than MIN_HEIGHT_FOR_SPINNER_ROW.
    let mut renderer = test_renderer(60, 10, 4, crate::cli::palette::ColorDepth::Truecolor);

    let status = default_status();

    let input = InputLine::new();

    renderer.draw_prompt("password:", &input, &status).unwrap();

    // The prompt text must be visible in the buffer.
    let buf = renderer.terminal.backend().buffer();
    let all_text: String = buf
        .content
        .iter()
        .flat_map(|c| c.symbol().chars())
        .collect();
    assert!(
        all_text.contains("password:"),
        "prompt region at height 4 must render the prompt text, got: {}",
        all_text
    );
}

#[test]
fn paste_safe_box_keeps_top_and_bottom_rules() {
    let mut renderer = make_test_renderer();

    let mut input = InputLine::new();
    input.insert_str("alpha\nbeta\ngamma");

    renderer.draw(&input, &default_status()).unwrap();

    let buf = renderer.terminal.backend().buffer();

    let (top, bottom, content_rows) = box_rules(buf);

    // The rule rows themselves: every column is a plain ─ except the
    // box-drawing corners at the ends (phase 10's rounded corners).
    let rule_ok = |y: u16| {
        row_text(buf, y)
            .chars()
            .all(|c| c == '─' || c == '╭' || c == '╮' || c == '╰' || c == '╯')
    };
    assert!(
        rule_ok(top),
        "top rule row {top} must be ─ with corners, got: {:?}",
        row_text(buf, top)
    );
    assert!(
        rule_ok(bottom),
        "bottom rule row {bottom} must be ─ with corners, got: {:?}",
        row_text(buf, bottom)
    );
    assert!(
        row_text(buf, top).starts_with('╭') && row_text(buf, top).ends_with('╮'),
        "the top rule opens ╭ and closes ╮: {:?}",
        row_text(buf, top)
    );
    assert!(
        row_text(buf, bottom).starts_with('╰') && row_text(buf, bottom).ends_with('╯'),
        "the bottom rule opens ╰ and closes ╯: {:?}",
        row_text(buf, bottom)
    );

    // And there really is content between them.
    assert!(
        !content_rows.is_empty(),
        "the box must have content rows between its rules"
    );
}

#[test]
fn paste_safe_box_has_blank_side_columns() {
    let mut renderer = make_test_renderer();

    let mut input = InputLine::new();
    input.insert_str("alpha\nbeta\ngamma");

    renderer.draw(&input, &default_status()).unwrap();

    let buf = renderer.terminal.backend().buffer();

    let (_top, _bottom, content_rows) = box_rules(buf);
    assert!(
        !content_rows.is_empty(),
        "the box must have content rows between its rules"
    );

    // First and last column of every content row are blank.
    for y in &content_rows {
        let row = row_text(buf, *y);
        assert_eq!(
            row.chars().next(),
            Some(' '),
            "left column of content row {y} must be blank, got: {row:?}"
        );
        assert_eq!(
            row.chars().last(),
            Some(' '),
            "right column of content row {y} must be blank, got: {row:?}"
        );
    }

    // And nowhere in the live region is a │.
    for y in 0..buf.area.height {
        let row = row_text(buf, y);
        assert!(
            !row.contains('│'),
            "no row of the live region may contain │, row {y}: {row:?}"
        );
    }
}

#[test]
fn paste_safe_box_blank_under_spinner_and_prompt() {
    let mut renderer = make_test_renderer();

    let status = default_status();

    renderer
        .draw_spinner("(◉)", "scrying", 3, "queued text", &status)
        .unwrap();
    let buf = renderer.terminal.backend().buffer();
    for y in 0..buf.area.height {
        let row = row_text(buf, y);
        assert!(
            !row.contains('│'),
            "spinner region must not contain │, row {y}: {row:?}"
        );
    }
    let (top, bottom, content_rows) = box_rules(buf);
    assert!(
        !content_rows.is_empty()
            && content_rows
                .iter()
                .all(|y| row_text(buf, *y).starts_with(' ') && row_text(buf, *y).ends_with(' ')),
        "spinner region content rows must have blank side columns, rows {content_rows:?}"
    );
    let rule_ok = |y: u16| {
        row_text(buf, y)
            .chars()
            .all(|c| c == '─' || c == '╭' || c == '╮' || c == '╰' || c == '╯')
    };
    assert!(
        rule_ok(top) && row_text(buf, top).starts_with('╭') && row_text(buf, top).ends_with('╮'),
        "spinner region top rule must be ╭─╮, got: {:?}",
        row_text(buf, top)
    );
    assert!(
        rule_ok(bottom)
            && row_text(buf, bottom).starts_with('╰')
            && row_text(buf, bottom).ends_with('╯'),
        "spinner region bottom rule must be ╰─╯, got: {:?}",
        row_text(buf, bottom)
    );

    let mut renderer = make_test_renderer();
    let mut input = InputLine::new();
    input.insert_str("typed input");
    renderer.draw_prompt("password:", &input, &status).unwrap();
    let buf = renderer.terminal.backend().buffer();
    for y in 0..buf.area.height {
        let row = row_text(buf, y);
        assert!(
            !row.contains('│'),
            "prompt region must not contain │, row {y}: {row:?}"
        );
    }
    let (top, bottom, content_rows) = box_rules(buf);
    assert!(
        !content_rows.is_empty()
            && content_rows
                .iter()
                .all(|y| row_text(buf, *y).starts_with(' ') && row_text(buf, *y).ends_with(' ')),
        "prompt region content rows must have blank side columns, rows {content_rows:?}"
    );
    let rule_ok = |y: u16| {
        row_text(buf, y)
            .chars()
            .all(|c| c == '─' || c == '╭' || c == '╮' || c == '╰' || c == '╯')
    };
    assert!(
        rule_ok(top) && row_text(buf, top).starts_with('╭') && row_text(buf, top).ends_with('╮'),
        "prompt region top rule must be ╭─╮, got: {:?}",
        row_text(buf, top)
    );
    assert!(
        rule_ok(bottom)
            && row_text(buf, bottom).starts_with('╰')
            && row_text(buf, bottom).ends_with('╯'),
        "prompt region bottom rule must be ╰─╯, got: {:?}",
        row_text(buf, bottom)
    );
}

/// Cursor sits one cell right of the last glyph on a short (non-wrapped)
/// input, on the first visual row inside the input box.
#[test]
fn cursor_sits_on_next_free_cell_of_short_input() {
    let mut renderer = make_test_renderer();

    let mut input = InputLine::new();
    input.insert_str("hello"); // cursor at index 5

    renderer.draw(&input, &default_status()).unwrap();

    // Read cursor before borrowing buffer immutably
    let cursor = renderer
        .terminal
        .backend_mut()
        .get_cursor_position()
        .unwrap();

    let buf = renderer.terminal.backend().buffer();
    let box_top = corner_row(buf);

    // Cursor should be at (x: 1+5, y: box_top+1) — one cell right of 'o'
    assert_eq!(
        cursor.x,
        1 + 5,
        "cursor x should be at col 6 (after 'hello')"
    );
    assert_eq!(
        cursor.y,
        box_top + 1,
        "cursor y should be one row below box top"
    );

    // The cell at (1+4, box_top+1) should hold 'o' — the last glyph
    assert_eq!(
        buf[(1 + 4, box_top + 1)].symbol(),
        "o",
        "cell at col 5 should hold 'o'"
    );
}

/// When input wraps via visual_lines, the cursor and glyphs agree on the
/// wrap point. If visual_lines were called with a different width than
/// cursor_visual_pos, the cursor would land on a different row than the
/// glyphs display. 57 'a's + " b" (59 chars): at width 58 the " b" wraps
/// to row 1; at width 59 everything fits on row 0.
#[test]
fn cursor_matches_glyph_on_word_wrapped_input() {
    let mut renderer = make_test_renderer();

    // 57 'a's, a space, then 'b' = 59 chars total.
    // With inner width 58, visual_lines wraps:
    //   row 0 = 57 'a's and the space (58 cells: the space fits)
    //   row 1 = "b"
    // cursor_visual_pos(58) places cursor at (row 1, col 1).
    // If visual_lines were called with 59 instead, everything fits on row 0
    // but cursor_visual_pos(58) still says row 1 — cursor and glyphs disagree.
    let mut input = InputLine::new();
    input.insert_str(&"a".repeat(57));
    input.insert(' ');
    input.insert('b');

    renderer.draw(&input, &default_status()).unwrap();

    // Read cursor before borrowing buffer immutably
    let cursor = renderer
        .terminal
        .backend_mut()
        .get_cursor_position()
        .unwrap();

    let buf = renderer.terminal.backend().buffer();
    let box_top = corner_row(buf);

    // Cursor should be on visual row 1 (box_top + 2), col 1
    assert_eq!(
        cursor.y,
        box_top + 2,
        "cursor y should be on visual row 1 (box_top + 2), got {}",
        cursor.y
    );
    assert_eq!(
        cursor.x,
        1 + 1,
        "cursor x should be at col 2 (after 'b'), got {}",
        cursor.x
    );

    // The cell at (1, box_top+2) should hold 'b' — the 'b' on row 1
    // This is the key assertion: if visual_lines were called with a
    // different width, the 'b' would be on a different row.
    assert_eq!(
        buf[(1, box_top + 2)].symbol(),
        "b",
        "cell at col 1 on visual row 1 should hold 'b'"
    );
}

/// The cursor clamp must never place the cursor on the border column.
/// With a 58-char unbroken word and the cursor at the end, the cursor parks
/// in the padding column (x = 1 + 58 = 59), after the last character: the
/// box's side columns are blank paste-safe columns, not drawn borders.
#[test]
fn cursor_clamp_never_reaches_border() {
    let mut renderer = make_test_renderer();
    let mut input = InputLine::new();
    input.insert_str(&"x".repeat(58));
    renderer.draw(&input, &default_status()).unwrap();
    // The drawn `_` and the hardware cursor are both at (59, 2).
    expect_underscore_cell(&mut renderer, 59, 2);
}

/// `input_content_width()` returns the same value that `draw` uses for
/// wrapping — inner content width = terminal width - 2.
#[test]
fn input_content_width_matches_draw_width() {
    let renderer = make_test_renderer();
    // TestBackend is 60 cols wide; inner content = 60 - 2 = 58
    assert_eq!(
        renderer.input_content_width(),
        58,
        "input_content_width should be 58 on a 60-wide backend"
    );
}

#[test]
fn repin_rows_parks_at_viewport_top() {
    // Park is `height − VIEWPORT_ROWS`, never `height − 1`.
    // content_end = 18 (park), so the new min-term is not binding.
    assert_eq!(repin_rows(10, 18, 24, VIEWPORT_ROWS), (10, 18));
}

#[test]
fn scrolled_repaint_plan_full_screen() {
    // Whole region is committed content: clear it all and repaint a full
    // screenful of history, bottom-anchored at the park row.
    assert_eq!(scrolled_repaint_plan(0, 100, 39), (0, 0, 39));
}

#[test]
fn scrolled_repaint_plan_short_history_bottom_anchors() {
    // Less history than region: paint the tail directly above the park.
    assert_eq!(scrolled_repaint_plan(0, 10, 39), (0, 29, 10));
}

#[test]
fn scrolled_repaint_plan_preserves_shell_prefix() {
    // Content starts mid-screen: rows above content_top are untouched
    // pre-renderer output, and the repaint never rises above the clear.
    assert_eq!(scrolled_repaint_plan(20, 100, 39), (20, 20, 19));
}

#[test]
fn scrolled_repaint_plan_content_top_past_park_clamps() {
    assert_eq!(scrolled_repaint_plan(50, 5, 39), (39, 39, 0));
}

#[test]
fn commit_tracks_rows_scrolled_once_viewport_hits_bottom() {
    let mut renderer = make_test_renderer();
    // 60x10 backend, 6-row viewport anchored at row 0: the viewport can
    // move down 4 rows before the region starts scrolling.
    renderer.commit("a\nb\nc\nd").unwrap();
    assert_eq!(renderer.rows_scrolled, 0);
    renderer.commit("e\nf\ng").unwrap();
    assert_eq!(renderer.rows_scrolled, 3);
}

#[test]
fn commit_methods_record_history_rows() {
    let mut renderer = make_test_renderer();
    renderer.commit("one\ntwo").unwrap();
    renderer.commit_styled(&[]).unwrap(); // empty slice still inserts one row
    renderer
        .commit_panel("t", &["body".to_string()], false)
        .unwrap();
    // panel = top border + 1 body + bottom border + trailing blank = 4
    assert_eq!(renderer.history.len(), 2 + 1 + 4);
    assert_eq!(renderer.inserted_rows, 7);
}

#[test]
fn history_ring_caps_at_max() {
    let mut renderer = make_test_renderer();
    for i in 0..(MAX_REPAINT_HISTORY + 50) {
        renderer.commit(&format!("line {i}")).unwrap();
    }
    assert_eq!(renderer.history.len(), MAX_REPAINT_HISTORY);
    // The tail must hold the newest lines.
    let last = renderer.history.back().unwrap().to_string();
    assert_eq!(last, format!("line {}", MAX_REPAINT_HISTORY + 49));
}

#[test]
fn repin_rows_clears_from_old_top_when_higher() {
    // Old viewport higher → clear from it. content_end >= park so not binding.
    assert_eq!(repin_rows(3, 18, 24, VIEWPORT_ROWS), (3, 18));
    // Old viewport below the new top → clear from the new top.
    assert_eq!(repin_rows(20, 18, 24, VIEWPORT_ROWS), (18, 18));
}

#[test]
fn repin_rows_short_terminal_saturates() {
    // Terminal shorter than the viewport: park saturates to row 0.
    assert_eq!(repin_rows(0, 0, 4, VIEWPORT_ROWS), (0, 0));
}

#[test]
fn repin_rows_clears_debris_between_content_and_park() {
    // Old viewport at the bottom (18), real content ends at row 10.
    // The wipe starts at 10, removing everything in the debris gap.
    assert_eq!(repin_rows(18, 10, 24, VIEWPORT_ROWS), (10, 18));
}

#[test]
fn repin_rows_content_past_park_clamps() {
    // Full-scrolled session: content_end past park, old_top < park.
    assert_eq!(repin_rows(10, 30, 24, VIEWPORT_ROWS), (10, 18));
    // Both old_top and content_end past park → clamped to park.
    assert_eq!(repin_rows(20, 30, 24, VIEWPORT_ROWS), (18, 18));
}

#[test]
fn commit_methods_count_inserted_rows() {
    let mut renderer = test_renderer(80, 24, 6, crate::cli::palette::ColorDepth::Truecolor);

    // commit("a\nb\nc") → 3 lines
    renderer.commit("a\nb\nc").unwrap();
    assert_eq!(renderer.inserted_rows, 3);

    // commit_panel("t", &[one body line], false) → top border + body +
    // bottom border + spacer = 4
    renderer
        .commit_panel("t", &["body".to_string()], false)
        .unwrap();
    assert_eq!(renderer.inserted_rows, 7);

    // commit_styled(&[two lines]) → 2
    renderer
        .commit_styled(&[Line::from("line1"), Line::from("line2")])
        .unwrap();
    assert_eq!(renderer.inserted_rows, 9);
}

/// Draw the approval panel on a fresh 80-col test renderer.
fn draw_approval_panel_test(
    renderer: &mut RatatuiRenderer<TestBackend>,
    session_label: &str,
    input: &InputLine,
) {
    renderer
        .draw_approval_panel(
            "approve command",
            session_label,
            input,
            &approval_test_status(),
        )
        .unwrap();
}

/// Collect the rendered rows of the live buffer as strings (80 cols wide).
fn buffer_rows(renderer: &RatatuiRenderer<TestBackend>) -> Vec<String> {
    let buf = renderer.terminal.backend().buffer();
    let symbols: Vec<String> = buf.content.iter().map(|c| c.symbol().to_string()).collect();
    (0..symbols.len())
        .step_by(80)
        .map(|i| symbols[i..std::cmp::min(i + 80, symbols.len())].join(""))
        .collect()
}

#[test]
fn approval_panel_options_multicolor() {
    let mut renderer = test_renderer(
        80,
        24,
        VIEWPORT_ROWS,
        crate::cli::palette::ColorDepth::Truecolor,
    );

    let input = InputLine::new();
    draw_approval_panel_test(&mut renderer, "session", &input);

    let rows = buffer_rows(&renderer);
    let options_row = rows
        .iter()
        .find(|r| r.contains("[Y]es"))
        .expect("options row with [Y]es should be rendered");
    assert!(
        options_row.contains("[A]pprove for session"),
        "options row should read [A]pprove for session, got: {}",
        options_row
    );
    assert!(
        options_row.contains("[N]o"),
        "options row should read [N]o, got: {}",
        options_row
    );

    // Key letters Y/A/N are bright yellow (bold); corners are blood red.
    let yellow = Color::Rgb(220, 160, 0);
    let red = Color::Rgb(180, 0, 0);
    let buf = renderer.terminal.backend().buffer();
    for (glyph, color) in [('Y', yellow), ('A', yellow), ('N', yellow)] {
        let cells: Vec<_> = buf
            .content
            .iter()
            .filter(|c| c.symbol() == glyph.to_string())
            .collect();
        assert!(
            !cells.is_empty(),
            "key letter '{}' should be rendered",
            glyph
        );
        for cell in &cells {
            assert_eq!(
                cell.style().fg,
                Some(color),
                "key letter '{}' should have yellow fg, got {:?}",
                glyph,
                cell.style().fg
            );
        }
    }
    for corner in ['╭', '╮', '╰', '╯'] {
        let cells: Vec<_> = buf
            .content
            .iter()
            .filter(|c| c.symbol() == corner.to_string())
            .collect();
        assert!(!cells.is_empty(), "corner '{}' should be rendered", corner);
        for cell in &cells {
            assert_eq!(
                cell.style().fg,
                Some(red),
                "corner '{}' should have blood-red fg, got {:?}",
                corner,
                cell.style().fg
            );
        }
    }
}

#[test]
fn approval_panel_sudo_session_label() {
    let mut renderer = test_renderer(
        80,
        24,
        VIEWPORT_ROWS,
        crate::cli::palette::ColorDepth::Truecolor,
    );

    let input = InputLine::new();
    draw_approval_panel_test(&mut renderer, "sudo session", &input);

    let rows = buffer_rows(&renderer);
    assert!(
        rows.iter()
            .any(|r| r.contains("[A]pprove for sudo session")),
        "options row should read [A]pprove for sudo session, got: {:?}",
        rows
    );
}

#[test]
fn approval_panel_has_no_command_row() {
    let mut renderer = test_renderer(
        80,
        24,
        VIEWPORT_ROWS,
        crate::cli::palette::ColorDepth::Truecolor,
    );

    let input = InputLine::new();
    draw_approval_panel_test(&mut renderer, "session", &input);

    let rows = buffer_rows(&renderer);
    assert!(
        !rows.iter().any(|r| r.contains("$ ")),
        "approval panel must not render a command row, got: {rows:?}"
    );
}

#[test]
fn approval_panel_shows_typed_input() {
    let mut renderer = test_renderer(
        80,
        24,
        VIEWPORT_ROWS,
        crate::cli::palette::ColorDepth::Truecolor,
    );

    let mut input = InputLine::new();
    input.insert_str("why");
    draw_approval_panel_test(&mut renderer, "session", &input);

    let rows = buffer_rows(&renderer);
    let input_row = rows
        .iter()
        .find(|r| r.contains('›'))
        .expect("input row with prompt glyph should be rendered");
    assert!(
        input_row.contains("why"),
        "input row should contain typed text 'why', got: {}",
        input_row
    );
}

#[test]
fn approval_panel_short_region_falls_back() {
    let mut renderer = test_renderer(80, 24, 3, crate::cli::palette::ColorDepth::Truecolor);

    let input = InputLine::new();
    // Must not panic — falls back to the plain prompt shape.
    renderer
        .draw_approval_panel(
            "approve command",
            "session",
            &input,
            &approval_test_status(),
        )
        .unwrap();
}

#[test]
fn an_empty_session_label_drops_the_approve_for_option() {
    let mut renderer = test_renderer(
        80,
        24,
        VIEWPORT_ROWS,
        crate::cli::palette::ColorDepth::Truecolor,
    );

    let input = InputLine::new();
    draw_approval_panel_test(&mut renderer, "", &input);

    let rows = buffer_rows(&renderer);
    let options_row = rows
        .iter()
        .find(|r| r.contains("[Y]es"))
        .expect("options row with [Y]es should be rendered");
    assert!(
        options_row.contains("[N]o"),
        "options row should still read [N]o, got: {}",
        options_row
    );
    assert!(
        !rows.iter().any(|r| r.contains("pprove for")),
        "no [A]pprove for option without a session offer, got: {rows:?}"
    );

    let mut with_label = test_renderer(
        80,
        24,
        VIEWPORT_ROWS,
        crate::cli::palette::ColorDepth::Truecolor,
    );
    draw_approval_panel_test(&mut with_label, "this session", &input);
    assert!(
        buffer_rows(&with_label)
            .iter()
            .any(|r| r.contains("pprove for this session")),
        "with the label the [A] option names it"
    );
}

fn draw_credential_panel_test(
    renderer: &mut RatatuiRenderer<TestBackend>,
    title: &str,
    detail: &str,
    input: &InputLine,
) {
    renderer
        .draw_credential_panel(title, detail, input, &approval_test_status())
        .unwrap();
}

#[test]
fn credential_panel_title_and_hint() {
    let mut renderer = test_renderer(80, 24, 6, crate::cli::palette::ColorDepth::Truecolor);

    let input = InputLine::new();
    draw_credential_panel_test(
        &mut renderer,
        "sudo password",
        "[sudo] password required",
        &input,
    );

    let rows = buffer_rows(&renderer);
    let title_row = rows
        .iter()
        .find(|r| r.contains("sudo password"))
        .expect("title row should be rendered");
    assert!(
        title_row.contains('╭') && title_row.contains('╮'),
        "top border row should have rounded corners, got: {}",
        title_row
    );

    let buf = renderer.terminal.backend().buffer();
    let corner = buf
        .content
        .iter()
        .find(|c| c.symbol() == "╭")
        .expect("top-left corner cell should be rendered");
    assert_eq!(
        corner.fg,
        renderer.palette.red(),
        "corner should be palette red"
    );

    let hint_row = rows
        .iter()
        .find(|r| r.contains("[Enter] submit"))
        .expect("hint row with [Enter] submit should be rendered");
    assert!(
        hint_row.contains("[Esc] cancel"),
        "hint row should contain [Esc] cancel, got: {}",
        hint_row
    );
}

#[test]
fn credential_panel_shows_bullets() {
    let mut renderer = test_renderer(80, 24, 6, crate::cli::palette::ColorDepth::Truecolor);

    let mut input = InputLine::new();
    input.insert('•');
    input.insert('•');
    input.insert('•');
    draw_credential_panel_test(
        &mut renderer,
        "sudo password",
        "[sudo] password required",
        &input,
    );

    let rows = buffer_rows(&renderer);
    let input_row = rows
        .iter()
        .find(|r| r.contains('›'))
        .expect("input row with prompt glyph should be rendered");
    assert!(
        input_row.contains("•••"),
        "input row should contain three bullets, got: {}",
        input_row
    );
}

#[test]
fn credential_panel_truncates_long_detail() {
    let mut renderer = test_renderer(80, 24, 6, crate::cli::palette::ColorDepth::Truecolor);

    let input = InputLine::new();
    let long_detail = format!("[sudo] password required {}", "x".repeat(300));
    draw_credential_panel_test(&mut renderer, "sudo password", &long_detail, &input);

    let rows = buffer_rows(&renderer);
    let detail_row = rows
        .iter()
        .find(|r| r.contains("password required"))
        .expect("detail row should be rendered");
    assert!(
        detail_row.ends_with("…│") || detail_row.trim_end().ends_with('…'),
        "detail row should be truncated with ellipsis before the right border, got: {}",
        detail_row
    );
}

#[test]
fn credential_panel_short_region_falls_back() {
    let mut renderer = test_renderer(80, 24, 3, crate::cli::palette::ColorDepth::Truecolor);

    let input = InputLine::new();
    // Must not panic — falls back to the plain prompt shape.
    renderer
        .draw_credential_panel(
            "sudo password",
            "[sudo] password required",
            &input,
            &approval_test_status(),
        )
        .unwrap();
}

// ── Phase 10: the input box takes the history panel's border ────────────────

#[test]
fn the_input_box_has_rounded_corners() {
    let mut renderer = make_test_renderer();
    let mut input = InputLine::new();
    input.insert_str("hello");
    renderer
        .draw(&input, &default_status())
        .expect("draw the live region");

    let buf = renderer.terminal.backend().buffer().clone();
    let (top, bottom, _) = box_rules(&buf);
    let top_rule = row_text(&buf, top);
    let bottom_rule = row_text(&buf, bottom);
    assert!(
        top_rule.starts_with('╭') && top_rule.ends_with('╮'),
        "the box's top rule opens ╭ and closes ╮: {top_rule:?}"
    );
    assert!(
        bottom_rule.starts_with('╰') && bottom_rule.ends_with('╯'),
        "the box's bottom rule opens ╰ and closes ╯: {bottom_rule:?}"
    );
}

#[test]
fn the_input_box_border_matches_the_history_panel() {
    let mut renderer = make_test_renderer();
    let input = InputLine::new();
    renderer
        .draw(&input, &default_status())
        .expect("draw the live region");
    renderer
        .commit_panel("Output", &["a body line".to_string()], false)
        .expect("commit the panel");

    let backend = renderer.terminal.backend();
    let buf = backend.buffer().clone();

    // A border cell from the committed history panel: the `history` rows the
    // renderer recorded at commit, whose rule spans carry the panel's style.
    // Compared field-for-field: the buffer's cell styles are fully
    // initialised (bg/underline_color set), the span's are sparse.
    let panel_style = renderer
        .history
        .iter()
        .find(|l| l.spans.iter().any(|s| s.content.starts_with('╭')))
        .and_then(|l| l.spans.iter().find(|s| s.content.starts_with('╭')))
        .map(|s| s.style)
        .expect("a history panel top-rule span is in the committed rows");
    let same = |a: &Style, b: &Style| a.fg == b.fg && a.add_modifier == b.add_modifier;

    // The input box's rule cells (all four corners and a mid-rule `─`).
    let (top, bottom, _) = box_rules(&buf);
    for y in [top, bottom] {
        for x in 0..buf.area.width {
            let cell = &buf[(x, y)];
            assert!(
                same(&cell.style(), &panel_style),
                "input-box border cell ({x},{y}) carries the history panel's style, got {:?} vs {:?}",
                cell.style(),
                panel_style
            );
        }
    }
}

#[test]
fn the_input_box_sides_stay_blank() {
    let mut renderer = make_test_renderer();
    let mut input = InputLine::new();
    input.insert_str("hello");
    renderer
        .draw(&input, &default_status())
        .expect("draw the live region");

    let buf = renderer.terminal.backend().buffer().clone();
    let (_, _, content_rows) = box_rules(&buf);
    assert!(
        !content_rows.is_empty(),
        "the box has at least one content row"
    );
    for y in content_rows {
        let row = row_text(&buf, y);
        assert!(
            row.starts_with(' ') && row.ends_with(' '),
            "content row {y}'s first and last cells are blank: {row:?}"
        );
    }
}

#[test]
fn the_prompt_and_spinner_boxes_have_the_same_corners() {
    let mut renderer = make_test_renderer();
    let input = InputLine::new();
    let status = default_status();

    let corner_glyphs = |buf: &ratatui::buffer::Buffer| {
        let (top, bottom, _) = box_rules(buf);
        let t = row_text(buf, top);
        let b = row_text(buf, bottom);
        (
            (t.chars().next(), t.chars().last()),
            (b.chars().next(), b.chars().last()),
        )
    };

    renderer
        .draw(&input, &status)
        .expect("draw the live region");
    let live = corner_glyphs(renderer.terminal.backend().buffer());

    let mut renderer = make_test_renderer();
    renderer
        .draw_prompt("password:", &input, &status)
        .expect("draw the prompt region");
    let prompt = corner_glyphs(renderer.terminal.backend().buffer());

    let mut renderer = make_test_renderer();
    renderer
        .draw_spinner("(◉)", "scrying", 3, "", &status)
        .expect("draw the spinner region");
    let spinner = corner_glyphs(renderer.terminal.backend().buffer());

    assert_eq!(
        live, prompt,
        "the prompt box's corners match the live box's"
    );
    assert_eq!(
        live, spinner,
        "the spinner box's corners match the live box's"
    );
}

// ── Input cursor (M50 07) ─────────────────────────────────────────────

/// The cell at (x, y) is the drawn underscore cursor — the whole
/// (symbol, fg, modifier) tuple — and the hardware cursor sits on it.
fn expect_underscore_cell(
    renderer: &mut RatatuiRenderer<ratatui::backend::TestBackend>,
    x: u16,
    y: u16,
) {
    let cell = renderer.terminal.backend().buffer()[(x, y)].clone();
    let expected_yellow = renderer.palette.yellow();
    assert_eq!(
        (cell.symbol().to_string(), cell.fg, cell.modifier),
        (
            "_".to_string(),
            expected_yellow,
            ratatui::style::Modifier::BOLD
        ),
        "cell ({x},{y}) should be the drawn underscore cursor"
    );
    let cursor = renderer
        .terminal
        .backend_mut()
        .get_cursor_position()
        .unwrap();
    assert_eq!(
        (cursor.x, cursor.y),
        (x, y),
        "hardware cursor should sit on the drawn cursor cell"
    );
}

#[test]
fn an_empty_input_shows_an_underscore_cursor() {
    let mut renderer = make_test_renderer();
    let input = InputLine::new();
    renderer.draw(&input, &default_status()).unwrap();
    expect_underscore_cell(&mut renderer, 1, 2);
}

#[test]
fn the_cursor_follows_the_text() {
    let mut renderer = make_test_renderer();
    let mut input = InputLine::new();
    input.insert('h');
    input.insert('i');
    renderer.draw(&input, &default_status()).unwrap();
    let buf = renderer.terminal.backend().buffer();
    assert_eq!(row_text(buf, 2).trim_end(), " hi_");
    expect_underscore_cell(&mut renderer, 3, 2);
}

#[test]
fn the_cursor_over_a_character_reverses_it() {
    let mut renderer = make_test_renderer();
    let mut input = InputLine::new();
    input.insert_str("hello");
    input.move_left();
    input.move_left();
    renderer.draw(&input, &default_status()).unwrap();
    let buf = renderer.terminal.backend().buffer();
    assert_eq!(row_text(buf, 2).trim_end(), " hello");
    let cell = buf[(4, 2)].clone();
    assert_eq!(
        (cell.symbol().to_string(), cell.fg, cell.modifier),
        (
            "l".to_string(),
            ratatui::style::Color::Reset,
            ratatui::style::Modifier::REVERSED
        ),
        "the cell over the second 'l' should be reversed"
    );
}

#[test]
fn the_cursor_after_wide_characters_aligns() {
    let mut renderer = make_test_renderer();
    let mut input = InputLine::new();
    input.insert_str("日本");
    renderer.draw(&input, &default_status()).unwrap();
    let buf = renderer.terminal.backend().buffer();
    assert_eq!(buf[(1, 2)].symbol(), "日");
    assert_eq!(buf[(2, 2)].symbol(), " ");
    assert_eq!(buf[(3, 2)].symbol(), "本");
    assert_eq!(buf[(4, 2)].symbol(), " ");
    expect_underscore_cell(&mut renderer, 5, 2);
}

#[test]
fn a_full_row_puts_the_cursor_after_the_last_character() {
    let mut renderer = make_test_renderer();
    let mut input = InputLine::new();
    input.insert_str(&"x".repeat(58));
    renderer.draw(&input, &default_status()).unwrap();
    let buf = renderer.terminal.backend().buffer();
    let last_char_cell = buf[(58, 2)].clone();
    assert_eq!(
        (
            last_char_cell.symbol().to_string(),
            last_char_cell.fg,
            last_char_cell.modifier
        ),
        (
            "x".to_string(),
            ratatui::style::Color::Reset,
            ratatui::style::Modifier::empty()
        ),
        "the last character keeps its cell, unreversed"
    );
    expect_underscore_cell(&mut renderer, 59, 2);
}

#[test]
fn the_prompt_region_shows_the_cursor() {
    let mut renderer = make_test_renderer();
    let mut input = InputLine::new();
    input.insert('a');
    input.insert('b');
    renderer
        .draw_prompt("Name: ", &input, &default_status())
        .unwrap();
    let buf = renderer.terminal.backend().buffer();
    assert_eq!(row_text(buf, 2).trim_end(), " ab_");
    expect_underscore_cell(&mut renderer, 3, 2);
}

#[test]
fn the_approval_panel_shows_the_cursor() {
    let mut renderer = make_test_renderer();
    let mut input = InputLine::new();
    input.insert('n');
    input.insert('o');
    renderer
        .draw_approval_panel("Approve rm?", "1 of 2", &input, &default_status())
        .unwrap();
    let buf = renderer.terminal.backend().buffer();
    assert_eq!(
        row_text(buf, 2).trim_end(),
        "│› no_                                                     │"
    );
    expect_underscore_cell(&mut renderer, 5, 2);
}

#[test]
fn the_credential_panel_shows_the_cursor() {
    let mut renderer = make_test_renderer();
    let mut input = InputLine::new();
    input.insert('•');
    input.insert('•');
    renderer
        .draw_credential_panel("API key", "sk-test", &input, &default_status())
        .unwrap();
    let buf = renderer.terminal.backend().buffer();
    assert_eq!(
        row_text(buf, 3).trim_end(),
        "│› ••_                                                     │"
    );
    expect_underscore_cell(&mut renderer, 5, 3);
}

#[test]
fn type_ahead_shows_the_cursor() {
    let mut renderer = make_test_renderer();
    renderer
        .draw_spinner("⠋", "Thinking", 3, "ls", &default_status())
        .unwrap();
    let buf = renderer.terminal.backend().buffer();
    assert_eq!(row_text(buf, 2).trim_end(), " ls_");
    expect_underscore_cell(&mut renderer, 3, 2);
}

#[test]
fn a_full_type_ahead_row_puts_the_cursor_after_the_last_character() {
    let mut renderer = make_test_renderer();
    let typed = "x".repeat(58);
    renderer
        .draw_spinner("⠋", "Thinking", 3, &typed, &default_status())
        .unwrap();
    let last_char_cell = renderer.terminal.backend().buffer()[(58, 2)].clone();
    assert_eq!(
        (
            last_char_cell.symbol().to_string(),
            last_char_cell.fg,
            last_char_cell.modifier
        ),
        (
            "x".to_string(),
            ratatui::style::Color::Reset,
            ratatui::style::Modifier::empty()
        ),
        "the last type-ahead character keeps its cell, unreversed"
    );
    expect_underscore_cell(&mut renderer, 59, 2);
}

/// A background run for the M52 03d2 tests, started 192 s ago.
fn background_run(shell: &str, command: &str) -> crate::ipc::BackgroundRun {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    crate::ipc::BackgroundRun {
        shell: shell.to_string(),
        where_label: format!("matt@pinky:{shell}"),
        command: command.to_string(),
        started_unix: now.saturating_sub(192),
    }
}

/// The rows of the live region as drawn: the viewport's rows of the buffer.
fn region_rows(r: &mut RatatuiRenderer<TestBackend>) -> (Rect, Vec<String>) {
    let area = r.terminal.get_frame().area();
    let buf = r.terminal.backend().buffer();
    let rows = (area.y..area.y + area.height)
        .map(|y| row_text(buf, y))
        .collect();
    (area, rows)
}

/// M52 03d2, M53 05b: two running background commands grow the live region
/// by two rows, drawn under the (blank) spinner row with the input box and
/// the status bar still below them; with none it is the base height again, and no line
/// is left on screen.
#[test]
fn the_viewport_grows_by_the_background_lines() {
    let mut r = test_renderer(
        80,
        24,
        VIEWPORT_ROWS,
        crate::cli::palette::ColorDepth::Truecolor,
    );
    let input = InputLine::new();
    let mut status = default_status();
    status.running = vec![
        background_run("s5", "cargo build"),
        background_run("s6", "make test"),
    ];
    r.set_extra_rows(crate::cli::background_lines::line_count(&status.running));
    r.draw(&input, &status).unwrap();
    let (area, rows) = region_rows(&mut r);
    assert_eq!(area.height, VIEWPORT_ROWS + 2, "{rows:?}");
    assert!(
        rows[0].trim().is_empty(),
        "the spinner row is blank: {rows:?}"
    );
    assert!(
        rows[1].starts_with("⛭ matt@pinky:s5 cargo build 3m"),
        "{rows:?}"
    );
    assert!(
        rows[2].starts_with("⛭ matt@pinky:s6 make test 3m"),
        "{rows:?}"
    );
    let top = corner_row(r.terminal.backend().buffer());
    assert!(
        top >= area.y + 3,
        "the input box is below the lines: {rows:?}"
    );
    assert!(
        !rows.last().map(|l| l.trim().is_empty()).unwrap_or(true),
        "the status bar still draws: {rows:?}"
    );

    status.running.clear();
    r.set_extra_rows(crate::cli::background_lines::line_count(&status.running));
    r.draw(&input, &status).unwrap();
    let (area, rows) = region_rows(&mut r);
    assert_eq!(area.height, VIEWPORT_ROWS, "{rows:?}");
    let buf = r.terminal.backend().buffer();
    let screen: Vec<String> = (0..buf.area.height).map(|y| row_text(buf, y)).collect();
    assert!(
        !screen
            .iter()
            .any(|l| l.contains("cargo build") || l.contains("make test")),
        "no background line is left: {screen:?}"
    );
}

/// M52 03d2: growing the region on a full screen scrolls the committed text
/// up rather than drawing over it — the last committed line sits directly
/// above the taller region, and the lines above it are still in order.
#[test]
fn committed_text_survives_the_viewport_growing() {
    let mut r = test_renderer(
        80,
        24,
        VIEWPORT_ROWS,
        crate::cli::palette::ColorDepth::Truecolor,
    );
    let input = InputLine::new();
    let idle = default_status();
    r.draw(&input, &idle).unwrap();
    for i in 0..40 {
        r.commit(&format!("line {i:02}")).unwrap();
    }
    r.draw(&input, &idle).unwrap();

    let mut status = default_status();
    status.running = vec![
        background_run("s1", "sleep 100"),
        background_run("s2", "sleep 200"),
        background_run("s3", "sleep 300"),
    ];
    r.set_extra_rows(crate::cli::background_lines::line_count(&status.running));
    r.draw(&input, &status).unwrap();
    let (area, rows) = region_rows(&mut r);
    assert_eq!(area.height, VIEWPORT_ROWS + 3, "{rows:?}");
    let buf = r.terminal.backend().buffer();
    let above: Vec<String> = (0..area.y)
        .map(|y| row_text(buf, y).trim_end().to_string())
        .collect();
    assert_eq!(
        above.last().map(String::as_str),
        Some("line 39"),
        "the last committed line is directly above the region: {above:?}"
    );
    let first: usize = above[0]["line ".len()..].parse().unwrap();
    for (i, line) in above.iter().enumerate() {
        assert_eq!(line, &format!("line {:02}", first + i), "{above:?}");
    }
    assert!(rows[1].starts_with("⛭ matt@pinky:s1 sleep 100"), "{rows:?}");
}

/// M52 03d2: a grow with no room below scrolls the screen, and the rows it
/// scrolled count, so the next `reanchor` repaints from history instead of
/// trusting row arithmetic that no longer holds.
#[test]
fn growing_at_the_bottom_counts_the_scrolled_rows() {
    let mut r = test_renderer(
        80,
        24,
        VIEWPORT_ROWS,
        crate::cli::palette::ColorDepth::Truecolor,
    );
    let input = InputLine::new();
    let idle = default_status();
    r.draw(&input, &idle).unwrap();
    for i in 0..18 {
        r.commit(&format!("line {i:02}")).unwrap();
    }
    r.draw(&input, &idle).unwrap();
    assert_eq!(r.rows_scrolled, 0, "18 lines and the region fit 24 rows");
    let old_top = r.terminal.get_frame().area().y;

    r.set_extra_rows(3);
    let new_top = r.terminal.get_frame().area().y;
    assert_eq!(old_top - new_top, 3, "the screen scrolled up three rows");
    assert_eq!(r.rows_scrolled, 3, "and those rows count as scrolled");
}

/// M53 05b: while a turn runs, the background lines sit under the spinner
/// row, above the input box — and the box keeps the row it had while idle,
/// so nothing moves when the turn starts.
#[test]
fn the_background_lines_sit_under_the_spinner() {
    let mut r = test_renderer(
        80,
        24,
        VIEWPORT_ROWS,
        crate::cli::palette::ColorDepth::Truecolor,
    );
    let input = InputLine::new();
    let mut status = default_status();
    status.running = vec![
        background_run("s7", "hostname; sleep 300"),
        background_run("s9", "make test"),
    ];
    r.set_extra_rows(crate::cli::background_lines::line_count(&status.running));
    r.draw(&input, &status).unwrap();
    let idle_top = corner_row(r.terminal.backend().buffer());
    r.draw_spinner("(◉)", "scrying", 3, "", &status).unwrap();
    let (area, rows) = region_rows(&mut r);
    assert!(
        rows[0].contains("scrying"),
        "the spinner row is first: {rows:?}"
    );
    assert!(
        rows[1].starts_with("⛭ matt@pinky:s7 hostname; sleep 300 3m"),
        "the first background line is under the spinner: {rows:?}"
    );
    assert!(
        rows[2].starts_with("⛭ matt@pinky:s9 make test 3m"),
        "{rows:?}"
    );
    let top = corner_row(r.terminal.backend().buffer());
    assert_eq!(
        top,
        area.y + 3,
        "the input box is under the lines: {rows:?}"
    );
    assert_eq!(top, idle_top, "the box keeps its idle row: {rows:?}");
}
