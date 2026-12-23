# Phase 09d1: top-live

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** 09c2
**Estimated diff:** ~700 lines, most of it removed panel code and rewritten tests
**Tags:** language=rust, kind=refactor, size=l

## Goal

The live `top` screen still draws the old panels: Runs, Budget, Shells, Alerts and Activity, with Tab cycling the focus. 09c2 built the new screen, `page()` in `top_page.rs`, and `top --once` prints it. This phase moves the live screen onto `page()` and deletes the old panels. Selection moves across the page's items by their `Target`. Enter on a shell attaches to it, and Enter on a run opens its detail (milestone README, § "`top`: the target screen"). The full-section view behind `… N more`, and Enter on an alert, a job or a chat, come in 09d2.

## Design

1. **The model** (`top_tui.rs`). `TopModel` loses the panel state:
   - `Panel` and `focus`;
   - `PanelHeights` and its per-panel heights;
   - `shells_top` and `shells_selected`;
   - `activity_top`, `tailing` and `activity_anchor`;
   - `follow` and the run index `selected`.

   It gains:
   - `selected: Option<Target>`: the selected item, kept by identity and not by index;
   - `size: Option<Rect>`: set by `after_refresh`;
   - `glyphs: &'static GlyphSet`: `EMOJI` in `TopModel::new`;
   - `palette: Palette`.

   `run_tui` sets the glyph set the way `--once` resolves it, and the palette from `Palette::from_env()`. Move `--once`'s glyph resolution into one shared function in `top.rs` that both call. One model method builds the page at the stored size: `page(&snapshot, &filter, glyphs, &palette, Instant::now(), width, Some(height - 1))`, where the last row is the footer. The selectable rows are the page rows whose `target` is `Some`.
2. **Selection.**
   - `Up`/`k` and `Down`/`j` move to the previous or next selectable row, skipping headings, the header and `… N more` rows. They stop at the ends and do not wrap.
   - `Home` and `End` go to the first and last selectable row. `PageUp` and `PageDown` act as `Home` and `End`, because the page always fits the screen.
   - The first frame selects the first selectable row.
   - After a refresh or a resize (`after_refresh`), the same `Target` keeps the selection when it is still on the page. When it is gone, including when folding hid it, the selection moves to the selectable row at the old position, clamped to the last one. With no selectable rows it is `None`.
3. **Enter.**
   - `Target::Shell(id)`: Enter or `a` requests the attach view, as today. `attach_candidate` returns the selected shell's id, and the attach view itself is unchanged.
   - `Target::Run(id)`: Enter opens the existing detail view through `open_detail`.
   - Any other target: nothing happens in this phase.

   `/` edits the filter, which applies to `Recent`. `q` and `Ctrl-C` quit. In the detail view, `Esc` goes back and the scroll keys scroll, as today.
4. **Drawing** (`top_tui_draw.rs`). The frame is the page rows, one per terminal row, from the top, with the selected row drawn reversed across its line. The last row is the footer, built like today's: `q quit · ↑↓ select · enter open · / filter`.
   - When a shell is selected, it reads `enter attach` instead of `enter open`.
   - Then come the attach note and the filter text, if any.
   - When the line does not fit, it drops hints from the left, never `q quit`.

   The detail view and the attach view draw as today. The detail view's height comes from the stored size: the full height minus the footer, inside its border.
5. **Detail liveness.** `detail_row` (`top_detail.rs`) takes the daemon's `in_flight` runs and passes them to `liveness`, in place of `None`. `load_detail` passes `self.snapshot.in_flight_runs.as_deref()`. A run the daemon no longer holds, with its log quiet past 10 s, then reads `Dead` in the detail too. `--run <id>` passes `None`, as the other no-daemon reads do.
6. **Remove the old panels.**
   - From `top_text.rs`: `runs_text`, `budget_text`, `budget_bar`, `BarLevel`, `activity_text`, `header_text`, `plan_layout`, `PanelRects`, `rect_or_area`, `alerts_body`, `alerts_lines`, `SHELLS_MAX_LINES`, `ALERTS_MAX_LINES`, `run_fades` and `shells_text`.
   - From `top_tui*.rs`: the panel drawing (`draw_panel`, `runs_window`, `window_text`, the Alerts panel, `panel_title*`, `shells_selected_line`), `layout_at`, `detail_rect`, `budget_lines`, `shells_lines`, `follow_target`, `hold_activity`, `filtered_activity`, the scroll helpers and `Panel`.
   - Remove their tests and re-exports with them. Keep `short_owner` and `format_age`, which are used elsewhere. Keep anything the compiler shows a remaining caller for.

## Facts

1. `page()`, `PageRow` and `once_text` are in `top_page.rs`. `Target` is in `top_screen.rs`. Its variants hold the alert's fingerprint, the run id, the shell id, the job name and the chat session id.
2. The attach tests in `top_tui_attach.rs` set `model.focus = Panel::Shells`. Rewrite them to select the shell's `Target`, and keep what each one proves. The same goes for the footer test, `top_attach_footer_names_enter_attach_and_the_open_error`.
3. `top_tui_tests.rs` is at 2012 lines, over the 2000-line test cap, with a line in `tests/hygiene_allowlist.txt`. Its panel tests (focus, scroll, tailing, follow, layout) go with the panels. When the file drops to 2000 lines or fewer, `cargo test --test hygiene` fails with "remove it". Delete that allowlist line then. Production code is capped at 800 lines per file. Run `cargo test --test hygiene` after each step.
4. Tests that open a run's detail read the turn log from disk. They hold `crate::test_home()` for the whole test body and write the log there, as the existing detail tests in `top_tui_tests.rs` do. Never run the daemoneye binary, `cargo run` included, without `HOME=<a temp dir>` on the same command line. The real `~/.daemoneye` must not change.
5. The `apply_disk` test (`top_tui_tests.rs`) asserts only on runs, budget, activity and spend. Seed it with one job and one failure too, and assert that both are copied.

**Closed file list:**
- `src/cli/commands/top_tui.rs`, `top_tui_draw.rs`, `top_tui_loop.rs`, `top_tui_attach.rs` and `top_tui_tests.rs`;
- `src/cli/commands/top_text.rs`, `top_detail.rs` and `top.rs` (the shared glyph function, `--run`'s `detail_row` call, and the tests of the removed texts);
- `src/cli/commands/top_load.rs` (only its tests of the removed texts) and `src/cli/commands/mod.rs` (re-exports);
- `CLAUDE.md`: the `top_tui_draw.rs` and `top_text.rs` rows;
- `tests/hygiene_allowlist.txt`;
- this phase doc.

Widen the list only if a gate demands it, and log why.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: give `detail_row` its `in_flight` argument, with `a_detail_row_uses_the_daemons_in_flight_runs`. Edit order:
1. detail liveness;
2. the model's new fields and selection, with the tests;
3. Enter;
4. drawing;
5. removing the old panels and their tests;
6. the allowlist.

Commit after each step that builds.

## Spec

1. **Break down** — read this doc and the files it names; list the steps in your Update Log.
2. **Implement** — the Design above, in the edit order given.
3. **DoD** — the four gates green; the acceptance criteria below pass.
4. **Evidence** — paste the mutation runs below into the Update Log.

## Test plan

- `a_detail_row_uses_the_daemons_in_flight_runs`: a running run's log is quiet past 10 s (set its mtime back). `detail_row` reads `Dead` with an `in_flight` list that does not name the run, and `Stale` with one that does.
- `down_and_up_move_the_selection_across_sections`: a snapshot with one alert, one running run, one shell and one job.
  - The first selection is the alert.
  - `Down` reaches the run, the shell and the job in page order, never a heading, and stops at the job.
  - `Up` comes back.
  - `Home` and `End` go to the first and last.
- `the_selection_follows_its_item_across_a_refresh`: with the shell selected, a refresh adds two alerts above it. The selection is still `Target::Shell` with the same id.
- `a_vanished_selection_lands_on_its_neighbour`: with the second of three jobs selected, a refresh removes it. The selection is the job now at the same position. With no selectable rows left, it is `None`.
- `enter_on_a_run_opens_its_detail`: with a turn log written under `test_home()`, selecting the run and pressing Enter opens its detail.
- `enter_on_a_shell_requests_the_attach`: Enter and `a` request the attach only while a shell is selected, never while a run is.
- `the_live_screen_draws_the_page`: drawn on a `TestBackend` of 100×30, row 0 starts with `daemoneye`, a `NEEDS YOU` heading is on screen, and the last row holds `q quit`.
- `the_selected_row_is_drawn_reversed`: the selected item's cells carry `Modifier::REVERSED`, and a heading's cells do not.

## Acceptance criteria

- [ ] `cargo test --lib -- a_detail_row_uses_the_daemons_in_flight_runs down_and_up_move_the_selection_across_sections the_selection_follows_its_item_across_a_refresh a_vanished_selection_lands_on_its_neighbour enter_on_a_run_opens_its_detail enter_on_a_shell_requests_the_attach the_live_screen_draws_the_page the_selected_row_is_drawn_reversed 2>&1 | grep -E 'test result: ok. [8-9] passed'` prints a line. Run it once.
- [ ] `grep -nE 'fn (runs_text|budget_text|budget_bar|activity_text|header_text|plan_layout|shells_text|alerts_body|run_fades)\b|enum Panel\b|struct PanelRects\b' src/cli/commands/*.rs | wc -l` prints `0`.
- [ ] `grep -c 'top_tui_tests.rs' tests/hygiene_allowlist.txt` prints `0`, or the file is still over 2000 test lines and the gate still passes with it.
- [ ] All four gates are green: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test`.

## Mutations

Run each one, paste the failing `test result:` line, then restore the file and check it with `git diff --stat`:
1. Keep the selection by index rather than by `Target` across a refresh: `the_selection_follows_its_item_across_a_refresh` fails.
2. Make Enter ignore `Target::Run`: `enter_on_a_run_opens_its_detail` fails.
3. Pass `None` to `liveness` in `detail_row` again: `a_detail_row_uses_the_daemons_in_flight_runs` fails.

## End-to-end verification

Covered by the `TestBackend` draw tests. The live terminal check is in phase 11.

## Authorizations

- Removing the old panel code and its tests, as listed above.
- Deleting the `top_tui_tests.rs` line from `tests/hygiene_allowlist.txt` when the gate asks.

## Out of scope

- `… N more` opening a full-section view, and Enter on an alert, a job or a chat (09d2).
- `daemoneye status` (09e).
- `page()`'s folding rules and the section builders. Change them only if a test here shows a bug, and log it.

## Update Log

### Update — 2026-12-23 16:20 (started)

Work begun on 09d1 top-live. Breakdown of the steps (edit order from the phase doc):

1. **Detail liveness** — `detail_row` (`top_detail.rs`) takes the daemon's `in_flight` runs and
   passes them to `liveness` in place of `None`; `load_detail` passes
   `snapshot.in_flight_runs.as_deref()`; `--run <id>` passes `None`. Test:
   `a_detail_row_uses_the_daemons_in_flight_runs`.
2. **The model's new fields and selection** — `TopModel` loses the panel state (`Panel`,
   `focus`, `PanelHeights` and heights, `shells_top`/`shells_selected`,
   `activity_top`/`tailing`/`activity_anchor`, `follow`, index `selected`) and gains
   `selected: Option<Target>`, `size: Option<Rect>`, `glyphs: &'static GlyphSet` and
   `palette: Palette`. One shared glyph-resolution function in `top.rs` for both `run_tui`
   and `--once`. `page()` built at the stored size. Selection by `Target` across refreshes,
   clamped to the selectable rows. Tests: `down_and_up_move_the_selection_across_sections`,
   `the_selection_follows_its_item_across_a_refresh`,
   `a_vanished_selection_lands_on_its_neighbour`.
3. **Enter** — `Target::Shell(id)` attaches (Enter or `a`, via `attach_candidate`);
   `Target::Run(id)` opens the detail through `open_detail`; other targets do nothing.
   Tests: `enter_on_a_run_opens_its_detail`, `enter_on_a_shell_requests_the_attach`.
4. **Drawing** — `top_tui_draw.rs` draws the page rows one per terminal row, the selected row
   reversed, footer on the last row (`q quit · ↑↓ select · enter open · / filter`, shell
   selected reads `enter attach`), then the attach note and filter, dropping hints from the
   left, never `q quit`. Tests: `the_live_screen_draws_the_page`,
   `the_selected_row_is_drawn_reversed`.
5. **Removing the old panels** — the named functions and structs leave `top_text.rs` and
   `top_tui*.rs` with their tests and re-exports; `short_owner` and `format_age` stay;
   `CLAUDE.md`'s two rows updated.
6. **The allowlist** — `top_tui_tests.rs`'s line leaves `tests/hygiene_allowlist.txt` when the
   file drops to 2000 test lines or fewer, with `cargo test --test hygiene` after each step.

<!-- entries appended below this line -->
