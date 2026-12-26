# Phase 03a: handoff-request

**Milestone:** M53 — Hand-off
**Status:** in-progress
**Depends on:** 01a–02
**Estimated diff:** ~150 lines, about half tests
**Tags:** language=rust, kind=feature, size=s

## Goal

The daemon side of M53 Behaviour 3, the hand-off key: a request that hands off the session's running foreground command **now**, without waiting for the hand-off point. Phase 03b adds the chat's Ctrl-B and the running line's hint on top of it.

- **A new request, `Request::HandOffNow { session_id: String }`.** It is additive, sent on a fresh connection like `Request::Cancel`, so there is no `PROTOCOL_VERSION` bump. Ingress checks its `session_id` as it checks `Cancel`'s (`daemon/server/ingress.rs`). The daemon answers `Response::Ok`, whether or not anything was running, as `Cancel` does, and logs which it was at `info`.
- **It hands off the session's foreground calls that are waiting in a hand-off race**: the plain race and the sudo race in `src/daemon/executor/handoff.rs`, both of which wait on `due()`. On the request, `due()` resolves as the timer does, so the result is 01a's still-running text with the run id. The sudo race's open-prompt rule still holds the hand-off until the prompt is answered.
- **A request with nothing waiting does nothing.** In particular, it must not hand off the session's *next* command the moment it starts. So use a wake-up that only reaches current waiters, never a stored permit (`tokio::sync::Notify::notify_waiters`, not `notify_one`). Calls with no hand-off (ghost, `ask`, `handoff_secs = 0`) are never reached by it.

**Where things go.** One process-wide map from session id to that session's wake-up, kept in `handoff.rs` (a `LazyLock<Mutex<HashMap<…>>>`, with every lock site through `.unwrap_or_log()`). `handoff_in` puts the session's wake-up on the `HandOff` it builds. `due()` takes it and resolves on it. Add a `pub(crate) fn hand_off_now(session_id: &str) -> bool` (true when a call was waiting) for the server to call from its `Request::Cancel` neighbour in `src/daemon/server/mod.rs`.

**Scoping hints.** The closed file list is:
- `src/ipc.rs` (the variant, with a doc comment like `Cancel`'s)
- `src/daemon/server/mod.rs`, `src/daemon/server/ingress.rs`
- `src/daemon/executor/handoff.rs`, `src/daemon/executor/handoff_tests.rs`
- `src/daemon/executor/mod.rs`, only if a re-export is needed
- this phase doc

If `tests/layering.rs` objects to the server reaching into the executor, route the call through the executor module's existing public surface rather than adding an allowlist line. You have 1200 turns. Your first edit, by turn 15: write `a_hand_off_request_hands_off_at_once` and watch it fail.

**Gotcha.** If a test fails that does not touch these files, run it alone with a fresh `HOME` (keep `CARGO_HOME`/`RUSTUP_HOME` pointing at `/home/matt`). Report it in the Update Log rather than bisecting.

## Spec

1. **Break down** the work: the first red test, the wake-up map and `due()`, the request and its handler, the remaining tests.
2. **Implement** it. Tests (names fixed):
   - `a_hand_off_request_hands_off_at_once` (`handoff_tests.rs`): `sleep 5; echo NOW_DONE` with a hand-off point of 20 s. A `hand_off_now(session_id)` call made about 500 ms after the call starts (from a spawned task) returns true, and the call returns the still-running text within a couple of seconds. The completion notice later carries `NOW_DONE`.
   - `a_hand_off_request_with_nothing_running_does_nothing` (`handoff_tests.rs`): `hand_off_now` for a session with no waiting call returns false. A quick command started right after it still returns its own output, not the still-running text.
   - `hand_off_now_round_trips` (in `src/ipc.rs`'s or the server's existing wire tests, wherever `Cancel`'s round-trip lives): the new request serialises and parses back.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, two production mutations with their failing output: `due()` not listening to the wake-up (fails `a_hand_off_request_hands_off_at_once`), and `notify_one` in place of `notify_waiters` (fails `a_hand_off_request_with_nothing_running_does_nothing`). Then the four gate tails (pin only the `test result:` lines).

## Acceptance criteria

- [ ] `grep -c 'HandOffNow' src/ipc.rs` prints at least 1.
- [ ] `grep -c 'fn a_hand_off_request_hands_off_at_once\|fn a_hand_off_request_with_nothing_running_does_nothing' src/daemon/executor/handoff_tests.rs` prints 2.
- [ ] `grep -rc 'fn hand_off_now_round_trips' src | grep -v ':0' | wc -l` prints 1.
- [ ] All four gates pass.

## Out of scope

- The chat client: the Ctrl-B key and the running line's hint (03b).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-25 22:08 (progress)

Work begun: read `handoff.rs`, `handoff_tests.rs`, the server dispatch and
ingress, and `ipc.rs`. Plan: first the red test `a_hand_off_request_hands_off_at_once`,
then the wake-up map and `due()`, then the `Request::HandOffNow` variant and
its handler, then the remaining tests and the wire round-trip.
