# Bug 1 on phase-04a: a server that dies after connecting restarts with no backoff, the backoff never reaches 30 s, and `supervisor.rs` adds three `expect`s

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-01)
**Filed:** 2026-12-01

## What's wrong

The gates are green on `cf8169d9`: fmt, build and clippy pass, and
`cargo test` gives lib 3307, integration 45, isolation 14, layering 13
and mcp_client 25. The spec's own mutation, which treats a changed entry
as unchanged, turns test 3 red. The locking is right: no
`std::sync::Mutex` guard is held across an `.await`. The daemon wiring
is right too. The defects are in the task loop, two tests, and the
evidence.

### 1. A connection that closes skips `Restarting` and the backoff

Fact 3, task step 4, says: "on connect `Err`, **or a connection that
closed**, drop the connection, set `Restarting { attempt, last_error,
retry_at }`, and sleep the backoff". The closed branch in
`src/mcp/supervisor.rs:268-278` breaks out of the watch loop and clears
the connection. Then it logs and falls through to `attempt += 1`
(`:303`), and the loop goes straight back to `Connecting` (`:229`). It
never sets `Restarting` and never sleeps.

The result: a server that finishes the handshake and then dies, for
example one that crashes on its first request, is restarted about every
0.5 s (the `WATCH_POLL` plus a connect) for as long as the daemon runs.
The backoff cap never applies to it. M44 decision 6 asks for "restarts
with capped backoff".

Required behaviour 2 says the killed server "shows `Restarting`". Review
probe: one line was added to `supervisor_restarts_a_killed_server`,
right after the `SIGKILL`:
`wait_for(&sup, "a", Duration::from_secs(10), |st| matches!(st, McpServerState::Restarting { .. })).await;`.
The test then failed: `panicked at tests/mcp_client.rs:684:9: a did not
reach the wanted state within 10s`. The test as written never checks
for `Restarting`, so it passes.

### 2. The backoff stops at 16 s, not 30 s

`supervisor.rs:281` computes
`MAX_BACKOFF.min(Duration::from_secs(1u64 << attempt.min(4)))`. The
largest value `1 << 4` can give is 16 s, so `MAX_BACKOFF` (30 s) is never
reached. Fact 3 asks for "1, 2, 4, 8, 16 then 30 s, capped". No test
covers the delay schedule.

### 3. Three new `expect`s in production code

```
src/mcp/supervisor.rs:102:  let slot = slots.remove(&name).expect("the name was just read");
src/mcp/supervisor.rs:111:  let slot = slots.remove(name).expect("the name was just read");
src/mcp/supervisor.rs:274:  if since.elapsed().expect("clock is monotonic") >= STABLE_THRESHOLD {
```

STANDARDS §1 forbids `.expect()` in production paths. The one at `:274`
can actually fire. `SystemTime` is wall-clock time, not monotonic, and
`elapsed()` returns `Err` when the clock steps backwards (an NTP
correction, or a manual `date` change). A panic there kills the server
task. The server then stays down until the next reload changes its
entry, and its status stays frozen in whatever state it last held.

### 4. Test 3 does not check that the changed server's old process ends

Required behaviour 3 says: "`b` gets a new pid, **and its old pid is
gone within 10 s**". `supervisor_reconcile_applies_added_removed_and_changed`
checks the new pid but never checks the old one. Review mutation: at
`supervisor.rs:112`, `let _ = slot.stop.send(true);` was replaced with
`std::mem::forget(slot);`, and separately with `drop(slot);`. Either way
the old task never sees a stop, so it keeps the old `b` server alive
with nothing tracking it. (With `drop`, this is because `borrow()` stays
`false` after the sender is dropped.) Both runs gave
`test result: ok. 25 passed`. Both edits were restored afterwards.

### 5. The mutation evidence is not from a run

The `(evidence)` entry describes the inverse mutation: "treat every
existing entry as changed". The spec asked for "treat a changed entry
as unchanged". The pasted red also could not come from this code:

- It panics at `tests/mcp_client.rs:832`, which is an `unreachable!`
  arm and not an assertion.
- Its message (`` left: `a_pid2` unchanged-entry pid, right: `a_pid` ``)
  is not in `assert_eq!`'s format.
- Under the mutation it describes, the test would fail earlier, in
  `wait_for` at `:684`.

The required red run after Edit 2 was never pasted. The acceptance
criteria say "Paste only runs you made."

## What should happen

- A closed connection gets the same treatment as a failed connect: drop
  it, set `Restarting { attempt, last_error, retry_at }` with a
  non-empty `last_error` naming the closed connection, and sleep the
  backoff. The sleep still wakes early on a stop signal. A connection
  that stayed up at least 60 s first resets the backoff to its first
  step, so the next delay is 1 s.
- The delay schedule is 1, 2, 4, 8, 16, 30, 30, … seconds (Fact 3).
- `src/mcp/supervisor.rs` has no `.unwrap()` / `.expect()` outside test
  code. Clock-step errors take a non-panicking path.
- Test 2 checks that the status passes through `Restarting`. Test 3
  checks that `b`'s old pid is gone within 10 s.

## Root cause

- The watch loop's `break` path (`supervisor.rs:268-278`) was written
  as a "connection closed, reconnect now" path. It shares only the
  `attempt` increment with the `Err` arm. The backoff sleep and the
  `Restarting` state exist only in the `Err` arm (`:279-301`).
- The shift exponent is clamped at 4 (`:281`), so the 30 s cap can
  never bind.
- The tests check only end states (Connected again, new pid), which
  both bugs still reach.

## Definition of done

- [ ] `sed '/#\[cfg(test)\]/,$d' src/mcp/supervisor.rs | grep -nE '\.(expect|unwrap)\('`
      prints nothing. It prints three lines on `cf8169d9`.
- [ ] `supervisor_restarts_a_killed_server` checks that the status reaches
      `Restarting { .. }` with a non-empty `last_error` after the
      `SIGKILL`, and before it reaches `Connected` with a different pid.
      On `cf8169d9`, that check fails (review probe above).
- [ ] A test pins the backoff schedule as 1, 2, 4, 8, 16, 30, 30 s. The
      test goes red with the `cf8169d9` formula
      (`1u64 << attempt.min(4)`).
- [ ] `supervisor_reconcile_applies_added_removed_and_changed` checks
      that `b`'s old pid is gone within 10 s (`process_alive`). With
      `supervisor.rs`'s changed-branch `stop.send(true)` replaced by
      `std::mem::forget(slot)`, the test goes red. On `cf8169d9` it
      stays green (review run: `25 passed`).
- [ ] All four gates pass. Every pasted run, including the spec's
      "changed treated as unchanged" mutation red and the two new reds
      above, is captured to a file on the final tree and pasted from
      that file.
