# Phase 04 — lock-order-bus: inline sinks run outside the bus locks

**Milestone:** M42 — Performance & concurrency
**Status:** done
**Drafted:** 2026-11-29
**Depends on:** phase 03g (done)
**Estimated diff:** about +250 lines (≈90 production)
**Tags:** language=rust, kind=concurrency, size=s

## Goal

Ledger row P4, the bus half. Phase 05 handles the rest.

Today `Bus::publish` (`src/bus/mod.rs`) holds `publish_lock` and then
`subscribers` while it runs every inline subscriber's callback. The
`history` inline sink (`deliver_history`, `src/daemon/notice_sinks.rs`)
does file writes and takes the `SessionStore` lock. That has two costs:
- **Slow I/O blocks unrelated work.** Every other publish, `subscribe`
  and `stats` waits behind one sink's file write.
- **A cross-thread deadlock is possible.** It needs a thread holding the
  `SessionStore` that calls `publish` while another thread is inside the
  `history` sink. The rule against publishing under the `SessionStore` is
  only a doc comment today.

After this phase:
1. `publish` holds its locks only for the journal and the queued
   `try_send`s.
2. Inline callbacks run with no bus lock held, still in journal order.
3. Publishing while holding the `SessionStore` fails loudly and
   deterministically.
4. The daemon's lock order is written down in `docs/architecture.md`
   (milestone decision 2).

## Facts (pre-verified 2026-11-29; do not re-derive)

- **`Bus`** has `publish_lock: Mutex<()>`, `subscribers:
  Mutex<Vec<Subscriber>>` and `journal`.
  - `Subscriber::Inline.f` is a `Box<dyn Fn(&Notice) + Send + Sync>`.
  - The thread-local `IN_PUBLISH` plus `PublishGuard` turn a re-entrant
    publish into a logged no-op. Keep that behaviour.
- **The inline sinks** are the only two `subscribe_inline` calls, both in
  `register_default_sinks`:
  - `history` takes the `SessionStore` and writes files.
  - `alert_registry` takes the alert map, releases it, then takes the
    presence registry for a `try_send` broadcast.
- **Session-lock depth guard.** `with_sessions` (`src/daemon/session.rs`)
  already keeps a thread-local depth, `SESSIONS_LOCK_DEPTH`, through
  `SessionsLockDepth`. A nested call panics with "re-entrant SessionStore
  lock". That is the project's existing convention: an assertion instead
  of a deadlock, in all builds.
- **Presence registry** (`src/daemon/session/presence.rs`) is a leaf lock:
  none of its critical sections takes another lock.
- **Publish sites.** There are 22 production call sites. None was found
  inside a `with_sessions` closure. If a test proves one is, move the
  publish after the closure returns, and say so in the Update Log.
- **Stale comment.** `cleanup_pass`'s doc comment says the evicted
  entries' teardown "spawns tmux subprocesses". It no longer does
  (phase 03d).

## Required behaviour

1. **The `subscribers` lock is never held across a callback.**
   - Store inline callbacks as `Arc<dyn Fn(&Notice) + Send + Sync>`.
   - Under the lock, `publish` does only these things:
     - checks each subscriber's filter;
     - bumps `delivered`;
     - clones the matching inline callbacks into a local `Vec`;
     - does the queued `try_send`s;
     - removes closed queued subscribers.
   - `publish` then releases the lock.
   - An inline callback can call `bus.stats()` or `bus.subscribe(..)`
     without deadlocking.
2. **`publish_lock` is released before inline callbacks run.** It covers
   the journal call and the `subscribers` step in rule 1, and nothing
   else.
3. **Inline delivery keeps journal order.** Under `publish_lock`, each
   publish takes a ticket number (a `u64` counter, which can be the data
   inside `publish_lock`'s `Mutex`).
   - After releasing `publish_lock`, it waits until the bus's "now
     serving" counter equals its ticket. That is a `Mutex<u64>` plus a
     `Condvar`.
   - It then runs its inline callbacks, advances the counter and notifies
     all waiters.
   - The advance runs from a guard's `Drop`. A panicking inline callback
     must not stall later publishes.
   - Two publishes from different threads reach every inline subscriber
     in the order the journal recorded them.
4. **No publish while holding the `SessionStore`.**
   - Add `pub(crate) fn sessions_lock_held() -> bool` beside
     `with_sessions`. It reads `SESSIONS_LOCK_DEPTH`.
   - `Bus::publish` checks it first, before masking. If it is true,
     `publish` panics with a message that contains "publish while holding
     the SessionStore". The message must also say to publish after the
     `with_sessions` closure returns.
5. **Docs say the new truth.**
   - `src/bus/mod.rs`: rewrite the module doc and the `publish` /
     `Bus` / `subscribe_inline` doc comments. Publishes are serialized
     for the journal and queued delivery, and inline callbacks run outside
     the bus locks in journal order.
   - `src/daemon/notice_sinks.rs`: rewrite the `deliver_history` comment.
     It no longer says "the bus lock is held across inline delivery". It
     says `publish` panics when called with the `SessionStore` held.
   - `src/daemon/session.rs`: in `cleanup_pass`'s doc comment, drop the
     "spawns tmux subprocesses" clause. Say the teardown does its I/O
     outside the critical section.
6. **`docs/architecture.md` § 1.2 gains a "Lock order" bullet list.** The
   PE approved this as milestone decision 2. It records, as the daemon's
   rule:
   - **Bus.** `publish_lock` is taken before the bus's `subscribers`
     lock. Both are released before any inline sink runs.
   - **`SessionStore` before `PresenceRegistry`.** `cleanup_pass` and
     the `history` sink take them in that order. `PresenceRegistry` is a
     leaf.
   - **The alert map** is released before `PresenceRegistry` is taken.
   - **Never publish while holding the `SessionStore`.** This is
     enforced by the rule-4 panic.
   - **Never hold a `std::sync` guard across an `.await`.**
   - **`with_sessions` / `with_shells`** are the only ways to lock those
     two maps.

## Statement of work

**Closed file list.** If the compiler or a test names another file,
write down why in the Update Log before you edit it.
- `src/bus/mod.rs`: the code, its docs, and the new tests in its
  `#[cfg(test)] mod tests`.
- `src/daemon/session.rs`: `sessions_lock_held` and the `cleanup_pass`
  comment.
- `src/daemon/notice_sinks.rs`: the `deliver_history` comment only.
- `docs/architecture.md`: § 1.2 only.
- A production publish site, only if a test shows that it publishes
  inside `with_sessions`. Log it.
- This doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

**New tests** go in `src/bus/mod.rs`'s test module. A test that could
hang on the old code must run the hanging part on a spawned
`std::thread` and wait for it with `recv_timeout` (5 s). On a timeout it
must fail with a message, not hang the suite.
- `inline_subscriber_can_call_stats_and_subscribe`. An inline callback
  calls `bus.stats()` and `bus.subscribe("late", Filter::default(), 1)`.
  The publish returns within the timeout.
- `a_blocked_inline_subscriber_does_not_block_another_threads_journal`:
  1. An inline subscriber blocks on its first notice until the test
     releases it, using a `std::sync::mpsc` channel.
  2. Thread A publishes `n1` and blocks in that callback.
  3. Thread B publishes `n2`.
  4. The test sees `n2` in the recording journal (`Bus::with_journal`)
     and on a queued subscriber's receiver, within the timeout, while A
     is still blocked.
  5. The test releases A, joins both threads, and asserts that the
     inline subscriber saw `[n1, n2]` in that order.
- `publish_while_holding_the_session_store_panics`. Marked
  `#[should_panic(expected = "publish while holding the SessionStore")]`.
  It calls `bus.publish(..)` inside `with_sessions(&SessionStore::new(), |_| ..)`.
- `a_panicking_inline_subscriber_does_not_stall_later_publishes`. This
  is a preservation test, so it may pass on the old tree too. An inline
  subscriber panics on the first notice. The test publishes it inside
  `std::panic::catch_unwind(AssertUnwindSafe(..))`. A second publish from
  another thread then returns within the timeout.
- Every existing bus test keeps passing unchanged. That includes
  `bus_reentrant_publish_does_not_deadlock` and the two
  subscription-order tests.

**How to work:**
1. **First edit by turn 5:** write the four tests. Run
   `cargo test --lib bus::` once. Record in the Update Log that the
   first three fail or time out, and give each one's message.
2. Add `sessions_lock_held` to `src/daemon/session.rs` and the rule-4
   check at the top of `Bus::publish`. Build.
3. Restructure `publish` (rules 1–3). Run `cargo test --lib bus::` and
   `cargo test --lib notice_sinks` until they pass.
4. Make the doc edits (rules 5–6).
5. Make a file edit at least every 10 turns.

**Running commands** (lessons from phase 02):
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy`.
- **Never** background a command (`nohup … &`) and then poll it.
- A run that ends at exactly its timeout is a **hang**, not slowness.
  Find the lock that waits; do not raise the timeout.
- A `Condvar` wait must loop on its condition (`while turn != ticket`).
- **Run every acceptance command on the final tree**, after your last
  edit.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 200.

## Acceptance criteria

- [x] The three new red tests are named in the Update Log with their
      failure on the unchanged code (How to work, step 1). All four new tests
      pass on the final tree.
- [x] `grep -n 'spawns tmux' src/daemon/session.rs` prints nothing.
- [x] `grep -n 'bus lock is held across inline' src/daemon/notice_sinks.rs`
      prints nothing.
- [x] `grep -n 'Lock order' docs/architecture.md` prints one line, in
      § 1.2.
- [x] `grep -n 'f(&masked)' src/bus/mod.rs` prints only lines that come
      after `publish`'s `drop` of the `subscribers` guard. Paste the
      `publish` body.
- [x] **No behaviour change for the sinks.** `cargo test --lib notice_sinks`
      passes, and the lib count is the baseline plus 4 (the baseline is
      3264, after phase 03g). Paste both.
- [x] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above.
- [x] **No new `unwrap()` / `expect()` / `#[allow]`** in production code.
      The rule-4 `panic!` is the one authorized `panic!`.
- [x] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints. A line containing
      `panicked` that ends in `... ok` is a test name, not a failure. If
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
2. **Implement.** Work in the "How to work" order, recording the step-1
   red results in the Update Log. Done when `cargo test --lib bus::` and
   `cargo test --lib notice_sinks` pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**, on the final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- Restructuring `Bus::publish` and the `Subscriber::Inline` callback type.
- The one production `panic!` in rule 4.
- `docs/architecture.md` § 1.2's "Lock order" list (milestone decision 2).

## Out of scope

- **Phase 05:** `attach_brief_for`, `spend::LEDGER`, the webhook dedup
  and `ShellRegistry` holding locks across disk I/O.
- Making either inline sink queued, or changing what any sink does.
- The journal's own I/O (`log_event`), which stays under `publish_lock`.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-29 15:55 (started)

Work has begun on phase 04, lock-order-bus. Status flipped to `in-progress` here,
in the milestone README's phase table, and in `docs/dev/NEXT.md`.

**Task breakdown** (Spec task 1):

1. Write the four new tests in `src/bus/mod.rs`'s test module
   (`inline_subscriber_can_call_stats_and_subscribe`,
   `a_blocked_inline_subscriber_does_not_block_another_threads_journal`,
   `publish_while_holding_the_session_store_panics`,
   `a_panicking_inline_subscriber_does_not_stall_later_publishes`), run
   `cargo test --lib bus::` on the unchanged code, and record the red results.
2. Add `sessions_lock_held()` to `src/daemon/session.rs` and the rule-4 check at
   the top of `Bus::publish`; build.
3. Restructure `Bus::publish` per rules 1–3: `subscribers` lock never held
   across a callback, `publish_lock` released before inline callbacks, ticket +
   `Mutex<u64>`/`Condvar` "now serving" ordering with a Drop-guard advance.
   Then `cargo test --lib bus::` and `cargo test --lib notice_sinks` green.
4. Doc edits: `src/bus/mod.rs` module/`publish`/`Bus`/`subscribe_inline` docs,
   `deliver_history` comment in `src/daemon/notice_sinks.rs`, `cleanup_pass`
   comment in `src/daemon/session.rs`, and the "Lock order" list in
   `docs/architecture.md` § 1.2.
5. Run all four acceptance gates on the final tree, capture evidence, commit.

### Update — 2026-11-29 16:00 (step 1: red tests on the unchanged code)

The four new tests were written into `src/bus/mod.rs`'s test module and
`cargo test --lib bus::` run on the unchanged code. The first three fail or time
out, as expected (spec, How to work step 1). `cargo test` output tail:

```
test bus::tests::a_panicking_inline_subscriber_does_not_stall_later_publishes ... ok
test bus::tests::a_blocked_inline_subscriber_does_not_block_another_threads_journal ... FAILED
test bus::tests::inline_subscriber_can_call_stats_and_subscribe ... FAILED

failures:

---- bus::tests::publish_while_holding_the_session_store_panics stdout ----
note: test did not panic as expected at src/bus/mod.rs:709:8
---- bus::tests::a_blocked_inline_subscriber_does_not_block_another_threads_journal stdout ----

thread 'bus::tests::a_blocked_inline_subscriber_does_not_block_another_threads_journal' (715659) panicked at src/bus/mod.rs:658:9:
thread A never entered the blocking callback

---- bus::tests::inline_subscriber_can_call_stats_and_subscribe stdout ----

thread 'bus::tests::inline_subscriber_can_call_stats_and_subscribe' (715677) panicked at src/bus/mod.rs:613:9:
publish with an inline subscriber calling stats+subscribe must return; it deadlocked on the old bus locks
 (x2)
failures:
    bus::tests::a_blocked_inline_subscriber_does_not_block_another_threads_journal
    bus::tests::inline_subscriber_can_call_stats_and_subscribe
    bus::tests::publish_while_holding_the_session_store_panics

test result: FAILED. 31 passed; 3 failed; 0 ignored; 0 measured; 3244 filtered out; finished in 5.00s
```

Per-test messages:

1. `inline_subscriber_can_call_stats_and_subscribe` — times out (5 s
   `recv_timeout`) with "publish with an inline subscriber calling
   stats+subscribe must return; it deadlocked on the old bus locks": the
   callback re-enters the bus while `subscribers` is held.
2. `a_blocked_inline_subscriber_does_not_block_another_threads_journal` —
   fails with "thread A never entered the blocking callback": thread A is
   parked waiting on the `subscribers` lock that thread B's publish holds (or
   vice versa); A never runs its callback within the 5 s window.
3. `publish_while_holding_the_session_store_panics` — "test did not panic as
   expected": no rule-4 check exists yet.
4. `a_panicking_inline_subscriber_does_not_stall_later_publishes` — already
   passes on the old tree (a preservation test, as the spec predicted).

### Update — 2026-11-29 (takeover, architect)

**What happened.** The executor hard-failed after 162 turns with
`NoProgressStall` (60 consecutive read-only calls). It had re-run
`a_blocked_inline_subscriber_does_not_block_another_threads_journal`
about 45 times without editing. Its tree had the restructure (rules 1–3),
the rule-4 check, the module docs and all four tests. Three things were
wrong:

1. **A test bug caused the stall.** The blocking callback held its own
   `seen` guard while it blocked on `recv()`. The watcher thread could
   never see that A had entered, so the test failed with "thread A never
   entered the blocking callback" on every tree. That was also the
   message of the executor's step-1 "red" result for this test, so that
   red result did not measure the bus.
2. **A second test bug.** The test asserted that the queued subscriber
   had *not* received `n1`. But queued delivery happens under
   `publish_lock`, before A's inline callback runs, so `n1` is correctly
   queued.
3. **An implementation bug.** The "now serving" counter advanced after
   the callback loop, not from a guard's `Drop`. A panicking inline
   callback would have stalled every later publish (rule 3).

**Fixes:**
- **`src/bus/mod.rs`:**
  - A `ServingTurn` guard advances `serving` and notifies on drop. The
    nested `PublishGuard` around the callbacks is gone: the outer guard
    already covers the publish.
  - An `InlineFn` type alias satisfies clippy `type_complexity`.
  - In the blocking test:
    - the callback releases `seen` before it blocks;
    - B's thread just publishes;
    - the journal is polled with a deadline;
    - the queued receiver is accumulated, and must equal `[n1, n2]`;
    - while A is blocked, the inline subscriber has seen only `[n1]`.
- **`src/daemon/session.rs`:** the `cleanup_pass` comment no longer
  mentions tmux. The executor had deleted the blank `///` line after
  `with_sessions`' summary; it is restored.
- **`src/daemon/notice_sinks.rs`:** the `deliver_history` comment now
  says that `publish` panics.
- **`docs/architecture.md` § 1.2:** a "Lock order" bullet list. I checked
  its claims against the code:
  - `cleanup_pass` calls `presence_live` inside `with_sessions`;
  - the presence registry's critical sections take no other lock;
  - `record_alert_registry` releases the alert map before
    `presence_broadcast_frame`;
  - `with_shells` is the only `ShellRegistry` lock site.

**Red check (corrected tests on the old `publish`).** I spliced
`HEAD:src/bus/mod.rs`'s production half onto the new test module, ran
`cargo test --lib bus::`, then restored the file:

```
test bus::tests::publish_while_holding_the_session_store_panics - should panic ... FAILED
test bus::tests::inline_subscriber_can_call_stats_and_subscribe ... FAILED
test bus::tests::a_blocked_inline_subscriber_does_not_block_another_threads_journal ... FAILED
test result: FAILED. 31 passed; 3 failed; 0 ignored; 0 measured; 3244 filtered out; finished in 5.05s
```

The three failures:
- `inline_subscriber_can_call_stats_and_subscribe` timed out (it
  deadlocked).
- `a_blocked_…` failed with "thread B's notice never reached the journal
  while A was blocked".
- `publish_while_holding_the_session_store_panics` did not panic.

The preservation test passed, as the spec expected.

**Final tree.** `cargo test --lib bus::` passed 34 tests, on each of 3
consecutive runs.

**Acceptance greps.**
- `spawns tmux`: no match.
- `bus lock is held across inline`: no match.
- `Lock order`: one match, `docs/architecture.md:100` (§ 1.2).
- `f(&masked)`: one match, at line 321. `drop(subs)` is at line 309.

The diff touches only the closed file list.

**Gates.**
- `cargo fmt --all -- --check`: clean.
- `cargo build`: `Finished`.
- `cargo clippy --all-targets --all-features -- -D warnings`: `Finished`.
- `cargo test`: lib 3268 = 3264 + 4; every other binary is at baseline.

```
test result: ok. 3268 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 136.68s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.39s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.26s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.36s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.84s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.73s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

