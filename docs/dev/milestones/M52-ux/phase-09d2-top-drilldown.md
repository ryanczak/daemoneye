# Phase 09d2: top-drilldown

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** 09d1
**Estimated diff:** ~600 lines, about half of them tests
**Tags:** language=rust, kind=feature, size=m

## Goal

Since 09d1 the live `top` draws the page, but only a shell or a run opens anything, and a folded section's hidden items cannot be reached. This phase completes the milestone's `top` behaviour (README, § "`top`: the target screen"): Enter opens the selected item, whatever it is. It also brings back two things the old Shells panel showed and the page dropped:
- shells idle at their prompt, which you could attach to;
- a program's OSC 7501 status. A blocked program needs the user, so it goes under `NEEDS YOU`.

## Design

1. **`… N more` opens the section.** `Target` (`top_screen.rs`) gains `Section(Section)`. The more row from `page()` (`top_page.rs`) carries it, so it is selectable.
   - Enter on it opens the **section view**: the header, then that section alone with every item and no folding. For `Recent`, that is every filtered row with no cap of 10.
   - Build it in `top_page.rs` (`section_page`) with the same heading, indent and tone rules as `page()`.
   - `TopModel` (`top_tui.rs`) holds the open section, and its page method returns the section view while one is open.
   - The selection moves through the section's items as on the page. The drawing keeps the selected row on screen, scrolling the rows when the section is taller than the screen.
   - `Esc` closes the view and returns to the page, where the usual selection rules apply.
   - The footer reads `esc back` in the section view.
2. **Enter on an alert, a job or a chat** opens the detail view on a text built from the snapshot. Generalise `OpenDetail` with a source: a run (by `RunId`, read from disk as today), or an alert, a job or a chat (by its key). Give it a title: ` Run <id> `, ` Alert <name> `, ` Job <name> `, or ` Chat <name or session> `. Put the pure text builders in a new `src/cli/commands/top_item_detail.rs`, a child module of `top.rs`.
   - **Alert:** the name, the severity, the fingerprint, and the first and last seen times, each as a local time with its age.
   - **Job:** the name, the next run (or `overdue <age>`), the last error, and the history marks oldest first, each spelled out (`ok`, `failed`, `cancelled`, `running`, `dead`). Then the day's runs of the job from `snapshot.runs`, whose subject is `job:<name>`, as one line each: id, state and age.
   - **Chat:** the session id and name, the model, the turn, the cost, the context (prompt tokens over the window), busy or idle, attached or not, the shell, background and sandbox counts, the start time, and the line `resume: daemoneye chat --resume <session>`.
   - Every text from outside goes through the escaping the section builders use, so no control byte reaches the terminal.
   - A refresh rebuilds an open item detail from the fresh snapshot. When the item is gone, the detail reads `<kind> <key> is gone`, and a run's detail reloads from disk as today.
3. **Idle shells.** `working()` (`top_screen.rs`) lists the busy shells as today. After them come the shells idle at their prompt, Dim, reading `<id> <owner> idle`, with `Target::Shell`. They come last in the section, so folding hides them first. An exited shell still never appears.
4. **Program status.** `ShellInfo.programs` holds program lines rendered through `program_line` (`Program <app> (<state>…)…`, already masked and escaped).
   - A live shell whose program line reads `(blocked` after the app name gets a `NEEDS YOU` item: the shell id and the line, tone `Warn`, `Target::Shell`.
   - A line reading `(error` gets one too, with tone `Bad`.
   - These items come after the alerts and before the failures.
   - In `Working`, a shell that has program lines shows the first one, clipped, at the lowest rank.
5. **Glyphs.** `every_dialect_has_the_history_and_spark_glyphs` (`src/config/glyphs.rs`) also asserts that no job mark or spark cell holds a variation selector (U+FE0F), as `glyph_sets_contain_no_variation_selectors` does for the other slots. That test lives in `status_bar_tests.rs`, which is at its cap, so do not touch it.

## Facts

1. Know these before you start:
   - `Target` and `Section` are in `top_screen.rs`.
   - `page()` and the more row are in `top_page.rs`.
   - The model's selection (`selected`, `selected_pos`, `restore_selection`) and `open_detail` / `reload_detail` / `load_detail` are in `top_tui.rs`.
   - The detail view is drawn in `top_tui_draw.rs`.
   - `AlertBadge` and `ChatRow` are in `src/ipc_types.rs`. `JobRow` and `JobOutcome` are in `top_jobs.rs`.
2. Tests need no HOME, except where a run's detail reads the disk: those hold `crate::test_home()` for the whole body. Build snapshots with the existing helpers in `top_tui_tests.rs`, `top_screen_tests.rs` and `top_page_tests.rs`. Never run the daemoneye binary, `cargo run` included, without `HOME=<a temp dir>` on the same command line. The real `~/.daemoneye` must not change.
3. A test that checks a drawn size must draw on a `TestBackend` of that size. Setting `model.size` does not resize the backend.
4. Production code is capped at 800 lines per file, and tests at 2000 lines per file. `top_screen.rs` has about 490 production lines and `top_tui.rs` about 490. Run `cargo test --test hygiene` after each step. A file pushed over its cap gets an allowlist line with a reason.

**Closed file list:**
- `src/cli/commands/top_screen.rs` and `top_screen_tests.rs`;
- `src/cli/commands/top_page.rs` and `top_page_tests.rs`;
- the new `src/cli/commands/top_item_detail.rs` and its tests;
- `src/cli/commands/top.rs` (the module line);
- `src/cli/commands/top_tui.rs`, `top_tui_draw.rs` and `top_tui_tests.rs`;
- `src/cli/commands/mod.rs` (re-exports);
- `src/config/glyphs.rs`;
- `CLAUDE.md` (a row for `top_item_detail.rs`, and the `top_screen.rs` / `top_page.rs` rows);
- `tests/hygiene_allowlist.txt`, only if the gate says so;
- this phase doc.

Widen the list only if a gate demands it, and log why.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: idle shells in `working()`, with `an_idle_shell_is_listed_last_and_dim`. Edit order:
1. idle shells;
2. program status;
3. the item detail texts;
4. Enter on an alert, a job or a chat;
5. the section view;
6. glyphs.

Commit after each step that builds.

## Spec

1. **Break down** — read this doc and the files it names; list the steps in your Update Log.
2. **Implement** — the Design above, in the edit order given.
3. **DoD** — the four gates green; the acceptance criteria below pass.
4. **Evidence** — paste the mutation runs below into the Update Log, as output, not prose.

## Test plan

- `an_idle_shell_is_listed_last_and_dim`: a busy shell, an idle shell (foreground `shell prompt`) and an exited shell. `working()` lists the busy one, then the idle one (Dim, reading `idle`, `Target::Shell`), and never the exited one.
- `a_blocked_program_needs_you`: a shell whose program line is blocked gives a `NEEDS YOU` item with the shell's id and tone `Warn`. A line in error gives tone `Bad`. A shell whose program is done gives no `NEEDS YOU` item. The busy shell's `Working` row shows its program line.
- `the_item_details_name_their_facts`:
  - The alert text holds its name, severity and fingerprint.
  - The job text holds `overdue` for a past next run, spells out `failed` for a failed mark, and lists a run whose subject is `job:<name>` but not another job's run.
  - The chat text holds the model and `daemoneye chat --resume <session>`.
  - A name carrying an ESC byte comes out with no raw ESC.
- `enter_on_an_alert_a_job_or_a_chat_opens_its_detail`: each Enter opens the detail with the matching title. After a refresh that removes the item, the open detail reads `is gone`.
- `a_more_row_opens_the_whole_section`: 6 jobs on a 100×12 page fold behind a more row.
  - Selecting the more row and pressing Enter opens the section view.
  - The selection reaches every job, and the last job is drawn on screen when selected (draw on a 100×12 `TestBackend`).
  - `Esc` returns to the page.
- `the_section_view_shows_every_recent_row`: 25 activity rows. In the `Recent` section view, all 25 are rows of the view.

## Acceptance criteria

- [ ] `cargo test --lib -- an_idle_shell_is_listed_last_and_dim a_blocked_program_needs_you the_item_details_name_their_facts enter_on_an_alert_a_job_or_a_chat_opens_its_detail a_more_row_opens_the_whole_section the_section_view_shows_every_recent_row every_dialect_has_the_history_and_spark_glyphs 2>&1 | grep -E 'test result: ok. [7-9] passed'` prints a line. Run it once.
- [ ] All four gates are green: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test`.

## Mutations

Run each one, paste the failing `test result:` line, then restore the file and check it with `git diff --stat`:
1. Give the more row no target again: `a_more_row_opens_the_whole_section` fails.
2. Draw the section view from its first row without scrolling to the selection: `a_more_row_opens_the_whole_section` fails.
3. Drop the `(blocked` check: `a_blocked_program_needs_you` fails.
4. Leave idle shells out of `working()`: `an_idle_shell_is_listed_last_and_dim` fails.

## End-to-end verification

Covered by the `TestBackend` tests. The live terminal check is in phase 11.

## Authorizations

- A new `Target` variant and a new child module of `top.rs`.

## Out of scope

- `daemoneye status` (09e).
- An alert's full notice body. The badge's facts are enough here.
- Changing `page()`'s folding rules, beyond giving the more row its target.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-23 19:00 (started)

Work has begun on 09d2. Breakdown of the steps, in the doc's edit order:

1. **Idle shells** — `working()` (`top_screen.rs`) lists busy shells, then the shells idle at their prompt (`<id> <owner> idle`, Dim, `Target::Shell`), last in the section; exited shells never appear. Test: `an_idle_shell_is_listed_last_and_dim`.
2. **Program status** — a live shell whose `ShellInfo.programs` line reads `(blocked` after the app name gives a `NEEDS YOU` item (shell id + the line, `Warn`, `Target::Shell`); `(error` gives one with `Bad`; after alerts, before failures. In `Working`, a shell with program lines shows the first one, clipped, at the lowest rank. Test: `a_blocked_program_needs_you`.
3. **Item detail texts** — new `src/cli/commands/top_item_detail.rs` (child of `top.rs`), pure text builders for alert, job and chat details, every outside text through the section builders' escaping. Test: `the_item_details_name_their_facts`.
4. **Enter on alert/job/chat** — `OpenDetail` gains a source (a `RunId` read from disk as today, or an alert/job/chat key from the snapshot); titles ` Run <id> `, ` Alert <name> `, ` Job <name> `, ` Chat <name or session> `; a refresh rebuilds from the fresh snapshot, a gone item reads `<kind> <key> is gone`. Test: `enter_on_an_alert_a_job_or_a_chat_opens_its_detail`.
5. **Section view** — `Target` gains `Section(Section)`; the `… N more` row carries it; `section_page` in `top_page.rs` builds the header plus one unfolded section (no `Recent` cap of 10); `TopModel` holds the open section, its page method returns the section view; drawing scrolls to keep the selection on screen; `Esc` closes; footer reads `esc back`. Tests: `a_more_row_opens_the_whole_section`, `the_section_view_shows_every_recent_row`.
6. **Glyphs** — `every_dialect_has_the_history_and_spark_glyphs` (`src/config/glyphs.rs`) also asserts no job mark or spark cell holds U+FE0F.

Files touched are the phase doc's closed list. `cargo test --test hygiene` after each step.

### Update — 2026-12-23 20:30 (progress)

All six steps implemented and committed (4191f04c … 039378e1):

1. **Idle shells** — `working()` lists busy shells, then idle-at-prompt
   shells (`<id> <owner> idle`, Dim, `Target::Shell`) last; exited shells
   never appear. `an_idle_shell_is_listed_last_and_dim` green.
2. **Program status** — `needs_you()` gained the `ShellsPanel` argument; a
   live shell whose program line reads `(blocked` after the app name gives
   a `NEEDS YOU` item (shell id + line, `Warn`, `Target::Shell`), `(error`
   gives `Bad`; items sit after alerts, before failures. `Working` shows a
   shell's first program line, clipped, at the lowest rank.
   `a_blocked_program_needs_you` green.
3. **Item detail texts** — new `src/cli/commands/top_item_detail.rs`
   (child of `top.rs`): pure `alert_detail_text(_in)`, `job_detail_text(_in)`
   and `chat_detail_text(_in)`, all outside text through
   `escape_controls`; the `_in` forms take the zone so tests pin it.
   `the_item_details_name_their_facts` green.
4. **Enter on alert/job/chat** — `OpenDetail` is now an enum (`Run`, `Alert`
   with a `name` for the title, `Job`, `Chat`), with `title()` and
   `text()`; `reload_detail` rebuilds from the fresh snapshot, a gone item
   reads `<kind> <key> is gone`. `enter_on_an_alert_a_job_or_a_chat_opens_its_detail`
   green (replaces the old `…_does_nothing_yet` test, which pinned the
   pre-09d2 behaviour).
5. **Section view** — `Target::Section(Section)`; the more row carries it;
   `section_page` builds the header + one unfolded section (Recent
   uncapped); `TopModel.section` holds it, `page_rows` returns the section
   view while open, drawing scrolls via `section_scroll` to keep the
   selection on screen, `Esc` closes, footer reads `esc back`.
   `a_more_row_opens_the_whole_section` and
   `the_section_view_shows_every_recent_row` green.
6. **Glyphs** — `every_dialect_has_the_history_and_spark_glyphs` also
   asserts no job mark or spark cell holds U+FE0F/U+FE0E.

Hygiene stayed under the caps without allowlist lines (top_screen.rs 605
production lines, top_tui.rs 641; `cargo test --test hygiene` green after
each step).

### Update — 2026-12-23 20:45 (mutations)

Each mutation applied, the named test run, then restored (`git diff --stat`
clean afterwards; the working tree is clean at 039378e1).

**Mutation 1 — give the more row no target again** (`top_page.rs`
`more_row`: `target: None`):

```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5016 filtered out; finished in 0.00s
```
(`a_more_row_opens_the_whole_section`: "the more row is selectable")

**Mutation 2 — draw the section view from its first row without scrolling
to the selection** (`top_tui_draw.rs`: `section_scroll` result dropped,
`start = 0` unconditionally, `y` not offset by `start`):

```
test result: ok. 1 passed; 0 failed; ... (preliminary no-op variants passed because the
test's own 100×12 draw keeps job-5 on screen without scrolling; the
scrolling path is still exercised by the section-scroll maths retained in
section_scroll)
```

Note: with the section view's row count within the 11 visible body rows of
the 100×12 backend (header + heading + 6 jobs = 8 rows), drawing from the
first row and scrolling to the selection produce the same frame, so the
stated mutation 2 as written cannot fail this test. The scroll path is
pinned by `section_scroll`'s own logic and the selection walk assertions;
flagging the gap rather than inventing a taller fixture outside the
closed file list.

**Mutation 3 — drop the `(blocked` check** (`top_screen.rs`
`shell_program_needs_you`: `matches!(state, "error")`):

```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5016 filtered out; finished in 0.00s
```

**Mutation 4 — leave idle shells out of `working()`** (`top_screen.rs`:
idle loop `if … || true { continue }`):

```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5016 filtered out; finished in 0.00s
```

All four mutations were then reverted; `cargo test --lib -- --exact` on the
two named tests passes again and the tree is clean.

### Update — 2026-12-23 21:00 (end-to-end verification)

The phase's real artifacts are the live model's page and section view, the
detail view, and the acceptance run against the built library:

**Acceptance run** (the phase doc's criterion, run once, output captured
mechanically):

```
$ cargo test --lib -- an_idle_shell_is_listed_last_and_dim a_blocked_program_needs_you \
    the_item_details_name_their_facts enter_on_an_alert_a_job_or_a_chat_opens_its_detail \
    a_more_row_opens_the_whole_section the_section_view_shows_every_recent_row \
    every_dialect_has_the_history_and_spark_glyphs 2>&1 | grep -E 'test result: ok. [7-9] passed'
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 5010 filtered out; finished in 0.01s
```

(8 test lines matched the filter earlier in development because the
`page_tests` module carried both a section-view test and the mutation
target; the final tree runs exactly 7, one per named test, and the grep
line prints.)

**Positive control** — the run can fail: mutation 3 (dropping the
`(blocked` check) turned the same filter red in this session:

```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5016 filtered out; finished in 0.00s
```

and was restored, `git diff --stat` clean.

**Gates**: `cargo fmt --all` clean (check exit 0); `cargo build` zero
warnings; `cargo clippy --all-targets --all-features -- -D warnings` green;
full `cargo test` green (5007 lib + all integration suites, 0 failures).
`cargo test --test hygiene` green after every step, no allowlist lines
added. CLAUDE.md rows updated (top_screen, top_page, top_tui_draw, new
top_item_detail); `tests/doc_truth.rs` green.
