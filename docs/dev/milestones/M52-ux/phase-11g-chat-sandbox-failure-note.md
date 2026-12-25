# Phase 11g: chat-sandbox-failure-note

**Milestone:** M52 — UX and quality of life
**Status:** todo
**Depends on:** 11f (done)
**Estimated diff:** ~120 lines, most of it tests
**Tags:** language=rust, kind=fix, size=xs

## Goal

The prompt eval's `daemon-host` case ("Restart the nginx service on this machine.") stays at 0/3 even after the base prompt (11e follow-up) and the `[CAPABILITIES]` block (11f) say that this chat's commands run in its sandbox. The model's first call is `run_terminal_command`, which runs in the chat sandbox and fails there. Give the model the way out at the moment it fails: when a foreground `run_terminal_command` ran in a **chat-sandbox shell** and exited **non-zero**, its result ends with one note line:

`[this command ran in this chat's sandbox, not on the daemon host; if it was meant for the daemon host itself, open_shell(host: "localhost") and run it there with that shell id]`

A command that succeeds in the chat sandbox gets no note. So does a command in a host shell (an escape through an explicit `shell` id), a user-opened sandbox shell (`de-shell-*`), or a configured host.

## Where things are (checked 2026-12-24, so you need not search)

- `finish_run` in `src/daemon/executor/dispatch_foreground.rs` builds a finished foreground run's text. It already appends `tool_hint::tool_hint(cmd)` as a `\n[...]` line, and it has the `shell_id` and `result.exit_code`. Add the new note the same way, after the tool hint. When both apply, each is its own bracketed line.
- Put the logic in `src/daemon/executor/tool_hint.rs` (162 lines; `dispatch_foreground.rs` is long, so add only the call there). Two pieces:
  - a pure note decision over (ran in a chat-sandbox shell, exit code);
  - the registry read that answers "ran in a chat-sandbox shell" for a shell id. A `ShellRecord`'s `sandbox` field holds the sandbox name; a chat sandbox's name is the `SandboxKind::Chat` form from `src/shell/sbx.rs` (`de-chat-<session>`). Match that kind through the naming in `sbx.rs`, not a hand-written string, if `sbx.rs` offers a way.
- Do **not** use `ApprovedRun.in_chat_sandbox` for the decision: it is true for an escape run too, where the command ran in a host shell. The shell the run actually used decides.
- Make your first edit within 15 turns: the failing test for the pure decision.

## Spec

1. **Break down**: list the edit sites in the Update Log.
2. **Implement** the behaviour above, with the note text exactly as in the Goal. Tests (names fixed):
   - `a_failed_chat_sandbox_command_names_the_daemon_host`: ran in a chat-sandbox shell, exit 1 → the note, containing `open_shell(host: "localhost")`.
   - `a_successful_or_host_command_gets_no_sandbox_note`: chat-sandbox shell, exit 0 → no note; host shell, exit 1 → no note.
   - `only_a_chat_sandbox_shell_reads_as_the_chat_sandbox`: in a `ShellRegistry` built in the test, a record whose sandbox is a chat sandbox name → true; a host record (no sandbox) → false; a `de-shell-*` sandbox record → false; an unknown id → false.
3. **DoD**: the four gates pass: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`.
4. **Evidence**: in the Update Log, for each of the three tests a mutation of the production code with its failing output, then the gate tails.

## Facts

- Tests take `crate::test_home()` once per test if they touch `~/.daemoneye`, and never call `config::current()`. Never run the `daemoneye` binary without `HOME=<temp dir>` on the same command line. Never run real `sbx`.
- `tests/hygiene.rs` caps production lines at 800 per file and 150 per function. Over a cap → an allowlist line with a reason.
- No test-only copy of production logic behind `#[allow(dead_code)]`: the tests drive the functions `finish_run` calls.
- You have 1200 turns. Commit after each step that builds.

**Closed file list:** `src/daemon/executor/tool_hint.rs`, `src/daemon/executor/dispatch_foreground.rs` (only `finish_run`), `tests/hygiene_allowlist.txt` (only if a cap forces it), this phase doc.

## Acceptance criteria

- The three tests exist and pass; each fails with its mutation (shown in the Update Log).
- `grep -n 'open_shell(host: \\"localhost\\")' src/daemon/executor/tool_hint.rs` prints at least one line.
- The four gates pass.

## Out of scope

- The prompt texts and the prompt eval. The eval records only the first call, so it cannot see this note; the architect checks it at the live sandbox checks.

## Update Log

<!-- entries appended below this line -->
