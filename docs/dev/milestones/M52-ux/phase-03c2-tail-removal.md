# Phase 03c2: tail-removal

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** phase-03c1
**Estimated diff:** ~400 lines removed, ~40 added
**Tags:** language=rust, kind=refactor, size=s

## Goal

Phase 03c1 made the chat ignore `Response::ToolOutput`. This phase removes the daemon code that builds and sends it. The PE decided this on 2026-12-22: "remove the tail code and keep the type". `Response::ToolOutput` stays in `src/ipc.rs`, so peers on either side still decode it, and `ipc::PROTOCOL_VERSION` is not bumped. The foreground run keeps everything else: the relay that carries the run's frames and the user's replies (sudo and credential prompts), and `KeepAlive`.

## Design

What goes:
- `src/daemon/executor/live_output.rs` (the 5-line cut and its masking), and its `mod` line in `src/daemon/executor/mod.rs`.
- From `drive_run_with_live_output` (`src/daemon/executor/client.rs`): the `live` receiver, the 500 ms tail ticker and `LIVE_TAIL_PERIOD`, the `shown` and `typed` state, `credential_in`, and `asked`, if nothing but the tail reads it. Rename the function `drive_run`, and rewrite its doc comment to say what is left: frames and replies through the relay, and the keepalive.
- The `live` watch channel feeding it: the `watch::channel` at both `dispatch_foreground.rs` call sites; the `live` parameter of `run_in_shell_with_prompts_and_live` (`src/daemon/executor/shell_exec.rs`) and of `run_command_with_prompts_and_live` (`src/shell/client.rs`); and `read_to_marker`'s `live` argument with `OutputCutter::live_window` and its test module (`src/shell/client_read.rs`). Where a `…_and_live` function then matches its plain sibling (`run_in_shell_with_prompts`, the plain `run_command_with_prompts`), keep one function and point the callers at it.
- Any item that becomes unused. Clippy names them; `scrub_answers` may still have another caller, so check before removing it.

What stays: `Response::ToolOutput` in `src/ipc.rs`. Rewrite its doc comment to say this daemon no longer sends it, that it is kept so an older peer still decodes, and that the chat ignores it. Its `ipc_types.rs` name arm stays too.

## Facts

1. Tests that pin the tail go: in `client.rs`, `a_running_command_sends_its_last_lines`, `a_question_holds_back_the_tail_but_not_the_keepalive` and `an_echoed_password_is_not_in_the_live_lines`, with the `live_lines` helper; in `dispatch_foreground.rs`, `a_foreground_command_shows_its_output_as_it_runs`. `a_run_reads_eof_when_the_user_is_gone`, `a_question_nobody_can_get_reads_eof` and `the_last_frames_of_a_run_arrive` stay, adjusted to the new signature.
2. `a_foreground_command_shows_its_output_as_it_runs` already drives a real bash through the foreground arm. Build the replacement test on it: same harness, and the assertion turned around.
3. `tests/hygiene_allowlist.txt` lists `src/daemon/executor/shell_exec.rs` and the `run_in_shell_with_prompts_and_live` function, and may list other files this phase shrinks. When the hygiene gate says to lower or remove a line, do what it says.
4. `CLAUDE.md`'s key-files table has a row for `live_output.rs`; delete it. Its `client.rs` row describes `drive_run_with_live_output` and the `ToolOutput` tail; rewrite that sentence for `drive_run`. Also check the `shell/client.rs` row.
5. Tests take `crate::test_home()` once each, and never set an environment variable.
6. A test that goes is deleted outright, with its attribute and doc comment. Never leave an empty stub such as `fn …_removed() {}`.

**Closed file list:** `src/daemon/executor/live_output.rs` (deleted), `src/daemon/executor/mod.rs`, `src/daemon/executor/client.rs`, `src/daemon/executor/dispatch_foreground.rs`, `src/daemon/executor/shell_exec.rs`, `src/shell/client.rs`, `src/shell/client_read.rs`, `src/ipc.rs` (the doc comment only), `tests/hygiene_allowlist.txt`, `CLAUDE.md`, this phase doc. Widen only if a gate demands it (another caller of a removed parameter, a test helper), and log why.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: delete `live_output.rs` and its `mod` line, then follow the compiler. Edit order: `live_output.rs`, `drive_run`, the two call sites, the `live` parameters down to `client_read.rs`, the tests, `ipc.rs`'s comment, the allowlist, `CLAUDE.md`. Commit after each step that builds.

## Tests (names are fixed)

- `a_foreground_command_sends_no_tool_output` (`dispatch_foreground.rs`): a real bash runs `echo one; sleep 2; echo two` through the foreground arm. No `Response::ToolOutput` frame goes out, and the `ToolResult` holds `one` and `two`.
- `a_long_run_still_sends_keepalives` (`client.rs`): under a paused tokio clock, `drive_run` over a run that lasts longer than two keepalive periods sends at least two `Response::KeepAlive` frames and no `ToolOutput`, and returns the run's output. If a test with this behaviour already exists, rename it to this name instead of adding one.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore it from the copy, and confirm with `cmp`; the named test must FAIL, and a mutation that does not compile is not evidence)

1. In `drive_run`, send one `Response::ToolOutput { tool_call_id, lines: vec!["x".into()] }` before returning → `a_foreground_command_sends_no_tool_output`.
2. In `drive_run`, remove the keepalive arm's send → `a_long_run_still_sends_keepalives`.

**Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the Design and the two named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the two mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1–4 fail today; run each from `bash -c '…'`, once)

1. `for t in a_foreground_command_sends_no_tool_output a_long_run_still_sends_keepalives; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `test -e src/daemon/executor/live_output.rs && echo present` prints nothing.
3. `grep -rnE "live_output|drive_run_with_live_output|_and_live\b|live_window|LIVE_TAIL_PERIOD" src CLAUDE.md` prints nothing.
4. `grep -rn "client.send(Response::ToolOutput" src/daemon` prints nothing (no daemon code sends the frame).
5. `grep -c "ToolOutput {" src/ipc.rs` prints `1` (the variant stays; preservation).
6. The four gates exit 0.

## Out of scope

- The chat client (phase 03c1).
- Background commands above the prompt (phase 03d).
- Any change to the sudo and credential prompt flow, or to `ipc::PROTOCOL_VERSION`.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-23 02:31 (started)

Task list (edit order):
1. Delete `src/daemon/executor/live_output.rs` and its `mod` line.
2. `drive_run_with_live_output` → `drive_run` in `src/daemon/executor/client.rs`: drop the tail ticker, `shown`/`typed`, `credential_in`, `asked`, the `live` receiver; rewrite the doc comment.
3. Drop the `watch::channel` at both `dispatch_foreground.rs` call sites; swap the replacement test in.
4. Remove the `live` parameter from `run_in_shell_with_prompts_and_live` (`shell_exec.rs`), `run_command_with_prompts_and_live` (`shell/client.rs`), and `read_to_marker` (`shell/client_read.rs`); drop `OutputCutter::live_window` and its tests; merge `…_and_live` into the plain siblings.
5. Delete the tests that pin the tail (`a_running_command_sends_its_last_lines`, `a_question_holds_back_the_tail_but_not_the_keepalive`, `an_echoed_password_is_not_in_the_live_lines`, `a_foreground_command_shows_its_output_as_it_runs`, the `live_lines` helper); adjust the three survivors to the new signature.
6. Add `a_long_run_still_sends_keepalives` (`client.rs`).
7. Rewrite `Response::ToolOutput`'s doc comment in `src/ipc.rs`.
8. Update `tests/hygiene_allowlist.txt` as the hygiene gate directs.
9. `CLAUDE.md`: delete the `live_output.rs` row, rewrite the `client.rs` row, check `shell/client.rs`.
10. Gates, mutation checks, end-to-end evidence, commit.

### Update — 2026-12-23 03:05 (end-to-end verification)

All six acceptance criteria, run from `bash -c`, one pass (evidence captured
from the actual runs this session):

1. The two named tests exist:
```
$ for t in a_foreground_command_sends_no_tool_output a_long_run_still_sends_keepalives; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done
(no output)
```
2. `live_output.rs` is gone:
```
$ test -e src/daemon/executor/live_output.rs && echo present
(no output)
```
3. No tail identifiers remain:
```
$ grep -rnE "live_output|drive_run_with_live_output|_and_live\b|live_window|LIVE_TAIL_PERIOD" src CLAUDE.md
(no output)
```
4. No daemon code sends the frame:
```
$ grep -rn "client.send(Response::ToolOutput" src/daemon
(no output)
```
5. The variant stays for old peers:
```
$ grep -c "ToolOutput {" src/ipc.rs
1
```
6. The four gates exit 0:
```
$ cargo fmt --all -- --check  → exit 0
$ cargo build                 → Finished `dev` profile, no warnings
$ cargo clippy --all-targets --all-features -- -D warnings → Finished, no warnings
$ cargo test                  → 4984 passed; 0 failed (lib) + all integration suites ok
```

Mutation checks (each run once under `timeout 300`, file copied first and
restored, confirmed with `cmp`):

1. `Response::ToolOutput` sent before returning in `drive_run`:
```
test daemon::executor::dispatch_foreground::approved_path_tests::a_foreground_command_sends_no_tool_output ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4993 filtered out
```
2. Keepalive send removed from `drive_run`'s keepalive arm:
```
test daemon::executor::client::tests::a_long_run_still_sends_keepalives ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4993 filtered out
```
Both mutations were reverted and confirmed byte-identical to the committed
state with `cmp` before the gates above were run.
