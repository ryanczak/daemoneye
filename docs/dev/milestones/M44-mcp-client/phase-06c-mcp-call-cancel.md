# Phase 06c — mcp-call-cancel: a run cancel cancels an in-flight MCP call

**Milestone:** M44 — MCP client
**Status:** in-progress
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
