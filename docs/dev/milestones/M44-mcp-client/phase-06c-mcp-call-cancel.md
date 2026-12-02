# Phase 06c — mcp-call-cancel: a run cancel cancels an in-flight MCP call

**Milestone:** M44 — MCP client
**Status:** done
**Drafted:** 2026-12-02
**Depends on:** phase 06a (done), phase 06b (done)
**Estimated diff:** about +150 lines
**Tags:** language=rust, kind=feature, size=s

## Goal

Since 06a an MCP call runs with `std::future::pending()` as its cancel
future (`src/daemon/executor/dispatch_mcp.rs`), so only the entry's
timeout ends it. The milestone's exit criterion says a turn cancel
cancels an in-flight MCP call, and the server gets
`notifications/cancelled`. Today the run's `RunCancelSignal` never
reaches the executor:
- in a chat turn it is a local in `run_conversation_loop`, polled only
  while the model streams;
- in a ghost run `do_ghost_turn` holds it but does not pass it to the
  tool batch.

This phase carries the signal into `SessionCtx` and has the MCP arm
cancel on it. No other tool changes behaviour.

## Facts (pre-verified 2026-12-02 — do not re-derive)

1. **The signal.** `crate::daemon::run::RunCancelSignal`
   (`src/daemon/run/cancel.rs`) is `Clone`.
   - `pub async fn cancelled(&mut self) -> CancelReason` resolves once
     the run is cancelled. It parks forever if the handle is dropped
     unflipped.
   - `RunCancelSignal::new() -> (RunCancelHandle, RunCancelSignal)`;
     `handle.cancel(reason)` flips it.
   - It is re-exported as `daemoneye::daemon::run::RunCancelSignal`
     (with `RunCancelHandle`), so `tests/` can name it.
   - `CancelReason` is `daemoneye::daemon::run::CancelReason`. Use
     `CancelReason::UserStop` in tests.
2. **`SessionCtx`** (`src/daemon/executor/mod.rs`) is `Copy`; adding a
   reference field keeps it `Copy`.
   - Add `pub cancel: Option<&'a crate::daemon::run::RunCancelSignal>`.
   - `SessionCtx::new` (`src/daemon/executor/route.rs`) keeps its six
     parameters and sets `cancel: None`.
   - Add `pub fn with_cancel(mut self, cancel: &'a RunCancelSignal) -> Self`
     beside `new`.
   - Every struct-literal construction (`grep -rn 'SessionCtx {' src`)
     gains `cancel: None,`. These are mostly tests. A destructuring
     `let SessionCtx { .. } = ctx` needs a change only if the compiler
     says so.
3. **Chat.** `run_conversation_loop` (`src/daemon/stream/conversation.rs`)
   holds `mut cancel_signal`.
   - Pass `&cancel_signal` to `handle_chat_done_event`, and on to
     `execute_chat_tool_batch` (both in
     `src/daemon/stream/conversation_helpers.rs`), as a new parameter
     `cancel: &crate::daemon::run::RunCancelSignal`.
   - In `execute_chat_tool_batch`, chain `.with_cancel(cancel)` onto
     the existing `SessionCtx::new(...)`.
4. **Ghost.** `do_ghost_turn` (`src/daemon/ghost/turn.rs`) has
   `cancel: &RunCancelSignal`.
   - Pass it to `execute_ghost_tool_batch`
     (`src/daemon/ghost/turn_helpers.rs`) as a new parameter.
   - In that function, chain `.with_cancel(cancel)` onto its
     `SessionCtx::new(...)`.
5. **The MCP arm** (`dispatch_mcp.rs`). Add
   `pub(super) fn cancel_future(cancel: Option<&RunCancelSignal>) -> impl Future<Output = ()> + use<>`.
   - It clones the signal and returns `async move { … }`.
   - With `Some`, the future awaits `cancelled()` and returns `()`.
   - With `None`, it awaits `std::future::pending::<()>()`.
   - `dispatch` passes `cancel_future(ctx.cancel)` to `conn.call`
     instead of `std::future::pending()`.
   - A cancelled call already gives `McpCallOutcome::Cancelled`, whose
     `to_text` is `MCP tool <name> was cancelled` and whose
     `event_outcome` is `cancelled` (06a), so no text changes.
6. **Gotcha.** `RunCancelSignal::cancelled` takes `&mut self`, so clone
   the signal into the `async move` block. Do not try to hold the
   borrowed `&RunCancelSignal` across the await.

## Required behaviour

1. **`cancel_future_follows_the_run_signal`** (in `dispatch_mcp.rs`'s
   tests, `#[tokio::test]`):
   - with `Some(&sig)` the future is still pending after 50 ms; after
     `handle.cancel(..)` it resolves within 1 s;
   - with `None` it is still pending after 100 ms;
   - a signal whose handle was dropped without cancelling is still
     pending after 100 ms.

   Check "still pending" with `tokio::time::timeout(.., fut).await.is_err()`.
2. **`a_run_cancel_cancels_an_in_flight_mcp_call`** (in
   `tests/mcp_client.rs`, registered in `run_tests!`):
   1. connect the fixture with `entry_with_mark(&mark)`;
   2. make a `RunCancelSignal::new()` pair;
   3. spawn a task that sleeps 200 ms, then calls `handle.cancel(..)`;
   4. call `slow` with `{"ms": 5000}` and a 30 s timeout, passing a
      cancel future built from the signal the way `cancel_future` does.
      `cancel_future` is private to the lib, so write the
      `async move { sig.cancelled().await; }` inline.

   It asserts:
   - the outcome is `McpCallOutcome::Cancelled`;
   - `outcome.to_text("mcp__a__slow", 30)` is `MCP tool mcp__a__slow was cancelled`;
   - the mark file appears within 3 s (the server saw
     `notifications/cancelled`).

**Counts:**
- no existing test is removed;
- lib rises by 1;
- mcp_client goes from 28 to 29;
- integration 45, isolation 14 and layering 13 stay the same.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/daemon/executor/mod.rs`, `src/daemon/executor/route.rs`,
  `src/daemon/executor/dispatch_mcp.rs`
- the files holding `SessionCtx {` struct literals (from the grep in
  Fact 2), for `cancel: None,` only
- `src/daemon/stream/conversation.rs`,
  `src/daemon/stream/conversation_helpers.rs`
- `src/daemon/ghost/turn.rs`, `src/daemon/ghost/turn_helpers.rs`
- `tests/mcp_client.rs`
- `CLAUDE.md`: in the `dispatch_mcp.rs` text of the executor-families
  row, say a run cancel (chat or ghost) cancels the call through
  `SessionCtx.cancel`
- this doc, the milestone README's 06c row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change.
- **Edit 1, by turn 3:** add the `cancel` field and `with_cancel`, then
  run `cargo build` (with `timeout_secs: 600`). The compiler lists
  every literal that needs `cancel: None,`; fix them all.
- **Then, in this order:**
  1. `cancel_future` + test 1 + the `dispatch` change;
  2. the chat threading (Fact 3);
  3. the ghost threading (Fact 4);
  4. test 2;
  5. CLAUDE.md.
- **Make a file edit at least every 8 turns.** Every symbol you need is
  named above, so do not survey. If you have read for 6 turns without
  editing, make the next edit from the Facts.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it. If a test run is killed at a timeout, it hung:
  do not re-run it. Read the test.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **The post-write `cargo clippy --fix` hook deletes imports that only
  tests use.** Keep test-only imports inside the test module.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] Tests 1 and 2 pass. Paste their `test result:` lines, using
      `cargo test --test mcp_client` for test 2.
- [ ] A mutation: make `cancel_future` ignore its argument and always
      await `pending`. Test 1 goes red. Paste the red, then restore.
- [ ] `grep -n 'with_cancel' src/daemon/stream/conversation_helpers.rs src/daemon/ghost/turn_helpers.rs`
      prints exactly one line per file.
- [ ] `grep -n 'std::future::pending()' src/daemon/executor/dispatch_mcp.rs`
      prints no line inside `fn dispatch`.
- [ ] `cargo test --test hygiene` passes.
      `git diff --stat HEAD -- tests/hygiene_allowlist.txt` prints
      nothing.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Capture each run to a file, then paste the file, into an Update Log
      entry headed `### Update — <date> (evidence)`. The known flakes,
      re-run by exact name, are
      `a_root_edit_on_a_host_answers_the_password_prompt` and
      `an_unanswered_root_edit_leaves_the_file_unedited`.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when tests 1–2
   pass.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The `SessionCtx.cancel` field and `with_cancel`.
- The new parameters on `handle_chat_done_event`,
  `execute_chat_tool_batch` and `execute_ghost_tool_batch`.

## Out of scope

- Cancelling any tool other than an MCP call.
- The live end-to-end cancel check (phase 07).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-02 12:06 (started)

Work has begun on phase 06c. Status flipped to `in-progress`.

**Task breakdown:**
1. Add `SessionCtx.cancel: Option<&'a RunCancelSignal>` field and
   `with_cancel` builder; set `cancel: None` in every struct literal;
   `cargo build` to enumerate them.
2. Add `cancel_future` to `dispatch_mcp.rs`, thread it into `conn.call`
   in `dispatch`, and write test 1 (`cancel_future_follows_the_run_signal`).
3. Chat threading: pass the signal from `run_conversation_loop` through
   `handle_chat_done_event` and `execute_chat_tool_batch` into
   `with_cancel`.
4. Ghost threading: pass the signal from `do_ghost_turn` through
   `execute_ghost_tool_batch` into `with_cancel`.
5. Test 2 (`a_run_cancel_cancels_an_in_flight_mcp_call`) in
   `tests/mcp_client.rs`, registered in `run_tests!`.
6. CLAUDE.md executor-families row wording.
7. Acceptance-criteria greps, mutation check, hygiene test, four gates,
   evidence entry, commit.

### Update — 2026-12-02 13:05 (end-to-end verification)

Test 1 (`cancel_future_follows_the_run_signal`, `cargo test --lib`):

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3375 filtered out; finished in 0.00s
```

Test 2 (`a_run_cancel_cancels_an_in_flight_mcp_call`,
`cargo test --test mcp_client` — 28 → 29 tests):

```
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

Mutation check: made `cancel_future` ignore its argument and always await
`std::future::pending::<()>()`; test 1 went red:

```
thread 'daemon::executor::dispatch_mcp::tests::cancel_future_follows_the_run_signal' panicked at src/daemon/executor/dispatch_mcp.rs:402:9:
the future resolves once the run is cancelled
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3375 filtered out; finished in 0.00s
```

Restored; test 1 green again (line above).

Acceptance greps:

- `grep -n 'with_cancel' src/daemon/stream/conversation_helpers.rs
  src/daemon/ghost/turn_helpers.rs` → exactly one line per file:
  `conversation_helpers.rs:500: .with_cancel(cancel),` and
  `turn_helpers.rs:502: .with_cancel(cancel),`
- `grep -n 'std::future::pending()' src/daemon/executor/dispatch_mcp.rs`
  → one match, line 130, inside `cancel_future`'s `None` arm — no match
  inside `fn dispatch`.
- `cargo test --test hygiene` → `test result: ok. 16 passed; 0 failed; …`
  and `git diff --stat HEAD -- tests/hygiene_allowlist.txt` prints nothing.

A note on the hygiene fix: threading `cancel` into
`execute_ghost_tool_batch` pushed `do_ghost_turn` over the 150-line cap
(156 lines), so the model-setup block was extracted to
`resolve_ghost_client` in `turn_helpers.rs` (no behaviour change; the
lib test count rises by 1 for test 1, as counted).

### Update — 2026-12-02 13:10 (evidence)

The four gates, run once each on the final tree, in four separate calls,
each captured to a file.

`cargo fmt --all -- --check` (/tmp/p06c/fmt.txt):

```
fmt exit: 0
```

(no output — clean)

`cargo build` (/tmp/p06c/build.txt):

```
   Compiling daemoneye v2.15.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 5.28s
build exit: 0
```

`cargo clippy --all-targets --all-features -- -D warnings`
(/tmp/p06c/clippy.txt):

```
    Checking daemoneye v2.15.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 14.42s
clippy exit: 0
```

`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`
(/tmp/p06c/test.txt):

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3366 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 144.79s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.51s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.24s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.46s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.70s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.02s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.80s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test exit: 0
```

Lib 3366 (was 3365 — +1 for test 1), mcp_client 29 (was 28), integration
45 / isolation 14 / layering 13 unchanged. No flakes appeared in this run,
so no re-runs were needed.

### Update — 2026-12-02 12:42 (complete, server-authored)

**Summary:** Phase 06c is implemented and committed. The run's `RunCancelSignal` now reaches the executor: `SessionCtx` gained `cancel: Option<&'a RunCancelSignal>` (still `Copy`) with a `with_cancel` builder; `run_conversation_loop` threads the signal through `handle_chat_done_event` → `execute_chat_tool_batch`, and `do_ghost_turn` threads it through `execute_ghost_tool_batch`; `dispatch_mcp` gained `cancel_future`, which clones the signal (Fact 6 gotcha) and awaits `cancelled()` — or `pending()` when no signal — and `dispatch` passes it to `conn.call` in place of the bare `std::future::pending()`. A cancelled call yields `McpCallOutcome::Cancelled` (`MCP tool <name> was cancelled`, event outcome `cancelled`) and the fixture server's `notifications/cancelled` mark appears.

**End-to-end verification:** test 1 (`cancel_future_follows_the_run_signal`, lib) and test 2 (`a_run_cancel_cancels_an_in_flight_mcp_call`, `tests/mcp_client.rs`) pass — lib 3366 (+1), mcp_client 29 (was 28), integration 45 / isolation 14 / layering 13 unchanged. The mutation (ignore the argument, always `pending`) turned test 1 red, then it was restored green. Acceptance greps match: exactly one `with_cancel` line per helper file, and no `std::future::pending()` inside `fn dispatch`. All four gates ran clean, once each, captured to files and pasted in the `(evidence)` Update Log entry. Two commits (`af1f3039` feat, `4ae96c8e` docs pointer); working tree clean; phase doc left at `in-progress`.

**Notes for review**

- **Files outside the closed list:** `resolve_ghost_client` was extracted in `src/daemon/ghost/turn_helpers.rs` (and its call in `turn.rs` collapsed) because threading `cancel` pushed `do_ghost_turn` to 156 lines, failing `hygiene::functions_fit_the_cap` — pure extraction, no behaviour change; noted in the phase doc's e2e entry. All other file additions were `cancel: None,` literals the compiler demanded (the phase's grep list undercounted; `git log -1 --stat` shows them).
- The mutation was exercised with the real test, pasted red, and restored; test 1 uses paused tokio time, so the 50 ms/1 s/100 ms bounds are virtual-time deterministic.
- `cancel_future` returns `impl Future + use<>` per spec; the signal is cloned into the `async move` block because `cancelled` takes `&mut self`.
- CLAUDE.md's `dispatch_mcp.rs` executor-families cell now says a run cancel (chat or ghost) cancels the call through `SessionCtx.cancel`; the milestone README 06c row and `docs/dev/NEXT.md` were also updated.
- No flakes appeared in the gate run, so no re-runs were made.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


TEST
lowlist ... ok
test every_allowlisted_edge_is_still_a_violation ... ok

test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.71s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test the_gate_ignores_plain_comment_lines ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.94s

test connects_and_lists_every_tool_across_pages ... ok
test echo_round_trips_text ... ok
test a_tool_error_is_is_error_not_a_failure ... ok
test a_non_text_block_is_named_not_dropped ... ok
test a_call_past_its_timeout_is_cancelled_on_the_server ... ok
test a_cancel_signal_cancels_the_call ... ok
test a_run_cancel_cancels_an_in_flight_mcp_call ... ok
test the_server_sees_only_the_allowed_environment ... ok
test roots_list_answers_from_config ... ok
test close_leaves_no_process ... ok
test a_server_that_exits_at_once_is_a_connect_error ... ok
test an_unreachable_http_server_is_a_connect_error ... ok
test http_connects_lists_and_calls ... ok
test http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_sends_the_static_headers ... ok
test http_a_bad_or_reserved_header_is_refused_by_name ... ok
test http_an_authorization_header_is_refused_by_name ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
test http_a_call_past_its_timeout_is_timed_out ... ok
test supervisor_connects_every_enabled_server ... ok
test supervisor_catalog_lists_a_connected_servers_tools ... ok
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.82s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-345db69f0311d59c)
kill: (1392983): No such process
kill: (-1393668): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-4de7bf042cce9273)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-c301f1a4c79bef7b)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-fcfb8d6393f16386)
     Running tests/hygiene.rs (target/debug/deps/hygiene-60e2cbb75e4bb809)
     Running tests/integration.rs (target/debug/deps/integration-4f566e713aec3be9)
     Running tests/isolation.rs (target/debug/deps/isolation-b44374d4bfb7cb56)
     Running tests/layering.rs (target/debug/deps/layering-cc9b9d0effc09dac)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-a2359718c9df3d20)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-29207b6524a51070)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-886fd49a22810bb9)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +1 -1
- `docs/dev/NEXT.md` — +1 -1
- `docs/dev/milestones/M44-mcp-client/README.md` — +1 -1
- `docs/dev/milestones/M44-mcp-client/phase-06c-mcp-call-cancel.md` — +120 -1
- `src/daemon/executor/dispatch_files.rs` — +1 -0
- `src/daemon/executor/dispatch_foreground.rs` — +1 -0
- `src/daemon/executor/dispatch_mcp.rs` — +61 -1
- `src/daemon/executor/dispatch_open_shell.rs` — +1 -0
- `src/daemon/executor/dispatch_send_input.rs` — +3 -0
- `src/daemon/executor/ghost_exec.rs` — +2 -0
- `src/daemon/executor/mod.rs` — +3 -0
- `src/daemon/executor/route.rs` — +9 -0
- `src/daemon/ghost/turn.rs` — +13 -20
- `src/daemon/ghost/turn_helpers.rs` — +28 -1
- `src/daemon/stream/conversation.rs` — +1 -0
- `src/daemon/stream/conversation_helpers.rs` — +5 -2
- `tests/mcp_client.rs` — +32 -0

**Commit:** 4ae96c8e3d912814e25bbd596db2bac2e0c05175

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-02

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** `do_ghost_turn`'s model setup was extracted to
  `resolve_ghost_client` (`src/daemon/ghost/turn_helpers.rs`) to keep the
  function under the 150-line hygiene cap after the `cancel` argument was
  threaded in. Both files are on the closed list, the extraction keeps
  behaviour (the entry is now cloned rather than borrowed), and the Update
  Log records it, though only after the edit. The grep in Fact 2 missed some
  `SessionCtx {` literals. The compiler's list was followed, and each one
  only gained `cancel: None,`.
- **Calibration:** none. The reviewer re-ran everything independently:
  fmt/build/clippy are clean; `cargo test` (under prlimit) shows lib 3366
  (+1), mcp_client 29 (+1), integration 45, isolation 14 and layering 13,
  with no flakes. The mutation (`cancel_future` always awaits `pending`)
  made `cancel_future_follows_the_run_signal` red at
  dispatch_mcp.rs:402, which matches the pasted evidence. It was restored
  and the tree is clean. The chat path (`cancel_signal` →
  `handle_chat_done_event` → `execute_chat_tool_batch` → `.with_cancel`)
  and the ghost path (`cancel` → `execute_ghost_tool_batch` →
  `.with_cancel`) are both threaded. `dispatch` passes
  `cancel_future(ctx.cancel)`. The hygiene allowlist is unchanged.
