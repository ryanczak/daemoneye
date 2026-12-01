# Phase 08e — state-spend: the day's spend ledger becomes `DaemonState.spend`; the spend free functions become test-only

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
**Drafted:** 2026-11-30
**Depends on:** phase 08d2 (done)
**Estimated diff:** about ±300 lines. It is mostly one added parameter,
threaded from a state holder down to the model-call sites.
**Tags:** language=rust, kind=refactor, size=m

## Goal

Ledger row A2, the spend half of the design note's "08e spend,
sandboxes" row
([`docs/design/m43-daemon-state.md`](../../../design/m43-daemon-state.md),
PE decisions D1/D2, 2026-11-30). That row is split in two at drafting:
- **08e** (this phase): the spend ledger;
- **08e2**: the sandbox maps.

The local-day spend ledger is a process-wide static,
`LEDGER: Mutex<Option<Ledger>>`, in `src/daemon/spend.rs`. Four free
functions reach it: `spent_today`, `record_under_lock`, `record` and
`cost_gate`.

After this phase:
- a `SpendLedger` type owns that mutex;
- the daemon builds one, in `run_daemon`, and keeps it in
  `DaemonState.spend`;
- every model call's cost gate and cost record use the ledger they are
  handed;
- `LEDGER` and the four free functions become `#[cfg(test)]`.

**Behaviour is unchanged:** one ledger, now passed in, with the same
lock-held seeding and recording.

## Facts (pre-verified 2026-11-30 — do not re-derive)

**The type.** In `spend.rs`:
- `#[derive(Default)] pub struct SpendLedger(Mutex<Option<Ledger>>)`.
- Its methods, moved verbatim from the free functions with the same doc
  comments: `spent_today(&self)`,
  `record_under_lock(&self, cost, write_line)`, `record(&self, cost)` and
  `cost_gate(&self, config, path)`.
- The free functions stay, `#[cfg(test)]`, as one-line delegations to a
  `#[cfg(test)]` `static LEDGER: SpendLedger`, or a `OnceLock` of one.
- `TestSpendGuard` pins whichever ledger it is given. Give
  `TestSpendGuard::set` a `&SpendLedger` parameter. Its one user outside
  `spend.rs` is in `src/daemon/scheduled_tests.rs`. Pass the ledger of the
  state that test drives, or the test static if the test drives no state.
- **Keep the lock-held write order exactly.** In `record_under_lock`, the
  seed, then `write_line()`, then the add, all under the one lock
  (bug-05-1, bug-06-1).

**`DaemonState`** (`src/daemon/state.rs`):
- add `pub spend: Arc<crate::daemon::spend::SpendLedger>`;
- `DaemonState::new` takes it as a parameter, and `run_daemon` passes
  `Arc::new(SpendLedger::default())`;
- `new_for_test_parts` builds a fresh one;
- the `handlers.rs` test literal gets `spend: state.spend.clone()`.

**Direct sites.** A non-test build with the four free functions gated
fails at exactly these sites:
- `src/cost.rs` l.175 (`emit_cost` → `record_under_lock`). Add a
  `pub spend: &'a SpendLedger` field to `CostCall` (`src/cost.rs`), and
  call `call.spend.record_under_lock(…)`.
- The seven `cost_gate` calls:
  - `src/daemon/auto_name.rs`, in `suggest_session_name`;
  - `briefing.rs`, in `do_generate_briefing`;
  - `digest.rs`, in `summarize_once`;
  - `ghost/turn_helpers.rs` l.77, the ghost turn step;
  - `scheduled.rs`, in `run_watchdog`;
  - `stream/conversation_helpers.rs`, in `check_chat_cost_gate`, which
    has `ctx.state`;
  - `src/webhook/process.rs`, in `maybe_analyze_alert` /
    `run_watchdog_query`.
- `src/daemon/server/handlers.rs`, in `build_daemon_status` →
  `spent_today()`. Its caller holds `state`.

**The cascade.** The seven `emit_cost(CostCall { … })` literals each need
`spend:`. Where the enclosing function has no ledger, add a
`spend: &SpendLedger` parameter, and follow the compiler up the call chain
until you reach a function that holds a state. Every chain ends in one:
- **Chat:** `ConversationLoopCtx` (`ctx.state.spend`) covers
  `record_model_call` (`stream.rs`), `suggest_session_name`, and
  compaction:
  - `spawn_compaction` (`context/background.rs`) → `run_compaction` →
    `build_narrative_summary` / `epochs::maybe_rollup` /
    `extract_memories_from_epoch` → `digest::summarize_once`.

    `spawn_compaction` is called from `conversation_helpers.rs`, so it
    takes an `Arc<SpendLedger>` clone, because it spawns.
  - `maybe_rollup` is also called from `server/ask_helpers.rs`. Thread it
    from that caller's `state`.
- **Ghost:** `trigger_ghost_turn` holds `daemon_state`, which covers
  `record_ghost_turn_cost`, the turn step's gate and
  `briefing::generate_and_save_briefing` → `do_generate_briefing`.
- **Scheduled:** `run_scheduled_job` holds `state`, which covers
  `run_script_job` → `run_watchdog` → `webhook::run_watchdog_query`.
- **Webhook:** `maybe_analyze_alert` holds `WebhookState.daemon`, which
  covers `run_watchdog_query`.

`cost.rs` already depends on `daemon` (the allowlisted `cost daemon` edge,
ledger 09f), so the new field adds no layering edge.

**Tests.** Test calls of changed functions (for example `maybe_rollup` in
`epochs.rs`'s tests, `record_model_call`'s tests in `stream.rs`, and the
`CostCall` literal in `cost.rs`'s tests) pass a fresh
`&SpendLedger::default()`. The exception is a test that pins spend with
`TestSpendGuard`, or asserts on a ledger total: that test must pass the
ledger it pins or reads. **Never change an assertion.**

## Required behaviour

1. **No production code reaches the global ledger.** With `LEDGER` and the
   four free functions `#[cfg(test)]`, a non-test `cargo build` succeeds.
   Production builds one `SpendLedger`, in `run_daemon`, and every gate,
   every record and the status report share it.
2. **Lock behaviour is byte-for-byte the same.** Seed, write and add stay
   under one lock, in the same order. `spent_today` seeds lazily and
   re-seeds when the local day rolls over, as before.
3. **Two ledgers are independent.** Add the test
   `two_spend_ledgers_do_not_share_spend` to `spend.rs`'s tests:
   - `record(1.25)` on ledger A;
   - A's `spent_today()` exceeds B's by 1.25. Use a throwaway HOME so
     both seed from the same empty log, and compare totals with a small
     epsilon.

   **Red first:** write it before the type exists, so it fails to
   compile. Paste the first error line.
4. **No other test assertion changes.**
5. **Docs.**
   - The design note § 2's `LEDGER` mention gets "(`DaemonState.spend`
     since 08e; the static kept `#[cfg(test)]`)".
   - CLAUDE.md: if a row names `spend::spent_today` or the ledger as
     global, reword it. Check with `grep -n 'spent_today\|LEDGER' CLAUDE.md`.
   - Nothing else.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- Production:
  - `src/daemon/spend.rs`, `src/cost.rs`, `src/daemon/state.rs`,
    `src/daemon/startup.rs`
  - the seven gate files above, `src/daemon/stream.rs`,
    `src/daemon/stream/conversation_helpers.rs`
  - `src/daemon/context/{background,epochs,epoch_extract}.rs`,
    `src/daemon/server/ask_helpers.rs`, `src/daemon/server/handlers.rs`
  - `src/daemon/ghost.rs`, `src/daemon/ghost/turn.rs`,
    `src/daemon/ghost/turn_helpers.rs`, `src/daemon/scheduled.rs`
- Tests: those `cargo build --all-targets` names.
- Docs: `CLAUDE.md`, `docs/design/m43-daemon-state.md`, this doc, the
  milestone README's 08e row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change. **Do not survey;**
the Facts map every chain.
- **Edit 1, by turn 3:** add the `SpendLedger` struct (empty methods are
  fine) and the red test. Run `cargo test --lib two_spend_ledgers`, and
  paste the first error.
- **Then:**
  1. move the four bodies into methods, and gate the free functions;
  2. add the `DaemonState` field;
  3. run `cargo build`, and fix the errors one chain at a time: chat,
     ghost, scheduled, webhook, status. Run `cargo build` after each file.
- **When production is clean:** run `cargo build --all-targets`, then
  `cargo test --lib`.
- **Too many arguments.** If a function passes 7 parameters, prefer
  passing `&DaemonState`, or putting the ledger in an existing context
  struct, over adding `#[allow(clippy::too_many_arguments)]`. If you do
  add one, say why in the Update Log.
- **Make a file edit at least every 10 turns.** Once the build is green,
  go to the gates; don't re-read finished files.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **Add no new comments** beyond doc comments on the new struct.
- **The `clippy --fix` hook removes test-only imports.** Gate any such
  import with `#[cfg(test)]`.
- `tests/layering.rs` must stay green, with no new allowlist line.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -n -B1 '^pub fn spent_today\|^pub fn record_under_lock\|^pub fn record(\|^pub fn cost_gate' src/daemon/spend.rs | grep -c 'cfg(test)'`
      prints `4`.
- [ ] `grep -rn 'spend::cost_gate(\|spend::spent_today(' src --include=*.rs | grep -v '_tests.rs'`
      prints nothing, or only lines inside `#[cfg(test)]` modules. Paste
      it.
- [ ] Red, then green, for `two_spend_ledgers_do_not_share_spend`. Paste
      the first compile error, then the `test result:` line.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      `cargo build` succeeding is the proof of rule 1. Paste **every** line
      into an Update Log entry headed `### Update — <date> (evidence)`.
      - The lib count is **3296** (3295 plus the new test).
      - Integration is 45, isolation 13.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when
   `cargo build` and `cargo build --all-targets` succeed.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The `SpendLedger` type, the `DaemonState.spend` field, the
  `CostCall.spend` field, and the threaded `&SpendLedger` parameters.
- Gating `LEDGER` and the four free functions behind `#[cfg(test)]`.

All under ledger A2, PE decisions D1/D2 (2026-11-30).

## Out of scope

- The sandbox maps (`CREATED`, `LAST_USED`, `CHAT_SANDBOX_LIFECYCLE`):
  that is 08e2.
- `stats::global()`: that is the 09d facade.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-30 20:57 (started)

Work has begun: phase status flipped to in-progress, README row updated.

**Task breakdown:**
1. Read `src/daemon/spend.rs`, `src/daemon/state.rs`, `src/cost.rs` to confirm the Facts.
2. Edit 1: add the `SpendLedger` struct (methods may start empty) + the red test `two_spend_ledgers_do_not_share_spend`; run `cargo test --lib two_spend_ledgers`, paste the first error.
3. Move the four free-function bodies into methods on `SpendLedger`; gate the free functions and `LEDGER` behind `#[cfg(test)]` delegating to a test static.
4. Add `DaemonState.spend` (`Arc<SpendLedger>`); `new` takes it; `new_for_test_parts` builds one; `run_daemon` passes a fresh one; fix `handlers.rs` literal.
5. `cargo build`, fix chains in order: cost.rs (`CostCall.spend`, `emit_cost` record), chat (suggest_session_name, check_chat_cost_gate, record_model_call, compaction chain, ask_helpers maybe_rollup), ghost (trigger_ghost_turn, turn, turn_helpers, briefing), scheduled (run_scheduled_job → run_script_job → run_watchdog), webhook (maybe_analyze_alert → run_watchdog_query), status (build_daemon_status).
6. Fix test callers with fresh `&SpendLedger::default()`; `TestSpendGuard::set` gains a `&SpendLedger` parameter; update `scheduled_tests.rs`; never change assertions.
7. Docs: design note §2 LEDGER mention; CLAUDE.md grep `spent_today\|LEDGER`; milestone README row; NEXT.md.
8. Gates: fmt --check, build, clippy -D warnings, full test; capture evidence entry.

### Update — 2026-11-30 21:05 (blocker)

**Blocked on:** A non-test `cargo build` reports the four new `#[cfg(test)]`
free functions in `src/daemon/spend.rs` as "configured out" — the same
functions compile fine under `cargo test` — as if `test` were not set
while building the lib test-free target, which it never should be for
`cargo build` (it builds the lib without `cfg(test)`; the issue is the
*free functions still being referenced by production code*, which is
exactly the state the phase expects mid-flight).

**What I tried:**
1. Confirmed the `#[cfg(test)]` attributes are syntactically attached
   (byte-level check) and that `cargo build` errors are E0425 "not
   found" with "note: found an item that was configured out" — i.e.
   production callers (`cost.rs:175`, the seven gate sites,
   `handlers.rs:316`) still reference the free functions, which I have
   not yet re-pointed at the state's ledger. This is the expected
   intermediate state per the phase's "run `cargo build`, fix the
   errors one chain at a time" instruction.
2. No toolchain/config anomaly found (`rustc 1.97.1`, no `check-cfg`
   overrides).

**What I need:** None — reclassifying as not a blocker. The E0425
errors are the expected signal for step 3 of the task list; proceeding
with the threading edits.

### Update — 2026-11-30 21:35 (end-to-end verification)

**Red, then green, for `two_spend_ledgers_do_not_share_spend`.**

First compile error (written before the methods existed):

```
error[E0599]: no method named `record` found for struct `spend::SpendLedger` in the current scope
```

Green:

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3305 filtered out; finished in 0.00s
```

**Acceptance-criterion greps, on the final tree:**

- `grep -n -B1 '^pub fn spent_today\|^pub fn record_under_lock\|^pub fn record(\|^pub fn cost_gate' src/daemon/spend.rs | grep -c 'cfg(test)'`
  prints `4`.
- `grep -rn 'spend::cost_gate(\|spend::spent_today(' src --include=*.rs | grep -v '_tests.rs'`
  prints nothing (exit 1 — no production callers of the gated free
  functions remain).

**Four gates, run once each on the final tree:**

`cargo fmt --all -- --check`:

```
(exit 0, no output)
```

`cargo build`:

```
   Compiling daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 9.45s
```

`cargo clippy --all-targets --all-features -- -D warnings`:

```
    Checking daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 26.11s
```

`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3296 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 139.02s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.45s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.38s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.67s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.85s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.78s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

The lib count is 3296 (3295 plus the new test), as expected; integration
is 45, isolation is 13. No failures; the flaky-root test did not fail.

### Update — 2026-11-30 21:40 (notes)

- **`#[allow(clippy::too_many_arguments)]` added to three functions**
  (`record_model_call`, `record_ghost_turn_cost`,
  `apply_turn_compaction_ladder`) — each crossed clippy's 7-argument
  threshold by exactly one with the new `spend` parameter. Passing
  `&DaemonState` into `record_model_call`/`record_ghost_turn_cost`
  instead would have widened their signatures to depend on the whole
  state where callers already hold the individual fields;
  `apply_turn_compaction_ladder` already carried the allow attribute's
  sibling on `run_emergency_compaction` in the same file. No new
  comments beyond doc comments on the new struct and methods.
- **Test ledgers.** `TestSpendGuard::set` now takes `&SpendLedger`;
  its one outside user (`scheduled_tests.rs`) pins the state's ledger
  after building it. `cost.rs`, `stream.rs`, `turn_helpers.rs`,
  `background.rs` and `epochs.rs` test modules use a fresh
  `LazyLock<Arc<SpendLedger>>`/`&spend::LEDGER` as appropriate;
  `cost.rs`'s ledger-feeding test reads the same `spend::LEDGER` it
  feeds (a `TestSpendGuard`-style pin was not needed — the assertion is
  before/after on one ledger).
- The test-only free functions/`LEDGER` are `pub fn` under
  `#[cfg(test)]` as the spec's grep prescribes; `LEDGER` itself is
  `pub(crate)`.
- Files touched outside the closed list: none.
