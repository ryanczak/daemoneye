# Phase 09f — storage-knots: the session lock guard, `archive_file` and the spend ledger move below `daemon`

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
**Drafted:** 2026-12-01
**Depends on:** phase 09e2 (done)
**Estimated diff:** about ±120 lines, plus one whole-file move
**Tags:** language=rust, kind=refactor, size=s

## Goal

Ledger row A1, the first half of the design note's 09f row
([`docs/design/m43-module-layering.md`](../../../design/m43-module-layering.md)
§ 3, the `bus → daemon`, `search → daemon::session::archive_file` and
`cost → daemon::spend` rows). The row is split at drafting:
- **09f** (this phase): three single-reference edges.
- **09f2**: the two `memory` edges, `read_epochs` and the agent
  namespace listing.

Every fix is a move, and the old paths keep working through re-exports.
No behaviour changes. **`docs/architecture.md` § 1.2's lock order is
unchanged:** the lock-order guard moves, but what it checks does not.

## Facts (pre-verified 2026-12-01 — do not re-derive)

1. **`bus → daemon`: the session-lock depth guard → `util` (L0).**
   - `src/bus/mod.rs` `publish` asserts
     `!crate::daemon::session::sessions_lock_held()`. That is its only
     production reference into `daemon`; its test module's
     `use crate::daemon::session::…` is skipped by the gate.
   - The guard is in `src/daemon/session.rs`, and is three items:
     - the `thread_local!` holding `SESSIONS_LOCK_DEPTH`;
     - `struct SessionsLockDepth`, with `enter()` and its `Drop`;
     - `pub(crate) fn sessions_lock_held()`.

     They depend only on `std`.
   - Move all three, with their doc comments and the `enter()` assert
     message, byte for byte, to `src/util.rs`, as `pub(crate)`:
     - `pub(crate) static` inside the `thread_local!`;
     - `pub(crate) struct SessionsLockDepth`;
     - `pub(crate) fn enter`.
   - `daemon/session.rs` imports them with
     `use crate::util::{SESSIONS_LOCK_DEPTH, SessionsLockDepth};` and
     `pub(crate) use crate::util::sessions_lock_held;`. Then:
     - `with_sessions` keeps calling `SessionsLockDepth::enter()`;
     - `daemon/server/catchup.rs`'s
       `crate::daemon::session::sessions_lock_held()` keeps working;
     - `session_tests.rs`, which reads `SESSIONS_LOCK_DEPTH` through
       `use super::*`, keeps working **unchanged**.
   - If the `clippy --fix` hook strips `SESSIONS_LOCK_DEPTH` from the
     import as test-only, gate that name with `#[cfg(test)]`.
   - `bus/mod.rs` calls `crate::util::sessions_lock_held()`.
2. **`search → daemon`: `archive_file` → `config` (L3).**
   - `src/search.rs` calls `crate::daemon::session::archive_file`.
   - `archive_file(id)` (`src/daemon/session.rs`) is
     `crate::config::sessions_dir().join(format!("{}.archive.jsonl", id))`.
     Move it, with its doc comment, to `src/config/load.rs`, beside
     `sessions_dir`, where it calls `sessions_dir()` directly.
   - `daemon/session.rs` gets `pub use crate::config::archive_file;`, so
     its ~30 daemon and test users keep working.
   - `search.rs` calls `crate::config::archive_file`.
3. **`cost → daemon`: the spend ledger → `cost::spend`.**
   - `src/cost.rs` `CostCall.spend` names
     `crate::daemon::spend::SpendLedger`.
   - Move all of `src/daemon/spend.rs`: run
     `git mv src/daemon/spend.rs src/cost/spend.rs`.
     - `src/cost.rs` gets `pub mod spend;`.
     - In `src/daemon/mod.rs`, `pub mod spend;` becomes
       `pub use crate::cost::spend;`. Every `crate::daemon::spend::…`
       path keeps working: the webhook, `cli/commands/top.rs`,
       `config/types.rs`'s doc link, the daemon, and the tests'
       `TestSpendGuard` / `LEDGER`.
   - `spend.rs`'s production references into `daemon` are code calls to
     `crate::daemon::utils::log_event` (two) and
     `crate::daemon::utils::sum_cost_between` (three). Change them to
     `crate::events::…`, their real home since 09c.
   - Its doc links to `crate::daemon::utils::sum_cost_between` and
     `crate::daemon::run_daemon` still resolve; **leave them**.
   - Its `crate::config` uses (`Config`, `cap_status`, `CapStatus`)
     point down from `cost` (L4 → L3), which is allowed. `cost_gate`
     stays a method.
   - `cost.rs`'s field names `spend::SpendLedger`, or
     `crate::cost::spend::SpendLedger`.

**The gate.** No `LAYERS` change is needed. Run
`cargo test --test layering 2>&1 | tail -30`, and delete exactly the
lines it reports as "not a violation today: remove it". Expect:
- `edge bus daemon`, `edge cost daemon` and `edge search daemon`;
- possibly `edge ipc bus`, a same-layer cycle edge that closed only
  through `bus → daemon`.

Do not delete any other line, and never add one.

**Docs.** CLAUDE.md:
- in the `src/daemon/session.rs` row, or wherever `archive_file` /
  `sessions_lock_held` are named, add "(now in `config::load` /
  `util`)";
- wherever `daemon/spend.rs` is named as a file, add "(now
  `src/cost/spend.rs`, aliased as `daemon::spend`)".

Check with `grep -n 'spend.rs\|archive_file\|sessions_lock_held' CLAUDE.md`.
If nothing matches, change nothing.

## Required behaviour

1. The `bus`, `cost` and `search` `→ daemon` lines are gone.
   `cargo test --test layering` passes, and no line is added.
2. **Only moves.** Moved items keep their bodies, doc comments and assert
   messages byte for byte, apart from the five `crate::daemon::utils` →
   `crate::events` code paths. No public path breaks.
3. **No test changes and no new test.** Do not edit any `*_tests.rs`
   file or inline test module. Tests reach the moved items through the
   re-exports, and the gate skips test code. The lib count stays **3299**.
4. **Add no new comments.**

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/util.rs`, `src/daemon/session.rs`, `src/bus/mod.rs`
- `src/config/load.rs`, `src/search.rs`
- `src/cost/spend.rs` (moved), `src/cost.rs`, `src/daemon/mod.rs`
- `tests/layering_allowlist.txt` (removals only)
- `CLAUDE.md`, this doc, the milestone README's 09f row, and
  `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change. **Do not survey;**
the Facts give every site.
- **Edit 1, by turn 3:** run the `git mv` of `spend.rs`, and make the
  `cost.rs` and `daemon/mod.rs` edits. Run `cargo build`.
- **Then:**
  1. do moves 1 and 2, and run `cargo build` after each;
  2. run the gate, and delete the lines it names;
  3. do the docs.
- **Make a file edit at least every 10 turns.** If you have read for 8
  turns without editing, make the next edit from the Facts.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. `git mv` is allowed for the one
  move. Never run `git stash`, `git checkout` or `git reset`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -cE '^edge (bus|cost|search) daemon$' tests/layering_allowlist.txt`
      prints `0`.
- [ ] `test -f src/cost/spend.rs && ! test -f src/daemon/spend.rs && echo moved`
      prints `moved`.
- [ ] `grep -n 'crate::daemon' src/bus/mod.rs src/search.rs src/cost.rs src/cost/spend.rs`
      prints only lines inside `#[cfg(test)]` modules, or `///` / `//!`
      doc lines. Paste it, and classify each line.
- [ ] Paste the gate output that named the lines you deleted.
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
   `cargo test --test layering` passes with the lines gone.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The three moves and their re-exports, the five event-log path changes,
  and deleting the allowlist lines the gate names (ledger A1, the design
  note's 09f row).

## Out of scope

- `memory → daemon` and `memory → agents`, which are 09f2.
- `webhook ↔ daemon`, which is 09g.
- Any change to the lock order or the guard's behaviour.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-01 14:56 (started)

Work on phase 09f has begun: status flipped to in-progress.

Task breakdown:

1. Break down — write this task list. (done)
2. Implement — the three moves in "How to work" order:
   a. `git mv src/daemon/spend.rs src/cost/spend.rs`; `cost.rs` gets `pub mod spend;`; `daemon/mod.rs` aliases `pub use crate::cost::spend;`; the five `crate::daemon::utils` code paths in `spend.rs` become `crate::events::…`; `cost.rs` field/test paths follow. `cargo build`.
   b. Move the lock guard (`SESSIONS_LOCK_DEPTH` thread_local, `SessionsLockDepth`, `sessions_lock_held`) to `src/util.rs` as `pub(crate)`; `daemon/session.rs` imports and re-exports; `bus/mod.rs` calls `crate::util::sessions_lock_held()`. `cargo build`.
   c. Move `archive_file` to `src/config/load.rs` beside `sessions_dir`; `daemon/session.rs` re-exports; `search.rs` calls `crate::config::archive_file`. `cargo build`.
   d. Run the layering gate; delete exactly the lines it names.
   e. Docs (CLAUDE.md grep found nothing to change).
3. Meet the acceptance criteria — run each once on the final tree.
4. Capture the evidence — four gates in four separate calls, pasted into an `(evidence)` entry.

### Update — 2026-12-01 15:04 (evidence)

Acceptance criteria, each run once on the final tree:

```
$ grep -cE '^edge (bus|cost|search) daemon$' tests/layering_allowlist.txt
0
```

```
$ test -f src/cost/spend.rs && ! test -f src/daemon/spend.rs && echo moved
moved
```

```
$ grep -n 'crate::daemon' src/bus/mod.rs src/search.rs src/cost.rs src/cost/spend.rs
src/bus/mod.rs:371:    use crate::daemon::session::{SessionStore, with_sessions};
src/cost/spend.rs:10://! midnight to now via [`crate::daemon::utils::sum_cost_between`], so a
src/cost/spend.rs:86:/// [`sum_cost_between`](crate::daemon::utils::sum_cost_between) reads.
src/cost/spend.rs:157:/// [`crate::daemon::run_daemon`] and held in `DaemonState.spend`; every
src/cost/spend.rs:190:    /// Gotcha honoured by the callers: [`crate::daemon::utils::log_event`]
```

Classification: `src/bus/mod.rs:371` is inside the `#[cfg(test)] mod tests`
block (test code, skipped by the gate); the four `src/cost/spend.rs` lines are
all `//!`/`///` doc links the spec says to leave.

Gate output that named the deleted allowlist lines (run mid-phase, before the
deletion):

```
4 stale allowlist entries (shrink them; never add a line):
edge bus daemon    # not a violation today: remove it
edge cost daemon    # not a violation today: remove it
edge ipc bus    # not a violation today: remove it
edge search daemon    # not a violation today: remove it
```

All four lines were deleted; no line was added.

The four gates, in four separate tool calls:

```
$ cargo fmt --all -- --check
(no output, exit 0)
```

```
$ cargo build
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s
```

```
$ cargo clippy --all-targets --all-features -- -D warnings
    Checking daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 25.83s
```

```
$ cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3299 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 139.02s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.45s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.20s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.40s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.65s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.87s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.78s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

Lib count 3299 (unchanged), integration 45, isolation 14, layering 10 — all as
pinned. No failures, no re-run needed.
