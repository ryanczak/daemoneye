# Phase 01a: handoff-core

**Milestone:** M53 — Hand-off
**Status:** done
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

1. **Break down**: do the work in this order, committing after each step.
   - **(a) The config key, first edit by turn 10.** `[shells] handoff_secs` in `src/config/shells.rs` beside the existing keys, plus `handoff_secs_defaults_to_fifteen`. Run `cargo test --lib config` and fix whatever schema or reference test it names. Commit.
   - **(b) `src/daemon/executor/handoff.rs`**: the pure result text (`handoff_text(shell, secs, screen_tail)`) with a unit test, then the start-then-race function. Commit.
   - **(c) The call site** in `shell_exec::run_plain` and the threading from `dispatch_foreground.rs`, then the four behaviour tests.
   Do not read further than the facts below before step (a): each later step names what it needs.
2. **Implement** the Goal. Tests (names fixed; in-process shell hosts as in `shell_exec_tests.rs` / `bg_shell.rs` tests, a hand-off point of a few hundred ms):
   - `a_long_foreground_command_is_handed_off`: a command that sleeps past the hand-off point returns the still-running result naming its shell. Later the session's completion notice carries the command's real output and exit code, and the shell is still open.
   - `a_quick_foreground_command_is_unchanged` (preservation): a command that ends before the hand-off point returns its output and exit code as today, and no completion notice is published.
   - `a_call_without_a_chat_is_not_handed_off` (preservation): with no interactive session, a command past its timeout is interrupted with today's message.
   - `handoff_secs_zero_keeps_the_old_timeout` (preservation): with the key at 0, a chat's command past its timeout is interrupted with today's message.
   - `handoff_secs_defaults_to_fifteen`: the key parses, defaults to 15, and rejects nothing in the range 0–3600.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, one production mutation per test above (the hand-off never firing, the notice never published, the hand-off firing for a non-chat call, the key ignored), each with its failing output. Then the four gate tails.

## Facts

- **Already checked for you (2026-12-25):**
  - The start call is `crate::shell::spawn_command` (`src/shell/client.rs`). It returns a `CommandHandle` once the command is running. Signature:
    ```
    ///
    /// The write half moves into the reader task and is dropped only when that
    /// task ends, so the connection stays open in both directions for as long as
    /// the outcome can still arrive — the host must not see EOF on its read side
    /// while the command runs.
    pub async fn spawn_command(
        sock: &Path,
        cmd: &str,
        shell_name: &str,
        timeout: Duration,
    ) -> anyhow::Result<CommandHandle> {
        let (reader, mut writer, nonce) = start_command(sock, cmd, shell_name).await?;
    ```
    `bg_shell::start_dedicated` shows it in use with `BackgroundStart`.
  - Test helpers in `bg_shell.rs`'s tests: `spawn_in_process_host(id)` starts a real in-process shell host. `store_with_entry(session_id)` gives a `SessionStore` holding `SessionEntry::new_interactive()`. `crate::daemon::notice_sinks::test_bus(sessions, Severity::…)` gives a bus that delivers to that store. Make them `pub(super)` or copy the pattern; don't hunt for others.
  - "Interactive chat": the session entry's `as_interactive_mut()` / `as_interactive()` is `Some` (as `auto_turn.rs` uses it). A ghost call has `is_ghost` true in `dispatch_foreground::dispatch`. A call with `session_id: None` has no session.
  - Pass the hand-off as one `Option<…>` value (the bus, the session store, the session id, the duration) from `dispatch_foreground` down to `run_plain`. `None` is today's path, unchanged.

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

### Update — 2026-12-25 21:55 (started)

Work on the hand-off has begun. Breakdown of edit sites follows; the first
code edit is the failing test.

### Notes for executor — 2026-12-25 (re-dispatch after a stall)

The first run read for 191 turns and made no code edit (NoProgressStall). The facts it was looking for are now under **Facts**, and the Spec gives a step order whose first edit is the small config key. Begin there.

### Update — 2026-12-25 (takeover by the architect)

Both executor runs ended `hard_fail` (NoProgressStall): the first at turn 191 with no code edit, the refined re-dispatch at turn 115 after step (a), the config key (9796f72a, kept). Taken over directly.

**What was built**
- `src/daemon/executor/handoff.rs` (new):
  - `HandOff`; `handoff_for` / `handoff_in` (the decision); `handoff_text` and `tail_lines` (pure).
  - `run_in_shell_handing_off`: `run_in_shell_with_prompts` plus a hand-off.
  - `run_plain_or_hand_off` (the plain run moved here from `shell_exec`) and the private `run_or_hand_off`, which starts the command with `spawn_command` and races its outcome against `handoff.after`. On the hand-off it hands the `CommandHandle` to `bg_shell::await_and_notify` after a `RunStarted` record, keeps `in_flight` set, and returns the masked last 20 screen rows.
- `shell_exec.rs`: `run_in_shell_core` takes `handoff: Option<HandOff>` (`None` from the existing wrappers). Its plain branch is one call into `handoff`, and `finish_run` is `pub(super)`. The file fell to 779 lines, so its allowlist line is removed.
- `dispatch_foreground.rs`: `ApprovedRun.handoff`, built by `handoff_for(&config, timeout_secs, is_ghost, &ctx)`. Both the local run (host or chat sandbox) and the named-host run go through `run_in_shell_handing_off`.

**Paths covered:** the plain foreground run, local, in the chat sandbox and on a configured host. The sudo path and `interactive` are unchanged (01b takes sudo). A turn cancelled before the hand-off drops the run as today.

**Deviation from the closed list:** `src/daemon/session.rs`, `src/daemon/server/chat_presence.rs` and `src/daemon/session/presence.rs` gained `InteractiveSession.chat_attached`. It is set at attach (`attach_brief_for`) and cleared at the last detach (`record_chat_detach`). The session entry could not tell a chat from `daemoneye ask`: both are interactive entries, and the presence registry is not in the executor's `SessionCtx`. The approved behaviour keeps `ask` on today's path, and this flag is what makes that possible.

**Tests:** `a_long_foreground_command_is_handed_off`, `a_quick_foreground_command_is_unchanged`, `a_call_without_a_chat_is_not_handed_off`, `handoff_secs_zero_keeps_the_old_timeout`, `handoff_secs_defaults_to_fifteen`, `the_handoff_text_names_the_shell_and_the_screen` (handoff_tests.rs), and `a_chat_attach_marks_the_session_and_its_detach_clears_it` (chat_presence.rs).

**Mutations** (each failed its test; the file was restored after each):
- the hand-off never fires (sleep 3600) → `a_long_foreground_command_is_handed_off` FAILED
- the watcher never polled (`let _ = (await_and_notify(…))`) → `a_long_foreground_command_is_handed_off` FAILED (no notice)
- the attached check removed → `a_call_without_a_chat_is_not_handed_off` FAILED
- `handoff_secs == 0` ignored → `handoff_secs_zero_keeps_the_old_timeout` FAILED
- the attach mark removed → `a_chat_attach_marks_the_session_and_its_detach_clears_it` FAILED

The first and fourth were re-run after the final refactor and still fail.

**Gates:** fmt 0; build 0 warnings; clippy clean; `cargo test` all ok (lib 5098 passed), no failure lines. The files under the real `~/.daemoneye` that changed after the run's marker all date from 13:52–13:59: the PE's 2.24.0 install, the daemon restart and the PE's own chat. None came from the tests.

### Review verdict — 2026-12-25

- **Verdict:** escalated
- **Bounces:** none (two hard fails → takeover)
- **Executor:** GLM-5.3-Flash (stalled twice; kept its config-key commit); implemented by Claude Code (direct)
- **Scope deviations:** `chat_attached` on the session (see above)
- **Calibration:** a phase that threads a new value through an existing call chain (dispatch → shell_exec → client) stalls GLM even with the step order and the facts written out. Take such phases over directly, or split each layer into its own phase with a red test of its own.
