# Phase 09c1: top-sections

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** 09b3
**Estimated diff:** ~450 lines, about half of them tests
**Tags:** language=rust, kind=feature, size=m

## Goal

`top` must show what the chat status bar shows, in the same style: the same glyph sets, lines that shrink to the space by dropping parts, and the bar's own code, not a second copy (milestone README, decision 5 and § "`top`: the target screen"). 09b1–09b3 gave `TopSnapshot` the data. This phase builds the screen's sections as pure functions that return fitted lines. It draws nothing new: 09c2 assembles the screen and moves `--once` onto it, and 09d moves the live screen.

## Design

1. **The bar's fitting, shared.** `src/cli/status_bar.rs` gains `pub(crate) fn fit_slots(slots: Vec<Vec<TwoFormPart>>, width: u16) -> Line<'static>`. It picks the separator the way `status_bar_line` does (`WIDE_SEP`, or `NARROW_SEP` below `NARROW_BELOW`), runs `drop_loop` and `join_slots`, and passes no grants segment. Make `TwoFormPart`, `two_form`, `one_form` and the `RANK_*` constants reachable from `crate::cli` (`pub(crate)`) so `top` builds parts with the bar's own constructors. Do not copy the fitting code.
2. **New glyph slots.** `GlyphSet` (`src/config/glyphs.rs`) gains five history marks, `job_ok`, `job_failed`, `job_cancelled`, `job_running` and `job_dead`, plus `spark: [&'static str; 8]`, the sparkline cells from lowest to highest. Set them in all three dialects. `EMOJI` and `SYMBOLS` use `▁▂▃▄▅▆▇█` for `spark`. `ASCII` uses only ASCII: `+ x - > !` for the marks and `_.-:=+*#` for `spark`. Pick single-cell marks where you can, so a history of 8 marks stays at most 16 cells wide.
3. **The sections.** Put them in a new `src/cli/commands/top_screen.rs`, a child module of `top.rs` like `top_jobs.rs`. Each builder is pure, takes the snapshot pieces it needs plus `&GlyphSet`, the clock and a width, and returns `Vec<ScreenItem>`. `ScreenItem` holds `section: Section`, `line: Line<'static>` (fitted to the width) and `target: Option<Target>`. 09d's Enter uses the target: `Target::{Alert(fingerprint), Run(id), Shell(id), Job(name), Chat(session)}`. `Section` is `NeedsYou, Chats, Working, Jobs, Spend, Recent`. Every line except a chat row is built as slots of `TwoFormPart`s and fitted with `fit_slots`. The lead part of a line, its name or id, gets the highest rank, so it is the last part to go.
   - `needs_you(alerts, failures, g, now_unix, width)`:
     - Each firing alert, worst first as the daemon orders them: its severity glyph (`alert_critical` / `alert_warning` / `alert_info` / `alert_unknown`), its name, and `firing <age>` from `first_seen_unix`. Use the bar's `age_str`. Target `Alert`.
     - Then each of today's failures: `job_failed` (or `job_dead` for a dead run), the subject, the outcome word, and the summary cut to one line, at the lowest rank. Target `Run`.
     - A daemon-down `AlertsPanel` gives one line with the `daemon_down` glyph and no target.
   - `chats(chats, g, palette, now, now_unix, width)`: one line per `ChatRow`, drawn by `status_bar_line(&StatusModel::from_chat_row(row, g, now, now_unix), now, palette, width)`. This is the bar's own drawing; do not build these from slots. Target `Chat`.
   - `working(runs, shells, g, now_unix, width)`:
     - The runs still running, `Liveness::Live` or `Stale`: the run id, `kind:subject` and the age. A stale run is marked. Target `Run`.
     - Then the shells running something: the shell id, the short owner (`short_owner`), what it runs, and its age. Find how `shells_text` and `ShellInfo.foreground` tell a shell at its prompt from one running a program. A shell at its prompt is left out, and so is an exited one. Target `Shell`.
     - Dead and finished runs never appear here.
   - `jobs(jobs, g, now, width)`: per `JobRow`, the name, its history as one string of marks oldest first (`Ok` → `job_ok`, and so on), and `next <age>` until `next_run`. A job with no next run shows its `last_error` cut to one line instead, at the lowest rank. Target `Job`.
   - `spend(spend, budget, g, width)`: one line. First the `cost` glyph and `$X.XX today`, with ` of $Y` when the budget has a cap. Then the sparkline: 24 cells, one per local hour, each picked from `g.spark` by its share of the busiest hour (the busiest gets the top cell, an empty hour the bottom one), with no sparkline when every hour is zero. Then up to three kinds, `chat $0.07`, largest first, at the lowest ranks. No target.
   - `recent(activity, width)`: the rows `collapse_activity` gives, oldest first, `time name summary`, with the summary at the lowest rank. No target.

## Facts

1. `status_bar_fit.rs` and `status_words.rs` are child modules of `status_bar.rs`; their items are `pub(super)` today. `StatusModel::from_chat_row(row, glyphs, now: Instant, now_unix: u64)` is in `src/cli/status_from_row.rs`. `Palette` is in `src/cli/palette.rs`; tests can use `Palette::for_depth(..)` with any depth.
2. A test reads a fitted line's text by joining its spans' content, and its width with `unicode_width`, as the status bar's tests do.
3. Glyph tests already exist (find them with `grep -rn "fn .*dialect\|fn .*glyph" src/config/glyphs.rs src/cli/status_bar*_tests.rs`). A test that checks every slot, such as for uniqueness or width, must still pass with the new slots, or be extended to cover them. `src/cli/status_bar_tests.rs` is at its allowlisted test-line count (2021) and may not grow, so put `every_dialect_has_the_history_and_spark_glyphs` in `glyphs.rs`'s own tests or in `top_screen`'s.
4. File sizes: `status_bar.rs` has about 50 production lines of headroom under the 800-line cap. Keep the new code in `top_screen.rs` and give `status_bar.rs` only `fit_slots` and the visibility changes. Run `cargo test --test hygiene` after each step. A file pushed over a cap gets an allowlist line in `tests/hygiene_allowlist.txt` with a one-line reason.
5. Tests need no HOME: every builder is pure. Build `ShellInfo`, `AlertBadge`, `ChatRow`, `TopRunRow`, `JobRow`, `FailureRow`, `SpendPanel` and `ActivityRow` values directly.

**Closed file list:**
- the new `src/cli/commands/top_screen.rs` and its tests (inline, or `top_screen_tests.rs` beside it);
- `src/cli/commands/top.rs`, only for the module line;
- `src/cli/status_bar.rs`, `src/cli/status_bar_fit.rs` and `src/cli/status_words.rs`, only for `fit_slots` and visibility;
- `src/config/glyphs.rs`;
- the glyph tests, if a slot check needs the new slots;
- `CLAUDE.md`, for a row naming `top_screen.rs` and the new glyph slots;
- `tests/hygiene_allowlist.txt`, only if the gate says so;
- this phase doc.

Widen only if a gate demands it, and log why.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: `fit_slots` in `status_bar.rs` and its test. Edit order: `fit_slots`, the glyph slots, then `top_screen.rs` section by section, each with its test. Commit after each step that builds.

## Spec

1. **Break down** — read this doc and the files it names; list the steps in your Update Log.
2. **Implement** — the Design above, in the edit order given.
3. **DoD** — the four gates green; the acceptance criteria below pass.
4. **Evidence** — paste the mutation runs below into the Update Log.

## Test plan

- `fit_slots_drops_the_lowest_rank_first`: three single-form parts with ranks 1, 5 and 9. At a width that holds only two of them, the rank-1 part is gone and the other two remain.
- `needs_you_lists_alerts_then_failures`: one critical alert and one hard-fail. The alert line comes first, starts with the critical glyph, names the alert and reads `firing`; its target is `Alert`. The failure line comes next with target `Run`. A daemon-down panel gives one line with no target.
- `working_shows_live_runs_and_busy_shells_only`: runs that are live, stale, dead and done, and shells that are running something, at a prompt and exited. Only the live run, the stale run and the busy shell appear, runs first.
- `a_jobs_line_shows_its_history_and_next_run`: a job with history `[Ok, Ok, Failed]` and a next run 2 minutes away reads, in the `SYMBOLS` set, its name, the marks `job_ok job_ok job_failed` together in order, and `next 2m`. A job with no next run shows its `last_error`.
- `spend_sparkline_scales_to_the_busiest_hour`: `by_hour` with 0.0 at hour 0, 0.5 at hour 1 and 1.0 at hour 2. Cell 2 is `spark[7]` and cell 0 is `spark[0]`. With every hour zero, the line holds no `spark` cell beyond the cost part.
- `section_lines_shrink_to_the_width`: build every section at width 120 and at width 30. No line is wider than its width, and the alert's name survives at 30.
- `every_dialect_has_the_history_and_spark_glyphs`: the five marks and the 8 spark cells are non-empty in all three dialects, and `ASCII`'s are all ASCII.

## Acceptance criteria

- `cargo test --lib -- fit_slots_drops_the_lowest_rank_first needs_you_lists_alerts_then_failures working_shows_live_runs_and_busy_shells_only a_jobs_line_shows_its_history_and_next_run spend_sparkline_scales_to_the_busiest_hour section_lines_shrink_to_the_width every_dialect_has_the_history_and_spark_glyphs 2>&1 | grep -E 'test result: ok. [7-9] passed'` prints one line. (Cargo takes several name filters after `--`.)
- `grep -c 'pub(crate) fn fit_slots' src/cli/status_bar.rs` prints 1.
- The four gates are green.

## Mutations (run each, paste the failing output, restore, and show the restore with `cmp`)

1. In `working`, keep dead runs. `working_shows_live_runs_and_busy_shells_only` fails.
2. In the sparkline, scale to a fixed 1.0 instead of the busiest hour. `spend_sparkline_scales_to_the_busiest_hour` fails. (Use a busiest hour other than 1.0 in the test, so this mutation can bite. Adjust the test's values if needed.)

## Out of scope

- The screen's assembly: section headings, the header line, folding to the height, and `--once` (09c2).
- The live screen, selection and Enter (09d).
- `daemoneye status` (09e).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-23 11:50 (started)

Work has begun on the phase's Spec: `fit_slots` in `status_bar.rs`, the new
glyph slots in `glyphs.rs`, then the section builders in `top_screen.rs`,
each with its tests and a commit per step that builds.

### Update — 2026-12-23 12:40 (mutations)

Mutation 1 — `working` keeps dead runs (the `Liveness::Live | Stale` filter
removed):

```
assertion `left == right` failed: runs first, then the one busy shell:
["live", "stale", "dead", "done", "s1"]
 left: ["live", "stale", "dead", "done", "s1"]
right: ["live", "stale", "s1"]
```

Restored (`cmp` clean against the pre-mutation copy).

Mutation 2 — the sparkline scales to a fixed value instead of the busiest
hour. The test's busiest hour is 1.0, which a fixed 1.0 cannot bite, so the
non-busiest hour was first moved to 0.5 (mutation bites: cell 1 draws
`▅` instead of `▃`) and then settled at 0.25, where the fixed-scale run
draws `▁▅█…` against the wanted `▁▃█…`:

```
cell 1 is a quarter, cell 0 empty: "$ today $0.77  of $5.00 · ▁▅█▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁ ·  chat $0.07"
```

Restored; the test keeps hour 1 at 0.25 so the mutation stays biteable.

### Update — 2026-12-23 12:45 (end-to-end verification)

The acceptance run against the real artifacts, captured mechanically:

```
$ cargo test --lib -- fit_slots_drops_the_lowest_rank_first needs_you_lists_alerts_then_failures working_shows_live_runs_and_busy_shells_only a_jobs_line_shows_its_history_and_next_run spend_sparkline_scales_to_the_busiest_hour section_lines_shrink_to_the_width every_dialect_has_the_history_and_spark_glyphs 2>&1 | grep -E 'test result: ok. [7-9] passed'
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 5037 filtered out; finished in 0.01s

$ grep -c 'pub(crate) fn fit_slots' src/cli/status_bar.rs
1
```

Positive control: both mutation runs above failed through the same test
binary before restoration, so the green run is live.

The four gates:

```
$ cargo fmt --all                      → clean
$ cargo build                          → Finished `dev` profile, no warnings
$ cargo clippy --all-targets --all-features -- -D warnings → clean
$ cargo test                           → 5216 passed, 0 failed (all suites)
```

`cargo test --test hygiene` passes with no new allowlist lines:
`top_screen.rs` is 474 production lines (under the 800 cap) and
`top_screen_tests.rs` 436 test lines (under 2000); `status_bar.rs` gained
only `fit_slots` and `gray`'s visibility.
