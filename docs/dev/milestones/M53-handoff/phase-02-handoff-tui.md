# Phase 02: handoff-tui

**Milestone:** M53 — Hand-off
**Status:** in-progress
**Depends on:** 01a, 01b1–01b3
**Estimated diff:** ~200 lines, about half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

M53 Behaviour 2: a full-screen program is recognised by the screen. In a chat with a hand-off (`handoff::HandOff`), a foreground command whose shell switches to the **alternate screen** before the hand-off point does not wait for the point. The call returns once the screen settles (up to 5 s), and its result is the screen, as an interactive launch's result is. This needs no list of program names. Codex, vim, top and claude all draw on the alternate screen.

- **The run is handed off at that moment.** It goes through the same `handoff::hand_off` as a timed hand-off: the `bg:` line, `/stop`, and a `[Background Task Completed]` notice when the program exits. Only the result text differs: it says the program took the full screen in `sN` and that the model can read it with `read_shell_screen` and type into it with `send_input`, that its result arrives as a `[Background Task Completed]` message when it exits, and `To stop it: /stop <run id>.`. It is followed by the settled screen, masked, as the interactive launch shows it.
- **Both hand-off races get it**: `handoff::run_or_hand_off` (plain) and `handoff::run_sudo_or_hand_off` (sudo; the open-prompt rule still holds the hand-off).
- **Unchanged:** a command that never uses the alternate screen behaves exactly as after 01b3. A call with no hand-off (ghost, `ask`, `handoff_secs = 0`) behaves exactly as today. `interactive: true` still takes its own launch path.

## Where things are

- The shell host's status reply carries the screen model's alternate-screen bit: `crate::shell::status(socket, timeout)` returns `ShellResponse::Status { alt_screen: Option<bool>, .. }`. `None` comes from an old host; treat it as false.
- The interactive launch's settle-and-read is `knowledge::read_shell_screen_in(reg, id, None, None, None, false, None, Some(500), Some(5), knowledge::SCREEN_TIMEOUT)` (see `shell_exec::launch_interactive`). It returns the masked screen with its header and records the shell's `last_foreground`.
- Both races already exist in `handoff.rs`. Each waits on `tokio::time::sleep(handoff.after)`. The natural change is one "due" future that resolves either on that timer or on the first status poll that shows `alt_screen: Some(true)` (poll every few hundred ms), and tells the race which. The tail `hand_off` takes the result text.

**Scoping hints.** The closed file list is `src/daemon/executor/handoff.rs`, `src/daemon/executor/handoff_tests.rs` and this phase doc. Do not touch `shell_exec.rs`, `shell_exec_auth.rs` or `bg_shell.rs`. You have 1200 turns. Your first edit, by turn 15: write `a_full_screen_program_returns_its_screen_at_once` and watch it fail. Edit order: the test, the due future, the plain race, the text, the sudo race, the remaining tests.

**Gotcha.** If a test fails that does not touch these files, run it alone with a fresh `HOME` (keep `CARGO_HOME`/`RUSTUP_HOME` pointing at `/home/matt`). Report it in the Update Log rather than bisecting.

## Spec

1. **Break down** the work in the edit order above.
2. **Implement** it. Tests (names fixed, in `handoff_tests.rs`, with its existing in-process host helpers and `crate::test_home()`; use a hand-off point of several seconds so a timed hand-off cannot be what returns):
   - `a_full_screen_program_returns_its_screen_at_once`: a command that switches to the alternate screen and draws a marker, then waits:
     ```
     printf '\033[?1049h'; printf 'TUI_DRAWN'; sleep 30; printf '\033[?1049l'
     ```
     The call returns well before the hand-off point. The result names the shell and the full screen, and contains `TUI_DRAWN` and `/stop `. The run is in flight and handed off (`counters_for_session` lists it).
   - `a_full_screen_program_that_exits_sends_its_notice`: the same with a short sleep (about 2 s). After the call returns, the completion notice arrives with the exit code.
   - `a_command_without_the_full_screen_waits_for_the_point` (preservation): `sleep 2; echo PLAIN` with a 600 ms hand-off point returns the still-running text from 01a, not the full-screen text.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, two production mutations with their failing output: the alternate-screen poll removed (fails `a_full_screen_program_returns_its_screen_at_once`), and the full-screen hand-off not going through `hand_off` (fails `a_full_screen_program_that_exits_sends_its_notice`). Then the four gate tails (pin only the `test result:` lines).

## Acceptance criteria

- [ ] `grep -c 'fn a_full_screen_program_returns_its_screen_at_once\|fn a_full_screen_program_that_exits_sends_its_notice\|fn a_command_without_the_full_screen_waits_for_the_point' src/daemon/executor/handoff_tests.rs` prints 3.
- [ ] `grep -c 'alt_screen' src/daemon/executor/handoff.rs` prints at least 1.
- [ ] `cargo test --lib -- handoff` passes.
- [ ] All four gates pass.

## Out of scope

- Ctrl-B (03), the prompt and docs (04), `is_interactive_command` and the `interactive` flag.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-26 04:35 (started)

Work has begun. Plan (edit order from the spec): (1) the red test
`a_full_screen_program_returns_its_screen_at_once` in `handoff_tests.rs`; (2) the
"due" future in `handoff.rs` — a poll of `shell::status`'s `alt_screen` bit on the
shell's socket racing the hand-off timer; (3) the plain race (`run_or_hand_off`);
(4) the full-screen result text via `hand_off`; (5) the sudo race
(`run_sudo_or_hand_off`); (6) the remaining tests.

### Update — 2026-12-26 05:20 (end-to-end verification)

Evidence, all captured mechanically from single runs.

**Grep gates (acceptance criteria):**

```
$ grep -c 'fn a_full_screen_program_returns_its_screen_at_once\|fn a_full_screen_program_that_exits_sends_its_notice\|fn a_command_without_the_full_screen_waits_for_the_point' src/daemon/executor/handoff_tests.rs
3
$ grep -c 'alt_screen' src/daemon/executor/handoff.rs
3
```

**Mutation 1 — the alternate-screen poll removed** (`due` returns `Timer` without
probing `status`; `Due::Screen` never constructed, build warns "variant `Screen`
is never constructed"):

```
running 1 test
test daemon::executor::handoff::tests::a_full_screen_program_returns_its_screen_at_once ... FAILED

thread '...' panicked at src/daemon/executor/handoff_tests.rs:676:5:
the call returned before the hand-off point: 6.061537208s

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5120 filtered out; finished in 6.07s
```

**Mutation 2 — the full-screen hand-off not going through `hand_off`** (the
plain race's `Due::Screen` arm returns the screen itself, without spawning the
`wait: false` watcher):

```
running 1 test
test daemon::executor::handoff::tests::a_full_screen_program_that_exits_sends_its_notice ... FAILED

thread '...' panicked at src/daemon/executor/handoff_tests.rs:734:5:
the run is in flight and handed off: []

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5120 filtered out; finished in 0.85s
```

Both mutations were reverted; the production tree is back to the passing state.

**Gate tails:**

```
cargo fmt --all:        (clean, no output)
cargo build:            Finished `dev` profile [unoptimized + debuginfo] target(s)
cargo clippy --all-targets --all-features -- -D warnings:
                        Finished `dev` profile [unoptimized + debuginfo] target(s) in 24.77s
cargo test (lib):       test result: ok. 5111 passed; 0 failed; 10 ignored
cargo test --lib -- handoff:
                        test result: ok. 18 passed; 0 failed; 0 ignored; 0 measured; 5103 filtered out; finished in 46.14s
```

**Behaviour observed live** (from an instrumented run during development, the
call's result text against the in-process host):

```
the command took the full screen in s0; its result will arrive as a [Background
Task Completed] message when it exits. Read it with read_shell_screen(shell:
"s0") and type into it with send_input(shell: "s0"). To stop it: /stop
26f4927a395048fd.
[waited 0.5 s: the screen settled]
Shell s0 — running sleep (TUI) — 24x80, cursor 0,9, alt screen:
TUI_DRAWN
```
