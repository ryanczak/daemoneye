# Phase 11 — chat-escape-hardening: hostile escapes are inert and SGR is colour on the chat turn path

**Milestone:** M48 — Issue backlog
**Status:** in-progress
**Drafted:** 2026-12-13
**Depends on:** none (independent of 10a/10b)
**Estimated diff:** about +260 / −30 lines (mostly tests)
**Tags:** language=rust, kind=hardening, size=s

## Status history

- 2026-12-13 — drafted (todo).

## Goal

GitHub issue #19, M48 decision 9. Chat turns already stream model text
through `MarkdownRenderer::feed_to_lines` → `parse_ansi_to_spans` →
`RatatuiRenderer::commit_styled`, so model text can already carry
colour. This phase pins that path with tests and fixes the escape parser
where they show it is wrong:
- **Hostile escapes are inert.** No escape in model text reaches the
  terminal, leaves visible residue, or changes the style of the text
  after it, except an SGR (`ESC [ … m`).
- **SGR is colour.** The common SGR codes in model text become cell
  attributes.

## Architecture references

- `parse_ansi_to_spans` and `apply_sgr` in `src/cli/render_ratatui.rs`.
  The markdown layer (`src/cli/markdown/mod.rs`) passes model text's
  escape bytes through unchanged into them.
- `commit_styled` in `src/cli/render_ratatui_draw.rs`. Ratatui drops any
  grapheme containing a control character (`char::is_control`, C0 and
  C1) when it renders a `Span`, so a raw ESC or BEL never reaches a cell.
- **The test analogue** is
  `streaming_tokens_appear_in_scrollback_without_escapes` in
  `src/cli/render_ratatui_tests.rs`: `make_test_renderer`, a
  `MarkdownRenderer`, then `commit_styled`, then the `TestBackend`'s
  `buffer()` and `scrollback()` cells.

## Required behaviour

1. **OSC is dropped whole.** `ESC ]` up to and including its terminator
   (BEL `\x07`, or ST `ESC \`) produces no text and no style change.
   This covers a window title (`\x1b]0;pwned\x07`) and a hyperlink
   (`\x1b]8;;http://x\x1b\\link\x1b]8;;\x1b\\`, which renders as
   `link`). An unterminated OSC drops to the end of the input.
2. **Only `m` is SGR.** A CSI (`ESC [`, then parameter bytes `0x30–0x3F`
   including `?`, intermediates `0x20–0x2F`, then one final byte
   `0x40–0x7E`) is consumed whole. Only a final `m` changes the style.
   - `\x1b[?1049h` leaves no `?1049h` text.
   - `\x1b[2J` does not turn on DIM.
3. **Other escapes are dropped.** An `ESC` followed by any other
   character drops both characters (for example `\x1b7` or `\x1bc`).
4. **SGR coverage.** These work, and every code mapped today keeps its
   current colour (the markdown palette depends on them):
   - an empty parameter list (`\x1b[m`) resets, as `0` does;
   - fg `30`–`37`, adding `30` Black, `34` Blue, `35` Magenta and `37`
     Gray;
   - `91` LightRed and `92` LightGreen;
   - `39` default fg;
   - bg `40`–`47` (the fg colours, as background), `49` default bg, and
     `48;5;n` and `48;2;r;g;b` (as the `38;…` forms do);
   - `4` / `24` underline on and off, and `7` / `27` reverse on and off.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `src/cli/render_ratatui.rs`: the parser and `apply_sgr`.
- `src/cli/render_ratatui_tests.rs`: the tests.
- A new child module for the parser, if `render_ratatui.rs` would pass
  the 800-line production cap (see Gotchas).
- This phase doc, and its row in the milestone README.

**Edit order. Your first file edit is step 1, by turn 10.**
1. Write `osc_in_model_text_is_dropped_whole` first. Run it, and paste
   its red `test result:` line **as your own tool output printed it**.
2. The parser changes (behaviours 1–3), with the other parser tests.
3. The SGR coverage (behaviour 4), with its test.
4. The two chat-path tests through `MarkdownRenderer` and
   `commit_styled`.

**Facts (verified at fd1e7011).**
- `parse_ansi_to_spans` today:
  - it drops an `ESC` that is not followed by `[`, but keeps what comes
    after it as text, so an OSC leaves `]0;pwned` visible;
  - its CSI loop stops at the first byte that is not a digit, `;` or a
    letter, so `\x1b[?1049h` leaves `?1049h`;
  - it hands every CSI to `apply_sgr`, which strips the final letter, so
    `\x1b[2J` reads as SGR `2`.
- `MarkdownRenderer::feed_to_lines` buffers to the end of a line before
  rendering, so an escape split across two tokens on one line arrives
  whole.

**Gotchas.**
- **The file cap.** `tests/hygiene.rs` caps a file at 800 production
  lines, and `render_ratatui.rs` is about 720 today. If your change
  would pass 800, move `parse_ansi_to_spans`, `apply_sgr` and
  `color_from_256` into a child module (`#[path]`) re-exported from
  `render_ratatui.rs`. Every `crate::cli::render_ratatui::parse_ansi_to_spans`
  caller must keep working unchanged. Do not add an allowlist entry.
- **No colour changes.** Do not change the colour of any code mapped
  today (`93`→Yellow, `94`→Blue, `97`→Gray, and the rest). The existing
  markdown and renderer tests must pass unchanged.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside the test module.
- **No new `#[allow]`.** No `unwrap`/`expect` outside tests.
- **Editing.** Do not use `sed -i`; the executor refuses it.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in osc_in_model_text_is_dropped_whole private_csi_in_model_text_leaves_no_residue non_sgr_csi_keeps_the_current_style other_escapes_are_dropped sgr_bare_reset_clears_the_style sgr_covers_standard_and_background_colours hostile_escapes_render_inert_on_the_chat_path sgr_in_model_text_becomes_cell_colour_on_the_chat_path; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
2. **The chat-path tests.** Both feed tokens through
   `MarkdownRenderer::feed_to_lines`, then `flush_to_lines`, then
   `commit_styled` on `make_test_renderer()`, and read the
   `TestBackend` cells (buffer and scrollback):
   - `hostile_escapes_render_inert_on_the_chat_path` feeds one line
     holding an OSC title, `\x1b[?1049h`, `\x1b[2J`, a BEL and an 8-bit
     CSI (`\u{9b}`) between ordinary words. No cell symbol contains a
     control character. The words appear, and neither `]0;` nor `1049`
     does.
   - `sgr_in_model_text_becomes_cell_colour_on_the_chat_path` feeds
     `\x1b[3` and `1mERROR\x1b[0m ok\n` as two tokens. The cell holding
     `E` has fg Red, and the cell holding `o` does not.
3. **Mutation check.** Make the CSI branch apply the SGR for any final
   byte, not only `m`. `non_sgr_csi_keeps_the_current_style` then fails.
   Restore it, and paste both `test result:` lines as your tool output
   printed them.
4. **Preservation:**
   - `git diff --stat fd1e7011 -- Cargo.toml Cargo.lock tests/ src/daemon/ src/cli/markdown/ src/cli/commands/`
     prints nothing.
   - `cargo test --test hygiene --test layering --test doc_truth` passes.
5. **Evidence:** paste into the Update Log:
   - the red line from step 1 of the edit order;
   - the lines from criterion 3;
   - the green lines for criteria 1 and 4.

## Test plan

- Parser unit tests on `parse_ansi_to_spans`: spans' text and style.
- Two chat-path tests through the markdown renderer and a `TestBackend`.
- The live check in a real terminal is done at the milestone close,
  phase 12.

## Authorizations

- Changing `parse_ansi_to_spans` and `apply_sgr` as above, and the
  child-module move if the cap needs it.

## Out of scope

- `commit(&str)`, the plain path. Slash commands use it for their own
  diagnostics, not model text.
- The transcript viewer, and PTY output annotation (`src/process/ansi.rs`).
- Closing issue #19 (phase 12).

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–4, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–4 hold.
4. **Evidence** — criterion 5: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently.

## Update Log

### Update — 2026-12-13 18:40 (started)

Work has begun. Task breakdown for the Spec:

1. Break down — this list.
2. Implement — write `osc_in_model_text_is_dropped_whole` first (red), then the parser changes for behaviours 1–3, then SGR coverage (behaviour 4), then the two chat-path tests.
3. Definition of done — four gates, acceptance criteria 1–4 (including the mutation check of criterion 3).
4. Evidence — paste the red line, the mutation lines, and the green lines into the Update Log. (The server flips the status to `review`; the executor leaves it `in-progress`.)

### Update — 2026-12-13 18:55 (end-to-end verification)

**Criterion 5 evidence.** (The first attempt at appending this entry was mangled
by shell interpolation; the entry below was rewritten in place. All lines are
pasted from the tool outputs as the run printed them.)

**Step 1 red line** — edit order step 1, `osc_in_model_text_is_dropped_whole`
written first, before the parser change. `cargo test --lib osc_in_model_text_is_dropped_whole`:

```
running 1 test
test cli::render_ratatui::tests::osc_in_model_text_is_dropped_whole ... FAILED

failures:

---- cli::render_ratatui::tests::osc_in_model_text_is_dropped_whole stdout ----

thread 'cli::render_ratatui::tests::osc_in_model_text_is_dropped_whole' (2111693) panicked at src/cli/render_ratatui_tests.rs:284:5:
assertion `left == right` failed
  left: "]0;pwned\u{7}after"
 right: "after"
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
 (x2)
failures:
    cli::render_ratatui::tests::osc_in_model_text_is_dropped_whole

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4349 filtered out; finished in 0.00s
```

**Criterion 3, mutation check** — the CSI branch mutated to
`Some(_) => { current_style = apply_sgr(current_style, &seq); }` (apply the SGR
for any final byte):

```
test cli::render_ratatui::tests::non_sgr_csi_keeps_the_current_style ... FAILED
thread 'cli::render_ratatui::tests::non_sgr_csi_keeps_the_current_style' (2141231) panicked at src/cli/render_ratatui_tests.rs:315:5:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4356 filtered out; finished in 0.00s
```

Restored (`Some('m')` back in place):

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4356 filtered out; finished in 0.00s
```

**Criterion 1** — the grep loop over the eight named tests printed nothing:

```
loop exit=0
```

and `cargo test --lib` (full suite):

```
test result: ok. 4347 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 166.93s
```

**Criterion 4, preservation** — `git diff --stat fd1e7011 -- Cargo.toml
Cargo.lock tests/ src/daemon/ src/cli/markdown/ src/cli/commands/` printed
nothing (exit 0). `cargo test --test hygiene --test layering --test doc_truth`:

```
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.25s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.17s
```
