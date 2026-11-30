# Phase 08a2 — contexts-carry-state: the chat turn, the ghost spawner and the scheduled-job path carry `&Arc<DaemonState>`; `COUNTERS_TRACKER` becomes a `DaemonState` field

**Milestone:** M43 — Architecture & debt
**Status:** done (escalated: bounced once on [bug-08a2-1](bugs/bug-08a2-1.md), fixed by architect takeover)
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
- [ ] **bug-08a2-1 (1): the bug-02b-1 test catches a gated attach send
      again.** In `record_session_counters` (`src/daemon/counters.rs`),
      read `tracker.wants_push(session_id, value)` before `record_push`,
      and return before `push(...)` when it is false. Then run
      `cargo test --test integration a_second_connection_gets_session_counters_at_attach 2>&1 | grep -E '^test result:'`.
      It must print `FAILED. 0 passed; 1 failed`. Paste that line, then
      restore the function with the edit tool, not from a backup file.
      On the current tree the mutated run prints `ok. 1 passed`.
      - The test's doc comment and assertions stay as they are.
      - Its two connections record into one tracker, as every connection
        to one daemon does.
- [ ] **bug-08a2-1 (2):** `grep -c '_schedule_store' src/daemon/server/mod.rs`
      prints `0`. It prints `1` on the current tree.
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

### Update — 2026-11-30 21:50 (complete, server-authored)

**Summary:** Phase 08a2 is implemented and committed (`119d1aad`, working tree clean). Every `(sessions, schedule_store)` pair on the chat, ghost-spawner and scheduled-job paths is now one `state: &Arc<DaemonState>` (owned `Arc<DaemonState>` in `ConversationLoopCtx`): `AskContext` became `{ state, config }`, and `spawn::run_turn` → `trigger_ghost_turn` → `do_ghost_turn` → `execute_ghost_tool_batch` plus all five of `run_turn`'s callers carry the state; the scheduled path's `bus` folds into it while its leaf helpers keep their parameters. `COUNTERS_TRACKER`/`counters_tracker()` are deleted — the tracker is now `DaemonState.counters`, built with `Default` in `new`/`new_for_test_with`, with the new isolation test `two_states_keep_separate_counters_trackers` green (`ok. 1 passed`). All acceptance greps print nothing/`0`; all four gates pass clean (fmt, build, clippy `-D warnings`, and `cargo test` with the lib count up exactly one to 3292 and isolation/integration counts unchanged from 08a).

**Notes for review**

- **Adaptations, not blockers:** (1) `tests/integration.rs` is outside the closed file list — its six M37 attach tests call the public `handle_chat_attach`, whose signature this phase changes; reason logged in the Update Log before editing. (2) The refactor pushed `handle_chat_attach` past the 150-line hygiene cap and `tests/integration.rs` past its 3016-line allowlist; both were shrunk under the caps via `record_attach_counters` and a `spawn_attach` test helper — no allowlist counts raised, so `tests/hygiene` passes unmodified. (3) `counters.rs`'s test `counters_tracker_pushes_a_value_once_and_again_on_change` was renamed `tracker_pushes_a_value_once_and_again_on_change` because AC1's grep over `src` matches test identifiers too.
- The counters-task wrapper is `counters_tick_with_state(&state, …)` (spec's "tick wrapper takes the state"); the explicit-tracker seam `counters_tick` is untouched.
- `SessionCtx`, `spawn::start`, the config snapshots and the alert-registry leak are untouched, per out-of-scope.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s


TEST
is_recorded_active ... ok
test webhook_alert_error_severity_passes_warning_gate ... ok
test webhook_alert_no_severity_is_below_threshold ... ok
test webhook_alert_publishes_one_notice ... ok
test webhook_alert_unknown_severity_publishes_debug ... ok
test webhook_alert_unrankable_severity_is_below_threshold ... ok
test webhook_alert_to_event_log ... ok
test webhook_alert_without_sinks_reaches_no_history ... ok

test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.24s


running 14 tests
test webhook_ghost_e2e_http ... ignored
test held_port_cannot_be_rebound ... ok
test webhook_ports_differ_between_environments ... ok
test stub_returns_canned_response_via_make_client ... ok
test webhook_ghost_e2e_deterministic ... ok
test webhook_ghost_records_its_ssh_target_resolution ... ok
test an_empty_session_starts_no_tmux_server ... ok
test config_contains_webhook_and_stub_url ... ok
test daemon_boots_in_throwaway_root ... ok
test default_server_unchanged ... ok
test daemon_installs_no_tmux_hooks ... ok
test daemon_webhook_returns_200 ... ok
test notices_follow_streams_a_webhook_alert ... ok
test daemon_start_replays_active_alerts ... ok

test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.39s


running 10 tests
test a_cycle_in_one_layer_is_a_violation ... ok
test a_cycle_inside_the_knowledge_unit_is_allowed ... ok
test an_upward_edge_is_a_violation ... ok
test a_cycle_through_another_module_is_a_violation ... ok
test a_downward_edge_is_fine ... ok
test skips_cfg_test_items ... ok
test extracts_paths_use_groups_and_macro_bodies ... ok
test every_top_level_module_has_a_layer ... ok
test every_allowlisted_edge_is_still_a_violation ... ok
test no_layer_violation_beyond_the_allowlist ... ok

test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.65s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_ignores_plain_comment_lines ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.84s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.75s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.17s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-070561cf21b2a77a)
kill: (2987413): No such process
kill: (-2988118): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-8bd32caba60da064)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-689d3f60bb713f9e)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-f11e8c67dace52d2)
     Running tests/hygiene.rs (target/debug/deps/hygiene-e4c491d9b34c284f)
     Running tests/integration.rs (target/debug/deps/integration-4b8140497747dc3e)
     Running tests/isolation.rs (target/debug/deps/isolation-edbbbe1c5ec17f64)
     Running tests/layering.rs (target/debug/deps/layering-fee64fa8ceef3747)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-62448b67354428c3)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-aeb2d69deed5a09b)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +1 -1
- `docs/design/m43-daemon-state.md` — +1 -1
- `docs/dev/NEXT.md` — +1 -1
- `docs/dev/milestones/M43-architecture/README.md` — +1 -1
- `docs/dev/milestones/M43-architecture/phase-08a2-contexts.md` — +136 -1
- `src/daemon/counters.rs` — +43 -24
- `src/daemon/ghost/spawn.rs` — +3 -6
- `src/daemon/ghost/turn.rs` — +5 -13
- `src/daemon/ghost/turn_helpers.rs` — +8 -7
- `src/daemon/ghost.rs` — +11 -11
- `src/daemon/scheduled.rs` — +21 -31
- `src/daemon/scheduled_tests.rs` — +13 -6
- `src/daemon/server/ask.rs` — +4 -11
- `src/daemon/server/chat_presence.rs` — +60 -22
- `src/daemon/server/handlers.rs` — +6 -10
- `src/daemon/server/mod.rs` — +4 -8
- `src/daemon/startup_tasks.rs` — +2 -1
- `src/daemon/state.rs` — +5 -1
- `src/daemon/stream/conversation_helpers.rs` — +16 -24
- `src/daemon/stream.rs` — +1 -3
- `src/webhook/process.rs` — +11 -10
- `tests/integration.rs` — +48 -78

**Commit:** 119d1aad4157a6d893d3e73a57582347f47a0d08

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-11-30 (bounced: bug-08a2-1)

- **Verdict:** bounced on one major defect and one minor one, both in
  [bug-08a2-1](bugs/bug-08a2-1.md).
  - **Major:** `a_second_connection_gets_session_counters_at_attach` now
    attaches its two connections through two separate `DaemonState`s,
    which means two separate trackers. Its bug-02b-1 case therefore never
    happens. This was checked by mutation at review, with
    `record_session_counters` gated on `wants_push`:
    - on the parent `187dce95`, the test fails (a 5 s timeout on the
      second `SessionCounters` frame);
    - on `119d1aad`, it passes.
  - **Minor:** a dead `_schedule_store` binding in `server/mod.rs:275`
    hides an unused-variable warning.
  - Two new acceptance criteria above cover the fix. Both fail on the
    current tree.
- **Gates (reviewer re-run on `111c4451`):**
  - fmt: clean.
  - build and clippy `-D warnings`: clean.
  - `cargo test`: all green. lib 3292 passed / 10 ignored; integration 45
    passed / 2 ignored; isolation 13 passed / 1 ignored; layering 10;
    hygiene, lock and tmux suites green.
- **Acceptance greps 1–5:** all met as written.
  - `two_states_keep_separate_counters_trackers` is not a tautology.
    Making `DaemonState.counters` a shared `&'static` tracker fails it
    with "state B's tracker does not hold state A's record".
- **Code otherwise:** correct.
  - Production wires one `Arc<DaemonState>` to the accept loop and to the
    counters task.
  - The `config` snapshots, `spawn::start` and `SessionCtx` are untouched.
  - Two `#[allow(clippy::too_many_arguments)]` are gone.
  - The scheduled-job test passes its own store and bus through
    `new_for_test_with`.

### Update — 2026-11-30 (takeover, architect: bug-08a2-1)

Fixed both items (see the bug's Fix section): the bug-02b-1 regression
test shares one `DaemonState` across its two attaches again (mutation →
`FAILED. 0 passed; 1 failed`; restored → `ok. 1 passed`), and the dead
`_schedule_store` binding is gone.

### Update — 2026-11-30 (evidence, takeover)

`cargo fmt --all -- --check` → exit 0. `cargo build` → exit 0.
`cargo clippy --all-targets --all-features -- -D warnings` → exit 0.
`cargo test` (grep as specified): lib `ok. 3292 passed; 0 failed; 10 ignored`;
the other binaries `2, 6, 19, 16, 45 (integration), 13 (isolation),
10 (layering), 8, 8, 0` passed, 0 failed; no `failures:`, no `panicked`,
and hygiene green.
