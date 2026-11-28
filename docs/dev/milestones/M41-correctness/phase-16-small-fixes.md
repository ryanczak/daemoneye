# Phase 16 — small-fixes

**Milestone:** M41 — Correctness & reliability
**Status:** todo
**Drafted:** 2026-11-28
**Depends on:** 15b
**Estimated diff:** ~200 lines
**Tags:** language=rust, kind=bugfix, size=s

## Goal

Close audit rows **C13**, **C22** and **C25**. The milestone README's
row 16 is split: this phase takes these three, and phase 16b takes
C26 (model context windows) and Q3c (atomic writes).

1. **C13: on a day whose local midnight does not exist, the daily spend
   resets** (`src/daemon/spend.rs`, `local_day_bounds`).
   - Some zones skip midnight when daylight saving starts. In
     `America/Havana`, 2026-03-08 has no 00:00–00:59; the day begins at
     01:00 (-04:00), which is 05:00 UTC.
   - On such a day, `Local.from_local_datetime(midnight)` returns
     `LocalResult::None`, and the fallback starts the window at
     `now_local`.
   - The window is then `[now, now]`, so the day's spend is summed as 0
     and the spend cap does not hold.
2. **C22: `index_memory_file` indexes memories that have already
   expired** (`src/memory/index/mod.rs`).
   - The rebuild, `reconcile.rs`, skips a memory whose
     `MemoryInfo::is_expired()` is true.
   - `index_memory_file`, which every `src/memory.rs` mutator calls,
     inserts the row anyway.
   - So a memory written or updated with a past `expires` is found by
     search until the next rebuild.
3. **C25: a long command is never counted** (`src/daemon/stats.rs`,
   `DaemonMetrics::finish_command`).
   - `finish_command` finds a command's mode, and with it the
     `fg_*`/`bg_*`/`sched_*` counter to bump, only through the six-slot
     `recent_commands` ring.
   - `start_command` pops the oldest entry once six are held. So a
     command that is still running when six newer ones start finishes
     with no counter bumped.

## Required behaviour

1. **`local_day_bounds`** returns `(start of the local day, now)` in UTC.
   - The start is local midnight when it exists.
   - When midnight is ambiguous, the start is the earlier of the two.
   - When midnight falls in a gap, the start is **the first instant of
     the local day that exists**. It must never be `now`, unless `now` is
     that first instant.
   - For testing, make the body generic over the zone, for example
     `local_day_bounds_in<Tz: TimeZone>(now: DateTime<Tz>)`.
     `local_day_bounds(now_local)` keeps its signature and calls it.
2. **`index_memory_file`, for a memory whose `expires` date has passed**
   (the same rule as `MemoryInfo::is_expired`), removes that memory's row
   and inserts nothing. A memory that is not expired is indexed as
   today.
3. **`finish_command(id, exit_code)` bumps the counter for `id`'s mode
   whether or not `id` is still in the ring.**
   - A second `finish_command` for the same `id` bumps nothing.
   - The record of a started, unfinished command's mode is bounded: at
     most 1024 are kept, and the oldest is dropped first. A finished
     command's record is removed.
   - `recent_commands()` and its six-slot display are unchanged.

## Statement of work

**Closed file list:**
- `src/daemon/spend.rs`, whose tests are inline;
- `src/memory/index/mod.rs`, whose tests are in `src/memory/index/tests.rs`
  (1582 lines, against a test cap of 2000);
- `src/daemon/stats.rs`, whose tests are inline (`mod tests`);
- this doc.

**Facts you need:**
- **`chrono-tz` 0.10 is a dependency.** Use
  `chrono_tz::America::Havana` in the C13 test. Its 2026-03-08 gap is
  00:00–01:00 local, so `local_day_bounds_in` at 14:00 local that day
  must return a start of `2026-03-08T05:00:00Z`.
  - Today's code returns the 14:00 instant, `19:00Z`.
  - Map the zone's own `LocalResult` the same way the current code maps
    `Local`'s.
- **Memory tests need a test home.** The tests in `index/tests.rs`
  take `crate::test_home_guard()` and point `HOME` at a tempdir.
  `reconcile`'s `expired_memory_is_not_indexed` is the model to follow. It is not re-entrant, so take it once
  per test.
  - The expiry rule compares the `expires` string as a date. Use
    `"2000-01-01"` for an expired memory, and leave `expires` unset for
    a live one.
- **Use a fresh `DaemonMetrics::new()` in each stats test,** never the
  global one.
- **Do not leave an import that only tests use.** The executor's
  `lint_fix` hook (`cargo clippy --fix`, lib target) deletes it after
  every edit. Put test-only imports inside the tests module.
- **Give each test its own fixtures.** Tests run in parallel in one
  process, so no `static` is shared between them.

**Edit order:**
1. **Your first tool call is an edit** that adds the six tests below,
   with any test-only accessor they need written as a stub that
   compiles. Do this by turn 10.
2. **Run them once, together:**
   `cargo test --lib -- day_bounds_skip_ index_memory_file_ finish_command_ in_flight_modes`
   - It must report **5 failed; 1 passed**. The one that passes is
     `in_flight_modes_stay_bounded`. Today's code keeps no in-flight
     record, so its stub accessor reports 0, and its newest command is
     still in the ring. It guards the record you add.
   - Paste that run's failure list and its `test result:` line verbatim,
     **into the breakdown entry, in the same edit**.
3. **The fixes,** in file order: `spend.rs`, `index/mod.rs`, `stats.rs`.
   Run the same command again: **6 passed**.

**Budget:** you have **1200 turns**; use them efficiently.

## Tests

| Test | File | Asserts | Today |
|---|---|---|---|
| `day_bounds_skip_a_missing_midnight` | `spend.rs` | `local_day_bounds_in` at `America/Havana` 2026-03-08 14:00 local returns a start of `2026-03-08T05:00:00Z` and an end of the 14:00 instant. On 2026-03-09 at 14:00 the start is that day's 00:00 local. | red: the start is `now` |
| `index_memory_file_skips_an_expired_memory` | `index/tests.rs` | write a memory file with `expires: "2000-01-01"`, call `index_memory_file`: an FTS search for a word in its body finds nothing | red: found |
| `index_memory_file_drops_a_row_on_expiry` | `index/tests.rs` | index a live memory, and a search finds it. Rewrite the file with `expires: "2000-01-01"` and call `index_memory_file` again: the search finds nothing. | red |
| `finish_command_counts_after_ring_eviction` | `stats.rs` | start one `"background"` command, then six `"foreground"` ones; finish the first with 0 → `bg_succeeded` is 1 | red: 0 |
| `finish_command_counts_each_command_once` | `stats.rs` | start a `"foreground"` command, finish it twice with 1 → `fg_failed` is 1 | red: 2 |
| `in_flight_modes_stay_bounded` | `stats.rs` | start 2000 commands without finishing them: the kept mode records number at most 1024. Finishing one of the newest still bumps its counter. | passes (guards the new record) |

Each assertion message names the case that failed.

## Acceptance criteria

- [ ] **All six tests pass, and the one red run is pasted.** The step-2
      run, `5 failed; 1 passed`, is pasted **as output** copied from its
      tool result and comes
      before the first production edit. **Paste only runs you made**: a
      run described but not in the session log is treated as
      fabricated.
- [ ] **Mutation runs, each pasted as output.** Each is an edit, then one
      run, then an undo. A run that does not fail as stated is pasted as
      it came out; do not describe it as a failure.
      - **(a)** Make the gap fallback start at `now` again. Run
        `cargo test --lib -- day_bounds_skip_` once; it must fail.
      - **(b)** Remove the expiry check from `index_memory_file`. Run
        `cargo test --lib -- index_memory_file_` once; both must fail.
      - **(c)** Make `finish_command` look up the mode only in the ring
        again. Run `cargo test --lib -- finish_command_counts_after` once;
        it must fail.
      - Then run `git diff --stat`.
- [ ] **No test was removed.** This prints nothing:
      `B=$(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-16-small-fixes.md); for f in src/daemon/spend.rs src/memory/index/tests.rs src/daemon/stats.rs; do LC_ALL=C comm -23 <(git show $B:$f | grep -A2 '#\[\(tokio::\)\?test' | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u) <(grep -A2 '#\[\(tokio::\)\?test' $f | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u); done`
- [ ] **Counts:** the lib suite reports exactly **3332 passed**
      (3326 + 6).
- [ ] **Closed file list:**
      `git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-16-small-fixes.md)`
      names only the files listed above, the milestone README and the
      `docs/dev/NEXT.md` status mirrors.
- [ ] **All four gates pass,** each run once, in four separate tool
      calls. Paste **each** `test result:` line, copied, not summed. A
      gate that fails and is re-run after a fix is pasted with both runs.

## Spec

1. **Break down.** Write the six tests and run them red (edit-order
   steps 1 and 2). Then write a numbered task list and the pasted red run
   into one Update Log entry, in one edit. Done when that entry is
   written.
2. **Implement.** Done when the step-3 command reports 6 passed.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls. Paste into a new Update Log entry:
   - each `test result:` line;
   - the three mutation runs, **as output copied from their tool
     results**;
   - the comm output.

   Done when the entry is written and the tree is committed.

## Authorizations

- The edits in the closed file list, including:
  - a generic `local_day_bounds_in`;
  - a bounded in-flight mode record in `DaemonMetrics`;
  - a `#[cfg(test)]` accessor for that record's length.

## Out of scope

- `MemoryInfo::is_expired`'s UTC-date rule.
- `reconcile.rs`.
- `top_load.rs`'s caller of `local_day_bounds`.
- C26 and Q3c, which are phase 16b.

## Update Log

<!-- entries below this line -->
