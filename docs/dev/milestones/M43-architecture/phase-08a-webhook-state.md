# Phase 08a — webhook-state: `WebhookState` carries the daemon's `Arc<DaemonState>`; `DAEMON_START` folds into `started_at`

**Milestone:** M43 — Architecture & debt
**Status:** todo
**Drafted:** 2026-11-30
**Depends on:** phase 09a (done); the PE's 08 decisions (2026-11-30)
**Estimated diff:** about ±250 lines across `src/webhook/`, `src/daemon/`,
and `tests/`
**Tags:** language=rust, kind=refactor, size=m

## Goal

This is ledger row A2's first phase. **PE decisions 2026-11-30**
([`docs/design/m43-daemon-state.md`](../../../design/m43-daemon-state.md)):
- D1: the series;
- D2: daemon code carries the whole `&Arc<DaemonState>`, not separate
  fields.

`WebhookState` (`src/webhook/server.rs`) copies four `DaemonState` fields
into fields of its own: `config`, `sessions`, `schedule_store` and `bus`.
Production `serve` already receives the daemon's `Arc<DaemonState>` and
clones each field out of it. Because of the copy, the webhook path cannot
hand the daemon state on to the ghost spawner, which the next phase (08a2)
needs.

This phase does three things:
- replaces those four fields with one, `daemon: Arc<DaemonState>`;
- gives tests a `DaemonState` constructor that takes the parts a webhook
  test supplies today;
- deletes the `DAEMON_START` static. `daemon_uptime_secs` reads
  `DaemonState.started_at` instead.

The refactor **preserves behaviour**.

## Facts (pre-verified 2026-11-30; do not re-derive)

- **`WebhookState`'s other three fields stay:** `dedup`, `rate_limit` and
  `ip_limits` are webhook-private.
- **`WebhookState { … }` is constructed 20 times:**
  - `src/webhook/server.rs`: production `serve` and two test helpers,
    `test_state` and `test_state_from`;
  - `src/webhook/trigger.rs`: one;
  - `tests/integration.rs`: 11;
  - `tests/isolation.rs`: 2.

  The tests build the four parts themselves. `bus` usually comes from
  `crate::daemon::notice_sinks::test_bus(&sessions, severity)`, which
  registers that test's sinks on a fresh `Bus`.
- **About 21 reads** under `src/webhook/` use
  `state.{config, sessions, schedule_store, bus}`. They become
  `state.daemon.{config, sessions, schedules, bus}`. Note that
  `schedule_store` is named **`schedules`** on `DaemonState`.
- **`DaemonState`** is in `src/daemon/state.rs`. `new_for_test(config)`
  builds fresh parts. It is a plain `pub fn` (not `#[cfg(test)]`), so
  `tests/` can call it.
- **`DAEMON_START`:**
  - it is set once in `src/daemon/startup.rs`
    (`DAEMON_START.get_or_init(Instant::now)`), and the result becomes
    `DaemonState.started_at`;
  - its only reader is `daemon_uptime_secs()` in `src/daemon/mod.rs`;
  - that function's only caller is `handle_status` in
    `src/daemon/server/handlers.rs`. Before 0, it returns 0.

## Required behaviour

1. **`WebhookState`'s fields** are `daemon: Arc<crate::daemon::DaemonState>`
   plus `dedup`, `rate_limit` and `ip_limits`. Every reader goes through
   `state.daemon`. Production `serve` stores the `Arc` it receives, with
   no field copies.
2. **A test constructor on `DaemonState`:**
   `pub fn new_for_test_with(config: Arc<ConfigHandle>, sessions: SessionStore, schedules: Arc<ScheduleStore>, bus: Arc<Bus>) -> Arc<Self>`.
   - Every other field is built fresh, as in `new_for_test`.
   - `new_for_test` delegates to it.
   - Test constructions of `WebhookState` use it, so each test keeps the
     exact parts it supplies today: its own sessions, its own schedule
     store, and its `test_bus`.
3. **`DAEMON_START` is gone.**
   - `handle_status` reports uptime from the `DaemonState` it is given,
     as `started_at.elapsed().as_secs()`.
   - `daemon_uptime_secs()` is removed, or takes `&DaemonState`. Your
     choice.
   - `handle_status`'s caller in `src/daemon/server/mod.rs` already holds
     the client's `Arc<DaemonState>`. Thread it in.
   - `startup.rs` sets `started_at` from `Instant::now()` directly.
4. **A test proves the isolation this buys.** Add
   `webhook_state_reads_the_daemon_state_it_was_given` in
   `src/webhook/server.rs`'s test module:
   1. build two `DaemonState`s with `new_for_test_with`, each with its own
      `SessionStore`;
   2. build a `WebhookState` on each;
   3. assert that a session inserted through one is visible through
      `state.daemon.sessions` on that one, and not on the other.

   A second test, `status_uptime_comes_from_started_at`, checks that a
   `DaemonState` whose `started_at` is 5 s in the past reports uptime
   ≥ 5. Put it in `handlers.rs`'s tests, or `state.rs`'s, wherever
   `handle_status`'s uptime is reachable.
5. **Docs.**
   - CLAUDE.md § "Global statics in daemon" names `DAEMON_START`. Delete
     that bullet, and say instead that uptime comes from
     `DaemonState.started_at`. If the section is then empty, remove it.
   - Add nothing else to CLAUDE.md.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log before you edit it.
- `src/webhook/server.rs`, `src/webhook/process.rs`,
  `src/webhook/trigger.rs`, and any other file under `src/webhook/` that
  reads one of the four fields. Find them with
  `grep -rn 'state\.\(config\|sessions\|schedule_store\|bus\)\b' src/webhook`.
- `src/daemon/state.rs`, `src/daemon/mod.rs`, `src/daemon/startup.rs`,
  `src/daemon/server/handlers.rs`, `src/daemon/server/mod.rs`
- `tests/integration.rs`, `tests/isolation.rs`
- `CLAUDE.md`, this doc, the milestone README's 08a row, and
  `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change.
- **First edit, by turn 10:** add `new_for_test_with` to `state.rs`, and
  make `new_for_test` delegate to it. This changes nothing else, so build
  it.
- **Then:**
  1. change `WebhookState`'s fields, and let `cargo build` list every
     reader;
  2. fix the readers in `src/webhook/`;
  3. fix the test constructions, file by file:
     - `server.rs`'s two helpers and `trigger.rs`;
     - `tests/isolation.rs`;
     - `tests/integration.rs`. It has 11 constructions, all with the
       same shape, so convert them one edit at a time.
  4. then `DAEMON_START`;
  5. then the two new tests;
  6. then the docs.
- **Make a file edit at least every 10 turns.** The compiler's error list
  is the work queue, so don't read ahead of it.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites of source files.
- Never run `git stash`, `git checkout` or `git reset`.
- **Add no new comments** to the code you move.
- **`tests/layering.rs` must stay green.** This phase adds no module edge:
  `webhook → daemon` is already allowlisted.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -n 'pub sessions\|pub schedule_store\|pub bus\|pub config' src/webhook/server.rs`
      prints nothing.
- [ ] `grep -rn 'DAEMON_START' src` prints nothing.
- [ ] Run each new test by its own name, in two calls:
      `cargo test --lib webhook_state_reads_the_daemon_state_it_was_given 2>&1 | grep -E '^test result:'`
      and
      `cargo test --lib status_uptime_comes_from_started_at 2>&1 | grep -E '^test result:'`.
      Each prints `ok. 1 passed`. Paste both.
- [ ] `cargo test --test isolation 2>&1 | grep -E '^test result:'` and
      `cargo test --test integration 2>&1 | grep -E '^test result:'` each
      print an `ok` line, with the passed count unchanged from before the
      phase: isolation **13**, integration **45**. Paste both.
- [ ] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints into an Update Log
      entry headed `### Update — <date> (evidence)`. The lib count rises
      by the new tests only (from **3289**). If the only failure is
      `a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run it by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when `cargo
   build` and `cargo test --no-run` succeed.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- `DaemonState::new_for_test_with`, a new public constructor (ledger A2;
  PE decision D2, 2026-11-30).
- Removing `daemon_uptime_secs`, or changing its signature.

## Out of scope

- The ghost spawner's signatures (`run_turn`, `trigger_ghost_turn`), and
  `AskContext` / `ConversationLoopCtx`. That is 08a2.
- `COUNTERS_TRACKER`. That is 08a2.
- Moving `src/webhook/`. That is 09g.
- `config::current()` callers (D3).

## Update Log

<!-- entries appended below this line -->
