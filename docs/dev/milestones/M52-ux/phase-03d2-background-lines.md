# Phase 03d2: background-lines

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** phase-03d1
**Estimated diff:** ~350 lines, about half of them tests
**Tags:** language=rust, kind=feature, size=m

## Goal

Phase 03d1 put the session's running `wait: false` commands on the chat's status model (`StatusModel.running`, a `Vec<BackgroundRun>` with `shell`, `command`, `started_unix`). This phase draws them, as the PE decided on 2026-12-22: one dim line per running command, just above the prompt, with its elapsed time, until its completion arrives. A line looks like `s5 cargo build --release 3m12s`.

## Design

- **The lines** come from a pure `background_lines(runs, now_unix, width) -> Vec<String>`, in a new `src/cli/background_lines.rs` or beside the status bar code:
  - Each line is `<shell> <command> <elapsed>`. The elapsed time is `crate::cli::status_bar::words::elapsed_str(now_unix − started_unix)` (saturating), as the running-tool line uses.
  - A line too wide for `width` cuts the command with `…`, never the shell id or the elapsed time. Widths are display columns, so CJK counts double.
  - There are at most 3 lines. With more than 3 runs, the first two show and the third reads `… N more running`, where N = runs − 2.
  - No runs, no lines.
- **Where they draw:** in the live region, on rows between the reserved spinner/prompt row and the input box, styled dim gray like the running-tool row. They show in the idle prompt (`render_prompt_region`) and during a turn (`render_spinner_region`). The approval, credential and picker panels draw as today.
- **The viewport grows by the line count.** Today it is a fixed `VIEWPORT_ROWS` (6) in `src/cli/render_ratatui.rs`, in `new` and in `reanchor`. Make the height `VIEWPORT_ROWS + extra`, with `extra` held on the renderer and set through one method, for example `set_extra_rows(n)`, which does nothing when `n` is unchanged.
  - **Growing:** committed text must scroll up, never be overdrawn. Insert `n_new − n_old` blank rows above the viewport the way a commit does (`insert_before`, counted in `inserted_rows`), then re-pin at the new height through `reanchor`.
  - **Shrinking:** re-pin at the new height. A gap of blank rows between the scrollback and the viewport is acceptable.
  - Every `Viewport::Inline(…)` and every `park` computation uses the current height. The chat loop calls `set_extra_rows(lines.len())` before each draw, so a push that adds or ends a run resizes the region on the next draw.
- **The clock ticks.** The idle input wait redraws every second only while `sb.is_time_based(now)` (`src/cli/commands/chat_loop.rs`). Make that true while `running` is non-empty. During a turn, the spinner already redraws.

## Facts

1. `reanchor` and `repin_rows` are delicate: they decide where committed text ends and when to repaint from the history ring. The tests in `render_ratatui_layout_tests.rs` and `render_ratatui`'s own tests pin them, and they must keep passing unchanged. A viewport-height change goes through `reanchor`, never around it.
2. The renderer tests use `renderer(cols, rows)` (`TestBackend`), `committed_rows`, `live_rows` and `viewport_rows` from `render_ratatui.rs`'s test helpers. `viewport_rows` reads the region by the viewport's place.
3. The status model is built in tests with `full_model()` in `src/cli/status_bar_tests.rs`.
4. Never run the `daemoneye` binary in a test. A terminal check by hand is the milestone-close live check (phase 11), not this phase's evidence.
5. File sizes: `render_ratatui.rs` 723 lines, `render_ratatui_draw.rs` 523, `chat_loop.rs` 969 (with its inline tests), `status_bar.rs` about 740 (the 800 cap counts production lines). Put the pure lines in their own file. A file pushed over the cap gets an allowlist line with a reason.
6. A test that goes is deleted outright. Never leave an empty stub.

**Closed file list:** `src/cli/background_lines.rs` (new, with `mod` in `src/cli/mod.rs`), `src/cli/render_ratatui.rs`, `src/cli/render_ratatui_draw.rs`, `src/cli/render_ratatui_layout_tests.rs`, `src/cli/commands/chat_loop.rs`, `src/cli/commands/stream_ask.rs` (the spinner draw's call), `src/cli/status_bar.rs` (`is_time_based`), `src/cli/status_bar_tests.rs`, `tests/hygiene_allowlist.txt` (only if the gate says so), `CLAUDE.md` (a row for the new file), this phase doc. Widen only if a gate demands it, and log why.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: create `background_lines.rs` with `background_lines` and its first test. Edit order: the pure lines, `is_time_based`, the renderer's height, drawing the lines in the two regions, the chat loop's calls, then the renderer tests. Commit after each step that builds.

## Tests (names are fixed)

- `background_lines_show_shell_command_and_elapsed`: one run `s5`, `cargo build`, started 192 s before `now_unix`, at width 80 → `["s5 cargo build 3m12s"]`. No runs → no lines.
- `background_lines_cut_the_command_and_keep_the_elapsed`: a 300-character ASCII command and a CJK command at widths 20 and 40. Each line fits the width, starts with its shell id, ends with its elapsed time, and holds `…`.
- `more_than_three_runs_fold_into_a_count`: 5 runs → 3 lines. The first two are runs, the third is `… 3 more running`. 3 runs → 3 run lines.
- `a_running_background_command_keeps_the_clock_ticking` (`status_bar_tests.rs`): an idle model with one run is time-based; the same model with none is not, all else equal.
- `the_viewport_grows_by_the_background_lines` (renderer, `TestBackend`): with 2 runs, the viewport is 8 rows, and its rows hold both lines above the input box, with the input box and the status bar still drawn. With the runs gone, it is 6 rows again and no line shows.
- `committed_text_survives_the_viewport_growing` (renderer): commit 40 numbered lines on a 24-row pane, then grow by 3. The last committed line is still on screen, directly above the viewport, and no committed row is overwritten by a background line.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore it from the copy, and confirm with `cmp`; the named test must FAIL, and a mutation that does not compile is not evidence)

1. In `background_lines`, show every run (no fold) → `more_than_three_runs_fold_into_a_count`.
2. In the grow path, skip the blank-row insert → `committed_text_survives_the_viewport_growing`.

**Paste a failure only from a run you made at that step, verbatim.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the Design and the six named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the two mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1–2 fail today; run each from `bash -c '…'`, once)

1. `for t in background_lines_show_shell_command_and_elapsed background_lines_cut_the_command_and_keep_the_elapsed more_than_three_runs_fold_into_a_count a_running_background_command_keeps_the_clock_ticking the_viewport_grows_by_the_background_lines committed_text_survives_the_viewport_growing; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `grep -c "Viewport::Inline(VIEWPORT_ROWS)" src/cli/render_ratatui.rs` prints `0` (every inline viewport takes the current height).
3. The four gates exit 0.

## Out of scope

- The daemon and the wire (phase 03d1).
- Ghost runs, background watches and scheduled jobs.
- `daemoneye top` (phases 09b–09d).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-23 04:40 (started)

Work on background-lines has begun. Task list, in the spec's edit order:

1. The pure lines: `src/cli/background_lines.rs` with `background_lines(runs, now_unix, width)`, `mod` in `src/cli/mod.rs`, plus its three fixed tests.
2. `is_time_based` gains the running-runs clause (`status_bar.rs`) and the test `a_running_background_command_keeps_the_clock_ticking` in `status_bar_tests.rs`.
3. The renderer's height: `extra_rows` on `RatatuiRenderer` with `set_extra_rows(n)`; every `Viewport::Inline(...)` and `park` computation takes `VIEWPORT_ROWS + extra`.
4. Drawing the lines in `render_prompt_region` and `render_spinner_region` (dim gray, in the rows above the input box).
5. The chat loop calls `set_extra_rows(lines.len())` before each draw; the spinner draw path in `stream_ask.rs` too.
6. The renderer tests `the_viewport_grows_by_the_background_lines` and `committed_text_survives_the_viewport_growing`.
7. Mutation checks, gates, end-to-end evidence.

### Update — 2026-12-23 (architect takeover after hard_fail)

The run hard-failed at turn 187 (`NoProgressStall: consecutive_read_only: 100`). It had committed the pure part (66415914: `background_lines.rs`, `is_time_based`) and then read ratatui's sources without editing the renderer. ratatui 0.30 has no API to change an inline viewport's height on a live `Terminal`, so there was nothing to find. The architect took the renderer over (eec45b06 and the commit after it):
- `RatatuiRenderer::set_extra_rows(n)`: nothing happens when `n` is unchanged. Otherwise it clears the old region, makes a fresh backend (`Rebuild`: a new `CrosstermBackend` on stdout, a clone in tests), parks the cursor at the old viewport top, and builds a new `Terminal` with `Viewport::Inline(6 + n)`. When there is no room below, ratatui's own inline init scrolls the screen up, so committed text moves rather than being drawn over. The shortfall `old_top − new_top` is added to `rows_scrolled`, so the next `reanchor` repaints from history.
- `reanchor` and `repin_rows` park at the current height (`rows()`).
- `split_background` carves the lines off the top of the region in `render_live_region`, `render_prompt_region` and `render_spinner_region`: as many as the region grew for, and no more than there are runs. The approval, credential and picker panels draw as today, `n` rows taller, without the lines.
- `redraw_chat` (idle) and `draw_spinner_tick` call `set_extra_rows(line_count(&running))` before drawing.
- `a_running_background_command_keeps_the_clock_ticking` moved into `background_lines.rs`: `status_bar_tests.rs` is at its allowlisted size, and the gate never raises a count.
- The Opus review of the takeover found that 3 runs showed two lines plus `… 1 more running` in the executor's pure code; the test only counted lines. Fixed: the fold applies only above 3 runs, and the test asserts the three run lines.
- Added `growing_at_the_bottom_counts_the_scrolled_rows` for the scroll accounting.
- Acceptance criterion 2 no longer fits: `new()` and the test helpers still build at the base height. In its place, `grep -c "Viewport::Inline(rows)" src/cli/render_ratatui.rs` prints `2` (`reanchor` and `set_extra_rows`).

Mutation checks, run by the architect (copy, mutate, `timeout 300`, restore, `cmp`):

```
# 1. background_lines shows every run (no fold)
thread 'cli::background_lines::tests::more_than_three_runs_fold_into_a_count' (1006047) panicked at src/cli/background_lines.rs:114:9:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4999 filtered out; finished in 0.00s
# 2. set_extra_rows builds a Fixed viewport at old_top - n (no scroll)
thread 'cli::render_ratatui::layout_tests::committed_text_survives_the_viewport_growing' (1006400) panicked at src/cli/render_ratatui_layout_tests.rs:1443:5:
assertion `left == right` failed: the last committed line is directly above the region: ["line 22", … "line 36"]
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4999 filtered out; finished in 0.01s
# 3. set_extra_rows drops the rows_scrolled update
thread 'cli::render_ratatui::layout_tests::growing_at_the_bottom_counts_the_scrolled_rows' (1042445) panicked at src/cli/render_ratatui_layout_tests.rs:1479:5:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5000 filtered out; finished in 0.01s
```

(Mutation 2's assertion line is shortened here with `…`. Its run printed the 15 rows `line 22` to `line 36`.)

Gates: the full `cargo test` passed (lib 4990), with fmt and clippy clean, before the review fix. After the fix: clippy clean, hygiene 16 passed, `cargo test --lib -- cli::` 855 passed. Nothing was written under the real `~/.daemoneye`.

### Review verdict — 2026-12-23

- **Verdict:** escalated
- **Bounces:** none; hard_fail (read-only stall), taken over by the architect
- **Executor:** GLM-5.3-Flash (187 turns; the pure lines and the clock tick are its work)
- **Scope deviations:** the clock test lives in `background_lines.rs`, not `status_bar_tests.rs`.
- **Phase 11 live check:** start two `wait: false` commands and watch the lines and their clocks. Then let one finish while text fills the screen, and confirm nothing is overdrawn and the region shrinks. Also check a resize and the viewer's return while lines show.
- **Calibration:** a spec that asks for a library capability names whether the library has it. Here it should have said that ratatui cannot resize an inline viewport and the `Terminal` must be rebuilt, as `reanchor` does. GLM spent 100 turns looking for the API.
