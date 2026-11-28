# Phase 15 — wrapping

**Milestone:** M41 — Correctness & reliability
**Status:** todo
**Drafted:** 2026-11-27
**Depends on:** 14
**Estimated diff:** ~250 lines
**Tags:** language=rust, kind=bugfix, size=m

## Goal

Close audit rows **C23a** and **C23b**. The milestone README's row 15
is split: this phase is the two wrapping bugs, and phase 15b is
`/clear` / `/new` (C23d) and `top`'s terminal restore (C23e).

1. **C23a: `wrap_line`** (`src/cli/render.rs`) **overflows at a span
   boundary.**
   - It breaks a row only when `!current.is_empty()`, and `current` is
     the text gathered so far from the span being walked.
   - So the first character of each new span is appended to the row
     even when the row is already full.
   - Spans `"abc"` and `"def"` at width 3 come out as `"abcd"` then
     `"ef"`.
2. **C23b: `InputLine::visual_lines`** (`src/cli/input/editor.rs`)
   **is wrong in two ways.**
   - **It measures characters, not display cells.** A CJK character or
     an emoji takes two cells, so a wrapped line can be twice the box
     width. `cursor_visual_pos` also returns its column in characters,
     but the renderer (`render_ratatui_draw.rs`, `draw`) places the
     terminal cursor at that column as a cell offset.
   - **It drops whitespace.** Whitespace before a `\n` is cleared
     without being placed on any line, and so is trailing whitespace
     that does not fit.
     - `cursor_visual_pos` and `visual_pos_to_cursor` walk the buffer
       by adding each visual line's length. They assume the visual lines
       are the buffer in order, minus only the `\n`s. A dropped
       character shifts every later mapping.
     - For example, in `"ab  \ncd"` the cursor on the `d` reports
       column 2, not column 1.

## Required behaviour

1. **`wrap_line`:**
   - No output row is wider than `width` cells, by
     `unicode_width::UnicodeWidthChar`. The one exception is a single
     character wider than `width`, which takes a row by itself.
   - Concatenating the rows' text reproduces the input text, and each
     piece keeps its span's style.
   - A line already within `width` is returned unchanged, as today.
2. **`InputLine::visual_lines(width)`:**
   - **(a) No line is wider than `width` cells,** by
     `unicode_width::UnicodeWidthChar` (`unwrap_or(0)`). The same
     exception applies to a single wider character.
   - **(b) No character is dropped.** Concatenating the visual lines,
     with a `\n` at each hard break, reproduces the buffer exactly.
     Whitespace that does not fit begins the next visual line, the same
     way a word does.
   - **(c) The word-wrap rule is unchanged otherwise:** words wrap
     whole, and an overlong word is hard-broken. `width == 0` and an
     empty buffer still return `vec![vec![]]`.
3. **`cursor_visual_pos(width)` returns `(row, col)` with `col` in
   display cells.** It is the sum of the widths of the characters
   before the cursor on its visual line.
4. **`visual_pos_to_cursor(row, col, width)` takes `col` in display
   cells.** It returns the buffer index of the first character whose
   cells start at or after `col`, clamped to the line's end.
   - For every cursor index `i`, `visual_pos_to_cursor` applied to
     `cursor_visual_pos` of `i` gives back `i`.
   - `move_up` and `move_down` keep working through these two
     functions, so they now keep a column measured in cells.
5. **Unchanged:** the renderer, `draw`, which already uses
   `visual_lines` and `cursor_visual_pos`.

## Statement of work

**Closed file list:**
- `src/cli/render.rs`, which has no test module yet: add
  `#[cfg(test)] mod tests { use super::*; … }` at its end;
- `src/cli/input/editor.rs`, whose tests are inline;
- this doc.

**Facts you need:**
- `unicode-width` 0.2 is already a dependency. `render.rs` already
  imports `UnicodeWidthChar`. In `editor.rs`, add
  `use unicode_width::UnicodeWidthChar;` at the top, outside the tests
  module, because production code uses it.
- **Building a test line.** `InputLine::new()` then `insert_str(s)`
  leaves the cursor at the end. To place it at index `i`, call
  `move_home()` and then `move_right()` `i` times.
  `visual_pos_to_cursor` is private, but the tests module is a child
  module, so it can call it.
- **Building a ratatui line for `wrap_line`:**
  `Line::from(vec![Span::raw("abc"), Span::raw("def")])`. A row's width
  is `line.width()`.
- **Existing editor tests may pin the old whitespace dropping.** If one
  fails only because whitespace is now kept, update its expected value
  to the new rule, and name it in the Update Log. Do not delete it.
- **Do not leave an import that only tests use.** The executor's
  `lint_fix` hook (`cargo clippy --fix`, lib target) deletes it after
  every edit. Put test-only imports inside the tests module.

**Edit order:**
1. **Your first tool call is an edit** that adds the seven tests below.
   They compile against today's code.
2. **Run them once, together:**
   `cargo test --lib -- wrap_line_ visual_lines_keep visual_lines_measure cursor_visual_col cursor_round_trips`
   - It must report **7 failed**. Paste that run's failure list and its
     `test result:` line verbatim, **into the breakdown entry, in the
     same edit**.
3. **The fixes:** `wrap_line` first, then `visual_lines`, then the two
   cursor functions. Run the same command again: **7 passed**. Then run
   `cargo test --lib editor` once: every editor test passes.

**Budget:** you have **1200 turns**; use them efficiently.

## Tests

| Test | File | Asserts | Today |
|---|---|---|---|
| `wrap_line_breaks_at_a_span_boundary` | `render.rs` | spans `"abc"` and `"def"`, width 3 → two rows, `"abc"` and `"def"` | red: `"abcd"` / `"ef"` |
| `wrap_line_rows_never_exceed_the_width` | `render.rs` | for the lines below at every width 1–8, every row's `width()` ≤ the width unless it is a single wider character, and the rows' text concatenates to the input: `["ab","cd","ef"]`, `["日本","語x"]`, `["a","日本語"]` | red |
| `visual_lines_keep_whitespace_before_a_hard_break` | `editor.rs` | `"ab  \ncd"`, width 40 → `["ab  ", "cd"]` | red: `["ab", "cd"]` |
| `visual_lines_keep_whitespace_that_does_not_fit` | `editor.rs` | `"abcd  "`, width 4 → `["abcd", "  "]` | red: the spaces are dropped |
| `visual_lines_measure_wide_chars_by_display_width` | `editor.rs` | `"日本語日本語"`, width 6 → `["日本語", "日本語"]` | red: one line |
| `cursor_visual_col_counts_display_cells` | `editor.rs` | `"日本x"` with the cursor at the end, width 10 → `(0, 5)` | red: `(0, 3)` |
| `cursor_round_trips_through_visual_positions` | `editor.rs` | for each buffer below at widths 3, 4, 6 and 40, and every cursor index `i` from 0 to the length: `visual_pos_to_cursor(row, col)` of `cursor_visual_pos` = `i`. Buffers: `"ab  \ncd"`, `"hello   world foo"`, `"abcd  "`, `"日本語 テキスト"`, `"a\n\nb"` | red |

Each assertion message names the buffer, width and index that failed.

## Acceptance criteria

- [ ] **All seven tests pass, and the one red run is pasted.** The step-2
      run is pasted **as output** copied from its tool result. It
      reports `7 failed` and comes before the first production edit.
      **Paste only runs you made**: a run described but not in the
      session log is treated as fabricated.
- [ ] **Mutation run, pasted as output.** Using an edit, make
      `visual_lines` measure each character as width 1 again. Run
      `cargo test --lib -- visual_lines_measure cursor_visual_col` once;
      both must fail. Undo the mutation, then run `git diff --stat`.
- [ ] **No test was removed.** This prints nothing:
      `B=$(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-15-wrapping.md); for f in src/cli/render.rs src/cli/input/editor.rs; do LC_ALL=C comm -23 <(git show $B:$f | grep -A2 '#\[\(tokio::\)\?test' | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u) <(grep -A2 '#\[\(tokio::\)\?test' $f | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u); done`
- [ ] **Counts:** the lib suite reports exactly **3320 passed**
      (3313 + 7).
- [ ] **Closed file list:**
      `git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-15-wrapping.md)`
      names only the files listed above, plus the milestone README and
      `docs/dev/NEXT.md` status mirrors.
- [ ] **All four gates pass,** each run once, in four separate tool
      calls. Paste **each** `test result:` line, copied, not summed. A
      gate that fails and is re-run after a fix is pasted with both runs.

## Spec

1. **Break down.** Write the seven tests and run them red (edit-order
   steps 1 and 2). Then write a numbered task list and the pasted red run
   into one Update Log entry, in one edit. Done when that entry is
   written.
2. **Implement.** Done when the step-3 commands pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls. Paste into a new Update Log entry:
   - each `test result:` line;
   - the mutation run, **as output copied from its tool result**;
   - the comm output.

   Done when the entry is written and the tree is committed.

## Authorizations

- The edits in the closed file list, including:
  - a test module in `render.rs`;
  - updating, never deleting, an existing editor test that pinned the
    dropped whitespace.

## Out of scope

- The renderer and the status bar.
- Grapheme clusters: a character is a `char`. A combining mark has width
  0 and stays on its base character's line.
- `markdown/mod.rs`, which calls `wrap_line` unchanged.

## Update Log

<!-- entries below this line -->
