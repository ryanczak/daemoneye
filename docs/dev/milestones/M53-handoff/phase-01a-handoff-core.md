# Phase 01a: handoff-core

**Milestone:** M53 — Hand-off
**Status:** todo
**Depends on:** M52 (2.24.0)
**Estimated diff:** ~300 lines, about half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

In an interactive chat, a foreground `run_terminal_command` that is still running at the hand-off point is handed off instead of interrupted. The PE approved this on 2026-12-25 (M53 README, "Proposed behaviour" 1 and 4).

- **The call returns at once.** Its result reads like: `still running in s3 after 15s; its result will arrive as a [Background Task Completed] message — do not poll it.` It is followed by the last lines of that shell's screen, masked, at most 20 lines.
- **The command keeps running in the same shell.** A watcher publishes the usual completion notice to the session when it ends, so an idle chat is woken as for `wait: false`. The shell is the session's ordinary shell: it is not closed afterwards.
- **The hand-off point** is the call's `timeout_secs` when given, otherwise the new key `[shells] handoff_secs`: default 15, applied live on `reload`, and 0 turns the hand-off off. Once handed off, the command gets the same cap as a `wait: false` run (`bg_shell::BACKGROUND_CMD_TIMEOUT`).
- **Unchanged:**
  - A command that finishes before the hand-off point returns exactly as today.
  - Ghost runs, `daemoneye ask` and any call with no interactive chat session to wake keep today's wait-then-Ctrl-C at `timeout_secs` (default 45 s).
  - With `handoff_secs = 0`, a chat keeps today's wait-then-Ctrl-C too.
  - A turn cancelled before the hand-off still interrupts the command, as today.

This phase covers the plain foreground run (`shell_exec::run_plain` and whatever reaches it, local or in the chat sandbox). The sudo path and the credential-prompt path keep today's behaviour here. Record in the Update Log which paths you covered.

## Where things are (checked 2026-12-25, so you need not search)

- **Today's foreground run:** `shell_exec::run_plain` calls `run_command_with_prompts(socket, typed, marker, applied_timeout, never_answer)` and maps a `CommandTimedOut` through `map_run_command_error`. The timeout comes from `LOCAL_CMD_TIMEOUT` (45 s) or `timeout_secs`, threaded from `dispatch_foreground.rs` (`ApprovedRun`, then `run_approved`).
- **The start-then-await shape** already exists for `wait: false`. `crate::shell::client` has a start call that returns a `CommandHandle` (`outcome: oneshot::Receiver<anyhow::Result<CommandOutcome>>`) as soon as the command is running. `bg_shell::await_and_notify(bus, sessions, session_id, cmd, BackgroundStart { run_id, shell_id, reg, before }, handle)` indexes the output, clears `in_flight`, publishes `background_notice` and logs `RunFinished`. Reuse it: do not write a second watcher.
- **Interactive vs not:** `auto_turn::decide_wake` / `deliver_wake` know which sessions are interactive chats that a notice can wake. Use the same fact. A ghost call has no session client (`NoClient`).
- **The screen tail:** the reader `read_shell_screen` uses (`knowledge/shell_screen.rs`, backed by `backend.rs` `screen_contents`). Mask it with `format_for_model`.
- **Config:** `src/config/shells.rs` holds `[shells]`. A new key needs its schema entry (`x-reload` live) and the generated `config-reference.md`; `tests/` will tell you if the reference is stale. Read it through `config::current()` at the call, never `Config::load()`.
- **Line caps:** `shell_exec.rs` is at its allowlisted cap (810), so put the new code in a new module, e.g. `src/daemon/executor/handoff.rs`, beside `bg_shell.rs`. A file pushed over its cap needs an allowlist line with a reason.

## Spec

1. **Break down**: list the edit sites and the paths covered in the Update Log. Make your first code edit within 20 turns: the failing test `a_long_foreground_command_is_handed_off`.
2. **Implement** the Goal. Tests (names fixed; in-process shell hosts as in `shell_exec_tests.rs` / `bg_shell.rs` tests, a hand-off point of a few hundred ms):
   - `a_long_foreground_command_is_handed_off`: a command that sleeps past the hand-off point returns the still-running result naming its shell. Later the session's completion notice carries the command's real output and exit code, and the shell is still open.
   - `a_quick_foreground_command_is_unchanged` (preservation): a command that ends before the hand-off point returns its output and exit code as today, and no completion notice is published.
   - `a_call_without_a_chat_is_not_handed_off` (preservation): with no interactive session, a command past its timeout is interrupted with today's message.
   - `handoff_secs_zero_keeps_the_old_timeout` (preservation): with the key at 0, a chat's command past its timeout is interrupted with today's message.
   - `handoff_secs_defaults_to_fifteen`: the key parses, defaults to 15, and rejects nothing in the range 0–3600.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, one production mutation per test above (the hand-off never firing, the notice never published, the hand-off firing for a non-chat call, the key ignored), each with its failing output. Then the four gate tails.

## Facts

- Never run the `daemoneye` binary without `HOME=<temp dir>` on the same command line. Tests use `crate::test_home()` and never touch the real `~/.daemoneye`.
- A test that spawns a background task must wait for the notice with a bounded timeout. A timeout kill means a hang: find which lock or sender is held, don't lengthen the timeout.
- No test-only copy of production logic, no `#[allow(dead_code)]`.
- You have 1200 turns. Commit after each step that builds.

**Closed file list:** `src/daemon/executor/shell_exec.rs` (the call into the new module only), `src/daemon/executor/handoff.rs` (new), `src/daemon/executor/mod.rs`, `src/daemon/executor/dispatch_foreground.rs`, `src/daemon/executor/dispatch_foreground_chat.rs`, `src/daemon/executor/bg_shell.rs` (visibility only), `src/config/shells.rs`, the config schema/reference files the gate names, their tests, `tests/hygiene_allowlist.txt`, this phase doc.

## Acceptance criteria

- The five tests exist and pass. Each listed mutation fails its test, shown in the Update Log.
- The four gates pass.

## Out of scope

- Showing a handed-off run as a `bg:` line, in `top` and to `/stop` (phase 01b); alternate-screen detection (02); Ctrl-B (03); the prompt and the tool description (04).

## Update Log

<!-- entries appended below this line -->
