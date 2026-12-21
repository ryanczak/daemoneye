# Phase 03b: live-output-client

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** phase-03a (done)
**Estimated diff:** ~250 lines with tests
**Tags:** language=rust, kind=feature, size=s

## Goal

While a command runs, the chat shows its last lines under the running tool. The result takes their place when it comes.

## The problem

The daemon sends `Response::ToolOutput { tool_call_id, lines }` at most twice a second (03a): at most 5 lines, masked, cut to 400 characters. `apply_frame` in `src/cli/commands/stream_ask.rs` drops it through its `_` arm.

The live region has six rows and cannot grow: a spinner row, the input box (a rule, two text rows, a rule) and the status bar. While a turn runs, the box only holds what the user types ahead, which is mostly nothing.

## Design

While the running tool has live lines **and nothing is typed ahead**, the four rows of the input box show the last four lines instead. As soon as the user types, the box is back with the text; when the text is gone, the lines are back. The spinner row and the status bar stay where they are.

```
(◉) run_terminal_command cargo test · 12s
  test memory::a ... ok
  test memory::b ... ok
  test memory::c ... ok
  test memory::d ... ok
<status bar>
```

## Statement of work

1. **Keep the lines.** `RunningTool` (`src/cli/commands/running_tool.rs`) holds the call's live lines. `apply_frame` puts a `ToolOutput`'s lines there when its id is the running call's, and ignores it otherwise. The `ToolResult` of that call empties them. The frame commits nothing: neither to the scrollback nor to the transcript.
2. **Draw them.** A drawing method beside `draw_spinner` in `src/cli/render_ratatui_draw.rs` takes the lines too, and `draw_spinner_tick` uses it. `draw_spinner` keeps its signature; share the code. `render_spinner_region` in `src/cli/render_ratatui.rs` is where the box is drawn.
   - The newest line is last. Fewer than four lines start at the top; the other rows are blank.
   - Two spaces, then the line in `Color::Gray`, cut to the width with `truncate_with_ellipsis`. No `│`: a copy from the terminal must not hold one.
   - A tab becomes spaces up to the next multiple of 8 (columns, counted from the line's start). ratatui draws a tab as nothing.
   - A region too low for the spinner row (`split_spinner_row`) shows the box as today.
3. **Two leftovers from 02b.**
   - A command the user approved shows in the spinner row as `"cargo test"`, in quotes and cut at 40 characters, because the row falls back to the summary. On an `ApprovalPrompt` for the running call, `apply_frame` takes the frame's `lines` as `ToolApproved` does. The call is still not drawn twice: `asked` stays what prevents it.
   - `prompt_approval_ratatui` in `src/cli/commands/stream_prompts_approval.rs` prints `… approved for this session this session` when the offer is `this session`. Make the sentence a small pure function: `this session` once for that offer, `<gate> approved for <scope> this session` for a scope.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: the approval sentence with its test. Edit order: 3, 1, 2. Read a file when its step starts, not before.

## Facts

1. The 80 ms tick draws (`draw_spinner_tick`). `apply_frame` only has to keep the lines.
2. `RunningTool.lines` are the approval's body lines. The live lines need a field of their own.
3. The `ToolFinished` that follows a `ToolResult` ends the running tool. Between the two, the box must be back.
4. A prompt panel draws over the whole live region; nothing to do there. After the answer, the tick shows the lines again.
5. `src/cli/commands/stream_ask_tests.rs` has the harness: `renderer`, `Harness::frame`, `started`, `result`, `finished`, `approval_prompt`. `live_rows` finds the region by the box's top rule, which is not drawn while live lines show: add a helper to `test_support` in `src/cli/render_ratatui.rs` that returns the last six rows of the drawn viewport.
6. ratatui hides the cursor when a frame sets none. That is right while the lines show.
7. The colour labels in the lines (`[ERROR: …]`, `[OK: …]`) are the ones the final output has. Leave them.
8. Lines of production code, of 800: `render_ratatui.rs` about 640, `render_ratatui_draw.rs` 523, `stream_ask.rs` about 550. `stream_ask_tests.rs` has 719 of 2000.
9. The post-write lint hook removes an import only a test uses; put it in the test module.
10. Never change a test's expectation to make it pass.

**Closed file list:** `src/cli/commands/running_tool.rs`, `src/cli/commands/stream_ask.rs`, `src/cli/commands/stream_ask_tests.rs`, `src/cli/commands/stream_prompts_approval.rs`, `src/cli/render_ratatui.rs`, `src/cli/render_ratatui_draw.rs`, `src/cli/render_ratatui_tests.rs`, `README.md` (one bullet of one or two sentences, `**Live output**`, after the `**No infinite spinner**` bullet), this phase doc.

## Tests (names are fixed)

- `a_running_command_shows_its_last_lines` — started, a `ToolOutput` of five lines, a tick: the four newest are on the four rows between the spinner row and the status bar, in order, and the spinner row still names the command. A second `ToolOutput` replaces them. With two lines, the other rows are blank.
- `typing_ahead_brings_the_input_box_back` — the same with typed text: the box with its text, no live line; with the text gone, the lines.
- `the_result_takes_the_place_of_the_live_lines` — after the `ToolResult` and before the `ToolFinished`: a tick shows the box; the committed rows hold the output once; no live line was committed or is in the transcript.
- `live_lines_of_another_call_are_not_shown`.
- `live_lines_after_an_answered_prompt` — started, `ApprovalPrompt`, answered, `ToolOutput`: the lines show, and the command's panel is not committed a second time.
- `live_lines_fit_every_width` — widths 20 to 120 with a long line, a wide character at the cut and a tab: no row passes the width, and the tab is spaces.
- `an_approved_command_is_shown_as_typed` — after an `ApprovalPrompt` with a 60 character command, the spinner row holds it whole and without quotes.
- `a_session_approval_says_this_session_once` — both offers.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore from the copy, and confirm with `cmp`; the named test must FAIL)

1. The `ToolResult` does not empty the lines → `the_result_takes_the_place_of_the_live_lines`.
2. The lines are drawn although text is typed → `typing_ahead_brings_the_input_box_back`.
3. The first four lines are drawn, not the last → `a_running_command_shows_its_last_lines`.

**Do not report a mutation as failing unless the named test is what failed. Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the three parts of the Statement of work and the eight named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the three mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1 and 2 fail today; run each from `bash -c '…'`, once)

1. `for t in a_running_command_shows_its_last_lines typing_ahead_brings_the_input_box_back the_result_takes_the_place_of_the_live_lines live_lines_of_another_call_are_not_shown live_lines_after_an_answered_prompt live_lines_fit_every_width an_approved_command_is_shown_as_typed a_session_approval_says_this_session_once; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `grep -c 'Response::ToolOutput' src/cli/commands/stream_ask.rs` prints at least `1`.
3. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

The reviewer runs a real chat in a throwaway HOME: a long plain command, a progress bar, a sudo command, and typing ahead while one runs.

## Authorizations

- None. No new dependency, no protocol change, no change under `src/daemon`.

## Out of scope

- A taller live region.
- Live lines in `daemoneye ask`, and for background commands.
- What the daemon sends.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-21 08:28

**Started.** Task breakdown (edit order):

1. Leftover 3b: `approval_sentence` pure function in `stream_prompts_approval.rs` + `a_session_approval_says_this_session_once` (both offers).
2. Leftover 3a + step 1: `ToolApproved`-style lines capture on `ApprovalPrompt` in `apply_frame`; spinner row shows `"command"` quoted, cut at 40; `an_approved_command_is_shown_as_typed`.
3. Step 1: `RunningTool` gains a live-lines field; `apply_frame` stores `ToolOutput` lines for the running call (ignored otherwise), `ToolResult` empties them.
4. Step 2: drawing — shared method beside `draw_spinner` in `render_ratatui_draw.rs`, used by `draw_spinner_tick`; `render_spinner_region` swaps box for last four lines when nothing typed ahead; tab expansion to next multiple of 8, gray, two-space indent, `truncate_with_ellipsis`.
5. Tests in `stream_ask_tests.rs` + `test_support` helper (last six rows of viewport) in `render_ratatui.rs`.
6. Mutation checks 1–3, DoD commands, end-to-end evidence entry.

### Update — 2026-12-21 10:31 (end-to-end verification)

Run from `bash -c '…'`, once per criterion, on the final tree.

**Criterion 1** — all eight named tests exist:

```
$ bash -c 'for t in a_running_command_shows_its_last_lines typing_ahead_brings_the_input_box_back the_result_takes_the_place_of_the_live_lines live_lines_of_another_call_are_not_shown live_lines_after_an_answered_prompt live_lines_fit_every_width an_approved_command_is_shown_as_typed a_session_approval_says_this_session_once; do grep -rqE "fn $t\b" src || echo "missing: $t"; done'
(no output; exit 0)
```

**Criterion 2** — `apply_frame` sees the frame:

```
$ bash -c "grep -c 'Response::ToolOutput' src/cli/commands/stream_ask.rs"
2
```

**Criterion 3** (preservation) — no failing result line anywhere:

```
$ bash -c "cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'"
0
```

Each named test, one at a time (`cargo test --lib <name>`), all `ok`:

```
a_running_command_shows_its_last_lines: test result: ok. 1 passed; 0 failed; ...
typing_ahead_brings_the_input_box_back: test result: ok. 1 passed; 0 failed; ...
the_result_takes_the_place_of_the_live_lines: test result: ok. 1 passed; 0 failed; ...
live_lines_of_another_call_are_not_shown: test result: ok. 1 passed; 0 failed; ...
live_lines_after_an_answered_prompt: test result: ok. 1 passed; 0 failed; ...
live_lines_fit_every_width: test result: ok. 1 passed; 0 failed; ...
an_approved_command_is_shown_as_typed: test result: ok. 1 passed; 0 failed; ...
a_session_approval_says_this_session_once: test result: ok. 1 passed; 0 failed; ...
```

**Mutation checks** (file copied, mutated, test failed, restored, `cmp` identical):

1. The `ToolResult` does not empty the lines (`tool.output_lines.clear()` removed
   from `stream_ask.rs`) → `the_result_takes_the_place_of_the_live_lines` FAILED:
   `test result: FAILED. 0 passed; 1 failed; ... "the lines are gone: ... '  test a ... ok' still in the live region"`.
2. The lines are drawn although text is typed (the `typeahead_text.is_empty()`
   guard dropped in `render_ratatui_draw.rs`) →
   `typing_ahead_brings_the_input_box_back` FAILED:
   `test result: FAILED. 0 passed; 1 failed; ... "the box holds the typed text" (the live lines were drawn instead)`.
3. The first four lines are drawn, not the last (the `.rev()` pair dropped in
   `render_ratatui.rs`) → `a_running_command_shows_its_last_lines` FAILED:
   `test result: FAILED. 0 passed; 1 failed; ... left: ["a", "b", "c", "d"], right: ["b", "c", "d", "e"]`.

**DoD commands** (final tree): `cargo fmt --all -- --check` clean;
`cargo build` zero warnings; `cargo clippy --all-targets --all-features -- -D
warnings` clean; `cargo test` — every `test result:` line `ok.`,
preservation check 0.
