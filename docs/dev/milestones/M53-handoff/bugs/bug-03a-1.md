# Bug 1 on phase-03a: the hand-off request's "nothing waiting" guarantee is unpinned, and `hand_off_now` says a call was waiting when none was

**Severity:** major
**Status:** fixed (2026-12-26, takeover)
**Filed:** 2026-12-26

## What's wrong

1. **`hand_off_now` returns `true` with nothing waiting, for every session that has ever armed a hand-off.** `hand_off_now` (`src/daemon/executor/handoff.rs`) answers from the presence of the session's entry in `SESSION_WAKES`, not from whether a race is waiting on it:

   ```rust
   let Some(wake) = wake else { ... return false; };
   log::info!("hand-off request for session {session_id}: handing off");
   wake.notify_waiters();
   true
   ```

   `wake_for` inserts the entry when `handoff_in` builds a `HandOff`, and nothing ever removes it. So in a real chat, after the first foreground command of the session, every later `Request::HandOffNow` with nothing running logs "handing off" and the server logs `waiting=true`. The phase's contract is "`true` when a call was waiting".

   Measured on the current tree with a probe test (one call with a 20 s point run to completion in session `ho-probe`, then `hand_off_now`, then `sleep 1; echo NOT_HANDED` with a 20 s point): `PROBE waiting=true`, the assertion `nothing was waiting` panics.

2. **No test can see a stored permit, so the spec's `notify_waiters`-not-`notify_one` guarantee is unpinned.** `a_hand_off_request_with_nothing_running_does_nothing` calls `hand_off_now` on a session that has never built a `HandOff`, so the map has no entry and `hand_off_now` returns before it notifies anything; the notify call is unreachable in that test. The executor reported that the `notify_one` mutation passes it (confirmed: `test result: ok. 1 passed`) and concluded the seam cannot expose the difference. It can: the window is the map entry that outlives the call, not a registration race. With `notify_one` in place of `notify_waiters`, the same probe hands off the next command at once:

   ```
   PROBE waiting=true
   PROBE text=still running in s0 after 20s; its result will arrive as a [Background Task Completed] message — do not poll it. To stop it: /stop 3dad73e6c9be45b9. ...
   test result: FAILED. 0 passed; 1 failed; ... finished in 0.05s
   ```

   That is exactly the failure the statement of work names: a stray Ctrl-B hands off the session's next command the moment it starts. Today's code uses `notify_waiters` and is correct on this point, but nothing stops a later change from regressing it.

3. **The map never shrinks, and its doc comment says it does.** `SESSION_WAKES`'s comment reads "registered when a hand-off is armed and taken when the call ends without one"; no code takes an entry. One `Arc<Notify>` per session id that ever ran a foreground command lives for the daemon's lifetime. On its own this is small (tens of bytes per chat session), but it is the cause of item 1.

## What should happen

- `hand_off_now(session_id)` returns `true` only when a hand-off race of that session is waiting at the moment of the call, and `false` otherwise — including for a session whose earlier calls armed and finished their hand-offs. The server's `waiting=` log follows it.
- A request with nothing waiting stores nothing that a later call can observe (the statement of work's rule), and a test proves it in a session that has already run a call with a hand-off.
- The process-wide map does not keep an entry for a session with no call waiting, and its doc comment says what the code does.

## Root cause

The map's entry is used as the "is a call waiting" signal, but its lifetime is the daemon's, not the race's: `wake_for` (called from `handoff_in`) creates it, `due()` only borrows it, and no path removes it when the race ends. The phase's "nothing waiting" test used a never-armed session, the one case where the entry is absent, so neither the return value nor the stored-permit rule is exercised after a real call.

## Nit (optional, executor may decline with a reason)

A request-driven hand-off reports the hand-off point, not the time the command actually ran: the probe's command handed off at ~0 s reads `still running in s0 after 20s`. The spec said "resolves as the timer does", so this is spec-consistent; a truthful elapsed time would read better to the model.

## Definition of done

- [x] `a_hand_off_request_after_an_earlier_call_does_nothing` exists in `src/daemon/executor/handoff_tests.rs` and passes: in one session, a call with a hand-off point of 20 s runs a quick command to completion; then `hand_off_now(session_id)` returns `false`; then `sleep 1; echo NOT_HANDED` with a 20 s point returns its own output (contains `NOT_HANDED`, not `still running`). Currently `grep -c 'fn a_hand_off_request_after_an_earlier_call_does_nothing' src/daemon/executor/handoff_tests.rs` prints 0; against the current production code the test fails at the `false` assertion.
- [x] `the_wake_map_forgets_a_finished_call` exists in `handoff_tests.rs` and passes: after a call with a hand-off ends (either way), `SESSION_WAKES` holds no entry for its session. Currently `grep -c 'fn the_wake_map_forgets_a_finished_call' src/daemon/executor/handoff_tests.rs` prints 0.
- [x] `a_hand_off_request_hands_off_at_once`, `a_hand_off_request_with_nothing_running_does_nothing` and every other `handoff_tests.rs` test still pass.
- [x] Mutation evidence in the Update Log, each with its failing `test result:` line: keep a session's entry after its race ends, as today (fails `a_hand_off_request_after_an_earlier_call_does_nothing` and `the_wake_map_forgets_a_finished_call`). Then run `notify_one` in place of `notify_waiters` against `a_hand_off_request_after_an_earlier_call_does_nothing` and paste its `test result:` line; if it passes, name in the Update Log the code path that makes a stored permit unreachable (for example: no entry exists while nothing waits).
- [x] The four gates pass.
