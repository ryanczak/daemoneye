# Phase 03b: handoff-key

**Milestone:** M53 — Hand-off
**Status:** todo
**Depends on:** 03a
**Estimated diff:** ~150 lines, about half tests
**Tags:** language=rust, kind=feature, size=s

## Goal

The chat side of M53 Behaviour 3. While a turn streams, **Ctrl-B** asks the daemon to hand off the session's running foreground command at once, through 03a's `Request::HandOffNow { session_id }` on a fresh connection. While a `run_terminal_command` runs, the running line shows the hint `ctrl+b background`.

- **The key does not end the turn.** The stream keeps reading. The command's still-running result arrives as a normal tool result, because the daemon hands it off and the turn goes on. A Ctrl-B with nothing running is harmless: the daemon answers `Ok` and does nothing.
- **Sending is best-effort, as `send_cancel` is** (`src/cli/commands/stream.rs`): a fresh connection to `config::default_socket_path()`, one JSON line, a 2 s bound, a `warn` log on failure. Share one helper between the two sends rather than copying it. The helper takes the socket path, so a test can point it at its own listener.
- **The hint.** `RunningTool` (`src/cli/commands/running_tool.rs`) draws `<tool> (<elapsed>)`. For `run_terminal_command` it becomes `run_terminal_command (<elapsed>) · ctrl+b background`. Both the plain text (`live_line`) and the styled line (`live_styled`) change; draw the hint dim. When the width is short, the hint is dropped before the name is cut. The elapsed time is never cut, as today. Other tools are unchanged.

## Where things are

- Key parsing: `src/cli/input/tty.rs` `read_key`. Byte `0x02` has no arm today, so it falls through to the default.
  **Gotcha:** the stream's `Typeahead::feed` keeps every `Key::Char` other than `\0` and ESC. So Ctrl-B read as `Key::Char('\x02')` would be typed into the next turn's text. It must become its own key (`Key::CtrlB`). Check every `match` over `Key` still compiles; most have a `_` arm.
- Stream keys: `stream_prompts.rs` `key_outcome` maps `CtrlO` to `StreamOutcome::OpenViewer`. Ctrl-B gets an outcome of its own. `stream_ask.rs` `ask_with_session_ratatui` handles each outcome; the new one sends the request when there is a session id, then `continue`s the loop, as `Tick` does.
- The prompt's line editor needs no change. Ctrl-B there does nothing new.

**Scoping hints.** The closed file list is:
- `src/cli/input/tty.rs`
- `src/cli/commands/stream.rs`, `stream_prompts.rs`, `stream_ask.rs`
- `src/cli/commands/running_tool.rs`
- other files only where a `match` over `Key` fails to compile
- this phase doc

Each file's 800-line production cap and 2000-line test cap is held by `tests/hygiene.rs`. If a file goes over, add a line to `tests/hygiene_allowlist.txt` with the reason. You have 1200 turns. Your first edit, by turn 15: write `ctrl_b_reads_as_its_own_key` and watch it fail. Edit order: the key, the outcome and the send, the hint.

**Gotcha.** If a test fails that does not touch these files, run it alone with a fresh `HOME` (keep `CARGO_HOME`/`RUSTUP_HOME` pointing at `/home/matt`). Report it in the Update Log rather than bisecting.

## Spec

1. **Break down** the work in the edit order above.
2. **Implement** it. Tests (names fixed):
   - `ctrl_b_reads_as_its_own_key` (`tty.rs`, beside the existing `read_key` tests): byte `0x02` reads as `Key::CtrlB`.
   - `ctrl_b_mid_turn_asks_for_a_hand_off` (`stream.rs`, alongside `select_stream_keeps_typed_text_for_the_next_turn`): `select_stream` fed `\x02` returns the hand-off outcome, and the typeahead text stays empty.
   - `a_hand_off_request_reaches_the_socket` (`stream.rs`): the shared send helper pointed at a `UnixListener` in a temp directory delivers one line that parses as `Request::HandOffNow` with the session id.
   - `the_running_line_of_a_terminal_command_names_ctrl_b` (`running_tool.rs`):
     - At width 80, `run_terminal_command`'s `live_line` contains `ctrl+b background`; `read_file`'s does not.
     - At a width too short for the hint, the line keeps the whole tool name and the elapsed time, and drops the hint.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, two production mutations with their failing output: the `0x02` arm removed (fails `ctrl_b_reads_as_its_own_key`), and the hint shown for every tool (fails `the_running_line_of_a_terminal_command_names_ctrl_b`). Then the four gate tails (pin only the `test result:` lines).

## Acceptance criteria

- [ ] `grep -c 'CtrlB' src/cli/input/tty.rs` prints at least 2.
- [ ] `grep -c 'ctrl+b background' src/cli/commands/running_tool.rs` prints at least 1.
- [ ] `grep -c 'HandOffNow' src/cli/commands/stream.rs` prints at least 1.
- [ ] `grep -rc 'fn ctrl_b_reads_as_its_own_key\|fn ctrl_b_mid_turn_asks_for_a_hand_off\|fn a_hand_off_request_reaches_the_socket\|fn the_running_line_of_a_terminal_command_names_ctrl_b' src/cli | awk -F: '{s+=$2} END {print s}'` prints 4.
- [ ] All four gates pass.

## Out of scope

- The prompt, the tool description and the docs (04). The daemon side (03a, done).

## Update Log

<!-- entries appended below this line -->
