# Phase 10d1: The factory in `top`, `daemoneye status` and the status bar

**Milestone:** M54 Factory foundations
**Status:** review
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

- [ ] The four gates pass.
- [ ] Behaviours 1 to 8 have a test that fails without them.
- [ ] End to end with the built binary, a temporary home and a provider double: a parked run in `top --once`, `status` and a chat's status bar, and gone from the bar after a stop.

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
