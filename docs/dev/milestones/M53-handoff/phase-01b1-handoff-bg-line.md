# Phase 01b1: handoff-bg-line

**Milestone:** M53 — Hand-off
**Status:** in-progress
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
