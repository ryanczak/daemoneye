# Phase 11 — turn-inbox

**Milestone:** M41 — Correctness & reliability
**Status:** in-progress
**Drafted:** 2026-11-27
**Depends on:** 10b
**Estimated diff:** ~180 lines
**Tags:** language=rust, kind=bugfix, size=s

## Goal

Close audit row **C14**.

**How the inbox works.** A chat turn opens the session's `turn_inbox`
(`SessionEntry::begin_turn`, through `take_turn_snapshot`).
`push_event` then copies each mid-turn event, such as a history-sink
notice or a webhook alert, into the inbox as well as into `messages`.
When the turn ends, `finish_turn(turn_messages)` writes the turn's
messages back, followed by the inbox, and closes the inbox.

1. **On a cold reload the inbox is never opened.**
   - `upsert_ask_session_and_load_state` (`src/daemon/server/ask_helpers.rs`)
     calls `take_turn_snapshot` first.
   - When the session is not resident, for example after a daemon
     restart, that call returns `None`. The messages are then read from
     disk, and the entry is inserted afterwards by
     `SessionEntry::from_disk`, but `begin_turn` is never called on it.
   - So the inbox stays `None` for that whole turn. Every event that
     arrives mid-turn is overwritten by `finish_turn`.
   - The architect probed this with a scratch test on 2026-11-27, since
     reverted: after the call on a cold session, the entry was resident
     but `turn_inbox.is_some()` was `false`.
2. **The inbox is left open on early exits.** Only three paths call
   `finish_turn`: the final answer, the cancel, and the client-gone
   ending.
   - These exits leave it open:
     - `end_turn_timeout`, `end_backend_error` and `end_stream_closed`;
     - the cost gate;
     - every `?` return in `handle_ask` and `run_conversation_loop`.
   - Until the next turn, every event is then cloned into an inbox that
     nothing will read.

## Required behaviour

1. **A cold session's turn opens the inbox.**
   - After `upsert_ask_session_and_load_state` on a session that was not
     resident, the entry is resident and its inbox is open.
   - The messages it returns are the ones on disk, as today.
   - An event pushed mid-turn survives `finish_turn`.
2. **Every turn closes the inbox it opened, on every exit path.**
   - An RAII guard closes it when dropped. It can live in
     `src/daemon/session.rs`, beside `begin_turn`.
   - The guard is returned inside `AskSessionState`, and `handle_ask`
     keeps it alive until the turn returns.
   - "Closes" means `turn_inbox = None`. It does **not** write anything
     back: each event is already in `messages`.
   - After `finish_turn` the inbox is already closed, and the drop
     changes nothing.
3. **A guard closes only its own turn's inbox.**
   - `begin_turn` stamps the inbox with a turn token. One way is a
     counter on `ConversationHistory` that `begin_turn` increments and
     returns.
   - The guard closes the inbox only while that token is current. A
     guard from an older turn must never close a newer turn's inbox.
4. **Unchanged:**
   - `finish_turn`'s write-back;
   - `push_event`;
   - the three paths that call `finish_turn` today;
   - a request with no `session_id`, which needs no guard.

## Statement of work

**Closed file list:**
- `src/daemon/session.rs`;
- `src/daemon/session_tests.rs`, the `#[path]` test module of
  `session.rs`;
- `src/daemon/server/ask_helpers.rs`;
- `src/daemon/server/ask.rs`;
- this doc.

**Facts you need:**
- **Never drop the guard inside a `with_sessions` closure.** Its `Drop`
  calls `with_sessions` itself. `with_sessions` asserts that it is not
  re-entered, because the store's `std::sync::Mutex` is not re-entrant,
  so nesting panics in tests and would deadlock the daemon.
- **Do not bind the guard to `_`.** In
  `let AskSessionState { …, inbox_guard: _ } = …` the guard is dropped
  on that line. Bind it to a named variable, such as
  `inbox_guard: _inbox_guard`, so it lives until `handle_ask` returns.
- **`session_tests.rs` already tests `take_turn_snapshot`.** See the test
  around "take_turn_snapshot opened the inbox". Copy its setup.
- **A cold session for a test:**
  - take a test home with `crate::test_home()`, once;
  - write the session file with
    `crate::daemon::session::write_session_file(id, &[msg])`;
  - start from an empty `SessionStore::new()`.
- **`ask_helpers.rs` has no test module yet.** Add
  `#[cfg(test)] mod tests { use super::*; … }` at its end. The call is
  `upsert_ask_session_and_load_state(Some(&id), "s", &None, &None, &sessions)`.

**Edit order:**
1. **Your first tool call is an edit** that adds the two cold-reload
   tests below to a new test module in `ask_helpers.rs`. They compile
   against today's code.
2. **Run them once, together:**
   `cargo test --lib -- cold_reload_opens_the_turn_inbox cold_reload_turn_keeps_a_mid_turn_event`
   - It must report **2 failed**. Paste that run's failure list and its
     `test result:` line verbatim, **into the breakdown entry, in the
     same edit**.
3. **The fix.** Run the same command again: **2 passed**.
4. **Add the four guard tests.** They fail to compile until the guard
   exists; that is expected. Write the guard and wire it in. Then run
   `cargo test --lib -- turn_inbox_guard upsert_state_drop` once:
   **4 passed**.

**Budget:** you have **1200 turns**; use them efficiently.

## Tests

| Test | File | Asserts | Today |
|---|---|---|---|
| `cold_reload_opens_the_turn_inbox` | `ask_helpers.rs` | on an empty store with the session on disk, after `upsert_ask_session_and_load_state` the entry is resident, its `turn_inbox` is `Some`, and the returned messages are the disk ones | red |
| `cold_reload_turn_keeps_a_mid_turn_event` | `ask_helpers.rs` | the same cold start, then `push_event(notice)`, then `finish_turn(returned messages + an assistant reply)`: the notice is in `messages` | red: the notice is lost |
| `turn_inbox_guard_closes_an_open_inbox_on_drop` | `session_tests.rs` | a turn is begun and its guard is dropped without `finish_turn`: `turn_inbox` is `None`, and an event pushed before the drop is still in `messages` | new symbol |
| `turn_inbox_guard_after_finish_turn_changes_nothing` | `session_tests.rs` | after `finish_turn`, dropping the guard leaves `messages` and `turn_inbox` (`None`) unchanged | new symbol |
| `turn_inbox_guard_leaves_a_newer_turns_inbox_open` | `session_tests.rs` | turn A is begun and finished, then turn B is begun, then A's guard is dropped: B's inbox is still `Some` | new symbol |
| `upsert_state_drop_closes_the_inbox` | `ask_helpers.rs` | the state returned by `upsert_ask_session_and_load_state` is dropped without `finish_turn`: the entry's `turn_inbox` is `None` | new behaviour |

## Acceptance criteria

- [ ] **All six tests pass, and the one red run is pasted.** The step-2
      run is pasted **as output** copied from its tool result. It
      reports `2 failed` and comes before the first production edit.
      **Paste only runs you made**: a run described but not in the
      session log is treated as fabricated.
- [ ] **One mutation run, pasted as output.** Make the guard's `Drop`
      do nothing, using an edit. Then run
      `cargo test --lib -- turn_inbox_guard_closes_an_open_inbox_on_drop upsert_state_drop_closes_the_inbox`
      once; both must fail. Undo the mutation with an edit, then run
      `git diff --stat`.
- [ ] **A second mutation run, pasted as output.** Make the guard close
      the inbox whatever its token, using an edit. Run
      `cargo test --lib turn_inbox_guard_leaves_a_newer_turns_inbox_open`
      once; it must fail. Undo the mutation.
- [ ] **The guard outlives the setup.** This prints **0**:
      `grep -cE 'inbox_guard: _[,} ]' src/daemon/server/ask.rs`
- [ ] **No test was removed.** This prints nothing:
      `for f in src/daemon/session_tests.rs src/daemon/server/ask_helpers.rs; do LC_ALL=C comm -23 <(git show $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-11-turn-inbox.md):$f | grep -A2 '#\[\(tokio::\)\?test' | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u) <(grep -A2 '#\[\(tokio::\)\?test' $f | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u); done`
- [ ] **Counts:** the lib suite reports exactly **3296 passed**
      (3290 + 6).
- [ ] **Closed file list:**
      `git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-11-turn-inbox.md)`
      names only the files listed above, plus the milestone README and
      `docs/dev/NEXT.md` status mirrors.
- [ ] **All four gates pass,** each run once, in four separate tool calls.

## Spec

1. **Break down.** Write the two cold-reload tests and run them red
   (edit-order steps 1 and 2). Then write a numbered task list and the
   pasted red run into one Update Log entry, in one edit. Done when that
   entry is written.
2. **Implement.** Done when the step-3 and step-4 commands pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls. Paste into a new Update Log entry:
   - each `test result:` line;
   - the two mutation runs, **as output copied from their tool
     results**;
   - the comm output.

   Done when the entry is written and the tree is committed.

## Authorizations

- The edits in the closed file list, including a new field on
  `ConversationHistory` and a new field on `AskSessionState`.

## Out of scope

- What the early-exit paths write back. They still write nothing; the
  guard only closes the inbox.
- `finish_turn`'s merge order.
- The ghost turn loop.

## Update Log

<!-- entries below this line -->

### Update — 2026-11-28 05:20 (end-to-end verification)

**Step-3 re-run (cold-reload fix), pasted from the tool result:**

```
running 3 tests
test daemon::server::ask::helpers::tests::cold_reload_opens_the_turn_inbox ... ok
test daemon::server::ask::helpers::tests::cold_reload_turn_keeps_a_mid_turn_event ... ok
test daemon::server::ask::helpers::tests::upsert_state_drop_closes_the_inbox ... ok

test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 3303 filtered out; finished in 0.01s
```

**Step-4 guard run, pasted from the tool result:**

```
running 4 tests
test daemon::session::tests::turn_inbox_guard_leaves_a_newer_turns_inbox_open ... ok
test daemon::session::tests::turn_inbox_guard_after_finish_turn_changes_nothing ... ok
test daemon::session::tests::turn_inbox_guard_closes_an_open_inbox_on_drop ... ok
test daemon::server::ask::helpers::tests::upsert_state_drop_closes_the_inbox ... ok

test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 3302 filtered out; finished in 0.00s
```

**Mutation run 1 — guard's `Drop` does nothing** (Drop body replaced with
`let _ = (&self.sessions, &self.id, self.token);`), pasted from the tool result:

```
thread 'daemon::session::tests::turn_inbox_guard_closes_an_open_inbox_on_drop' (1870018) panicked at src/daemon/session_tests.rs:938:9:
the guard closes the inbox it was issued for
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

---- daemon::server::ask::helpers::tests::upsert_state_drop_closes_the_inbox stdout ----

thread 'daemon::server::ask::helpers::tests::upsert_state_drop_closes_the_inbox' (1870017) panicked at src/daemon/server/ask_helpers.rs:533:9:
assertion `left == right` failed: dropping the state without finish_turn closes the inbox
  left: Some(true)
 right: Some(false)
 (x2)
failures:
    daemon::server::ask::helpers::tests::upsert_state_drop_closes_the_inbox
    daemon::session::tests::turn_inbox_guard_closes_an_open_inbox_on_drop

test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 3304 filtered out; finished in 0.00s
```

Undo with an edit; `git diff --stat` then showed the same 7 files as the
closed-list check below.

**Mutation run 2 — guard closes the inbox whatever its token** (the
`turn_token == self.token` conjunct removed from `Drop`), pasted from the
tool result:

```
thread 'daemon::session::tests::turn_inbox_guard_leaves_a_newer_turns_inbox_open' (1870723) panicked at src/daemon/session_tests.rs:1032:9:
a stale guard from turn A never closes turn B's inbox
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
 (x2)
failures:
    daemon::session::tests::turn_inbox_guard_leaves_a_newer_turns_inbox_open

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3305 filtered out; finished in 0.00s
```

Undo with an edit.

**Guard outlives the setup:** `grep -cE 'inbox_guard: _[,} ]'
src/daemon/server/ask.rs` prints `0`.

**No test removed:** the `comm -23` loop over `session_tests.rs` and
`ask_helpers.rs` prints nothing (only `comm-done` echoed after it).

**Closed file list:** `git diff --stat` against the phase doc's creation
commit names exactly `docs/dev/NEXT.md`, `docs/dev/milestones/M41-correctness/README.md`,
the phase doc, `src/daemon/server/ask.rs`, `src/daemon/server/ask_helpers.rs`,
`src/daemon/session.rs`, `src/daemon/session_tests.rs` — 7 files, 369
insertions, 18 deletions. No file outside the closed list.

**The four gates, each in its own tool call:**

- `cargo fmt --all`: exits 0, no output.
- `cargo build`: `Finished \`dev\` profile ... in 10.83s`, zero warnings.
- `cargo clippy --all-targets --all-features -- -D warnings`:
  `Finished \`dev\` profile ... in 14.77s`, clean.
- `cargo test --lib`: `test result: ok. 3296 passed; 0 failed; 10 ignored;
  0 measured; 0 filtered out; finished in 150.16s` — exactly **3296 passed**
  (3290 + 6). Full `cargo test` across all targets: aggregated
  `passed=3413 failed=0`.


**Executor status:** work has begun on phase-11 (turn-inbox). Status flipped
`todo → in-progress` in this doc and in the milestone README's phase table.

**Numbered task list:**

1. Add the two cold-reload tests to a new `#[cfg(test)] mod tests` at the
   end of `src/daemon/server/ask_helpers.rs` (done — they compile against
   today's code).
2. Run them red: `cargo test --lib -- cold_reload_opens_the_turn_inbox
   cold_reload_turn_keeps_a_mid_turn_event` — paste below (done).
3. Fix `upsert_ask_session_and_load_state` so a cold reload opens the
   turn inbox: when the session is not resident, insert `from_disk`, then
   call `begin_turn` under the same `with_sessions` acquisition.
   Re-run: 2 passed.
4. Add a turn token to `ConversationHistory` (`turn_token: u64`),
   incremented and returned by `begin_turn`; add an RAII
   `TurnInboxGuard` in `src/daemon/session.rs` whose `Drop` closes the
   inbox via `with_sessions` only while the token is current.
5. Add the four guard tests (`turn_inbox_guard_closes_an_open_inbox_on_drop`,
   `turn_inbox_guard_after_finish_turn_changes_nothing`,
   `turn_inbox_guard_leaves_a_newer_turns_inbox_open` in
   `session_tests.rs`; `upsert_state_drop_closes_the_inbox` in
   `ask_helpers.rs`), wire the guard into `AskSessionState` and
   `handle_ask` (`inbox_guard: _inbox_guard`, named binding), and run
   `cargo test --lib -- turn_inbox_guard upsert_state_drop`: 4 passed.
6. Run the two mutation checks and the acceptance-criteria commands
   (once each); check off every box.
7. Capture evidence: four gates in four separate tool calls; write the
   end-to-end verification Update Log entry; `cargo fmt --all`; commit.

**Red run (step 2), pasted verbatim from the tool result:**

```
running 2 tests
test daemon::server::ask::helpers::tests::cold_reload_opens_the_turn_inbox ... FAILED
test daemon::server::ask::helpers::tests::cold_reload_turn_keeps_a_mid_turn_event ... FAILED

failures:

---- daemon::server::ask::helpers::tests::cold_reload_opens_the_turn_inbox stdout ----

thread 'daemon::server::ask::helpers::tests::cold_reload_opens_the_turn_inbox' (1860224) panicked at src/daemon/server/ask_helpers.rs:520:9:
assertion `left == right` failed: a cold reload opens the turn inbox for the turn it starts
  left: Some(false)
 right: Some(true)
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

---- daemon::server::ask::helpers::tests::cold_reload_turn_keeps_a_mid_turn_event stdout ----

thread 'daemon::server::ask::helpers::tests::cold_reload_turn_keeps_a_mid_turn_event' (1860225) panicked at src/daemon/server/ask_helpers.rs:567:9:
the mid-turn event survives finish_turn: ["hello", "done"]
 (x2)
failures:
    daemon::server::ask::helpers::tests::cold_reload_opens_the_turn_inbox
    daemon::server::ask::helpers::tests::cold_reload_turn_keeps_a_mid_turn_event

test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 3300 filtered out; finished in 0.00s

error: test failed, to rerun pass `--lib`
```

