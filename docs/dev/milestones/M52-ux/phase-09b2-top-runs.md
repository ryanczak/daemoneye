# Phase 09b2: top-runs

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** 09b1
**Estimated diff:** ~350 lines, about half of them tests
**Tags:** language=rust, kind=feature, size=m

## Goal

Two `top` problems from the milestone README. Every refresh parses every run log under `var/log/runs/` (11,225 on the PE's machine, about half a second) and reads each one twice. And a run whose process is gone, such as a run from 2026-11-08 that never finished, shows as running forever. This phase keeps a run cache across refreshes, so a finished run is read once, and calls a running run dead when the daemon does not hold it. The Runs panel draws as today, with `dead` as a new liveness word; phase 09c redraws the screen.

## Design

- **Run cache** (a new `src/cli/commands/top_runs.rs`, a child module of `top.rs` like `top_load.rs`): `RunCache` keeps one entry per run log, keyed by file name: its mtime and length, its `RunSummary` and its `RunStarted` instant. `RunCache::refresh(&mut self, dir)` lists the directory, reading the metadata only.
  - A cached run that is finished is reused without reading the file: a finished log never changes.
  - A cached running run whose mtime and length are unchanged is reused.
  - Any other log is read **once**, and its kind, state, turns and start all come from that read (`summarize` in `src/daemon/run/list.rs` plus the start instant). Today's `load_runs` reads each log twice.
  - An entry whose file is gone is dropped.
  - The cache counts the files it reads (a plain counter field), so a test can assert that a second refresh with nothing changed reads none.
  - `refresh` returns every cached run, newest first, with its start and mtime. The Runs panel takes its 20 rows from that, as `load_runs` does now. Phase 09b3 reads per-job history from the same list.
- **Dead runs** (`Liveness` and `liveness` in `top.rs`): add `Liveness::Dead`, labelled `dead`. The rule takes the daemon's `in_flight_runs` from phase 09b1, an `Option<&[String]>` that is `None` when the daemon did not answer.
  - A running run is `Dead` when the daemon answered, its id is not in the list, and its log has not changed in the last 10 s. The 10 s grace covers a run whose log exists before its cancel handle is registered.
  - When the daemon did not answer, the old `Live` / `Stale` rule stands.
  - A finished run is `Done`.
  - Sort dead runs with the finished ones, not with the running ones (`sort_rows`).
- **Wiring:** the live loop (`run_tui` in `top_tui_loop.rs`) owns one `RunCache` for its lifetime, and both of its disk reads (the first `take_snapshot` and the fingerprint-driven `disk_panels`) go through it. `--once` builds a fresh cache. `fingerprint` is unchanged.

## Facts

1. `list_runs` is also used by `daemoneye run list` and `/runs`. Leave it and its callers alone; the cache is `top`'s.
2. `RunId::as_str()` is the run log's file stem and the string `in_flight_runs` carries.
3. Tests take `crate::test_home()` at most once each and hold it for the whole body. Write run logs with `append_turn_event` under it, as the `list.rs` tests do; never touch the real runs directory. A test that needs an older mtime sets it on the file (`std::fs::File::set_modified`), never sleeps.
4. File sizes: `src/cli/commands/top.rs` is 2184 lines with its inline tests, under both caps today. Put the new code in `top_runs.rs`, and check `cargo test --test hygiene` after each step. `top_load.rs` is 333 lines, and `top_tui_loop.rs` 288.

**Closed file list:** a new `src/cli/commands/top_runs.rs` (and its tests), `src/cli/commands/top.rs` (the `Liveness` rule and the module line only), `src/cli/commands/top_load.rs`, `src/cli/commands/top_tui_loop.rs`, `src/cli/commands/top_text.rs` and `top_tui_draw.rs` only if a `match` on `Liveness` needs the new arm, the existing `top` test files only where a call's signature changed, `CLAUDE.md` (a row for `top_runs.rs`), `tests/hygiene_allowlist.txt` (only if the gate says so), this phase doc. Widen only if a gate demands it, and log why.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: `Liveness::Dead` and the new `liveness` rule with its test. Edit order: the liveness rule, `RunCache` and its tests, then the wiring. Commit after each step that builds.

## Spec

1. **Break down** — read this doc and the files it names; list the steps in your Update Log.
2. **Implement** — the Design above, in the edit order given.
3. **DoD** — the four gates green; the acceptance criteria below pass.
4. **Evidence** — paste the mutation runs below into the Update Log.

## Tests (names are fixed)

- `a_running_run_the_daemon_does_not_hold_is_dead`: a running run whose id is missing from `Some(list)`, with a log 60 s old, is `Dead`. The same run inside the list is `Live` or `Stale` by the old rule. With `None`, it follows the old rule. With a log 2 s old and missing from the list, it is not `Dead`.
- `the_run_cache_reads_a_finished_run_once`: two logs, one finished and one running. The first refresh reads 2 files. A second refresh with nothing changed reads 0. After appending a turn to the running log, a third refresh reads 1, and its summary shows the new turn.
- `the_run_cache_drops_a_deleted_log`: after one log's file is removed, the next refresh no longer returns it.
- `dead_runs_sort_with_the_finished`: in `sort_rows`, a dead run comes after every live or stale running run.

## Acceptance criteria

- `cargo test --lib -- a_running_run_the_daemon_does_not_hold_is_dead the_run_cache_ dead_runs_sort_with_the_finished 2>&1 | grep -E 'test result: ok. [4-9] passed'` prints one line.
- `grep -c 'Dead' src/cli/commands/top.rs` is at least 2.
- The four gates are green.

## Mutations (run each, paste the failing output, restore, and show the restore with `cmp`)

1. In `RunCache::refresh`, read every file on every refresh. `the_run_cache_reads_a_finished_run_once` fails.
2. In `liveness`, drop the 10 s grace. `a_running_run_the_daemon_does_not_hold_is_dead` fails.

## Out of scope

The new screen (09c), jobs, failures and spend (09b3), and run log retention.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-23 08:35 (started)

Work on phase 09b2 (top-runs) has begun: the `Liveness::Dead` rule, the
`RunCache` in a new `top_runs.rs`, and the live-loop wiring.

### Update — 2026-12-23 10:12 (takeover)

The executor (GLM-5.3-Flash) committed the dead-run rule (e510e002) and the
`RunCache` (6c2a92c1). It then hard-failed with `VerifierFailurePersistent`
after 280 turns, leaving the live-loop wiring uncommitted. That code had a
syntax error, dropped two snapshot fields, ran the disk read without the
daemon's runs in flight, and used an `expect`. The architect discarded it
and wired the phase (a1cf1353):
- One `RunCache` for the live loop's life, filled by the first frame and
  locked only inside the blocking disk refresh. `--once` uses a fresh one.
- The shells tick fetches the chat rows and the runs in flight through
  `ShellFetcher::chats`, so a run started after `top` opened is not
  called dead.
- New test: `shells_refresh_follows_the_runs_in_flight`.

The Opus review asked for a fix (622a0691):
- **Wrong `Dead` (high).** The daemon's `in_flight_runs` named only runs
  with a cancel handle, so a `wait: false` command or a scheduled job drew
  as dead 10 s after its last write. Fix: `append_turn_event` now keeps the
  set of run logs open in the daemon (from `RunStarted` to
  `RunFinished`), and `TopState` lists that set with the cancel handles.
  Tests: `a_run_log_is_open_from_its_start_to_its_finish` and
  `top_state_counts_an_open_run_log_in_flight`.
- **Production `expect`.** The cache keeps each run's `RunId` instead.
- **Re-read logs.** A log with no `RunStarted` is remembered by its mtime
  and length, so it is not re-read on every refresh. Test:
  `the_run_cache_reads_a_log_without_a_start_once`.
- **Test gap.** The finished-run test now moves the finished log's mtime
  and asserts it is not read again.
- **Fading.** A dead run fades like a finished one.

Left as they are:
- The `chats()` default on `ShellFetcher`. Only the test fakes use it,
  and `top_tui_tests.rs` is at 1,999 test lines.
- The detail view's liveness still passes `None`. That belongs to 09d,
  the drilldown.

Mutations, each run and then restored:
1. Read every file on every refresh, with the finished short-circuit
   disabled. `the_run_cache_reads_a_finished_run_once` failed: panic at
   `top_runs.rs:279`, test result FAILED, 0 passed, 1 failed.
2. Disable the unchanged check.
   `the_run_cache_reads_a_finished_run_once` and
   `the_run_cache_reads_a_log_without_a_start_once` failed: 2 failed.
3. Make the 10 s grace `> -1`.
   `a_running_run_the_daemon_does_not_hold_is_dead` failed: panic at
   `top.rs:1034`.
4. Never insert into the open-log set. Both open-log tests failed.

Checks:
- Criteria: `test result: ok. 4 passed`. `grep -c Dead` gives 6.
- All four gates are green (lib 5019).
- Real HOME: nothing newer than `marker09b2`.

### Review verdict — 2026-12-23

- **Verdict:** escalated
- **Bounces:** none (hard_fail, then a takeover. One Opus review round led
  to fixes.)
- **Executor:** GLM-5.3-Flash for the liveness rule and the cache. Claude
  Code (direct) for the wiring and the review fixes.
- **Scope deviations:**
  - `daemon/run/turn_log.rs` gained the open-log set and
    `daemon/server/top.rs` lists it. The rule needs it to be true for every
    run kind.
  - Dead runs fade.
- **Calibration:** the review caught a definition gap carried over from
  09b1, where "in flight" meant only runs with a cancel handle. Before a
  spec builds a rule on a list, check which producers fill that list.
