# Phase 07 — input-cursor: a visible cursor in every chat input, aligned with the text

**Milestone:** M50 — Live sandboxes
**Status:** in-progress
**Drafted:** 2026-12-16 (facts checked against `7abec4c9`)
**Depends on:** none
**Estimated diff:** about +250 lines: one cursor painter, five call sites, one clamp fix, about eight tests
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-16 — drafted (todo).

## Goal

The PE asked: "add a cursor (ie. `_`) to the chat input dialog and make sure the cursor aligns with the text properly."

1. **A drawn cursor.** Every chat input draws its cursor into the frame's own buffer, so it shows whatever the terminal does with the hardware cursor:
   - a blank cell at the cursor shows `_` in the palette's yellow, bold;
   - a cell holding a character keeps that character and adds `Modifier::REVERSED`.

   The hardware cursor is still placed on the same cell (`frame.set_cursor_position`), so terminals, IMEs and the existing cursor tests keep working. One computed `(x, y)` feeds both, which is what keeps them aligned.
2. **Everywhere input is typed:**
   - the main input box (`RatatuiRenderer::draw` → `render_live_region`);
   - the prompt region (`draw_prompt` → `render_prompt_region`);
   - the approval panel (`draw_approval_panel`), after the `› `;
   - the credential panel (`draw_credential_panel`), after the `› ` and the bullets;
   - the type-ahead box during a turn (`draw_spinner` → `render_spinner_region`), at the end of the type-ahead text.
3. **The full-row clamp.** `render_live_region` clamps the cursor column to `content_area.width - 3`. That is the last text cell, so a cursor at the end of a full row lands **on** the last character. Clamp it to the text width instead (`content_area.width - 2`, the padding column right of the text), so the cursor sits **after** the last character. The cell is blank and inside the box.
4. **The prompt region wraps like the input box.** `render_prompt_region` gets the `InputLine` and renders `visual_lines(content_width)` with the cursor from `cursor_visual_pos(content_width)`, as `draw` does. Drop its `Wrap`, which wraps differently from `visual_lines`, so the cursor and the glyphs agree.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts, and widen only if one proves wrong (log why in the Update Log). **Make your first edit by turn 5.** Edit 1 is the new `paint_cursor` function.

## Facts (checked at drafting)

1. **Files.**
   - `src/cli/render_ratatui.rs`: `render_live_region`, `render_prompt_region`, `render_spinner_region`, `input_box_block` (top and bottom rules, horizontal padding 1, so text starts at `area.x + 1`).
   - `src/cli/render_ratatui_draw.rs`: `draw`, `draw_prompt`, `draw_spinner`, `draw_approval_panel`, `draw_credential_panel`, all methods of `RatatuiRenderer`. The approval and credential panels render a `Paragraph` in `alert_panel(…)`, a bordered block. Their input line is `Line::from(vec![Span::styled("› ", …), Span::raw(input_text)])`.
   - `src/cli/input/editor.rs`: `InputLine::visual_lines(width)` and `cursor_visual_pos(width) -> (row, col_cells)`. The column counts display cells (`UnicodeWidthChar`), not chars, so wide characters already align. Do not change `editor.rs`.
2. **The painter.** Put `pub(super) fn paint_cursor(frame: &mut ratatui::Frame, x: u16, y: u16, palette: &Palette)` in `render_ratatui_draw.rs`, which has room. It reads `frame.buffer_mut().cell_mut((x, y))`:
   - a symbol of `" "` becomes `"_"` with `Style::default().fg(palette.yellow()).add_modifier(Modifier::BOLD)`;
   - otherwise the cell gets `.add_modifier(Modifier::REVERSED)`.

   Every site calls it **after** rendering its widgets, then calls `frame.set_cursor_position((x, y))` on the same `(x, y)`.
3. **The panels' input cell.**
   - The inner area is the panel area shrunk by the border: `x + 1`, and `width - 2`.
   - The input row is the panel's last content row: inner row 1 for approval, row 2 for credential.
   - The cursor x is `inner.x + 2 + cursor_cells`, where `cursor_cells` is the display width of `input.as_str()`'s chars before `input.cursor_pos()`, clamped to `inner.x + inner.width - 1`.
4. **Type-ahead.** `render_spinner_region(…, typeahead_text: &str, …)` renders the text in `input_box_block`. The cursor goes at the end of the text's last line: `x = area.x + 1 + display_width(last line)` (clamped as in goal 3), `y = box top + 1 + (lines - 1)`. With empty type-ahead the `_` sits at the first text cell.
5. **Caps.** `render_ratatui.rs` has about 765 production lines, which leaves about 35 lines of headroom under the 800 cap. Keep new code in `render_ratatui_draw.rs` (464 lines). If `render_ratatui.rs` still goes over, add an allowlist line with a reason. Put the tests in `src/cli/render_ratatui_layout_tests.rs` (1135 lines), which has `test_renderer(cols, rows, viewport, depth)` and `make_test_renderer()` in reach, as the existing `cursor_sits_on_next_free_cell_of_short_input` does.
6. **The existing cursor tests stay.** `cursor_sits_on_next_free_cell_of_short_input` and `cursor_matches_glyph_on_word_wrapped_input` read `get_cursor_position()`, and must still pass unchanged.
7. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside the test file.

## Calibration: assert whole values

Three M50 phases in a row bounced for substring asserts. In the new tests:
- read a cell as the whole tuple `(cell.symbol(), cell.fg, cell.modifier)`, and compare it with `assert_eq!` against the full expected tuple;
- read a row as the whole trimmed string.

Do not use `contains` or `starts_with` on a row, and do not write `assert!(a && b)`.

## Tests (named; add to `src/cli/render_ratatui_layout_tests.rs` under a `// ── Input cursor (M50 07)` line)

1. `an_empty_input_shows_an_underscore_cursor`: `draw` with an empty input. The cell at the first text position is `("_", <yellow>, BOLD)`, and the hardware cursor is on that cell.
2. `the_cursor_follows_the_text`: input `hi`. The input row, trimmed at the end, is `" hi_"`. The `_` cell is the hardware cursor's cell.
3. `the_cursor_over_a_character_reverses_it`: input `hello` with the cursor moved left twice. The cell holding the second `l` is `("l", <the text's fg>, REVERSED)`, and the trimmed row is `" hello"` (no `_`).
4. `the_cursor_after_wide_characters_aligns`: input `日本`. The `_` sits at `x = 1 + 4`. The row's cells at `x = 1..5` are `日`, the wide-char continuation, `本`, its continuation, then `_`.
5. `a_full_row_puts_the_cursor_after_the_last_character`: input exactly as wide as the text area. The last character keeps its cell, unreversed, and the `_` is in the padding column (`x = width - 1`). This fails today: the clamp puts the cursor on the last character.
6. `the_prompt_region_shows_the_cursor`: `draw_prompt("Name: ", …)` with input `ab`. The `_` follows `ab` in the box, and the hardware cursor is on it.
7. `the_approval_panel_shows_the_cursor`: `draw_approval_panel` with input `no`. The panel's input row, trimmed, ends `› no_`. Assert the whole trimmed row, border characters included.
8. `the_credential_panel_shows_the_cursor`: input `••`. The `_` follows the bullets, and the whole trimmed row is asserted.
9. `type_ahead_shows_the_cursor`: `draw_spinner(…, "ls", …)`. The `_` follows `ls`.

Derive each exact row by rendering once and reading it, then check it by hand against the layout above before pinning it. Do not paste output unread.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. `paint_cursor` leaves a blank cell blank → `the_cursor_follows_the_text` fails.
2. Restore the `width - 3` clamp → `a_full_row_puts_the_cursor_after_the_last_character` fails.
3. Drop the `paint_cursor` call from `draw_approval_panel` → `the_approval_panel_shows_the_cursor` fails.

## Spec

1. **Break down.** Make edit 1 (`paint_cursor`) by turn 5, then seed tasks from goals 1–4.
2. **Implement.** The painter, then the main box and the clamp, the prompt region, the two panels and type-ahead, each with its tests.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
   - `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only the `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in an_empty_input_shows_an_underscore_cursor the_cursor_follows_the_text the_cursor_over_a_character_reverses_it the_cursor_after_wide_characters_aligns a_full_row_puts_the_cursor_after_the_last_character the_prompt_region_shows_the_cursor the_approval_panel_shows_the_cursor the_credential_panel_shows_the_cursor type_ahead_shows_the_cursor; do grep -qE "fn $t\b" src/cli/render_ratatui_layout_tests.rs || echo "missing: $t"; done` prints nothing.
2. `sed -n '/Input cursor (M50 07)/,$p' src/cli/render_ratatui_layout_tests.rs | grep -cE 'starts_with\(|\.contains\('` prints `0`. The marker is the last section of that one file.
3. `grep -c "fn paint_cursor" src/cli/render_ratatui_draw.rs` prints `1`.
4. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
5. `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).

## Out of scope

- A blinking cursor, cursor shapes, or a config key for the glyph.
- The attached shell view (`tail_view.rs`), which shows the shell's own cursor.
- `daemoneye top`.

## Update Log

### Update — 2026-12-16 21:10 (started)

Work on the input cursor has begun: the `paint_cursor` painter goes into
`render_ratatui_draw.rs`, then the five call sites, the full-row clamp fix in
`render_live_region`, and the prompt-region rewrap onto `visual_lines`, each
with its named tests in `render_ratatui_layout_tests.rs`.

### Update — 2026-12-16 21:10 (end-to-end verification)

**Acceptance criterion 1** — every named test present:

```
$ for t in an_empty_input_shows_an_underscore_cursor the_cursor_follows_the_text the_cursor_over_a_character_reverses_it the_cursor_after_wide_characters_aligns a_full_row_puts_the_cursor_after_the_last_character the_prompt_region_shows_the_cursor the_approval_panel_shows_the_cursor the_credential_panel_shows_the_cursor type_ahead_shows_the_cursor; do grep -qE "fn $t\b" src/cli/render_ratatui_layout_tests.rs || echo "missing: $t"; done
(no output — all nine present)
```

**Acceptance criterion 2** — no substring asserts in the new section:

```
$ sed -n '/Input cursor (M50 07)/,$p' src/cli/render_ratatui_layout_tests.rs | grep -cE 'starts_with\(|\.contains\('
0
```

**Acceptance criterion 3** — the painter exists once:

```
$ grep -c "fn paint_cursor" src/cli/render_ratatui_draw.rs
1
```

**Acceptance criterion 4** — the full suite, preservation:

```
$ cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'
0
```

(lib tail: `test result: ok. 4623 passed; 0 failed; 10 ignored; ...`)

**Acceptance criterion 5** — `sbx ls --json` before and after the full run:

```
$ sbx ls --json
[]
(before)

$ sbx ls --json
[]
(after)
```

**Mutation checks** (each run once; restored afterwards):

```
1. paint_cursor leaves a blank cell blank:
   test cli::render_ratatui::layout_tests::the_cursor_follows_the_text ... FAILED
   test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4632 filtered out

2. Restore the `width - 3` clamp in render_live_region:
   test cli::render_ratatui::layout_tests::a_full_row_puts_the_cursor_after_the_last_character ... FAILED
   test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4632 filtered out

3. Drop the paint_cursor call from draw_approval_panel:
   test cli::render_ratatui::layout_tests::the_approval_panel_shows_the_cursor ... FAILED
   test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4632 filtered out
```

**Gate commands** (final state):

```
$ cargo fmt --all -- --check   → FMT-OK (no output)
$ cargo build                  → Finished `dev` profile, zero warnings
$ cargo clippy --all-targets --all-features -- -D warnings
                               → Finished `dev` profile, zero warnings
$ cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.' → 0
```

**Positive control.** The full-row test `a_full_row_puts_the_cursor_after_the_last_character`
is itself the live check against the old behaviour: the pre-existing
`cursor_clamp_never_reaches_border` test failed with the new clamp
(`cursor x=59 must not exceed max content column (1+57=58)`) until its
expectation was updated to the phase's layout — the cursor in the padding
column at `x = 1 + 58 = 59`, which is the box's blank paste-safe side
column, not a drawn border (the box draws only top/bottom rules plus
corners). It now asserts the cursor cell holds the drawn `_` glyph, which
fails if the painter is broken (mutation 1) or the clamp regresses (mutation 2).
