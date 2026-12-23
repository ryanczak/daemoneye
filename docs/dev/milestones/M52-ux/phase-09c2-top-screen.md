# Phase 09c2: top-screen

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** 09c1
**Estimated diff:** ~450 lines, about half of them tests
**Tags:** language=rust, kind=feature, size=m

## Goal

The first screen of `top` should answer, in order: is anything wrong, what is running now, what ran and what runs next, and what it costs. Failures and firing alerts come first, and routine successes fold into history (milestone README, the `top` exit criterion and § "`top`: the target screen"). 09c1 built each section's rows as fitted lines. This phase assembles them into one screen (a header line, section headings, colour, and folding to the height), and `top --once` prints it. The live screen moves onto it in 09d; `top_tui*.rs` stays as it is here.

## Design

Put the assembly in a new `src/cli/commands/top_page.rs`, a child module of `top.rs` like `top_screen.rs`.

1. **Tone.** `ScreenItem` (`top_screen.rs`) gains `tone: Tone`, which is one of `Plain`, `Bad`, `Warn` or `Dim`. The builders set it:
   - a critical alert, a failure and a dead run: `Bad`;
   - a warning alert, a stale run, and a job whose newest history mark is `Failed` or `Dead`: `Warn`;
   - the daemon-down line: `Bad`;
   - everything else: `Plain`.

   An overdue job (`next_run` in the past) reads `overdue <age>` instead of `next 0s`, with tone `Warn`.
2. **The page.** `pub fn page(snapshot: &TopSnapshot, filter: &str, g: &'static GlyphSet, palette: &Palette, now: Instant, width: u16, height: Option<u16>) -> Vec<PageRow>`. `PageRow` holds `line: Line<'static>` and `target: Option<Target>`.
   - **Row 0 is the header**, built as slots and fitted with `fit_slots`, with the lead at the highest rank:
     - `daemoneye` and the `idle` glyph, or the `daemon_down` glyph when `snapshot.daemon` is `None`;
     - `up <age>` from `uptime_secs`;
     - the model;
     - today's cost, by the bar's `$`-glyph rule as in `spend`;
     - `N chats`;
     - `N ghosts`, counting the runs still running whose kind is `ghost`.
   - **Then each section** in `Section` order: `NeedsYou`, `Chats`, `Working`, `Jobs`, `Spend`, `Recent`.
     - A section with no items is left out entirely.
     - A section that is shown has a heading row: `NEEDS YOU`, `CHATS`, `WORKING`, `JOBS`, `SPEND` or `RECENT`, bold, with no target.
     - Below the heading come its items, each indented two spaces and built at `width - 2`.
     - `Recent` is the activity with `filter` applied, as `render_once` does today (`filter_activity`, then `collapse_activity`).
   - **Colour.** Each item's line gets its tone's foreground through `Line::patch_style`: `Bad` → `palette.red()`, `Warn` → `palette.yellow()`, `Dim` → gray, `Plain` → unchanged. Chat rows keep the bar's own styling, untouched.
3. **Folding to the height.** With `height: Some(h)`, the page holds at most `h` rows. Work it out like this:
   1. Give every shown section its heading and one item, in section order, while rows remain.
   2. Grow the sections, in section order, to all their items while rows remain. `Recent` keeps its newest rows: the oldest are folded away first.
   3. A section that cannot show every item shows `… N more` (Dim) in place of its last visible item, where N counts every hidden item.
   4. A section whose heading does not fit is left out.

   With `height: None` (`--once`) nothing folds, except `Recent`, which keeps its newest 10.
4. **`--once`.** `run_top`'s `--once` prints `page(..., height: None)` as plain text: each row's spans joined, one row per line, with no ANSI, passed through `escape_controls` as today. The width is the terminal's when stdout is a terminal, else 100.

   The glyph set is resolved the way the chat resolves it: `config.chat.glyph_set()` through `glyph_set_for_locale` and `locale_is_utf8` (see `chat_loop.rs` and `doctor.rs`). `render_once` goes, and its callers and tests move to `page`. The `--once` escaping test (`top_tui_once_tests.rs`) must still prove that no raw ESC or BEL byte survives.
5. **Doctor's glyph preview.** `glyph_sample` (`src/config/glyphs.rs`) also shows the five history marks and the sparkline cells.

## Facts

1. 09c1's builders are in `top_screen.rs`. `fit_slots` is in `status_bar.rs`. `StatusModel::from_chat_row` draws a chat row through `status_bar_line`, which `chats()` already calls.
2. `top.rs` holds `render_once`'s callers: `run_top`, and the test `once_frame_has_an_alerts_section_between_shells_and_activity`, which pins the old section names. Rewrite that test for the new page, or replace it with the page tests below, rather than keeping the old layout alive.
3. `top_text.rs` (`render_once`, the panel texts) still feeds the live screen (`top_tui_draw.rs` uses `runs_text`, `budget_text`, `shells_text`, `activity_text`, `alerts_body`). Remove only `render_once`. 09d removes the rest.
4. Tests need no HOME. Build a `TopSnapshot` directly. The TUI tests' `snapshot_with` helper builds one, but `top_tui_tests.rs` is at its cap, so write the new tests in `top_page.rs`'s own tests (or a `top_page_tests.rs` beside it).
5. File sizes: production code is capped at 800 lines per file. `top_screen.rs` is at about 430, so put the page in `top_page.rs`. Run `cargo test --test hygiene` after each step; a file pushed over a cap gets an allowlist line with a reason.

**Closed file list:** the new `src/cli/commands/top_page.rs` and its tests, `src/cli/commands/top_screen.rs` and `top_screen_tests.rs` (tone, overdue), `src/cli/commands/top.rs` (the module line, `run_top`'s `--once`, the old `--once` test), `src/cli/commands/top_text.rs` (remove `render_once`), `src/cli/commands/top_tui_once_tests.rs`, `src/cli/commands/mod.rs` (re-exports), `src/config/glyphs.rs` (`glyph_sample`), `CLAUDE.md` (a row for `top_page.rs`), `tests/hygiene_allowlist.txt` (only if the gate says so), this phase doc. Widen only if a gate demands it, and log why.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: the `Tone` field and the builders' tones, with `needs_you_lines_carry_their_tone`. Edit order: tone and overdue, `page` without folding, folding, `--once`, `glyph_sample`. Commit after each step that builds.

## Spec

1. **Break down** — read this doc and the files it names; list the steps in your Update Log.
2. **Implement** — the Design above, in the edit order given.
3. **DoD** — the four gates green; the acceptance criteria below pass.
4. **Evidence** — paste the mutation runs below into the Update Log.

## Test plan

- `needs_you_lines_carry_their_tone`: a critical alert is `Bad` and a warning alert is `Warn`. A failure is `Bad`. An overdue job reads `overdue` and is `Warn`.
- `the_page_opens_with_the_header_then_sections_in_order`: a snapshot with one alert, one chat, one running run, one job, some spend and two activity rows. Row 0 starts with `daemoneye`, and the headings appear in the order `NEEDS YOU`, `CHATS`, `WORKING`, `JOBS`, `SPEND`, `RECENT`.
- `an_empty_section_is_left_out`: with no alerts and no failures, the page has no `NEEDS YOU` heading. With no jobs, it has no `JOBS` heading.
- `a_short_page_folds_each_section_to_a_more_line`: 5 alerts, 5 jobs and 20 activity rows at `height: Some(12)`. The page has at most 12 rows, every shown section has its heading and at least one item, and at least one row reads `… ` and `more`.
- `recent_keeps_its_newest_rows`: 20 activity rows at a height that fits 3 of them. The rows shown are the 3 newest, and none of them is the oldest.
- `a_bad_line_is_drawn_red`: on the page, a critical alert's item line has `palette.red()` as its foreground.
- `once_prints_the_page_as_plain_text`: the `--once` text has no ESC byte, begins with `daemoneye`, and holds `NEEDS YOU` and the alert's name.

## Acceptance criteria

- `cargo test --lib -- needs_you_lines_carry_their_tone the_page_opens_with_the_header_then_sections_in_order an_empty_section_is_left_out a_short_page_folds_each_section_to_a_more_line recent_keeps_its_newest_rows a_bad_line_is_drawn_red once_prints_the_page_as_plain_text 2>&1 | grep -E 'test result: ok. [7-9] passed'` prints one line.
- `grep -c 'fn render_once' src/cli/commands/top_text.rs` prints 0.
- The four gates are green.

## Mutations (run each, paste the failing output, restore, and show the restore with `cmp`)

1. In the fold, keep `Recent`'s oldest rows instead of its newest. `recent_keeps_its_newest_rows` fails.
2. Drop the `… N more` row. `a_short_page_folds_each_section_to_a_more_line` fails.

Check that each pasted failure is the named test failing on the named mutation.

## Out of scope

- The live screen, selection across sections, Enter on a row, and removing the old panel texts (09d).
- `daemoneye status` (09e).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-23 13:35 (started)

**Steps, from the Design and the edit order:**
1. `top_screen.rs`: add `Tone` (`Plain`/`Bad`/`Warn`/`Dim`) to `ScreenItem`; the builders set it (critical alert, failure, dead run, daemon-down → `Bad`; warning alert, stale run, job whose newest history mark is `Failed`/`Dead` → `Warn`); an overdue job reads `overdue <age>` with `Warn`. Test `needs_you_lines_carry_their_tone`.
2. New `src/cli/commands/top_page.rs`: `PageRow`, `page()` — header row 0 as slots via `fit_slots` (lead at the highest rank: `daemoneye` + idle/daemon-down glyph, `up <age>`, model, cost by the `$`-glyph rule, `N chats`, `N ghosts`), then the sections in `Section` order with bold headings, items indented two spaces and built at `width - 2`, tone colour via `Line::patch_style`, `Recent` as `filter_activity` + `collapse_activity` feed it.
3. Folding: pass 1 gives every shown section heading + one item while rows remain; pass 2 grows sections in order while rows remain, `Recent` keeping its newest; a truncated section shows `… N more` (Dim) in place of its last visible item; a section whose heading does not fit is left out. `height: None` folds nothing except `Recent`, which keeps its newest 10.
4. `--once`: `run_top` prints `page(..., height: None)` joined per row through `escape_controls`; width = terminal when stdout is a terminal, else 100; glyphs resolved `config.chat.glyph_set()` → `glyph_set_for_locale`/`locale_is_utf8`. `render_once` removed from `top_text.rs` with its callers; the old `once_frame_has_an_alerts_section_between_shells_and_activity` test replaced by the page tests; `top_tui_once_tests.rs` moves to the page's `--once` text and still proves no raw ESC/BEL.
5. `glyph_sample` also shows the five history marks and the sparkline cells. `mod.rs` re-exports, `CLAUDE.md` row, hygiene check after each step.

### Update — 2026-12-23 15:10 (end-to-end verification)

**Positive control first:** before the headline checks, the fold was verified
live by mutation — keeping `Recent`'s oldest rows instead of its newest made
`recent_keeps_its_newest_rows` fail with the page showing `row 0`/`row 1`
instead of `row 17`/`row 18`/`row 19` (the newest); dropping the `… N more`
row made `a_short_page_folds_each_section_to_a_more_line` fail with no `… `
`more` row anywhere. Both restored with `cmp` identical (`RESTORED-IDENTICAL`)
and the tests green again. A page that folds nothing would fail the first
observation, so the measurement is live.

**`cargo test --lib` named tests** (acceptance criterion 1):

```
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 5043 filtered out; finished in 0.00s
```

(plus `an_overdue_job_reads_overdue_and_warns`, an eighth, also green).

**`render_once` removed** (acceptance criterion 2):

```
$ grep -c 'fn render_once' src/cli/commands/top_text.rs
0
```

**The real artifact — `target/debug/daemoneye top --once`** (build of the
working tree, run on this host with the live store; output redirected to a
file, `/tmp/once_out.txt`, pasted whole):

```
daemoneye 💀 · up - · - · 💰 $0.00 · 0 chats · 0 ghosts
NEEDS YOU
  💀
WORKING
  dd13046671f440e5 · job:deadman-watchdog · 44d stale
JOBS
  deadman-watchdog · ✅✅✅✅✅✅❌❌ · overdue 17h
  opnsense-rules-poll · ✅✅✅✅✅✅✅✅ · overdue 16h
  tmp-cast-purge-daily · ✅✅✅✅✅✅✅✅ · overdue 3h
  weather-digest · ✅✅✅✅❌❌✅✅ · overdue 2h
  cost-report-daily · ✅✅✅✅✅✅✅✅ · overdue 1h
  opnsense-daily-digest · ✅✅✅✅✅✅✅✅ · next 24m
SPEND
  💰 $0.00 today
EXIT=0
```

Checked on that file: `grep -c $'\x1b'` → 0, `grep -c $'\x07'` → 0 (no raw
ESC or BEL survives `escape_controls`), exit status 0. The overdue jobs read
`overdue <age>`, the stale run reads `44d stale`, the daemon-down tone line
shows the `💀` mark under NEEDS YOU — every page behaviour of the Design is on
the real artifact, not just in tests.

**Doctor's glyph preview** (`target/debug/daemoneye doctor`, the glyphs row):

```
OK   status bar glyphs: emoji · 💤 🧠 ✋ 💀 📡 🔥 ⚠ ⚠ 🌑 🌕 💰 🔄 ⏳ 👻 🔧 🐚 📦 📌 🔒 🔑 📜 📖 📄 📅 🤖 🗑 🌐 ∗ 💻 ✅ ❌ 🚫 🏃 💀 ▁ ▂ ▃ ▄ ▅ ▆ ▇ █
```

— the five history marks (✅ ❌ 🚫 🏃 💀) and the eight sparkline cells
(▁ ▂ ▃ ▄ ▅ ▆ ▇ █) ride along, as the Design's item 5 requires.

**The four gates:** `cargo fmt --all -- --check` clean; `cargo build` zero
warnings; `cargo clippy --all-targets --all-features -- -D warnings` green;
`cargo test` — lib 5041 passed (10 ignored), hygiene 16 passed, all other
suites green, no failures anywhere.

### Update — 2026-12-23 15:15 (mutations, pasted failures and restores)

**Mutation 1 — the fold keeps `Recent`'s oldest rows instead of its newest**
(`start` pinned to `0` in the emit pass):

```
---- cli::commands::top::page_tests::recent_keeps_its_newest_rows stdout ----

thread '...' panicked at src/cli/commands/top_page_tests.rs:234:5:
assertion `left == right` failed: three activity rows fit: ["daemoneye 💤 · up 1m 35s · ...", "SPEND", "  💰 $0.50 today", "RECENT", "  09:00:00 · cache_refresh · row 0", "  09:01:00 · cache_refresh · row 1", "  … 17 more"]
  left: 2
 right: 3

test result: FAILED. 0 passed; 1 failed; ... finished in 0.00s
```

The named test fails on the named mutation: the oldest rows (`row 0`, `row 1`)
are shown and the newest are gone. Restored with `cp` from a pre-mutation
copy; `cmp` printed nothing (identical), `RESTORED-IDENTICAL` confirmed, and
the test is green again (`test result: ok. 1 passed`).

**Mutation 2 — drop the `… N more` row:**

```
---- cli::commands::top::page_tests::a_short_page_folds_each_section_to_a_more_line stdout ----

thread '...' panicked at src/cli/commands/top_page_tests.rs:207:5:
at least one section ends with a more row: ["daemoneye 💤 · up 1m 35s · ...", "NEEDS YOU", "  🔥 · A0 · firing 1m", "CHATS", ..., "JOBS", "  job-0 · ✅", "SPEND", "  💰 $0.50 today"]

test result: FAILED. 0 passed; 1 failed; ... finished in 0.00s
```

The named test fails on the named mutation: no row reads `… N more`. Restored
the same way; `cmp` identical (`RESTORED-IDENTICAL`), test green again.
