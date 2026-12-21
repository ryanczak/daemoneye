# Phase 02b — tool-visibility: the chat shows what is running, and what was approved without asking

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Drafted:** 2026-12-20
**Depends on:** phase 02a
**Estimated diff:** about +450 / -60 lines, more than half of them tests.
**Tags:** language=rust, kind=feature, size=m

## Goal

In chat, every tool call is visible while it runs and named once it has run. The spinner row names the running tool and its elapsed time. Its panel lands above its output, and says so when nobody was asked. A call the user approved in the approval panel is not drawn a second time.

## Today

Since phase 02a the daemon sends, for every call and all with the same `id`: `ToolStarted { tool, summary }`, then `ToolApproved { source, where_label, lines }` when the gate allowed it without asking or `ApprovalPrompt` when it asked, then perhaps `ToolResult` (a command's output), then `ToolFinished { ok, elapsed_ms }`. The client (`src/cli/commands/stream_ask.rs`) parks `ToolStarted` in `pending_tool` and draws nothing until `ToolFinished`. It ignores `ToolApproved`. So a five-minute `watch_shell` shows only "scrying...", a command's name lands **below** its output, and an approved call is drawn twice.

## Statement of work

Replace `pending_tool: Option<(String, Vec<String>)>` with `running: Option<RunningTool>`, a small struct in a new file `src/cli/commands/running_tool.rs` (declare it with `#[path]` in `stream_ask.rs`, as `stream.rs` declares `ask`). It holds the call's id, tool, summary, the approval facts, when it started, whether the user was asked, and whether its panel is already drawn. `apply_frame` drives it:

1. **`ToolStarted`** sets it. Nothing is committed (the held text is still flushed first).
2. **`ToolApproved`** with the same id stores the source, the where-label and the lines. Nothing is committed.
3. **`ApprovalPrompt`** with the same id marks the call as asked, and restarts its clock once the user has answered, so the elapsed time is the tool's and not the user's.
4. **The panel** is committed once, before anything else the call draws: on `ToolResult`, on `CredentialPrompt`, on `ToolFinished`, or when the turn ends or is interrupted. Never for a call the user was asked about.
   - Title: the where-label when there is one, else the tool name.
   - Body: the approval's lines when there are any, else `▸ <summary>`; with no summary, `▸ <tool>`.
   - Bottom label: `auto-approved: <source>` when the gate allowed it; the time and the tick or cross (`tool_runtime_label`) when it is committed on `ToolFinished`; both joined with ` · ` when both are known.
   - The same panel goes to the transcript as a `Block::ToolPanel`, before the call's `Block::Output`.
5. **`ToolFinished`** with the same id commits the panel if it is not drawn yet, then clears `running`. With another id it draws nothing and leaves `running` alone. With no running tool it keeps today's bare `result` panel.
6. **The live region.** While a tool runs, the spinner row (`draw_spinner_tick`, from both the tick and `KeepAlive`) shows the tool instead of the verb: `<tool> <subject> · 12s`, where the subject is the first approval line or the summary. It is cut to the row by display width with `…`, and the elapsed time is never the part that is cut. Ages read as `crate::shell::status::format_age` writes them. With no tool running the row is as today.
7. **Leaving the turn early.** The interrupt, connection-error and deadline exits commit the panel of a running tool after the held text and before what they draw. The leftover `pending_tool` code after the loop goes through the same function.

## You have 1200 turns (max_turns). Use them efficiently.

**Make the first edit by turn 10:** the new file with `RunningTool` and its pure panel and live-line functions. Edit order: `running_tool.rs` with its tests → `apply_frame` and `handle_tool_feedback_frame` → `draw_spinner_tick` → the early exits → the client tests. Run `cargo build --tests` after each. Start from the files named here. Read others only when you cannot finish without them, and say in the Update Log which and why.

## Facts (checked at drafting against 02a's close)

1. **The test harness exists.** `src/cli/commands/stream_ask_tests.rs` drives `apply_frame` over a test renderer, and `committed_rows` (`render_ratatui::test_support`) gives the rows in screen order. `src/cli/render_ratatui_tests.rs` shows how to read the live region from the backend's buffer (`spinner_draws_the_typeahead_in_the_input_box`); from `stream_ask_tests.rs` you may add one more `#[cfg(test)]` helper to `test_support` that returns the live region's rows.
2. **`draw_spinner` takes the text as its `verb` argument** and appends `dot_count` dots. Pass 0 dots with a running tool. Its signature stays; many tests call it.
3. **The clock.** Keep an `Instant` in `RunningTool` and pass `now` into the pure functions, so tests need no sleeping.
4. **Existing tests.** The phase 01 tests use `pending_tool` in their `Harness`; move the field to the new type and keep their assertions. `held_text_lands_before_every_frame_that_draws` feeds `ToolFinished` with no start: that is the "no running tool" case.
5. **An older daemon** sends `ToolStarted` only for some calls and no `ToolApproved`. A `ToolResult` with no running tool draws just the output panel, as today.
6. **Width.** Use `unicode-width` for measuring and cutting, as `truncate_with_ellipsis` and `take_width` in `render_ratatui.rs` do; make one of them `pub(crate)` rather than writing a third. The only approval frames are `ApprovalPrompt` and `CredentialPrompt`; `handle_tool_or_cred_prompt` answers both, after `apply_frame` returns `OpenPrompt`.
7. **Cap headroom** (800 production lines per file, 150 per function). `stream_ask.rs` has about 490 production lines. Its `ask_with_session_ratatui` is about 135 lines: add calls there, not logic. Over a cap → a `tests/hygiene_allowlist.txt` line with its count and a one-line reason; do not squeeze blank lines or comments.
8. **Lint fix.** The post-write hook deletes imports only tests use. Import test-only items inside the test module.
9. **Timing.** `cargo build` takes about 40 s; the full suite about 4 minutes. Give the full suite a `timeout_secs` of at least 600.

## Closed file list

`src/cli/commands/running_tool.rs` (new), `src/cli/commands/stream_ask.rs`, `src/cli/commands/stream_ask_tests.rs`, `src/cli/render_ratatui.rs` (the visibility change and the test helper), `tests/hygiene_allowlist.txt` (only per Fact 7), and this phase doc.

## Tests (named; none exists today)

- `a_running_tool_shows_in_the_live_region`. After `ToolStarted` (`watch_shell`, `s3 60s`), one spinner tick 75 s later: the live region holds `watch_shell`, `s3 60s` and the age. After `ToolFinished` the next tick shows a verb and no `watch_shell`.
- `an_auto_approved_command_shows_above_its_output`. `Token("Let me check.")`, `ToolStarted`, `ToolApproved` (`safe`, `matt@pinky:s0`, `df -h`), `ToolResult`, `ToolFinished`: the rows hold, in this order and each once, the text, `matt@pinky:s0`, `df -h`, `auto-approved: safe`, the output. The transcript holds the assistant text, one `ToolPanel`, one `Output`, in that order.
- `a_prompted_call_is_not_drawn_twice`. `ToolStarted`, `ApprovalPrompt` with the same id, `ToolResult`, `ToolFinished`: `apply_frame` commits the output panel and no panel naming the tool. The same without a `ToolResult` commits nothing.
- `a_quiet_tool_gets_one_panel_with_its_time`. `read_file` started and finished: one panel, with the path and `✓ 0.0s`. With a `ToolApproved` of source `config` the label holds both parts. With `ok: false` it holds the cross.
- `a_credential_prompt_shows_the_command_first`. An auto-approved `sudo` command, then `CredentialPrompt`: the panel is committed before the prompt is handed back, and not again on `ToolFinished`.
- `an_interrupt_shows_the_running_tool`. The function the early exits call, with a held text and a running tool: the text, then the tool's panel. With an asked call, only the text.
- `the_running_line_fits_every_width`. For widths 20, 40, 80 and 200, a 300-character command and one with wide (CJK) characters: the line's display width never passes the width, and the age is always whole.
- `a_finish_for_another_call_leaves_the_running_tool`. `ToolStarted` id `a`, `ToolFinished` id `b`: nothing is committed and `a` is still running.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore from the copy, and confirm with `cmp`; the named, kept test must FAIL)

1. `ToolResult` no longer commits the running tool's panel first → `an_auto_approved_command_shows_above_its_output` fails.
2. `ApprovalPrompt` no longer marks the call as asked → `a_prompted_call_is_not_drawn_twice` fails.
3. The live line is cut at the end, age included → `the_running_line_fits_every_width` fails.
4. `ToolFinished` ignores the id → `a_finish_for_another_call_leaves_the_running_tool` fails.
5. The panel's `auto-approved` label is dropped → `an_auto_approved_command_shows_above_its_output` fails.

**Do not report a mutation as failing unless the kept, named test is what failed. Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the seven parts of the Statement of work and the eight named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the five mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry, with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1–3 fail today; run each from `bash -c '…'`, once)

1. `for t in a_running_tool_shows_in_the_live_region an_auto_approved_command_shows_above_its_output a_prompted_call_is_not_drawn_twice a_quiet_tool_gets_one_panel_with_its_time a_credential_prompt_shows_the_command_first an_interrupt_shows_the_running_tool the_running_line_fits_every_width a_finish_for_another_call_leaves_the_running_tool; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `grep -rn 'pending_tool' src/cli` prints nothing.
3. `grep -c 'ToolApproved' src/cli/commands/stream_ask.rs` prints at least `1`.
4. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

The reviewer runs the real chat in a throwaway HOME: a `safe` command, a granted one, an approved one, `read_file`, a long `watch_shell`, and an interrupt during a tool.

## Authorizations

- The new file, and the `pub(crate)` change in `render_ratatui.rs`.
- A hygiene allowlist line, only per Fact 7. No new dependency. No daemon or IPC change.

## Out of scope

- The command's live output under the running line (03a, 03b).
- Showing the diff of an auto-approved edit.
- `daemoneye ask --raw`, which prints text only.
- `README.md` § "Tool call history", which describes the old line: the architect updates it.

## Update Log

### Update — 2026-12-20 21:56 (started)

Work on tool-visibility has begun: status flipped to `in-progress`.

**Task breakdown (edit order):**
1. `src/cli/commands/running_tool.rs` — `RunningTool` struct plus its pure
   panel and live-line functions, with unit tests.
2. `stream_ask.rs` — `apply_frame` and `handle_tool_feedback_frame` drive
   `RunningTool`; `ToolApproved` stored; the panel committed once before the
   call's output; `ApprovalPrompt` marks the call asked.
3. `render_ratatui.rs` — make `take_width`/`truncate_with_ellipsis`
   `pub(crate)`; the spinner row shows the running tool; a test helper for
   the live region's rows.
4. The early exits (interrupt / connection-error / deadline) commit the
   running tool's panel through the same function; the leftover
   `pending_tool` code after the loop goes through it too.
5. The eight named tests in `stream_ask_tests.rs`; harness moves to
   `RunningTool`.
6. Mutation checks, DoD gates, end-to-end evidence.

### Update — 2026-12-21 05:51 (end-to-end verification)

**Acceptance criteria, each run once from `bash -c`:**

1. The eight named tests all exist:
```
$ for t in a_running_tool_shows_in_the_live_region an_auto_approved_command_shows_above_its_output a_prompted_call_is_not_drawn_twice a_quiet_tool_gets_one_panel_with_its_time a_credential_prompt_shows_the_command_first an_interrupt_shows_the_running_tool the_running_line_fits_every_width a_finish_for_another_call_leaves_the_running_tool; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done
(no output)
```
2. `pending_tool` is gone:
```
$ grep -rn 'pending_tool' src/cli
(exit 1, no output)
```
3. `ToolApproved` is handled in `stream_ask.rs`:
```
$ grep -c 'ToolApproved' src/cli/commands/stream_ask.rs
1
```
4. Preservation: `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0`
   (full suite: 5019 passed, 0 failed).

**Mutation checks (each run once; the named test is what failed; each run
ended with the file restored from its copy and `cmp` confirmed identical):**

1. `ToolResult` no longer commits the running tool's panel first →
```
test cli::commands::stream::ask::stream_ask_tests::an_auto_approved_command_shows_above_its_output ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4850 filtered out
```
2. `ApprovalPrompt` no longer marks the call as asked →
```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4850 filtered out
```
   (the failing test: `a_prompted_call_is_not_drawn_twice`)
3. The live line is cut at the end, age included →
```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4850 filtered out
```
   (the failing test: `the_running_line_fits_every_width`)
4. `ToolFinished` ignores the id →
```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4850 filtered out
```
   (the failing test: `a_finish_for_another_call_leaves_the_running_tool`)
5. The panel's `auto-approved` label is dropped →
```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4850 filtered out
```
   (the failing test: `an_auto_approved_command_shows_above_its_output`)

**DoD gates:** `cargo fmt --all -- --check` clean; `cargo build` clean (0
warnings); `cargo clippy --all-targets --all-features -- -D warnings` clean;
`cargo test` 5019 passed / 0 failed.
