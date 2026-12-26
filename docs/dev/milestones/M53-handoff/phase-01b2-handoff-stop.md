# Phase 01b2: handoff-stop

**Milestone:** M53 — Hand-off
**Status:** in-progress
**Depends on:** 01a, 01b1
**Estimated diff:** ~150 lines, most of it tests
**Tags:** language=rust, kind=feature, size=s

## Goal

The user can stop a handed-off command with `/stop <run>` (or `daemoneye stop <run>`). This is part of M53 Behaviour 4 ("After the hand-off it belongs to the session like a `wait: false` run, and is stopped with `/stop` or `close_shell`").

Today `/stop` only writes a stop sentinel file (`daemon::run::request_stop`), and only runs with a cancel handle in the run registry watch for it. Neither a handed-off command nor a `wait: false` command watches its sentinel, so `/stop` does nothing to them. Both are watched by the same function, `bg_shell::await_and_notify`, and both already have a run id (`BackgroundStart.run_id`, logged as `RunStarted`), so `/runs` lists them.

- **While `await_and_notify` waits for the outcome, it also checks the run's sentinel** every `daemon::run::STOP_POLL_INTERVAL` (`sentinel_present`). When the sentinel appears, it clears it (`clear_sentinel`) and interrupts the command once: `crate::shell::send_signal(&crate::shell::socket_path(shell_id.as_str()), ShellSignal::Int, <a few seconds>)`. It keeps waiting for the outcome. The completion notice still arrives and reports what the interrupted command did. A failed signal send is logged at `warn` and the wait goes on.
- **The sentinel never outlives the run.** Any sentinel left when the outcome arrives is cleared.
- **The hand-off result names the run.** `handoff::handoff_text` gains the run id. After "— do not poll it." the result says `To stop it: /stop <run id>.` `run_or_hand_off` already creates the `RunId` before it builds the text.
- This covers `wait: false` runs too, because they share the watcher. Their dispatch reply text does not change in this phase.

**Scoping hints.** The closed file list is `src/daemon/executor/bg_shell.rs`, `src/daemon/executor/handoff.rs`, `src/daemon/executor/handoff_tests.rs`, and this phase doc. If `bg_shell.rs`'s production lines pass the 800 cap (`cargo test --test hygiene` tells you), move the wait-with-stop loop into a new `src/daemon/executor/bg_stop.rs` child module rather than adding an allowlist line. Put the new tests in `handoff_tests.rs`, beside `a_long_foreground_command_is_handed_off`, using its helpers: `bg_shell.rs`'s inline tests are near their 2000-line cap. You have 1200 turns; the first edit (the run id in `handoff_text` and its test) should land by turn 15.

**Gotcha.** `a_tick_after_an_attach_pushes_nothing_and_after_the_forget_pushes_again` was made hermetic in 01b1. If any test fails that does not touch the files above, run it alone with a fresh `HOME` before you look into it, and report it in the Update Log rather than bisecting.

## Spec

1. **Break down** the statement of work into tasks, in this order: the run id in the text (and the existing `the_handoff_text_names_the_shell_and_the_screen` updated), the sentinel watch in the outcome wait, the tests.
2. **Implement** it. Tests (names fixed, in `handoff_tests.rs`, real in-process PTY hosts and `crate::test_home()`):
   - `a_stop_request_interrupts_a_handed_off_command`: hand off `sleep 30; echo NOT_REACHED` with a hand-off point of a few hundred ms, read the run id out of the result, call `crate::daemon::run::request_stop` with it, and within 10 s the session history holds the completion notice, which does not contain `NOT_REACHED`. Afterwards the sentinel is gone (`sentinel_present` false), and the shell is still open with `in_flight` cleared.
   - `the_handoff_result_names_its_run`: a handed-off call's result contains `/stop <id>`, where `<id>` parses as a `RunId`.
   - `a_long_foreground_command_is_handed_off` (from 01a) must still pass: with no stop request, the command runs to its end.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, two production mutations with their failing output: the sentinel never checked (fails `a_stop_request_interrupts_a_handed_off_command`), and the run id left out of the text (fails `the_handoff_result_names_its_run`). Then the four gate tails (pin only the `test result:` lines).

## Acceptance criteria

- [ ] `grep -c 'fn a_stop_request_interrupts_a_handed_off_command' src/daemon/executor/handoff_tests.rs` prints 1.
- [ ] `grep -c 'fn the_handoff_result_names_its_run' src/daemon/executor/handoff_tests.rs` prints 1.
- [ ] `grep -rc 'sentinel_present' src/daemon/executor/bg_shell.rs src/daemon/executor/bg_stop.rs 2>/dev/null | grep -v ':0' | wc -l` prints at least 1.
- [ ] `cargo test --lib -- handoff bg_shell` passes.
- [ ] All four gates pass.

## Out of scope

- The `wait: false` dispatch reply text, the chat client, `top`, and the sudo path (01b3).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-26 00:30 (started)

Work has begun: task breakdown done (run id in the text → sentinel watch in the wait → tests), starting with `handoff_text` and its test.

### Update — 2026-12-26 01:20 (end-to-end verification)

Acceptance criteria, run against the real artifacts:

- `grep -c 'fn a_stop_request_interrupts_a_handed_off_command' src/daemon/executor/handoff_tests.rs` → `1`
- `grep -c 'fn the_handoff_result_names_its_run' src/daemon/executor/handoff_tests.rs` → `1`
- `grep -rc 'sentinel_present' src/daemon/executor/bg_shell.rs src/daemon/executor/bg_stop.rs 2>/dev/null | grep -v ':0' | wc -l` → `1` (bg_stop.rs: `sentinel_present` is imported and called in the watcher's poll loop; bg_shell.rs has 0)
- The pinned literal `/stop {run_id}.` is in `src/daemon/executor/handoff.rs:95` (grep `/stop {run_id}` → line 95); the watcher's pinned constants are in `src/daemon/executor/bg_stop.rs` (`STOP_POLL_INTERVAL` poll, `ShellSignal::Int` send, `SIGNAL_TIMEOUT` budget).
- `cargo test --lib -- handoff bg_shell` → `test result: ok. 42 passed; 0 failed; 0 ignored; 0 measured; 5070 filtered out; finished in 32.86s`

Production mutations, each re-run after revert (real failing output captured mechanically above):

- **Sentinel never checked** (`if false && sentinel_present(run_id)` in `bg_stop.rs`): `a_stop_request_interrupts_a_handed_off_command` FAILED — `panicked at src/daemon/executor/handoff_tests.rs:353:5: the completion notice arrives within 10 s: ` (empty history). Reverted → passes.
- **Run id left out of the text** (`/stop {run_id}.` → `/stop <run>.` in `handoff.rs`): `the_handoff_result_names_its_run` FAILED — `panicked at src/daemon/executor/handoff_tests.rs:310:27: the named stop id parses as a RunId: Invalid run id: '<run>' — expected exactly 16 lowercase hex characters`. Reverted → passes.

Positive control for the stop test itself: before `request_stop` the history is asserted to hold no `NOT_REACHED` and no completion; the notice's arrival within 10 s is the measured difference, and the shell-free probe (`shell_is_free`, an `Idle`-with-no-child status read) is what fires it — the same probe returning `false` before the interrupt leaves the run waiting.
