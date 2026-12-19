# Phase 07d — approvals-diff: the panel's diff coloured, clipped at 80 rows, Ctrl+O for all of it

**Milestone:** M51 — One approval gate
**Status:** in-progress
**Drafted:** 2026-12-19
**Depends on:** phase 04b (the one approval panel)
**Estimated diff:** about +350 lines: one client module, its tests, and the panel flow.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-19 — drafted (todo).
- 2026-12-19 — executor started (in-progress).

## Goal

Since phase 04b, the approval panel prints `ApprovalPromptFrame.diff` as plain text lines inside the panel body: no colour, no clip, no way to page through a long diff. The pre-M51 edit panel did better. It used `src/cli/diff.rs`, deleted in `92187c94`, which drew green `+` rows, red `-` rows and cyan hunk headers as real ratatui styles, clipped a long view at 80 rows with a footer naming Ctrl+O, and opened the transcript viewer on the whole diff when the user pressed Ctrl+O. This phase brings that back for every gate whose frame carries a diff.

The daemon now sends the diff as **unified-diff text** (`similar`'s `unified_diff()` output, from `artifact_gate::writer_diff`, `file_gate` and `config::edit`), not old and new contents. So the restored module renders **from that text**. It does not recompute a diff.

1. **`src/cli/diff.rs`** (`pub(crate) mod diff;` in `src/cli/mod.rs`). It holds `pub(crate) struct DiffView { rows: Vec<Line<'static>>, full: Vec<Line<'static>> }` and `pub(crate) fn render_unified_text(diff: &str) -> DiffView`. Each row is the two-space indent followed by the line, styled by its prefix:
   - `---` / `+++` file headers: bold;
   - `@@` hunk headers: cyan;
   - `+`: green;
   - `-`: red;
   - anything else: unstyled.

   The first row is a bold summary, `changes: +A -R`. `A` and `R` count the `+` and `-` lines, excluding the `+++` / `---` headers. `full` holds every row. `rows` holds the summary and at most `DIFF_ROW_CAP = 80` diff lines, then, when lines were cut, one dim footer `… (N more lines — ctrl+o to view all)`. No span holds an escape byte (`\x1b`).
2. **The panel.**
   - `approval_panel_body` (`src/cli/commands/stream_prompts_approval.rs`) stops putting diff lines in the body.
   - `prompt_approval_ratatui` commits the panel. When the frame has a diff, it then commits the `DiffView`'s `rows`, each wrapped at the renderer's width with `crate::cli::render::wrap_line` and pushed through `renderer.commit_styled`, so the styles become cell attributes and no row is clipped with `…`.
   - When the frame has a diff, the answer reader runs with Ctrl+O offered. Each Ctrl+O opens the transcript viewer on `full` (one `Block::Output` holding the rows' text, run through `crate::cli::viewer::run_transcript_viewer` with a SIGWINCH stream), then returns to the same prompt and the same deadline. Ctrl+O is not an answer and commits nothing.
   - Without a diff, Ctrl+O is ignored, as today.
   - The old `open_diff_viewer` in `git show 92187c94^:src/cli/commands/stream_prompts.rs` is the pattern to copy.
3. **A pure seam.** `fn panel_view(frame) -> Option<DiffView>` returns `Some` exactly when `frame.diff` is `Some` and not empty. The reader is told to offer Ctrl+O exactly when it returns `Some`.

## You have 1200 turns (max_turns). Use them efficiently.

**Make the first edit by turn 5:** create `src/cli/diff.rs` with `DiffView` and `render_unified_text`, and add the `mod` line. Edit order: `diff.rs` and its tests → `panel_view` and `approval_panel_body` → the commit and the Ctrl+O loop in `prompt_approval_ratatui` → `read_approval_input_panel` gaining the `offered` flag (`read_approval_input_with` already takes it, as `viewing`). Run `cargo build` after each.

## Facts (checked at drafting against `23c4f4e4`)

1. **What to restore.** `git show 92187c94^:src/cli/diff.rs` is the old module (382 lines; its `render_unified` recomputes from contents, which this phase does not do). Take its styles, `INDENT`, the footer wording and the `DiffView` shape. Its tests `approval_diff_rows_carry_styles_not_escapes`, `approval_diff_clipped_footer_names_key` and `approval_diff_full_is_uncapped` show the assertions this phase needs.
2. **Seams that exist today.**
   - `approval_step(line, key, offered)` in `stream_prompts.rs` returns `ApprovalStep::View` for Ctrl+O when `offered` is true.
   - `read_approval_input_with(renderer, stdin, deadline, viewing, redraw)` returns `VIEW_SIGNAL` for it.
   - `read_approval_input_panel` passes `false` today.
   - `commit_styled` is in `src/cli/render_ratatui_draw.rs`, `wrap_line` in `src/cli/render.rs`, and `run_transcript_viewer` in `src/cli/viewer.rs`.
3. **Existing tests that change.** The panel test in `stream_prompts_approval.rs` asserting `body.contains("--- a/src/main.rs")` and `"+++ b/src/main.rs"` pins the plain-text diff this phase removes from the body. Change it to assert that the body does **not** contain those lines, and that `panel_view(&frame)` has rows that do. Name the change in the Update Log. Delete no other test.
4. **Caps.**
   - `stream_prompts_approval.rs` is 213 lines and `stream_prompts.rs` 236, both far under 800.
   - `src/cli/render_ratatui_tests.rs` is 1238 test lines, but put the new tests in `diff.rs`'s own `mod tests` and in `stream_prompts_approval.rs`'s.
5. **Lint fix.** The hook deletes imports that only tests use. Import test-only items inside `mod tests`.
6. **Timing.** `cargo build` takes about 40 s; the full suite takes about 4 minutes.

## Closed file list

`src/cli/diff.rs` (new), `src/cli/mod.rs`, `src/cli/commands/stream_prompts_approval.rs`, `src/cli/commands/stream_prompts.rs`, this phase doc, and the M51 README row.

## Tests (named; none exists today)

In `src/cli/diff.rs`:
- `the_diff_rows_are_styled_by_their_prefix`. A diff with `---`, `+++`, `@@`, `+`, `-` and context lines:
  - the `+` row's styled span has `fg == Some(Color::Green)`, `-` has `Red` and `@@` has `Cyan`;
  - the context row has no `fg`;
  - no span contains `\x1b`.
- `the_summary_counts_added_and_removed_lines`. Two `+` lines and one `-` line, plus the `+++`/`---` headers, give a first row containing `+2 -1`.
- `a_long_diff_is_clipped_at_80_rows_with_a_ctrl_o_footer`. A 200-line `+` diff (its header lines included) gives `rows.len() == 1 + 80 + 1`. The last row contains `ctrl+o` and the exact count of cut lines.
- `the_full_view_is_uncapped`. For the same diff, `full` holds the summary plus every line and no footer.
- `a_short_diff_has_no_footer`. A five-line diff has no row containing `ctrl+o`.

In `stream_prompts_approval.rs`:
- `the_panel_offers_ctrl_o_only_with_a_diff`. `panel_view` is `Some` with a diff, and `None` for `diff: None` and for `diff: Some("")`.

## Mutation checks (run each once; copy the file first, restore from the copy, and confirm with `cmp`; the named, kept test must FAIL)

1. `+` rows lose their green style → `the_diff_rows_are_styled_by_their_prefix` fails.
2. The summary counts the `+++` header as an added line → `the_summary_counts_added_and_removed_lines` fails.
3. `DIFF_ROW_CAP` becomes 81 → `a_long_diff_is_clipped_at_80_rows_with_a_ctrl_o_footer` fails.
4. `full` is cut at the cap too → `the_full_view_is_uncapped` fails.
5. `panel_view` returns `Some` for an empty diff → `the_panel_offers_ctrl_o_only_with_a_diff` fails.

**Do not report a mutation as failing unless the kept, named test is what failed.** Run each mutated test under `timeout 180`.

## Spec

1. **Break down.** Make the first edit by turn 5, then seed tasks per the edit order.
2. **Implement** `diff.rs`, the panel flow and the six tests.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run every mutation check.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in the_diff_rows_are_styled_by_their_prefix the_summary_counts_added_and_removed_lines a_long_diff_is_clipped_at_80_rows_with_a_ctrl_o_footer the_full_view_is_uncapped a_short_diff_has_no_footer the_panel_offers_ctrl_o_only_with_a_diff; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `grep -c 'commit_styled' src/cli/commands/stream_prompts_approval.rs` prints at least `1`.
3. `grep -c 'run_transcript_viewer' src/cli/commands/stream_prompts_approval.rs src/cli/commands/stream_prompts.rs | grep -v ':0' | wc -l` prints `1`.
4. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- The new module `src/cli/diff.rs`.
- No new dependency: `ratatui` and `similar` are already in `Cargo.toml`.
- No IPC change.

## Out of scope

- Recomputing the diff on the client, or sending old and new contents in the frame.
- A Ctrl+O hint on the answer line (the footer row names the key).
- Docs (08).

## Update Log

### Update — 2026-12-19 11:30 (started)

Work begun: `src/cli/diff.rs` rendering from the frame's unified-diff text,
the panel diff commit, and the Ctrl+O viewer flow.

### Update — 2026-12-19 12:10 (end-to-end verification)

**Acceptance criteria (each run once, from `bash -c`):**

- AC1 (all six named tests exist):
  ```
  $ for t in the_diff_rows_are_styled_by_their_prefix the_summary_counts_added_and_removed_lines a_long_diff_is_clipped_at_80_rows_with_a_ctrl_o_footer the_full_view_is_uncapped a_short_diff_has_no_footer the_panel_offers_ctrl_o_only_with_a_diff; do grep -rqE "fn $t\b" src || echo "missing: $t"; done
  (no output)
  ```
- AC2 (`commit_styled` in the panel flow): `AC2: 1`
- AC3 (`run_transcript_viewer` in exactly one of the two files): `AC3: 1`
- AC4 (preservation — no non-ok `test result` line in the full suite):
  `grep 'test result' | grep -vc 'ok\.'` → `0`; full suite all `ok.`.

**Mutation checks (each run once under `timeout 180`, restored from a copy
afterwards, restore confirmed with `cmp`):**

1. `+` rows lose green → `the_diff_rows_are_styled_by_their_prefix ... FAILED`
   (`test result: FAILED. 0 passed; 1 failed`)
2. summary counts the `+++` header → `the_summary_counts_added_and_removed_lines ... FAILED`
   (`test result: FAILED. 0 passed; 1 failed`)
3. `DIFF_ROW_CAP` becomes 81 → `a_long_diff_is_clipped_at_80_rows_with_a_ctrl_o_footer ... FAILED`
   (`test result: FAILED. 0 passed; 1 failed`)
4. `full` cut at the cap → `the_full_view_is_uncapped ... FAILED`
   (`test result: FAILED. 0 passed; 1 failed`)
5. `panel_view` accepts an empty diff → `the_panel_offers_ctrl_o_only_with_a_diff ... FAILED`
   (`test result: FAILED. 0 passed; 1 failed`)

**DoD commands:** `cargo fmt --all -- --check` clean; `cargo build` zero new
warnings; `cargo clippy --all-targets --all-features -- -D warnings` clean;
`cargo test` — every `test result:` line `ok.`.

**Test change noted per the spec:** the panel-body test in
`stream_prompts_approval.rs` no longer asserts the body contains
`--- a/src/main.rs` / `+++ b/src/main.rs`; it asserts the body does **not**
contain them and that `panel_view`'s rows do. No other test deleted.
