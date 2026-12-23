# Phase 03c1: live-ticker

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** phase-03b (done)
**Estimated diff:** ~250 lines, most of them removed or rewritten tests
**Tags:** language=rust, kind=feature, size=s

## Goal

While a tool call runs, the chat's spinner row shows `<tool> <subject> · <age>`, and the input box shows the command's last output lines from the daemon's `Response::ToolOutput` frames. The PE reversed that on 2026-12-22 (milestone README, decision 3 amendment): a running tool shows only its name and its elapsed time, for example `run_terminal_command 12s`. The command's panel and its output still commit to scrollback when the call completes, as they do today. This phase changes the chat client only. Phase 03c2 removes the daemon's side.

## Design

- **The spinner row** (`RunningTool::live_line`, `src/cli/commands/running_tool.rs`) is `<tool> <elapsed>`: the tool's name, one space, then the time since the call's clock started. Drop the subject and the ` · ` separator. When the row is too narrow, cut the tool's name with `…`; never cut the elapsed time. This covers every tool between `ToolStarted` and `ToolFinished`, including `watch_shell`, a waiting `read_shell_screen` and `await_agent_result`. The clock still restarts when the user answers an approval prompt (`restart_clock`).
- **The elapsed time** comes from a new `elapsed_str(secs)` in `src/cli/status_words.rs`, next to `age_str`:
  - under a minute: `45s`;
  - under an hour: `3m12s`, with the seconds always two digits (`1m00s`, `59m59s`);
  - an hour or more: `1h05m`, with the minutes always two digits (`25h00m`).
- **The status bar's state segment** (`state_part` in `src/cli/status_bar.rs`) uses `elapsed_str` for `thinking <elapsed>`, so the two clocks read alike. Today it shows bare seconds (`thinking 312s`).
- **`Response::ToolOutput` is ignored.** The frame still arrives from older daemons, and from this one until 03c2. Its arm in `stream_ask.rs` changes nothing on screen and in the transcript. Remove `RunningTool.output_lines`, the `output_lines` argument of `draw_spinner_with_lines` (`src/cli/render_ratatui_draw.rs`), and the branch of `render_spinner_region` (`src/cli/render_ratatui.rs`) that draws output lines in place of the input box. The box always holds the type-ahead text. Fold `draw_spinner_with_lines` into `draw_spinner` if nothing else needs it.
- Leave `Response::ToolOutput` in `src/ipc.rs` as it is. 03c2 rewrites its doc comment.

## Facts

1. `src/cli/commands/stream_ask_tests.rs` holds the live-line tests: `the_result_takes_the_place_of_the_live_lines`, `live_lines_of_another_call_are_not_shown`, `live_lines_after_an_answered_prompt`, `live_lines_fit_every_width`, and the region test just above them. They test the tail that goes, so remove them. `the_running_line_fits_every_width` and `the_clock_restarts_when_the_user_answers` stay, rewritten for the new line: its end is the elapsed time, with no ` · `.
2. `running_tool.rs`'s inline tests about the subject (`live_line_names_the_tool_its_subject_and_the_age`, `live_line_uses_the_first_approval_line_as_subject`, `live_line_with_no_summary_names_only_the_tool_and_age`, `live_line_cuts_the_head_and_keeps_the_age_whole`) test the old line. Replace them with the named tests below. Keep `first_line` only if something still uses it.
3. `src/shell/status.rs`'s `format_age` is the slash commands' shell age. It is not touched.
4. `status_line_working_state_shows_elapsed_seconds` (`src/cli/status_bar_tests.rs`) pins `thinking 12s`, which the new helper still gives. It must keep passing unchanged.

**Closed file list:** `src/cli/commands/running_tool.rs`, `src/cli/commands/stream_ask.rs`, `src/cli/commands/stream_ask_tests.rs`, `src/cli/render_ratatui.rs`, `src/cli/render_ratatui_draw.rs`, `src/cli/status_words.rs`, `src/cli/status_bar.rs`, `src/cli/status_bar_tests.rs`, this phase doc. Widen only if a gate demands it, and log why.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: add `elapsed_str` and its test. Edit order: `elapsed_str`, `live_line`, the ignored `ToolOutput` and the removed lines, the status bar, then the tests. Commit after each step that builds.

## Tests (names are fixed)

- `elapsed_str_reads_like_the_status_bar` (`status_words.rs`): 0 → `0s`, 45 → `45s`, 59 → `59s`, 60 → `1m00s`, 192 → `3m12s`, 3599 → `59m59s`, 3600 → `1h00m`, 3900 → `1h05m`, 90000 → `25h00m`.
- `the_running_line_is_the_tool_and_its_elapsed_time` (`running_tool.rs`): a `run_terminal_command` call with summary `make install` and approval lines, started 12 s ago, gives exactly `run_terminal_command 12s`. Started 192 s ago, it gives `run_terminal_command 3m12s`. Neither `make` nor `·` appears.
- `a_narrow_running_line_keeps_the_elapsed_time_whole` (`running_tool.rs`): at widths 8, 12 and 20, a call started 3900 s ago fits the width, ends with `1h05m`, and its name is cut with `…` where it does not fit.
- `tool_output_frames_change_nothing` (`stream_ask_tests.rs`): after `ToolStarted`, the live region drawn before and after a `ToolOutput` frame for that call is the same, and shows the input box. After the result and `ToolFinished`, neither the scrollback rows nor the transcript holds the `ToolOutput` text, and the result's text is there once.
- `the_thinking_time_reads_in_minutes` (`status_bar_tests.rs`): `Working` with the turn started 192 s ago shows `thinking 3m12s`.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore it from the copy, and confirm with `cmp`; the named test must FAIL, and a mutation that does not compile is not evidence)

1. In `elapsed_str`, format the seconds of the minute form without padding (`{}` in place of `{:02}`) → `elapsed_str_reads_like_the_status_bar`.
2. In the `ToolOutput` arm, put the frame's lines back on screen: commit them as a panel → `tool_output_frames_change_nothing`.

**Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the Design and the five named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the two mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1–3 fail today; run each from `bash -c '…'`, once)

1. `for t in elapsed_str_reads_like_the_status_bar the_running_line_is_the_tool_and_its_elapsed_time a_narrow_running_line_keeps_the_elapsed_time_whole tool_output_frames_change_nothing the_thinking_time_reads_in_minutes; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `grep -rn "output_lines" src/cli` prints nothing.
3. `grep -rcE "fn live_lines_|fn the_result_takes_the_place_of_the_live_lines" src/cli/commands/stream_ask_tests.rs` prints `0`.
4. The four gates exit 0.

## Out of scope

- The daemon's tail code (`live_output.rs`, the 500 ms `ToolOutput` timer, the `live` watch channel): phase 03c2.
- Background commands above the prompt: phase 03d.
- `src/ipc.rs`.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-23 01:10 (started)

Task list, in edit order:

1. `elapsed_str(secs)` in `src/cli/status_words.rs`, next to `age_str`, plus `elapsed_str_reads_like_the_status_bar`.
2. `RunningTool::live_line` → `<tool> <elapsed>` (`running_tool.rs`); remove `output_lines`, `first_line` if unused; rewrite the inline tests to `the_running_line_is_the_tool_and_its_elapsed_time` and `a_narrow_running_line_keeps_the_elapsed_time_whole`.
3. `stream_ask.rs`: the `ToolOutput` arm becomes a no-op on screen; drop the `output_lines` plumbing into `draw_spinner_with_lines` (folded into `draw_spinner`) and `render_spinner_region`. `stream_ask_tests.rs`: remove the live-line tests, add `tool_output_frames_change_nothing`.
4. `status_bar.rs` `state_part` uses `elapsed_str`; `the_thinking_time_reads_in_minutes` in `status_bar_tests.rs`.
5. Mutation checks, gates, end-to-end evidence, commit.

### Update — 2026-12-23 02:35 (end-to-end verification)

Each acceptance criterion ran once, from `bash -c '…'`, output redirected to a
file and pasted verbatim.

Criterion 1 — the five named tests exist (`/tmp/e2e1.txt`):

```
criterion-1 exit: 0
```

(no `missing:` lines — every name is present)

Criterion 2 — no `output_lines` left in `src/cli` (`/tmp/e2e2.txt`; grep's
exit 1 is "no matches"):

```
criterion-2 exit: 1
```

Criterion 3 — the live-lines tests are gone from `stream_ask_tests.rs`
(`/tmp/e2e3.txt`; the count is `0`, grep's exit 1 is "no matches"):

```
0
criterion-3 exit: 1
```

The five named tests, each run individually (`/tmp/named1..5.txt`):

```
test cli::status_bar::words::tests::elapsed_str_reads_like_the_status_bar ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5000 filtered out; finished in 0.00s

test cli::commands::stream::ask::running_tool::tests::the_running_line_is_the_tool_and_its_elapsed_time ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5000 filtered out; finished in 0.00s

test cli::commands::stream::ask::running_tool::tests::a_narrow_running_line_keeps_the_elapsed_time_whole ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5000 filtered out; finished in 0.00s

test cli::commands::stream::ask::stream_ask_tests::tool_output_frames_change_nothing ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5000 filtered out; finished in 0.01s

test cli::status_bar::tests::the_thinking_time_reads_in_minutes ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5000 filtered out; finished in 0.00s
```

The four gates (`/tmp/gates.txt`): `cargo test` — every suite `test result:
ok.` (4991 lib tests, 0 failed); `cargo fmt --all -- --check` exit 0; `cargo
build` exit 0; `cargo clippy --all-targets --all-features -- -D warnings`
exit 0.

Mutation check 1 — `elapsed_str`'s minute seconds unpadded (`{}` for `{:02}`),
file restored from the copy afterwards (`/tmp/mut1.txt`):

```
thread 'cli::status_bar::words::tests::elapsed_str_reads_like_the_status_bar' (761081) panicked at src/cli/status_words.rs:298:13:
assertion `left == right` failed: 60s
  left: "1m0s"
 right: "1m00s"
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5000 filtered out; finished in 0.00s
RESTORED
```

Mutation check 2 — the `ToolOutput` arm commits the frame's lines as a panel,
file restored afterwards (`/tmp/mut2.txt`):

```
thread 'cli::commands::stream::ask::stream_ask_tests::tool_output_frames_change_nothing' (761437) panicked at src/cli/commands/stream_ask_tests.rs:751:5:
assertion `left == right` failed: ["╭─ output ───…╮", "  compiling", "  linking", "╰───╯", …, "  left: 1", " right: 0"]
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5000 filtered out; finished in 0.01s
RESTORED
```


