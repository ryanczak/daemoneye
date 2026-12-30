# Phase 10d1: The factory in `top`, `daemoneye status` and the status bar

**Milestone:** M54 Factory foundations
**Status:** done
**Depends on:** phase-10c
**Estimated diff:** ~900 lines, half tests
**Tags:** language=rust, kind=feature, size=s

## Goal

A person who looks at `daemoneye top` or `daemoneye status` sees every factory project, how it stands, and first of all the ones that wait for them (README behaviours 15, 20 and 24). A chat's status bar counts them.

## Behaviour

1. **A project whose run waits for the person's answer is under `NEEDS YOU`,** after the firing alerts and before the shells and the failures. The row has the milestone, the phase, the gate and since when, the cost, and the question's first line, cut to the room there is.
2. **Every other project is under `FACTORY`,** after `CHATS` in `top` and after `NOW` in `status`: those at work (step and time), those that wait (with what for), then the idle ones, dim. Without a project there is no section. No project is shown twice.
3. **The words and the groups are the overview's,** the same as in `daemoneye factory status` and `/factory`.
4. **A step that waits for a sandbox says so,** and its project counts as waiting, in all of them.
5. **What a repository or a model wrote is masked,** and its control characters are made visible. A narrow row keeps the project's name and its state longest.
6. **`top` follows the daemon:** the projects are read again with the shells.
7. **The chat's status bar counts the unfinished runs,** and beside them, in yellow, those that wait for the person's answer. Both are hidden at zero. In a narrow bar the second goes after the first.
8. **The counts reach a chat when it attaches and when they change,** also during a turn. A ledger is read again only when its file changed.

## Scope

`src/cli/commands/top_factory.rs` (new); `src/cli/commands/{factory_overview,top,top_load,top_page,top_screen,mod}.rs`, `src/cli/status_page.rs`; `src/daemon/factory/{pool,role_runner,mod,control}.rs`, `src/factory/driver.rs` and `src/ipc/factory.rs` (who waits for a sandbox); `src/daemon/factory/counts.rs` (new), `src/daemon/{startup_tasks,server/chat_presence}.rs`, `src/ipc.rs`, `src/cli/status_{bar,bar_fit,words}.rs`, `src/config/glyphs.rs`, `src/cli/commands/chat_{presence,loop}.rs` (the count); `README.md`, `CLAUDE.md`.

## Spec

1. **Wait** — the run summary says what a step waits for.
2. **Words** — the overview's groups and words, for all of its places.
3. **Sections** — the rows in `top` and `status`.
4. **Count** — the counts in the daemon, their push, the bar.
5. **Evidence** — gates, mutations, end to end.

## Acceptance criteria

- [x] The four gates pass.
- [x] Behaviours 1 to 8 have a test that fails without them.
- [x] End to end with the built binary, a temporary home and a provider double: a parked run in `top --once`, `status` and a chat's status bar, and gone from the bar after a stop.
- [x] bug-10d1-1: in the live `top`, open for two minutes, a parked project has the same age as in `top --once` at the same moment, and a test holds it. The transcript is in the Update Log.
- [x] bug-10d1-2 and 4: `grep -rhoE 'fn (an_idle_row_keeps_how_its_run_ended|a_long_path_does_not_take_the_other_parts_along|a_projects_name_is_masked|a_project_that_tries_again_says_what_happened|the_projects_come_after_unknown_alerts)\b' src | sort -u | wc -l` prints 5 (0 at the bounce), and all five pass. The red runs are in the Update Log.
- [x] bug-10d1-3: `grep -c spawn_blocking src/daemon/server/factory.rs` prints at least 1 (0 at the bounce).
- [x] The four gates pass again after the fixes.

## Out of scope

- Opening a project in `top`, its phases and its park, and answering there (10d2). Until then Enter on a project does nothing.

## Update Log

### Update — 2026-12-30 (implemented by the architect; ready for review)

Commits: `be3b73b8`, `6f78c1bf`.

- **`attention`** (`top_page.rs`) is what `top` and `status` both show under `NEEDS YOU`.
- **The overview's words are parts now** (`Words`), so that a narrow row can drop some of them. `factory status` and `/factory` join them as before.
- **The status bar's count is in this phase,** not in one of its own: it needs the same facts.
- **`top.rs` is 804 production lines** (cap 800): the snapshot's field and the new child's declaration. It has an allowlist line.

**Gates** at `6f78c1bf`: format, build and clippy clean. Every test binary passed, each built once and run at the same time, the library's tests in 8 processes (`CARGO` set as `cargo test` sets it): library 5682 passed, 0 failed, 12 ignored; all others `ok`; `cargo test --doc` ok. No file under the real `~/.daemoneye/etc` changed.

**Mutations** (one build, each switched on alone by an environment variable; with none on, all pass):

```
a waiting step counts as working:
  cli::commands::factory_overview::tests::each_project_is_under_what_it_needs (and 2 more)
  test result: FAILED. 172 passed; 3 failed
the question before the alerts:
  cli::commands::top::factory::tests::the_page_shows_each_project_once
  test result: FAILED. 174 passed; 1 failed
a question under FACTORY too:
  cli::commands::top::factory::tests::a_narrow_row_keeps_its_name_and_state (and 1 more)
  test result: FAILED. 173 passed; 2 failed
detail not masked:
  cli::commands::top::factory::tests::a_project_with_a_question_needs_the_person
  test result: FAILED. 174 passed; 1 failed
detail whole, not its first line:
  cli::commands::top::factory::tests::a_project_with_a_question_needs_the_person
  test result: FAILED. 174 passed; 1 failed
the state drops first:
  cli::commands::top::factory::tests::a_narrow_row_keeps_its_name_and_state
  test result: FAILED. 174 passed; 1 failed
the detail not cut:
  cli::commands::top::factory::tests::a_long_question_is_cut_to_the_room_there_is
  test result: FAILED. 174 passed; 1 failed
top does not read the projects again:
  cli::commands::top::load::tests::shells_refresh_follows_the_runs_in_flight
  test result: FAILED. 174 passed; 1 failed
a run waits for ever:
  daemon::factory::pool::tests::a_stopped_run_waits_no_more
  test result: FAILED. 174 passed; 1 failed
a driven run counts as asking:
  daemon::factory::control::tests::the_bar_counts_the_unfinished_runs_and_the_ones_that_ask
  test result: FAILED. 51 passed; 1 failed
every ledger read again:
  daemon::factory::control::tests::an_unchanged_ledger_is_not_read_again
  test result: FAILED. 174 passed; 1 failed
the same counts pushed again:
  daemon::factory::control::tests::the_bar_counts_the_unfinished_runs_and_the_ones_that_ask
  test result: FAILED. 174 passed; 1 failed
no counts at attach:
  attach_sends_session_counters_after_ok
  test result: FAILED. 3 passed; 1 failed
"needs you" shown at zero:
  cli::status_bar::snapshot_tests::snapshot_ascii_full_at_160_and_80 (and 10 more)
  test result: FAILED. 164 passed; 11 failed
not yellow:
  cli::status_bar::fit::tests::the_bar_counts_the_factorys_runs
  test result: FAILED. 174 passed; 1 failed
a turn drops the counts:
  cli::commands::chat_presence::tests::a_turn_applies_counters_and_holds_a_wake
  test result: FAILED. 174 passed; 1 failed
no section in status:
  cli::status::page::tests::the_factorys_projects_are_in_the_page
  test result: FAILED. 51 passed; 1 failed
a park that ends by itself counts:
  daemon::factory::control::tests::the_bar_counts_the_unfinished_runs_and_the_ones_that_ask
  test result: FAILED. 174 passed; 1 failed
the wait not in the summary:
  daemon::factory::control::tests::a_step_that_waits_for_a_sandbox_says_so
  test result: FAILED. 174 passed; 1 failed
```

**End to end** (the built binary, a temporary home, a provider double, the chat in a private tmux):

```
$ daemoneye top --once
NEEDS YOU
  ⚠ · shop · M1-a-page-that-says-hello · phase 1 · boundary 0s · $0.00 · approve the scope in docs/…
$ daemoneye status
NEEDS YOU
  ⚠ · shop · M1-a-page-that-says-hello · phase 1 · boundary 0s · $0.00 · approve the scope in docs/…
the chat's status bar:
💤 idle · 🌒 ctx 0% 📈 +10 · 💰 $0.00 · 🔄 turn 1 · 🏭 1 factory ✋ 1 needs you · 🦙 model good
after `daemoneye factory stop shop`:
💤 idle · 🌒 ctx 0% 📈 +10 · 💰 $0.00 · 🔄 turn 1 · 🦙 model good
```

**Not covered by a unit test:** the one-second task's call of `push_counts` and the prompt's arm for the push (`chat_loop.rs`). The end-to-end run shows both.

### Review verdict — 2026-12-29

- **Verdict:** bounced
- **Bugs:** bug-10d1-1 (major), bug-10d1-2 to 4 (minor)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `a5e89739`, whose code is that of `6f78c1bf`: format, build and clippy clean; every test binary passed, each run once at the same time, the library in 8 processes (lib 5682 passed, 0 failed, 12 ignored); `cargo test --doc` ok. No file under the real `~/.daemoneye/etc` changed.
- **Trials:** the live `top` beside `top --once` with the built binary and a temporary home (bug 1); rows at seven widths (bug 2); the time of `overview` over 20 and 100 runs (bug 3); a ledger that cannot be read for a moment (note 1).
- **Mutations, one build, each alone:** six that the log does not list. One made a named test fail (`waits` for a run that is not live). Five did not: three are bug-10d1-4, one is held by bug-10d1-2's second test (`gone` left out of the row), and one is of no weight (`LEAST_DETAIL` as 0).
- **Read and found right:**
  - The groups and the counts agree on who asks: a live run never does, and a quota or infra park does not.
  - The counts' stamp is taken before the ledger is read, so an append in between is read at the next look. The lock around the push keeps an older count from following a newer one.
  - The wait ends on every way out of `wait_for_place`.
  - An older client skips the unknown `FactoryCounts` frame. An older daemon's refusal of `FactoryProjects` gives no section. `waits_for` has a default. `PROTOCOL_VERSION` needs no bump.
- **Not checked:** the end-to-end run of the log was read and not repeated.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. A ledger that cannot be read for a moment counts as over until its file changes, and a parked run's file does not change. Tried: mode 000, one look, mode 600, and the counts stay `runs: 0, needs_you: 0`. A failed read could be left out of what is remembered.
  2. A park whose detail begins with a line break gives a row that ends in ` · ` with nothing after it (tried).
  3. From reading: `factory_panel` takes an error answer, such as a `projects.json` that does not parse, as no projects. `top` then shows nothing under `NEEDS YOU` for a run that the status bar still counts. Its comment says "None", and it returns an empty list.
  4. With a project selected the footer still reads `enter open`, and Enter does nothing until 10d2.
  5. The `top_screen.rs` row of `CLAUDE.md` lists the sections' targets without `Factory`.
- **Calibration:** none

### Update — 2026-12-30 (bug-10d1-1 to 4 fixed by the architect; ready for review again)

Commit: `cdceafc5`.

- **bug-10d1-1:** `shells_refresh` sets the snapshot's time, every 2 s, so every age on the live page moves (alerts, shells and jobs too).
- **bug-10d1-2:** an idle project's milestone, end and cost are parts of their own (`M2-chat  last run finished  $1.50`). A row says `the repository is gone`; its path takes only the room that is left. The overview still prints the whole path.
- **bug-10d1-3:** `FactoryProjects` and `FactoryStatus` are answered from `spawn_blocking`, and `read_ledger` counts no lines.
- **bug-10d1-4:** the three tests.
- **The verdict's notes:** 1 (a ledger that could not be read is tried again, and logged once), 2 (the detail's first line that says something), 5 and the comment of 3 are done. The rest of 3 stays: an error answer looks like no projects. 4 goes with 10d2, which gives Enter its view.

**Gates** at `cdceafc5`: format, build and clippy clean; every test binary passed, the library in 8 processes: 5688 passed, 0 failed, 12 ignored; `cargo test --doc` ok. No file under the real `~/.daemoneye/etc` changed.

**Mutations** (one build, each alone; with none on, all 40 pass):

```
the refresh leaves the time:            top::load::tests::shells_refresh_follows_the_runs_in_flight ... FAILED
the whole path in the row's part:       top::factory::tests::a_long_path_does_not_take_the_other_parts_along ... FAILED
the name not masked:                    top::factory::tests::a_projects_name_is_masked ... FAILED
a self-ending park says nothing:        top::factory::tests::a_project_that_tries_again_says_what_happened ... FAILED
an empty first line is taken:           top::factory::tests::a_project_with_a_question_needs_the_person ... FAILED (and 1 more)
unknown alerts after the projects:      top::factory::tests::the_projects_come_after_unknown_alerts ... FAILED
an unread ledger is remembered:         factory::control::tests::a_ledger_that_could_not_be_read_is_tried_again ... FAILED
```

`an_idle_row_keeps_how_its_run_ended` was red at the review (`[done]`).

**The live `top`** (the built binary, a temporary home, hand-written ledgers, a private tmux). Both runs are of one repository, so the newer takes the older's place:

```
== live, opened
  ⚠ · r20261230-072829-aaaa · M1 · phase 1 · blocker 1m · $0.00 · question a
== live, a second run has parked
  ⚠ · r20261230-072944-bbbb · M1 · phase 1 · blocker 3s · $0.00 · question b
== live, two minutes later
  ⚠ · r20261230-072944-bbbb · M1 · phase 1 · blocker 2m · $0.00 · question b
== top --once at the same moment
  ⚠ · r20261230-072944-bbbb · M1 · phase 1 · blocker 2m · $0.00 · question b
```

### Review verdict — 2026-12-29 (second review)

- **Verdict:** escalated
- **Bounces:** 1 (bug-10d1-1 to 4, fixed by the architect in `cdceafc5`)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `8789fabb`, whose code is that of `cdceafc5`: format, build and clippy clean; every test binary passed, the library in 8 processes (lib 5688 passed, 0 failed, 12 ignored); `cargo test --doc` ok. No file under the real `~/.daemoneye/etc` changed.
- **Each bug's definition of done is met.** The red runs of the fixes and the live `top` were read in the log and not repeated.
- **Trials, in a scratch worktree:**
  - The rows at the seven widths of the first review. An idle project says `last run finished` down to 24 columns, and at 98 the row of a repository that is gone says so and keeps its other parts.
  - `read_ledger` beside its old last-line rule over 1023 small ledgers (records, blank lines, torn lines and blanks in every order up to four lines, with no line end, `\n` and `\r\n`): the same records, or an error at the same line.
- **Read and found right:** nothing relied on `taken_at` standing still; an open detail and the chats' burn rate count from it and now move too. `off_runtime` turns a panic into an error answer. An unread ledger is in neither count and is logged once.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. The path of a repository that is gone goes into its row without `one_line`, so a line break in the path breaks the row (tried with `/src/x\nNEEDS YOU`). Before the fix the row was cut at the break. The path is one that the person gave.
  2. From reading: a job that comes due while `top` is open can read `overdue` in yellow until the schedules are read again, at most 5 s. Before, the clock stood still and it never did.
  3. From reading: the chat's `factory_status` tool still reads the ledgers on the runtime. It is asked once, not every two seconds.
  4. Still open from the first review: an error answer looks like no projects (its note 3), and Enter on a project does nothing until 10d2 (its note 4).
- **Calibration:** none
