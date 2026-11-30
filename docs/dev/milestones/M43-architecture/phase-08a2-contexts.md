# Phase 08a2 — contexts-carry-state: the chat turn, the ghost spawner and the scheduled-job path carry `&Arc<DaemonState>`; `COUNTERS_TRACKER` becomes a `DaemonState` field

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
**Drafted:** 2026-11-30
**Depends on:** phase 08a (done)
**Estimated diff:** about ±350 lines across `src/daemon/` and
`src/webhook/process.rs`
**Tags:** language=rust, kind=refactor, size=m

## Goal

Ledger row A2. **PE decision D2** (2026-11-30,
[`docs/design/m43-daemon-state.md`](../../../design/m43-daemon-state.md)):
daemon code carries the whole `&Arc<DaemonState>`, not separate fields.

Today the chat turn, the ghost spawner's turn and the scheduled-job path
each pass `sessions: &SessionStore` and `schedule_store: &Arc<ScheduleStore>`
as two separate parameters. Both are `DaemonState` fields. This phase:
- replaces every such pair with one `state: &Arc<DaemonState>` (or an owned
  `Arc<DaemonState>` in a struct that owns its fields);
- turns `COUNTERS_TRACKER`, a process-wide static, into a `DaemonState`
  field.

The refactor **preserves behaviour**. No other static moves: the shells, the
bus and the runs come in 08b–08e.

**The `config: &Config` snapshot parameters stay as they are.** A turn reads
one config snapshot and keeps it, which is the existing convention (D3). Do
not replace them with `state.config.current()`.

## Facts (pre-verified 2026-11-30; do not re-derive)

- **The pairs to replace**, in call order:
  - **Chat:** `AskContext` (`src/daemon/server/ask.rs`) has `sessions`,
    `schedule_store` and `config`. It is built once, in
    `src/daemon/server/mod.rs`, inside `handle_client`, which already holds
    the client's `Arc<DaemonState>`.
  - **Chat:** `ConversationLoopCtx` (`src/daemon/stream.rs`) owns
    `sessions: SessionStore` and `schedule_store: Arc<ScheduleStore>`. It is
    built once, in `ask.rs`. It is read in `stream/conversation.rs` and
    `stream/conversation_helpers.rs` (whose chat consumer calls
    `spawn::run_turn`).
  - **Ghost spawner:** `spawn::run_turn` (`src/daemon/ghost/spawn.rs`) →
    `trigger_ghost_turn` (`src/daemon/ghost.rs`) → `do_ghost_turn`
    (`ghost/turn.rs`) → `execute_ghost_tool_batch` (`ghost/turn_helpers.rs`,
    whose nested-ghost consumer calls `spawn::run_turn` again). Each takes
    `sessions` and `schedule_store`.
  - **`spawn::run_turn`'s five production callers:**
    - the webhook (`src/webhook/process.rs`), via `state.daemon` since 08a;
    - the scheduled-job path (`src/daemon/scheduled.rs`);
    - resume (`handle_resume_run` in `src/daemon/server/handlers.rs`,
      called from `server/mod.rs`, which has the state);
    - the chat consumer;
    - the nested consumer.
  - **Scheduled job:** `run_scheduled_job(job, state: &Arc<DaemonState>)`
    already takes the state. It splits it again into
    `run_scheduled_job_inner(job, store, sessions, config, bus)` and
    `run_scheduled_ghost_job(…, store, sessions, config, bus, …)`.
    - `run_scheduled_job_inner` has one test caller in
      `src/daemon/scheduled_tests.rs`. It builds its own store and bus.
      Give that test a `DaemonState::new_for_test_with(…)` (added in 08a)
      built from the same parts.
    - `bus` is a `DaemonState` field too, so it folds into `state` here as
      well.
    - **Only those two functions change.** The leaf helpers they call
      (`notify_job_result`, and the other `store` / `bus` helpers in
      `scheduled.rs`) keep their parameters. They are tested on their own,
      and the two callers pass `&state.schedules` / `&state.bus` to them.
- **`spawn::start(sessions, …)` keeps its `SessionStore` parameter.** Its
  tool-path caller (`executor/knowledge/ghost.rs`) reaches it through
  `SessionCtx`, which does not carry the state until 08b. Leave `start`
  and `SessionCtx` alone.
- **`COUNTERS_TRACKER`** (`src/daemon/counters.rs`) is a
  `OnceLock<Mutex<CountersTracker>>` reached through `counters_tracker()`.
  - Three production functions use it:
    - `record_session_counters`, called from
      `server/chat_presence.rs` `handle_chat_attach`;
    - `forget_session_counters`, called from `chat_presence.rs` on the
      last close;
    - `counters_tick_with_global`, called by the counters task in
      `src/daemon/startup_tasks.rs`.
  - `counters_tick(reg, ghosts, ids, &mut tracker, push)` is already the
    seam that takes an explicit tracker. It stays.
  - `chat_presence.rs`'s functions take a `SessionStore` today. Thread the
    state to them from `server/mod.rs` the same way as the ask path.

## Required behaviour

1. **Every `(sessions, schedule_store)` pair** on the chat, ghost-spawner
   and scheduled-job paths named in Facts becomes one
   `state: &Arc<DaemonState>`. Where the holder is a struct that owns its
   fields (`ConversationLoopCtx`), it becomes `state: Arc<DaemonState>`.
   - Readers use `state.sessions` and `state.schedules`.
   - The scheduled path's `bus` parameter becomes `state.bus`.
   - `AskContext` becomes `{ state: &Arc<DaemonState>, config: &Config }`.
2. **`DaemonState` gains `counters: Mutex<CountersTracker>`.**
   - `new` and `new_for_test_with` build it with `Default`.
   - `COUNTERS_TRACKER` and `counters_tracker()` are deleted.
   - `record_session_counters`, `forget_session_counters` and the tick
     wrapper take the state, or its tracker, instead.
   - `counters.rs`'s own tests that called the `_with_global` wrapper drive
     a `DaemonState::new_for_test(…)` instead. Nothing global is left to
     share.
3. **Tests.** Add `two_states_keep_separate_counters_trackers` in
   `counters.rs`'s test module:
   1. two `DaemonState::new_for_test`;
   2. record one session's counters through state A;
   3. assert that state A's tracker holds it and state B's does not.

   That is the isolation this phase buys.
4. **Docs.**
   - In CLAUDE.md, the `src/daemon/counters.rs` row says "the
     `CountersTracker` last-pushed map". Say it is a `DaemonState` field.
   - The `docs/design/m43-daemon-state.md` § 4 08a row lists
     `COUNTERS_TRACKER` as removed in 08a. Add "(08a2)".
   - Nothing else.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log before you edit it.
- `src/daemon/server/ask.rs`, `ask_helpers.rs`, `mod.rs`, `handlers.rs`,
  `chat_presence.rs`
- `src/daemon/stream.rs`, `stream/conversation.rs`,
  `stream/conversation_helpers.rs`
- `src/daemon/ghost.rs`, `ghost/spawn.rs`, `ghost/turn.rs`,
  `ghost/turn_helpers.rs`
- `src/daemon/scheduled.rs`, `scheduled_tests.rs`, `startup_tasks.rs`
- `src/daemon/counters.rs`, `src/daemon/state.rs`
- `src/webhook/process.rs`
- `CLAUDE.md`, `docs/design/m43-daemon-state.md`, this doc, the milestone
  README's 08a2 row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change.
- **First edit, by turn 10:** add `counters: Mutex<CountersTracker>` to
  `DaemonState`, plus the red test `two_states_keep_separate_counters_trackers`.
  Build it, and see the test fail or not compile.
- **Then the counters functions,** until that test is green.
- **Then the ghost spawner chain,** from the bottom up:
  1. `execute_ghost_tool_batch`;
  2. `do_ghost_turn`;
  3. `trigger_ghost_turn`;
  4. `spawn::run_turn`;
  5. its five callers.
- **Then the chat path:** `ConversationLoopCtx`, then `AskContext`.
- **Then the scheduled path.**
- **Then the docs.**
- After each signature change, let `cargo build`'s error list be the work
  queue. Don't read ahead of it.
- Make a file edit at least every 10 turns.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a command
  and poll it.
- No `python`/`perl`/`sed -i` rewrites of source files.
- Never run `git stash`, `git checkout` or `git reset`.
- **Add no new comments** to the code you change. You may edit an existing
  doc comment that names a removed parameter or static.
- `tests/layering.rs` must stay green. This phase adds no module edge.
- **Test isolation gotcha (08a found it).** Webhook and alert tests that
  fire through a `test_bus` still reach the process-global alert registry.
  If a test outside your change starts failing with an unexpected
  `AlertState` frame, the cause is a leaked registry entry. Do not change
  the test's assertion.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -rn 'COUNTERS_TRACKER\|fn counters_tracker' src` prints
      nothing.
- [ ] `grep -rn 'schedule_store: &Arc<ScheduleStore>' src/daemon/ghost src/daemon/ghost.rs src/daemon/stream src/daemon/stream.rs src/daemon/scheduled.rs`
      prints nothing.
- [ ] `grep -n 'async fn run_scheduled_job_inner\|async fn run_scheduled_ghost_job' -A9 src/daemon/scheduled.rs | grep -c 'ScheduleStore\|SessionStore\|bus:'`
      prints `0`.
- [ ] `grep -n 'pub sessions\|pub schedule_store' src/daemon/stream.rs src/daemon/server/ask.rs`
      prints nothing.
- [ ] `cargo test --lib two_states_keep_separate_counters_trackers 2>&1 | grep -E '^test result:'`
      prints `ok. 1 passed`. Paste it.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints into an Update Log entry
      headed `### Update — <date> (evidence)`.
      - The lib count rises by the new test only, from 08a's final count.
      - The `isolation` and `integration` counts are unchanged.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when `cargo build`
   and `cargo test --no-run` succeed.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The `DaemonState.counters` field (ledger A2; PE decisions D1 and D2,
  2026-11-30).
- Changing the signatures of the private and `pub(crate)` functions named
  in Facts.

## Out of scope

- `SessionCtx` and `spawn::start`. That is 08b.
- `crate::shell::registry()`, `bus::global()`, `alert_registry()` and the
  run registries. Those are 08b–08d.
- The `config: &Config` snapshots (D3).
- The process-global alert registry's test leak. It goes in 08c, when
  alerts move into the state.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-30 12:55 (started)

Work on 08a2 has begun: status flipped to in-progress here and in the
milestone README's 08a2 row.

**Task breakdown:**
1. Add `counters: Mutex<CountersTracker>` to `DaemonState` (`new` and
   `new_for_test_with` build it with `Default`) plus the red test
   `two_states_keep_separate_counters_trackers`; build and see it fail.
2. Convert the counters functions: delete `COUNTERS_TRACKER` /
   `counters_tracker()`; `record_session_counters`, `forget_session_counters`
   and the tick wrapper take the state or tracker; update `counters.rs`'s
   tests that used the `_with_global` wrapper to drive
   `DaemonState::new_for_test`; green the new test.
3. Thread the state to `chat_presence.rs` (`handle_chat_attach`, last close)
   from `server/mod.rs`; update `startup_tasks.rs`'s counters task.
4. Ghost spawner chain bottom-up: `execute_ghost_tool_batch` →
   `do_ghost_turn` → `trigger_ghost_turn` → `spawn::run_turn`, then its five
   callers (webhook, scheduled, resume, chat consumer, nested consumer).
5. Chat path: `ConversationLoopCtx` (owned `Arc<DaemonState>`), then
   `AskContext` → `{ state, config }`.
6. Scheduled path: `run_scheduled_job_inner` and
   `run_scheduled_ghost_job` take the state (bus folds in); the
   `scheduled_tests.rs` caller gets `DaemonState::new_for_test_with(…)`;
   leaf helpers keep their parameters.
7. Docs: CLAUDE.md counters row, design doc §4 08a row "(08a2)",
   `docs/dev/NEXT.md`.
8. Run the acceptance-criteria greps, the four gates, write the `(evidence)`
   entry, commit.

### Update — 2026-11-30 13:05 (progress)

Counters work landed. `DaemonState` gained `counters: Mutex<CountersTracker>`
(built with `Default` in `new` and `new_for_test_with`);
`COUNTERS_TRACKER` / `counters_tracker()` are deleted;
`record_session_counters` and `forget_session_counters` take the tracker,
`counters_tick_with_global` became `counters_tick_with_state(&state, …)`,
and the counters.rs tests drive a `DaemonState::new_for_test` instead of the
static. `two_states_keep_separate_counters_trackers` is green:

```
test daemon::counters::tests::two_states_keep_separate_counters_trackers ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3301 filtered out; finished in 0.00s
```

`handle_chat_attach` now takes `Arc<DaemonState>` (threaded from
`dispatch_client_request` in `server/mod.rs`); its tests build the state with
`new_for_test_with`.

**File outside the closed list, with reason:** `tests/integration.rs` — its
six M37 attach tests call the public `handle_chat_attach`, whose signature
this phase changes; they build the state with a local `attach_state` helper
over `new_for_test_with`.

### Update — 2026-11-30 13:05 (progress, 2)

Ghost spawner, chat and scheduled paths landed. `spawn::run_turn`,
`trigger_ghost_turn`, `do_ghost_turn` and `execute_ghost_tool_batch` each
carry `&Arc<DaemonState>`; all five `run_turn` callers (webhook, scheduled,
resume, chat consumer, nested consumer) pass the state. `ConversationLoopCtx`
holds an owned `state: Arc<DaemonState>`; `AskContext` is now
`{ state: &Arc<DaemonState>, config: &Config }`. `run_scheduled_job_inner`
and `run_scheduled_ghost_job` take the state (store, sessions and bus read
off it); the leaf helpers keep their parameters and the
`scheduled_tests.rs` caller builds a `DaemonState::new_for_test_with` from
the same parts. `handle_resume_run` and `handle_chat_attach` take the state
from `dispatch_client_request`. `SessionCtx` and `spawn::start` untouched,
per scope.

Two hygiene caps would have tripped: `handle_chat_attach` grew past the
150-line function cap (the attach-counters block became a
`record_attach_counters` helper), and `tests/integration.rs` grew past its
3016-line allowlist (the six attach tests share a `spawn_attach` helper).
Both stay under the caps; the allowlist counts are unchanged.

### Update — 2026-11-30 13:46 (evidence)

**Acceptance-criteria greps (final tree):**

- `grep -rn 'COUNTERS_TRACKER\|fn counters_tracker' src` → no output.
- `grep -rn 'schedule_store: &Arc<ScheduleStore>' src/daemon/ghost
  src/daemon/ghost.rs src/daemon/stream src/daemon/stream.rs
  src/daemon/scheduled.rs` → no output.
- `grep -n 'async fn run_scheduled_job_inner\|async fn
  run_scheduled_ghost_job' -A9 src/daemon/scheduled.rs | grep -c
  'ScheduleStore\|SessionStore\|bus:'` → `0`.
- `grep -n 'pub sessions\|pub schedule_store' src/daemon/stream.rs
  src/daemon/server/ask.rs` → no output.
- `cargo test --lib two_states_keep_separate_counters_trackers 2>&1 | grep
  -E '^test result:'`:

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3301 filtered out; finished in 0.00s
```

**Four gates, each run once, each in its own tool call:**

`cargo fmt --all -- --check` → clean (exit 0, no output).

`cargo build`:

```
   Compiling daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 11.43s
```

`cargo clippy --all-targets --all-features -- -D warnings`:

```
    Checking daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 15.39s
```

`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`
— every line it prints:

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3292 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 139.08s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.41s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.42s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.65s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.84s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.75s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

The lib count rose from 08a's 3291 to 3292 — the new
`two_states_keep_separate_counters_trackers` only. The `isolation` (2) and
`integration` (45) counts are unchanged from 08a's final run.
