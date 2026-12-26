# Phase 01b1: handoff-bg-line

**Milestone:** M53 — Hand-off
**Status:** done
**Depends on:** 01a (handoff-core)
**Estimated diff:** ~120 lines, most of it tests
**Tags:** language=rust, kind=feature, size=s

## Goal

A command handed off by 01a shows in the chat as a `bg:` line, like a `wait: false` command, until it ends. This is part of M53 Behaviour 1 ("While it runs, it shows as a `bg:` line and in `top` / `status`").

Today the chat's `bg:` lines and its ⏳ count come from `counters::counters_for_session`. That function counts only **dedicated** shells with a command in flight. A handed-off command runs in the session's ordinary shell, which is not dedicated, so it is invisible. An ordinary foreground command that is still being waited on must stay invisible, as it is today.

`top` and `status` already see the run: 01a appends `RunStarted` at the hand-off. Nothing to do there.

## Statement of work

- **Mark the hand-off on the shell's in-flight record.** `InFlight` (`src/shell/registry.rs`) gains a `handed_off: bool`. `set_in_flight` and `InFlightGuard` keep setting it to `false`. Add one way to set the mark with `handed_off: true`, and have `handoff::run_or_hand_off` (`src/daemon/executor/handoff.rs`) use it where it re-sets `in_flight` after dropping the guard. `bg_shell::await_and_notify` clears `in_flight` when the command ends; that already removes the mark.
- **Count it.** In `counters_for_session` (`src/daemon/counters.rs`), an own shell's in-flight command counts toward `background` and `running` when the shell is dedicated **or** the command is handed off. Update the function's doc comment to say so.
- The other `InFlight { … }` literals (`src/shell/foreground.rs`, `src/daemon/server/shells_tests.rs`) get `handed_off: false`.

**Scoping hints.** The closed file list is: `src/shell/registry.rs`, `src/daemon/counters.rs`, `src/daemon/executor/handoff.rs`, `src/daemon/executor/handoff_tests.rs`, `src/shell/foreground.rs`, `src/daemon/server/shells_tests.rs`, `tests/hygiene_allowlist.txt`, and this phase doc. Read those first. Widen only if the compiler sends you elsewhere, and say why in the Update Log. You have 1200 turns; your first edit (the `InFlight` field) should land by turn 15.

**Line caps.** `registry.rs` is allowlisted at 846 production lines and is at that cap. Raise its `file src/shell/registry.rs` count in `tests/hygiene_allowlist.txt` to the new count, and add one comment line above it naming this phase and why (the hand-off mark). `counters.rs` and `handoff.rs` are well under 800.

## Spec

1. **Break down** the statement of work into tasks, in this order: the field and its setter, the literals, the counter, the tests.
2. **Implement** it. Tests (names fixed):
   - `a_handed_off_command_counts_as_background` (in `counters.rs`'s tests): an own, **not** dedicated, live shell whose in-flight command is handed off counts once in `background`, and appears in `running` with its shell id and command.
   - `a_handed_off_command_shows_until_it_ends` (in `handoff_tests.rs`, beside `a_long_foreground_command_is_handed_off` and with the same helpers): right after the call returns the still-running result, `counters_for_session(&reg, session_id, 0).running` holds one entry for the shell; once the completion notice is in the session history, `running` is empty.
   - The existing `session_counters_count_dedicated_shells_with_a_command_in_flight_as_background` and the `running` test beside it must still pass unchanged: a busy, non-dedicated shell whose command is **not** handed off does not count.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, two production mutations with their failing output: the counter ignoring `handed_off` (fails `a_handed_off_command_counts_as_background`), and the hand-off setting `handed_off: false` (fails `a_handed_off_command_shows_until_it_ends`). Then the four gate tails (pin only the `test result:` lines).

## Acceptance criteria

- [ ] `grep -c 'fn a_handed_off_command_counts_as_background' src/daemon/counters.rs` prints 1.
- [ ] `grep -c 'fn a_handed_off_command_shows_until_it_ends' src/daemon/executor/handoff_tests.rs` prints 1.
- [ ] `grep -c 'handed_off' src/shell/registry.rs` prints at least 2.
- [ ] `cargo test --lib -- counters handoff` passes.
- [ ] All four gates pass.

## Out of scope

- `/stop` for a handed-off command (01b2) and the sudo path (01b3).
- Any change to `top`, `status`, the chat client, or the `bg:` line rendering.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-25 (started)

Work begun: `InFlight` gains a `handed_off` mark, `handoff::run_or_hand_off`
sets it, and `counters_for_session` counts a handed-off command in
`background` / `running` even on a non-dedicated shell. Tests
`a_handed_off_command_counts_as_background` and
`a_handed_off_command_shows_until_it_ends` to follow.

### Update — 2026-12-25 (takeover by the architect)

The executor run (867a7918) ended `hard_fail` (NoProgressStall at 100 read-only turns, 288 turns in all). Its code was complete and correct:
- `InFlight.handed_off` and `set_in_flight_handed_off` (`set_in_flight` delegates to it with `false`).
- The hand-off sets the mark.
- `counters_for_session` counts `dedicated || handed_off`.
- Both named tests and the allowlist line (registry.rs 846 → 863, with a reason).

It spent the rest of the run bisecting one failing test, `a_tick_after_an_attach_pushes_nothing_and_after_the_forget_pushes_again`. That failure is old and has nothing to do with this phase. The test never moved `HOME`, and it gave its shell a start time of 1, so the tick's stamp pass (issue #42) probed the shell's lock file under the **real** `~/.daemoneye/var/run/shells/`. Whether it passed depended on that directory existing (shown: green with a fresh `HOME`, red once `var/run/shells` is created). The probe also left an `s40.lock` file in the real HOME, which I removed.

**Architect changes:**
- That test now takes `crate::test_home()` and starts its shell now. It is outside the closed list, but it was blocking the gate.
- `a_handed_off_command_counts_as_background` pins a fixed start time instead of copying the value it asserts on.
- The executor's WIP checkpoint commit was folded into the feature commit.

**Mutations** (each failed its test; the file was restored after each):
- the counter ignores `handed_off` (`&& record.dedicated`) → `a_handed_off_command_counts_as_background` FAILED and `a_handed_off_command_shows_until_it_ends` FAILED
- the hand-off sets `handed_off: false` → `a_handed_off_command_shows_until_it_ends` FAILED

**Gates:** fmt 0; build 0 warnings; clippy clean; `cargo test`: `test result: ok. 5100 passed; 0 failed; 10 ignored` (lib), no failure lines. Leak check: the `var/` files that changed under the real HOME are stamped on the minute (16:15:00, 16:25:00), which is the PE's daemon running its schedules. None of them came from the tests.

### Review verdict — 2026-12-25

- **Verdict:** escalated
- **Bounces:** none (one hard fail → takeover)
- **Executor:** GLM-5.3-Flash (code complete; stalled on an unrelated old test); finished by Claude Code (direct)
- **Scope deviations:** the hermetic fix to `a_tick_after_an_attach_pushes_nothing_and_after_the_forget_pushes_again` (counters.rs)
- **Calibration:** when a full-suite failure is unrelated to the phase, GLM bisects instead of reporting it. Run the full suite before drafting, so the phase doc can name tests that are already red.
