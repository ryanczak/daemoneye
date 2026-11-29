# Phase 09c — memory-tools: the read-only memory and recall tools run on the blocking pool

**Milestone:** M42 — Performance & concurrency
**Status:** done
**Drafted:** 2026-11-29
**Depends on:** phase 09b (done)
**Estimated diff:** about +90 lines (≈35 production)
**Tags:** language=rust, kind=performance, size=xs

## Goal

This phase covers the last part of ledger row P9: the memory tools.

`dispatch_memory::dispatch` (`src/daemon/executor/dispatch_memory.rs`)
runs three read-only tools inline, on a tokio worker:
- `ReadMemory` calls `knowledge::read_memory`, which reads a file;
- `SearchRepository` calls `knowledge::search_repository`, a grep over
  runbooks, scripts, memory and events, and the heaviest of the three;
- `RecallContext` calls `recall_context`, which runs an FTS5 query and
  reads the archive.

After this phase, those three run through `tokio::task::spawn_blocking`.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **Signatures:**
  - `knowledge::read_memory(key: &str, category: &str, namespaces: &[&str]) -> String`
    is at `src/daemon/executor/knowledge/memory.rs:181`.
  - `knowledge::search_repository(query: &str, kind: &str, namespaces: &[&str]) -> String`
    is at `memory.rs:264`.
  - `recall_context(session_id: Option<&str>, args: &RecallArgs) -> String`
    is at `dispatch_memory.rs:108`.
  - `RecallArgs { query: Option<String>, turn_start: Option<u32>,
    turn_end: Option<u32>, scope: Option<String> }` is owned, and is
    built in the `RecallContext` arm.
- **`dispatch`'s borrowed namespaces.** Its `memory_namespaces` is
  `&[&str]`, and `artifact_ctx.namespaces` is `&[&str]` too.
  `SearchRepository` passes `artifact_ctx.namespaces`; `ReadMemory`
  passes `memory_namespaces`. To move them into a closure, collect them
  into a `Vec<String>`, then rebuild a `Vec<&str>` inside the closure.
- **None of these three logs an event**, so the test-HOME-lock rule in
  phase 09b's Facts does not apply. The writes (`AddMemory`,
  `UpdateMemory`, `DeleteMemory`) do log events. They are out of scope.
- **Use `spawn_blocking`, not `process::off_runtime`.** The latter has a
  tmux timeout and tmux wording.

## Required behaviour

1. **A helper.** Add
   `async fn on_blocking_pool(what: &'static str, f: impl FnOnce() -> String + Send + 'static) -> String`
   to `dispatch_memory.rs`. It runs `f` in `spawn_blocking`. A
   `JoinError` becomes `format!("Error: {what} failed: {e}")`, the same
   `Error:` form the tools already return.
2. **The three arms** call it with owned arguments:
   - **`ReadMemory`:** `key.clone()`, `category.clone()` and the
     namespaces as a `Vec<String>`.
   - **`SearchRepository`:** `query.clone()`, `kind.clone()` and
     `artifact_ctx.namespaces` as a `Vec<String>`.
   - **`RecallContext`:** `session_id.map(str::to_string)` and the
     `RecallArgs`.

   Each result text is unchanged.
3. Every other arm is unchanged.

## Statement of work

**Closed file list.** If the compiler or a test names another file,
write down why in the Update Log before you edit it.
- `src/daemon/executor/dispatch_memory.rs`: the helper, the three arms
  and the tests, in its existing test module.
- This doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

**New tests** in `dispatch_memory.rs`'s test module:
- **`on_blocking_pool_runs_off_the_calling_thread`** is the red test.
  1. Make it a plain `#[test]`.
  2. Build a `tokio::runtime::Builder::new_current_thread().enable_all()`
     runtime. Record the test thread's `std::thread::current().id()`.
  3. `block_on(on_blocking_pool("t", move || format!("{:?}", std::thread::current().id())))`.
  4. Assert that the returned id differs from the test thread's id.

  On a current-thread runtime, an inline `f()` runs on the test thread,
  so the ids match. That is the red result.
- **`on_blocking_pool_reports_a_panic_as_an_error`.** Use a closure that
  panics. Assert that the result starts with `"Error: t failed:"`.

**How to work:**
1. **First edit by turn 5.** Add `on_blocking_pool` with an inline body,
   `f()` (prefix the unused `what` with `_`, or use it in a
   `let _ = what;`), and add the red test.
2. Run `cargo test --lib on_blocking_pool_runs_off` once. Record in the
   Update Log the inequality assertion's failure. Any other failure is a
   test bug: fix it first.
3. Write the real body (rule 1), and add the panic test. Point the three
   arms at the helper (rule 2). Run `cargo test --lib dispatch_memory`
   and `cargo test --lib daemon::executor`.
4. Make a file edit at least every 10 turns.

**Running commands** (lessons from phases 02–09b):
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy`.
- **Never** background a command (`nohup … &`) and then poll it.
- **Check why a red test fails, not only that it fails.** Never re-run
  an unchanged test hoping for a different result.
- **Paste a red result only from a run you made**, at the step that
  makes it.
- The post-write lint hook can delete an import that only tests use. Put
  a test-only `use` inside the `#[cfg(test)]` item.
- **Run every acceptance command on the final tree**, after your last
  edit.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 80.

## Acceptance criteria

- [x] The Update Log records the red result from the step 2 run.
- [x] Both new tests pass, and so does every existing test in
      `daemon::executor`, unchanged.
- [x] `grep -c 'on_blocking_pool(' src/daemon/executor/dispatch_memory.rs`
      prints at least `6`. That is the definition, three arm calls, and
      the two tests' calls.
- [x] **Behaviour preserved.** The lib count is the baseline plus 2. The
      baseline is phase 09b's final lib count, as recorded in its doc.
      Paste it.
- [x] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above.
- [x] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]`** in
      production code. The panic test's `panic!` is test code.
- [x] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints. A line containing
      `panicked` that ends in `... ok` is a test name, not a failure. A
      `thread '…' panicked at src/daemon/executor/dispatch_memory.rs`
      line comes from the panic test's own closure, on a blocking-pool
      thread whose output the harness does not capture. It is expected
      while every `test result:` line says `0 failed`. If
      the only failure is `ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
      or `daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run that one test by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [x] **Paste only runs you made.** Every pasted output must match a real
      tool result in the session log.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
   Done when that entry is written.
2. **Implement.** Work in the "How to work" order, recording the red
   result at step 2. Done when the step 3 commands pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**, on the final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- `on_blocking_pool`, and the owned-argument clones in the three arms.

## Out of scope

- The write tools (`AddMemory`, `UpdateMemory`, `DeleteMemory`) and
  `ListMemories`.
- `AwaitAgentResult`, which already awaits.

## Update Log

<!-- entries appended below this line -->


### Update — 2026-11-29 20:35 (started)

Work has begun. Status flipped `todo` → `in-progress`; README and
`docs/dev/NEXT.md` mirrors updated.

**Task breakdown (Spec item 1):**

1. Break down — this entry. Write the numbered task list.
2. Implement:
   2a. Add `on_blocking_pool(what, f)` to `dispatch_memory.rs` with an
       inline body (`f()`, `what` unused), plus the red test
       `on_blocking_pool_runs_off_the_calling_thread` (plain `#[test]`,
       current-thread runtime, assert the returned thread id differs
       from the test thread's id).
   2b. Run `cargo test --lib on_blocking_pool_runs_off` once; record the
       red result (ids match on a current-thread runtime) in the Update
       Log.
   2c. Write the real body (`tokio::task::spawn_blocking`; `JoinError`
       → `format!("Error: {what} failed: {e}")`), add
       `on_blocking_pool_reports_a_panic_as_an_error`.
   2d. Point the three read-only arms (`ReadMemory`, `SearchRepository`,
       `RecallContext`) at the helper with owned arguments (collect
       namespaces into `Vec<String>`, rebuild `Vec<&str>` inside the
       closure; `RecallArgs` moved whole).
   2e. Run `cargo test --lib dispatch_memory` and
       `cargo test --lib daemon::executor`.
3. Meet the acceptance criteria — run each acceptance command once on
   the final tree; check off every item; paste the lib count (baseline
   3286, phase 09b's final) plus 2 = 3288 expected; confirm the closed
   file list via `git diff --stat` against the drafting commit
   `96f74cbb`.
4. Capture the evidence — run the four gates in four separate tool
   calls with `timeout_secs: 600`, paste results into a new Update Log
   entry; `cargo fmt --all` before staging; one conventional commit;
   leave status `in-progress` (the server authors the completion tail).


### Update — 2026-11-29 20:55 (red result and implementation)

**Task breakdown (Spec item 1):** written in the started entry above.

**Step 2b — red result.** `cargo test --lib on_blocking_pool_runs_off`
with the inline body `f()` (no `spawn_blocking`):

```
running 1 test
test daemon::executor::dispatch_memory::tests::on_blocking_pool_runs_off_the_calling_thread ... FAILED

failures:

---- daemon::executor::dispatch_memory::tests::on_blocking_pool_runs_off_the_calling_thread stdout ----

thread 'daemon::executor::dispatch_memory::tests::on_blocking_pool_runs_off_the_calling_thread' (1161227) panicked at src/daemon/executor/dispatch_memory.rs:148:9:
assertion `left != right` failed: the closure must not run on the calling thread
  left: "ThreadId(2)"
 right: "ThreadId(2)"
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
 (x2)
failures:
    daemon::executor::dispatch_memory::tests::on_blocking_pool_runs_off_the_calling_thread

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3296 filtered out; finished in 0.00s
```

Exactly the predicted red: on a current-thread runtime the inline
closure ran on the calling thread, so the ids matched.

**Step 3 — implementation.** `on_blocking_pool` now runs `f` via
`tokio::task::spawn_blocking` and formats a `JoinError` as
`Error: {what} failed: {e}`. The three read-only arms (`ReadMemory`,
`SearchRepository`, `RecallContext`) call it with owned arguments:
`key`/`category`/`query`/`kind` cloned, namespaces collected to
`Vec<String>` and rebuilt as `Vec<&str>` inside the closure,
`session_id.map(str::to_string)`, and the owned `RecallArgs` moved in.
The write arms, `ListMemories` and `AwaitAgentResult` are untouched.

- `cargo test --lib dispatch_memory`:
  `test result: ok. 3 passed; 0 failed; 0 ignored; ...`
- `cargo test --lib daemon::executor`:
  `test result: ok. 553 passed; 0 failed; 9 ignored; ...`

**Acceptance checks:**

- `grep -c 'on_blocking_pool(' src/daemon/executor/dispatch_memory.rs`
  → `6` (definition, three arm calls, two test calls).
- **Behaviour preserved.** Phase 09b's final lib count, recorded in its
  doc, is 3286 (`test result: ok. 3286 passed; 0 failed; 10 ignored;`),
  so the final lib count is 3286 + 2 = **3288**. The run on the final
  tree: `test result: ok. 3288 passed; 0 failed; 10 ignored;
  0 measured; 0 filtered out; finished in 136.43s`.
- **Closed file list.** `git diff --stat` against the drafting commit
  `96f74cbb` names only `dispatch_memory.rs`, this doc, the milestone
  README and `docs/dev/NEXT.md`:
  ```
   docs/dev/NEXT.md                                   |  2 +-
   docs/dev/milestones/M42-performance/README.md      |  2 +-
   .../M42-performance/phase-09c-memory-tools.md      | 39 +++++++++-
   src/daemon/executor/dispatch_memory.rs             | 87 ++++++++++++++++++++--
   4 files changed, 119 insertions(+), 11 deletions(-)
  ```
- **No new `unwrap()` / `expect()` / `panic!` / `#[allow]`** in
  production code: the only ones in `dispatch_memory.rs` are in the
  test module (runtime build `unwrap()`s and the panic test's
  `panic!("boom")`), plus pre-existing test `unwrap()`s in
  `recall_context_uses_the_configured_tool_result_chars`.


### Update — 2026-11-29 21:00 (end-to-end verification)

The four gates, each run once in its own tool call with
`timeout_secs: 600`, on the final tree (after `cargo fmt --all`):

**Gate 1 — `cargo fmt --all -- --check`:** clean, no output, exit 0.

**Gate 2 — `cargo build`:**
```
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.13s
```
Zero warnings (a fresh full build earlier in the session also finished
with no warnings).

**Gate 3 — `cargo clippy --all-targets --all-features -- -D warnings`:**
```
    Checking daemoneye v2.13.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 15.28s
```

**Gate 4 — `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`** — every line the command printed:
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3288 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 136.59s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.39s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.24s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.37s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.84s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.75s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
No `failures:` line. The lone non-`test result` line is a passing test
name, not a panic. Every `test result:` line says `0 failed`.

**Positive control for the phase's headline claim:** the red result in
the previous entry is the control — with the inline body the same test
failed with `left: "ThreadId(2)" / right: "ThreadId(2)"`; with the
`spawn_blocking` body it passes with a differing id, so the test can
fail and the fix is what made it pass.

### Update — 2026-11-29 20:46 (complete, server-authored)

**Summary:** Phase 09c is implemented in `src/daemon/executor/dispatch_memory.rs`: a new `on_blocking_pool(what, f)` helper runs its closure via `tokio::task::spawn_blocking` and formats a `JoinError` as `Error: {what} failed: {e}`, and the three read-only arms (`ReadMemory`, `SearchRepository`, `RecallContext`) now call it with owned arguments (namespaces collected to `Vec<String>` and rebuilt as `Vec<&str>` inside the closure; `RecallArgs` moved whole). Two tests were added — `on_blocking_pool_runs_off_the_calling_thread` (red first, recorded in the Update Log with the exact `ThreadId(2) == ThreadId(2)` failure) and `on_blocking_pool_reports_a_panic_as_an_error`. All four gates pass on the final tree; lib count is 3288 = phase 09b's 3286 + 2; `git diff --stat` against the drafting commit `96f74cbb` names only the closed file list (source, this doc, milestone README, `docs/dev/NEXT.md`); tree committed and clean.

**Notes for review:** No deviations from the spec — the `spawn_blocking`-not-`off_runtime` rule, the owned-argument clones, and the closed file list were all followed; the write arms, `ListMemories` and `AwaitAgentResult` are untouched. The panic test's `panic!("boom")` is test code only; no new `unwrap()`/`expect()`/`panic!`/`#[allow]` in production code. Status left at `in-progress` per the lifecycle split; the completion bookkeeping is the server's.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s


TEST
_the_snapshot ... ok
test g4_briefing_injects_on_next_run ... ok
test g4_briefing_read_and_clear ... ok
test g6_agent_config_roundtrip ... ok
test g6_agent_namespace_field_persisted ... ok
test presence_attach_sends_alert_state_when_alerts_are_active ... ok
test window_switch_does_not_corrupt_chat ... ignored
test presence_attach_sends_ok_before_alert_state ... ok
test session_index_persistence ... ok
test session_jsonl_round_trip ... ok
test g5_mailbox_write_and_read ... ok
test webhook_alert_at_threshold_is_injected ... ok
test webhook_alert_below_threshold_discarded ... ok
test webhook_alert_below_threshold_is_not_injected ... ok
test webhook_alert_below_threshold_is_recorded_active ... ok
test webhook_alert_error_severity_passes_warning_gate ... ok
test webhook_alert_no_severity_is_below_threshold ... ok
test webhook_alert_publishes_one_notice ... ok
test webhook_alert_unrankable_severity_is_below_threshold ... ok
test webhook_alert_unknown_severity_publishes_debug ... ok
test webhook_alert_to_event_log ... ok
test webhook_alert_without_sinks_reaches_no_history ... ok

test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.27s


running 14 tests
test webhook_ghost_e2e_http ... ignored
test held_port_cannot_be_rebound ... ok
test webhook_ports_differ_between_environments ... ok
test stub_returns_canned_response_via_make_client ... ok
test webhook_ghost_e2e_deterministic ... ok
test webhook_ghost_records_its_ssh_target_resolution ... ok
test daemon_installs_no_tmux_hooks ... ok
test an_empty_session_starts_no_tmux_server ... ok
test daemon_boots_in_throwaway_root ... ok
test notices_follow_streams_a_webhook_alert ... ok
test daemon_webhook_returns_200 ... ok
test config_contains_webhook_and_stub_url ... ok
test default_server_unchanged ... ok
test daemon_start_replays_active_alerts ... ok

test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.36s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test the_gate_ignores_plain_comment_lines ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.86s


running 8 tests
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.76s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.17s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-e787dc9e2bf6c450)
kill: (1195757): No such process
kill: (-1196431): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-c6617894852cdd28)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-2e46d34d692b7d7b)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-3600ce00cb183bc1)
     Running tests/hygiene.rs (target/debug/deps/hygiene-8f2fcc77c1eabbd1)
     Running tests/integration.rs (target/debug/deps/integration-7d0ebdf350cd1dd2)
     Running tests/isolation.rs (target/debug/deps/isolation-dbcd5540580c17c8)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-fd40c8d9321d12d7)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-9caa89c71c33c88f)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/NEXT.md` — +1 -1
- `docs/dev/milestones/M42-performance/README.md` — +1 -1
- `docs/dev/milestones/M42-performance/phase-09c-memory-tools.md` — +152 -1
- `src/daemon/executor/dispatch_memory.rs` — +79 -8

**Commit:** e1ff117f89fe41175a90ef0791ae8377833fb57a

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-11-29

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash (54 turns)
- **Scope deviations:** none
- **Calibration:** none

Reviewer checks (all run on HEAD `8bcef74c`):
- Red evidence real: session jsonl turn 28, `cargo test --lib
  on_blocking_pool_runs_off` → `... FAILED` (preview truncated after the
  panic line). Reproduced on a temporary splice making
  `on_blocking_pool`'s body `let _ = what; f()`: the `left != right`
  assertion failed, `left: "ThreadId(2)"` / `right: "ThreadId(2)"`, `3297
  filtered out`; file restored, `git diff HEAD` empty.
- Behaviour: `on_blocking_pool` runs `f` through
  `tokio::task::spawn_blocking`; a `JoinError` becomes `Error: {what}
  failed: {e}`. `ReadMemory` passes `memory_namespaces`,
  `SearchRepository` `artifact_ctx.namespaces`, `RecallContext`
  `session_id`, each as owned clones, into the same callee as before; no
  other arm is in the diff. The existing test changed only its `use`
  line.
- Gates: fmt exit 0; build exit 0; clippy exit 0; `cargo test` lib
  `3288 passed; 0 failed; 10 ignored` (09b: 3286), others 2, 6, 19, 16,
  45, 13, 8, 8, 0. `cargo test --lib daemon::executor` 553 passed, 9
  ignored. Hygiene 16 passed; allowlist diff empty.
- `grep -c 'on_blocking_pool('` → 6. The diff's only new `unwrap()` and
  `panic!` lines are in the test module. `git diff --stat` names only
  the closed file list.
