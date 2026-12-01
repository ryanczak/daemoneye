# Phase 09d — metrics: `daemon/stats.rs` becomes `crate::metrics` (L2)

**Milestone:** M43 — Architecture & debt
**Status:** todo
**Drafted:** 2026-12-01
**Depends on:** phase 09c (done)
**Estimated diff:** about ±60 lines, plus one whole-file move
**Tags:** language=rust, kind=refactor, size=s

## Goal

Ledger row A1. This is the design note's 09d row
([`docs/design/m43-module-layering.md`](../../../design/m43-module-layering.md)).
It follows two decisions:
- 08's D4 (a): the counters become a low-level, write-only telemetry
  facade;
- **PE decision D8 (2026-12-01):** `daemon/stats.rs` moves **whole** to
  `crate::metrics`, at **L2** beside `ipc`. L0 is out, because the file
  uses `ipc::RecentCommand` and the event log.

`memory`, `scripts`, `runbook` and `scheduler` then count through
`crate::metrics` instead of reaching into `daemon`. `daemon::stats`
becomes an alias of `crate::metrics`, so no daemon call site changes.
No behaviour changes.

## Facts (pre-verified 2026-12-01 — do not re-derive)

1. **The move.**
   - Run `git mv src/daemon/stats.rs src/metrics.rs`. The file's inline
     `#[cfg(test)] mod tests` moves with it, unchanged.
   - `src/lib.rs` gets `pub mod metrics;`.
   - In `src/daemon/mod.rs`, `pub mod stats;` becomes
     `pub use crate::metrics as stats;`. Every `crate::daemon::stats::…`
     path and every `use crate::daemon::stats;` keeps working. That
     includes `daemon/memory_prompt.rs`, `daemon/state.rs`,
     `startup.rs`, `ghost.rs`, the webhook, `cli` and the tests.
2. **The file's one production reference into `daemon`:**
   `compute_cost_today` calls `crate::daemon::utils::for_each_event_between`.
   Change it to `crate::events::for_each_event_between`, which 09c made
   the item's real home.
   - Its other `crate::` uses are allowed: `crate::util::UnpoisonExt` (L0)
     and `crate::ipc::RecentCommand` (L2, the same layer).
   - Its test module uses `crate::config::events_path` and
     `crate::test_home_guard`. The gate skips test modules, so leave
     them.
3. **The callers below `daemon` switch to `crate::metrics::…`.** These
   are every production reference left from those modules into
   `daemon`:
   - `src/runbook.rs`: `inc_runbooks_executed`, `inc_runbooks_created`,
     `inc_runbooks_deleted`;
   - `src/scripts.rs`: `inc_scripts_created`, `inc_scripts_deleted`;
   - `src/scheduler.rs`: `inc_schedules_created`, `inc_schedules_deleted`;
   - `src/memory.rs`: `inc_memories_created` (twice),
     `inc_memories_deleted`, `inc_memories_recalled`.

   Leave `src/memory/index/tests.rs`'s `get_runbooks_executed`: it is
   test code, and the alias keeps it working.
4. **The gate.** `tests/layering.rs`'s `LAYERS` gains `"metrics"` in
   `transport` (2). D8 authorizes this; make no other change to that file.
   - Once the callers move, `runbook`, `scripts` and `scheduler` have no
     production reference into `daemon`. The gate should then call
     these three allowlist lines no longer needed:
     `edge runbook daemon`, `edge scheduler daemon`,
     `edge scripts daemon`. Delete them.
   - `edge memory daemon` stays, because `memory` still reaches
     `daemon::context` and `daemon::memory_prompt` (09f).
   - Delete only lines the gate names. Never add one.
5. **Docs.**
   - CLAUDE.md: wherever `daemon/stats.rs` or `daemon::stats` is named
     as a file, add "(now `src/metrics.rs`, aliased as `daemon::stats`)".
     Check with `grep -n 'stats' CLAUDE.md`.
   - Nothing else.

## Required behaviour

1. **`runbook`, `scripts` and `scheduler` leave the allowlist,** and
   `cargo test --test layering` passes.
2. **Only moves.** `src/metrics.rs` equals the old `src/daemon/stats.rs`
   except for the one `for_each_event_between` path.
   `git diff -M HEAD --stat` shows the rename. No public path breaks.
3. **No test changes and no new test.** The lib count stays **3299**.
4. **Add no new comments.**

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/metrics.rs` (moved from `src/daemon/stats.rs`), `src/lib.rs`,
  `src/daemon/mod.rs`
- `src/runbook.rs`, `src/scripts.rs`, `src/scheduler.rs`, `src/memory.rs`
- `tests/layering.rs` (the one table name), `tests/layering_allowlist.txt`
  (removals only)
- `CLAUDE.md`, this doc, the milestone README's 09d row, and
  `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change. **Do not survey;**
the Facts give every site.
- **Edit 1, by turn 3:** run the `git mv`, and add the `lib.rs` and
  `daemon/mod.rs` lines. Then run `cargo build`.
- **Then:**
  1. Change the `for_each_event_between` path, and the ten caller sites.
     Run `cargo build`.
  2. Add `"metrics"` to the gate table. Run
     `cargo test --test layering 2>&1 | tail -20`.
  3. Delete the allowlist lines the gate names. Run the gate again.
- **Make a file edit at least every 10 turns.**
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. `git mv` is allowed for the one
  move. Never run `git stash`, `git checkout` or `git reset`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `test -f src/metrics.rs && ! test -f src/daemon/stats.rs && echo moved`
      prints `moved`.
- [ ] `grep -cE '^edge (runbook|scheduler|scripts) daemon$' tests/layering_allowlist.txt`
      prints `0`.
- [ ] `grep -n 'daemon::stats' src/runbook.rs src/scripts.rs src/scheduler.rs src/memory.rs`
      prints nothing.
- [ ] `git diff -M 70e0fee0 -- src/metrics.rs src/daemon/stats.rs | grep -E '^[-+][^-+]'`
      prints exactly two lines: the `for_each_event_between` path, old
      and new. Paste it.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line into an Update Log entry headed
      `### Update — <date> (evidence)`.
      - The lib count stays **3299**.
      - Integration stays 45, isolation 14, and layering 10.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when
   `cargo test --test layering` passes with the three lines gone.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The move to `crate::metrics`, the `daemon::stats` alias, the caller
  path changes, `"metrics"` in `tests/layering.rs`'s `LAYERS`, and
  deleting the allowlist lines the gate names (ledger A1; PE decisions
  D4 (a) of the 08 note, and D8, 2026-12-01).

## Out of scope

- Splitting `DaemonMetrics`, or changing who reads it
  (`DaemonState.metrics` stays the `status` read path).
- `memory → daemon` (09f).

## Update Log

<!-- entries appended below this line -->
