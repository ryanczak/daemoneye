# Phase 01b3: handoff-sudo

**Milestone:** M53 — Hand-off
**Status:** todo
**Depends on:** 01a, 01b1, 01b2
**Estimated diff:** ~250 lines, about half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

A foreground command that uses `sudo` is handed off like any other long command, once its password exchange is over. Today 01a hands off only the plain path: a command that names `sudo` takes `run_in_shell_core`'s sudo branch (`shell_exec_auth::run_sudo_command`), which still waits until `timeout_secs` and then types Ctrl-C. `sudo apt upgrade` is the commonest long command a sysadmin chat runs.

Behaviour:
- **Same hand-off point and result as 01a.** In a chat with a hand-off (`HandOff`, from `handoff::handoff_for`), a sudo command still running at `handoff.after` returns the 01a/01b2 still-running result: the run id, and the stop instruction. It keeps running in its shell, and `bg_shell::await_and_notify` delivers its completion notice. `/stop` and the `bg:` line work as for a plain hand-off (`set_in_flight_handed_off`, the reader's `AbortHandle`).
- **A password prompt is never cut off.** The password (and any other credential prompt `run_sudo_command` answers) is asked while the call is still live, through the call's own client, exactly as today. While a prompt is waiting for its answer, the hand-off waits too. It happens at the first moment past `handoff.after` with no prompt open.
- **After the hand-off nobody can answer.** A prompt that appears after the hand-off is cancelled (`relay_client`'s "once nobody serves it, it is cancelled", as a `wait: false` sudo does today). Its completion notice says so, through the existing background-sudo wording (`bg_shell`'s "got no valid password at a prompt").
- **Unchanged:** a sudo command that ends before the hand-off point returns exactly as today, including the sudo-window refresh (`refresh_sudo_ok`) and the masked-answer scrub. Ghosts, `daemoneye ask` and `handoff_secs = 0` keep today's path (`handoff` is `None`).

## Statement of work

The pieces exist:
- `dispatch_foreground` already runs every foreground call under `client::drive_run` with a relay. The `client` that `run_in_shell_core` sees is a `RelayClient` borrowed for the call.
- `shell_exec_auth::spawn_sudo_command` already starts a sudo run in its own task, asking through an owned `RelayClient`, and returns a `CommandHandle`. Today it hard-codes `HostId::Local` and `SudoShell::Background`. Give it the host name and `SudoShell` it needs, keeping `bg_shell`'s call unchanged in behaviour.
- In `run_in_shell_core`'s sudo branch, when a hand-off is given: start the command through that spawn with a fresh relay pair, serve that relay through the call's own client while racing the outcome against `handoff.after` (`drive_run` serves a relay through a `ToolClient`), and on the timer, hand off as `handoff::run_or_hand_off` does. Share that code; do not copy it. When the outcome comes first, settle it exactly as the sudo branch settles today.

**Scoping hints.** The closed file list is:
- `src/daemon/executor/shell_exec.rs`, `shell_exec_auth.rs`, `handoff.rs`, `handoff_tests.rs`, `bg_shell.rs` (only the `spawn_sudo_command` call), `client.rs`
- `tests/hygiene_allowlist.txt`, and this phase doc

`shell_exec.rs` is 779 production lines against the 800 cap, so put new code in `handoff.rs`. A file pushed over its cap gets an allowlist line with a reason.

For tests, `bg_shell.rs`'s private tests have what you need: `FAKE_SUDO` (a shell function that reads a password from `$SUDO_PROMPT`) and the scripted `User` client (which answers credential prompts). Copy what you need into `handoff_tests.rs`; `bg_shell.rs`'s inline tests are near their 2000-line cap.

You have 1200 turns. Your first edit, by turn 15: write `a_long_sudo_command_is_handed_off_after_its_password` and watch it fail.

**Gotcha.** If a test fails that does not touch these files, run it alone with a fresh `HOME` (keep `CARGO_HOME`/`RUSTUP_HOME` pointing at `/home/matt`). Report it in the Update Log rather than bisecting.

## Spec

1. **Break down** the statement of work into tasks: the first red test, the `spawn_sudo_command` parameters, the hand-off in the sudo branch, the prompt-holds rule, the remaining tests.
2. **Implement** it. Tests (names fixed, in `handoff_tests.rs`, real in-process PTY hosts, `crate::test_home()`, a hand-off point of a few hundred ms):
   - `a_long_sudo_command_is_handed_off_after_its_password`: `FAKE_SUDO; sudo true; sleep 3; echo SUDO_DONE` (or similar). The scripted user is asked once and answers. The call returns the still-running result naming its run. Later the completion notice carries `SUDO_DONE` and never the password.
   - `a_quick_sudo_command_is_unchanged` (preservation): a sudo command that ends before the hand-off point returns its output and exit code as today, and no completion notice is published.
   - `a_sudo_prompt_holds_the_handoff`: the scripted user answers only after the hand-off point has passed. The call does not return before the answer; then the command is handed off (or finishes) normally.
   - `a_prompt_after_the_handoff_is_cancelled`: `FAKE_SUDO; sleep 1; sudo true` with a hand-off point before the prompt. The call is handed off without asking, and the completion notice says no valid password was given.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, one production mutation per new test with its failing output:
   - the sudo branch ignoring the hand-off
   - the hand-off firing while a prompt is open
   - the post-hand-off prompt left waiting instead of cancelled
   - the quick path routed through the hand-off text

   Then the four gate tails (pin only the `test result:` lines).

## Acceptance criteria

- [ ] `grep -c 'fn a_long_sudo_command_is_handed_off_after_its_password\|fn a_quick_sudo_command_is_unchanged\|fn a_sudo_prompt_holds_the_handoff\|fn a_prompt_after_the_handoff_is_cancelled' src/daemon/executor/handoff_tests.rs` prints 4.
- [ ] `cargo test --lib -- handoff bg_shell shell_exec` passes.
- [ ] All four gates pass.

## Out of scope

- Ghost and `ask` behaviour, the `wait: false` path's own sudo rules, alternate-screen detection (02), Ctrl-B (03).

## Update Log

<!-- entries appended below this line -->
