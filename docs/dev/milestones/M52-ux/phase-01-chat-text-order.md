# Phase 01 — chat-text-order: the agent's text is on screen before the tool call it introduces

**Milestone:** M52 — UX and quality of life
**Status:** done
**Drafted:** 2026-12-20
**Depends on:** none
**Estimated diff:** about +300 lines, more than half of them tests.
**Tags:** language=rust, kind=bugfix, size=m

## Goal

In chat, the last line of the agent's text appears at the end of the turn, after the output of the command it introduces. Fix it: all text the model sent before a frame is on screen before anything that frame draws, and text from two model calls never joins on one line.

## The bug

The model writes "Let me check the disk." and then calls a tool. It almost never ends that text with a newline: in 17 real chat logs, 0 of 2,669 such messages did. `MarkdownRenderer::feed_to_lines` renders only on a newline and holds the rest. `handle_stream_frame` (`src/cli/commands/stream_ask.rs`) flushes the held text only on `Response::Ok`, the end of the turn. Every panel and prompt in between is drawn first. The next model call's text then joins the held line: "Let me check the disk.The disk is fine."

## Statement of work

1. **Client: flush before anything draws.** Split `handle_stream_frame` so its logic can be tested:
   - A new `apply_frame<B: ratatui::backend::Backend>` takes `&mut RatatuiRenderer<B>` and handles every frame. It returns what the loop does next: continue, end the turn, or open a prompt (carrying the `ApprovalPrompt` / `CredentialPrompt` frame back to the caller).
   - `handle_stream_frame` keeps its signature. It calls `status.frame(&msg)`, then `apply_frame`, and opens the prompt itself with `handle_tool_or_cred_prompt` when asked to. `handle_tool_or_cred_prompt` is unchanged.
   - A new `flush_held_text<B>(md, renderer, width)` commits what `md.flush_to_lines` returns, and nothing when that is empty. `apply_frame` calls it before it draws anything for `Ok`, `Error`, `SystemMsg`, `ToolStarted`, `ToolFinished`, `ToolResult`, `ApprovalPrompt` and `CredentialPrompt`. `ToolStarted` draws nothing itself yet, but the text must show while the tool runs.
   - It does **not** flush for `KeepAlive`, `Token`, `SessionInfo`, `UsageUpdate` or an ignored frame. Those arrive while the model is mid-line, and a flush would cut the line in two.
2. **Client: flush when the turn ends early.** In `ask_with_session_ratatui`, call `flush_held_text` before the `⊘ interrupted` panel, and before returning on `StreamOutcome::Error` and `StreamOutcome::Deadline`.
3. **Daemon: end the line between model calls.** Some tools send the client no frame at all, so the client cannot know that a new model call began. Add `end_text_line(tx, full_response)` to `src/daemon/stream/conversation_helpers.rs`. It sends one `Response::Token("\n")` when `full_response` is not empty and does not end with a newline, and nothing otherwise. Call it:
   - in `handle_chat_done_event`, when there are pending calls, before the tool batch runs;
   - in `run_conversation_loop` (`conversation.rs`), where a stream that closed without `Done` is about to be re-issued.

   The break goes to the client only. `full_response`, the history and the session log keep the model's own text. A failed send in `handle_chat_done_event` is logged at debug and does not end the turn there: the tool batch already detects a client that has gone and saves the history (`end_client_gone`).

## You have 1200 turns (max_turns). Use them efficiently.

**Make the first edit by turn 10:** `end_text_line` and its two calls. Edit order: the daemon part and its two tests → the two test helpers (Fact 1) → `flush_held_text` and `apply_frame` → the three early exits → the client tests. Run `cargo build` after each. Start from the files named here. Read others only when you cannot finish without them, and say in the Update Log which and why.

## Facts (checked at drafting against `33233eef`)

1. **A test cannot build a renderer from `stream_ask.rs` today.** `RatatuiRenderer`'s fields are private and `make_test_renderer` is visible only inside `render_ratatui`. Add two `#[cfg(test)] pub(crate)` helpers on `RatatuiRenderer<TestBackend>` in `src/cli/render_ratatui.rs`: a constructor taking columns and rows (build it as `test_renderer` in `render_ratatui_tests.rs` does), and one returning the committed rows as `Vec<String>`, oldest first, from the `history` ring. `commit`, `commit_styled` and `commit_panel_labeled` all record there, so the order of rows in `history` is the order on screen.
2. **What is already generic.** `commit`, `commit_styled`, `commit_panel`, `commit_panel_labeled` and `draw_spinner` are on `impl<B: Backend> RatatuiRenderer<B>`. `draw_spinner_tick` and `handle_tool_feedback_frame` name `RatatuiRendererStdout` only in their signatures: make them generic. The prompt functions open the transcript viewer and really need the stdout renderer, so leave them alone.
3. **Flushing is safe mid-block.** The code-block state lives in `MarkdownRenderer` fields, not in the held line, and survives `flush_to_lines`.
4. **The daemon test pattern.** `src/daemon/stream/budget_tests.rs` is a child module of `conversation_helpers.rs`. Its `ctx_for`, `read_file_call` and `run_batch` drive a real tool batch with a `Vec<u8>` as the client. Do the same with `handle_chat_done_event`, then parse the bytes as one JSON `Response` per line. `read_file` sends `ToolStarted`, so the frame order is visible. Take `HomeGuard` once per test; it is not reentrant.
5. **Existing tests that stay as they are.** `feed_to_lines_buffers_partial_lines` pins the holding of a partial line, which this phase keeps.
6. **Cap headroom** (800 production lines per file, 150 per function). `stream_ask.rs` has 416 production lines, `render_ratatui.rs` about 640, `conversation.rs` 150, `conversation_helpers.rs` under 714. `run_conversation_loop` is about 130 lines: add one call there, no more. Over a cap → a `tests/hygiene_allowlist.txt` line with its count and a one-line reason; do not squeeze blank lines or comments.
7. **Lint fix.** The post-write hook deletes imports only tests use. Import test-only items inside the test module, or gate them with `#[cfg(test)]`.
8. **Timing.** `cargo build` takes about 40 s; the full suite takes about 4 minutes. Give the full suite a `timeout_secs` of at least 600.

## Closed file list

`src/cli/commands/stream_ask.rs`, `src/cli/commands/stream_ask_tests.rs` (new, for the client tests, declared with `#[path]`; the three existing inline tests stay where they are), `src/cli/render_ratatui.rs`, `src/daemon/stream/conversation.rs`, `src/daemon/stream/conversation_helpers.rs`, `src/daemon/stream/text_line_tests.rs` (new, for the daemon tests, declared as `budget_tests.rs` is), `tests/hygiene_allowlist.txt` (only per Fact 6), and this phase doc.

## Tests (named; none exists today)

Client. Each feeds `apply_frame` a `Token("Let me check.")` first, then reads the committed rows. Use an 80-column renderer.

- `held_text_lands_before_every_frame_that_draws`. For each of `Ok`, `Error`, `SystemMsg`, `ToolStarted`, `ToolFinished` and `ToolResult`, with a fresh renderer: `Let me check.` is committed exactly once, and its row index is lower than the row of what the frame draws (the error text, the message text, the panel). `Ok` and `ToolStarted` draw nothing, so for those check only that the text is there.
- `a_prompt_frame_flushes_then_hands_the_prompt_back`. For `ApprovalPrompt` and `CredentialPrompt`: the text is committed, and `apply_frame` returns the prompt frame with its `id` unchanged.
- `a_keep_alive_does_not_split_a_line`. `KeepAlive`, `UsageUpdate` and `SessionInfo` after the token commit no row. Then `Token(" Done.")` and `Ok` commit one row containing `Let me check. Done.`
- `held_code_keeps_its_block_open`. This one feeds its own text: a `Token` of an opening fence and a newline, then `Token("# one")` with no newline, then `SystemMsg`, then `Token("# two\n")`. Both `# one` and `# two` are committed with their `#` (code), not as headings.
- `the_final_answer_lands_before_a_system_message`. `SystemMsg("name this session?")`, then `Ok`: the answer is above the message and is committed once. This is the auto-name suggestion, which the daemon sends just before `Ok`.

Daemon. Each calls `handle_chat_done_event` with one `read_file` call.

- `text_before_a_tool_call_ends_with_a_line_break`. With the text `Let me check.`, the first frame is `Token("\n")`, it comes before `ToolStarted`, and there is exactly one `Token`. The assistant message pushed to `ctx.messages` is still exactly `Let me check.`
- `text_that_ends_its_line_gets_no_second_break`. With `Let me check.\n`, and with an empty text, no `Token` frame is sent.

## Mutation checks (run each once under `timeout 180`; copy the file first, restore from the copy, and confirm with `cmp`; the named, kept test must FAIL)

1. `apply_frame` no longer flushes for `ToolFinished` and `ToolStarted` → `held_text_lands_before_every_frame_that_draws` fails.
2. `apply_frame` no longer flushes for the prompt frames → `a_prompt_frame_flushes_then_hands_the_prompt_back` fails.
3. `apply_frame` also flushes for `KeepAlive` → `a_keep_alive_does_not_split_a_line` fails.
4. `handle_chat_done_event` calls `end_text_line` after the tool batch → `text_before_a_tool_call_ends_with_a_line_break` fails.
5. `end_text_line` sends the break whatever the text → `text_that_ends_its_line_gets_no_second_break` fails.

**Do not report a mutation as failing unless the kept, named test is what failed. Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order. Make the first edit by turn 10.
2. **Implement** — the three parts of the Statement of work and the seven named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the five mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry, with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1–4 fail today; run each from `bash -c '…'`, once)

1. `for t in held_text_lands_before_every_frame_that_draws a_prompt_frame_flushes_then_hands_the_prompt_back a_keep_alive_does_not_split_a_line held_code_keeps_its_block_open the_final_answer_lands_before_a_system_message text_before_a_tool_call_ends_with_a_line_break text_that_ends_its_line_gets_no_second_break; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `grep -c 'flush_held_text(' src/cli/commands/stream_ask.rs` prints at least `4` (`apply_frame` and the three early exits).
3. `grep -c 'end_text_line(' src/daemon/stream/conversation.rs` prints `1`.
4. `grep -c 'fn apply_frame<' src/cli/commands/stream_ask.rs` prints `1`.
5. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

The three early exits and the re-issue call have no unit test: criteria 2 and 3 hold them. The architect checks the real chat at review, in a throwaway HOME: a `safe` command, an approved command, a tool that sends no frame, and an interrupt.

## Authorizations

- The two test-only helpers in `render_ratatui.rs`.
- A hygiene allowlist line, only per Fact 6.
- No new dependency. No IPC change: `Token` already exists, so `PROTOCOL_VERSION` stays.

## Out of scope

- Showing an auto-approved command, or a tool while it runs (phase 02), and live output (03a, 03b). `ToolStarted` stays parked in `pending_tool`.
- Drawing a partial line while the model is still writing it.
- The ghost turn loop, which has no chat client.
- README, CLAUDE.md and CHANGELOG: the architect does them at the close.

## Update Log

### Update — 2026-12-21 02:50 (started)

Work has begun. Task breakdown, in edit order:

1. Daemon: `end_text_line` in `conversation_helpers.rs` + call in `handle_chat_done_event` (before the tool batch) + call in `run_conversation_loop` (conversation.rs, re-issue path).
2. Daemon tests: `text_line_tests.rs` (child module, `budget_tests.rs` pattern).
3. Test helpers on `RatatuiRenderer<TestBackend>` in `render_ratatui.rs` (Fact 1).
4. Client: `flush_held_text` + `apply_frame` in `stream_ask.rs`; `handle_stream_frame` delegates.
5. Client early exits: `ask_with_session_ratatui` — before `⊘ interrupted`, on `Error`, on `Deadline`.
6. Client tests: `stream_ask_tests.rs` (new, `#[path]` child module).
7. Mutation checks ×5, then DoD, then end-to-end evidence entry.

### Update — 2026-12-21 03:35 (end-to-end verification)

Each acceptance criterion run once from `bash -c '…'`:

1. The seven named tests exist (criterion 1):
```
$ for t in held_text_lands_before_every_frame_that_draws a_prompt_frame_flushes_then_hands_the_prompt_back a_keep_alive_does_not_split_a_line held_code_keeps_its_block_open the_final_answer_lands_before_a_system_message text_before_a_tool_call_ends_with_a_line_break text_that_ends_its_line_gets_no_second_break; do grep -rqE "fn $t\b" src || echo "missing: $t"; done; echo "exit=$?"
exit=0
```
(no `missing:` lines printed)
2. `flush_held_text(` call count in `stream_ask.rs` (criterion 2): `9` (≥ 4 — `apply_frame`'s flushes plus the three early exits).
3. `end_text_line(` in `conversation.rs` (criterion 3): `1`.
4. `fn apply_frame<` in `stream_ask.rs` (criterion 4): `1`.
5. Preservation (criterion 5):
```
$ cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'
0
```
Full suite: `test result: ok. 4820 passed; 0 failed; 10 ignored`.

Mutation checks — each applied once, the kept, named test run at that step,
then the file restored from a copy (`cmp`-confirmed):

1. `apply_frame` stops flushing for `ToolFinished` and `ToolStarted` →
```
test cli::commands::stream::ask::stream_ask_tests::held_text_lands_before_every_frame_that_draws ... FAILED
test result: FAILED. 0 passed; 1 failed
```
2. `apply_frame` stops flushing for the prompt frames →
```
test cli::commands::stream::ask::stream_ask_tests::a_prompt_frame_flushes_then_hands_the_prompt_back ... FAILED
test result: FAILED. 0 passed; 1 failed
```
3. `apply_frame` also flushes for `KeepAlive` →
```
test cli::commands::stream::ask::stream_ask_tests::a_keep_alive_does_not_split_a_line ... FAILED
test result: FAILED. 0 passed; 1 failed
```
4. `handle_chat_done_event` calls `end_text_line` after the tool batch →
```
test daemon::stream::conversation::helpers::text_line_tests::text_before_a_tool_call_ends_with_a_line_break ... FAILED
test result: FAILED. 0 passed; 1 failed
```
5. `end_text_line` sends the break whatever the text →
```
test daemon::stream::conversation::helpers::text_line_tests::text_that_ends_its_line_gets_no_second_break ... FAILED
test result: FAILED. 0 passed; 1 failed
```

Command gates: `cargo fmt --all -- --check` clean; `cargo build` zero warnings;
`cargo clippy --all-targets --all-features -- -D warnings` passes; `cargo test`
passes (4820 + 0 failed).

### Update — 2026-12-21 03:31 (complete, server-authored)

**Summary:** Phase 01 (chat-text-order) is implemented and committed as `9ee67dd9`; the phase doc's status remains `in-progress` with the started and end-to-end-verification Update Log entries in place, ready for the server's completion tail.

- **Client:** `handle_stream_frame` now delegates to a generic `apply_frame<B: Backend>` (returns `FrameOutcome::Continue/EndTurn/OpenPrompt(Box<Response>)`; the caller opens prompts via the unchanged `handle_tool_or_cred_prompt`), and a new `flush_held_text` commits `md.flush_to_lines` output before `Ok`, `Error`, `SystemMsg`, `ToolStarted`, `ToolFinished`, `ToolResult`, `ApprovalPrompt`, `CredentialPrompt`, and before the `⊘ interrupted` panel, `StreamOutcome::Error`, and `StreamOutcome::Deadline` — never for `KeepAlive`/`Token`/`SessionInfo`/`UsageUpdate`. `draw_spinner_tick` and `handle_tool_feedback_frame` were made generic per Fact 2.
- **Daemon:** `end_text_line` in `conversation_helpers.rs` sends one `Token("\n")` when the response is non-empty and doesn't end a line; called in `handle_chat_done_event` before the tool batch (failure logged at debug) and in `run_conversation_loop` before a channel-closed re-issue. History and session log keep the model's own text.
- **Tests:** two `#[cfg(test)] pub(crate)` helpers in `render_ratatui.rs` (`test_support::renderer`/`committed_rows`); six client tests in new `stream_ask_tests.rs` and two daemon tests in new `text_line_tests.rs` (budget_tests pattern, real `handle_chat_done_event` with a `Vec<u8>` client). All five mutation checks performed with the named kept test failing each time; full gates pass (`fmt`, `build` zero warnings, `clippy -D warnings`, `cargo test` 4820 passed / 0 failed, all 5 acceptance criteria quoted in the Update Log).

**Notes for review**

- Adaptation: `FrameOutcome::OpenPrompt` carries a `Box<Response>` (clippy large-variant-diff fix) and `apply_frame` carries `#[allow(clippy::too_many_arguments)]` to match the existing style on `handle_stream_frame`; the prompt frame is returned with its id unchanged, as specified.
- `ToolStarted` commits no row itself (parked in `pending_tool` per phase 02), so its ordering assertion lives in `ok_and_tool_started_draw_nothing_but_the_text_shows` rather than the "draws" test — matching the spec's "for those check only that the text is there."
- While fixing a broken `cargo test` run I found `alert_panel` in `render_ratatui.rs` had been left mid-edit from an earlier failed patch (colors dropped, two layout tests failing); I restored its original styled body — that restoration is included in the commit.
- File sizes stay under the Fact 6 caps (largest: `conversation_helpers.rs` 738 incl. tests); no hygiene allowlist line needed. The one code path with no unit test — the `run_conversation_loop` re-issue call — is held by acceptance criterion 3.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.23.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 15.90s


LINT
    Checking daemoneye v2.23.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 21.34s


TEST
ropped ... ok
test a_call_past_its_timeout_is_cancelled_on_the_server ... ok
test a_cancel_signal_cancels_the_call ... ok
test a_run_cancel_cancels_an_in_flight_mcp_call ... ok
test the_server_sees_only_the_allowed_environment ... ok
test roots_list_answers_from_config ... ok
test close_leaves_no_process ... ok
test a_server_that_exits_at_once_is_a_connect_error ... ok
test an_unreachable_http_server_is_a_connect_error ... ok
test http_connects_lists_and_calls ... ok
test http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_sends_the_static_headers ... ok
test http_a_bad_or_reserved_header_is_refused_by_name ... ok
test http_an_authorization_header_is_refused_by_name ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
test http_a_call_past_its_timeout_is_timed_out ... ok
test supervisor_connects_every_enabled_server ... ok
test supervisor_catalog_lists_a_connected_servers_tools ... ok
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 2 tests
test a_resize_reaches_the_vm ... ignored
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.89s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-18fc87e51bdb2e18)
kill: (117607): No such process
kill: (-118280): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-cff0f9e5260f922c)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-48c1a192096e7df7)
     Running tests/config_cli.rs (target/debug/deps/config_cli-095a92576ad26f65)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-03e20ff8c05bea01)
     Running tests/hygiene.rs (target/debug/deps/hygiene-a03404aa81ef5dc8)
     Running tests/integration.rs (target/debug/deps/integration-25fdf8b314e603b8)
     Running tests/isolation.rs (target/debug/deps/isolation-bdf61a054ebc6edb)
     Running tests/layering.rs (target/debug/deps/layering-bfceaff733606642)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-cb877fd054c8d19e)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-8fc12a3552b72f82)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-d1cb637b23d6cd97)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-7380c873c13ca188)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-533b2745b95735d8)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-d250f94a95f2e5b2)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M52-ux/README.md` — +1 -1
- `docs/dev/milestones/M52-ux/phase-01-chat-text-order.md` — +66 -1
- `src/cli/commands/stream_ask.rs` — +117 -38
- `src/cli/commands/stream_ask_tests.rs` — +283 -0
- `src/cli/render_ratatui.rs` — +49 -0
- `src/daemon/stream/conversation.rs` — +1 -0
- `src/daemon/stream/conversation_helpers.rs` — +24 -0
- `src/daemon/stream/text_line_tests.rs` — +152 -0

**Commit:** 9ee67dd9981773aa3b4aab2af00915d09cfe5446

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-20

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash (180 turns)
- **Gates (independent re-run):** fmt, build (0 warnings), clippy and the full suite pass (4820 lib tests, 0 failed).
- **Live check:** the same scripted model ran against the installed 2.23.0 and this build, in a throwaway HOME. 2.23.0 showed the bug in every case: "Let me check the disk.The disk is fine." below the command's output, no text above the approval panel, and the interrupted turn's text lost. This build shows the text above the output, the `read_file` panel, the approval panel and `⊘ interrupted`, and keeps the two texts on separate lines after a tool that sends no frame. The timeout, connection-error and re-issue paths were read in the diff, not driven live.
- **Scope deviations:** a failed terminal write in `Token` and `flush_held_text` now prints to stderr instead of being ignored; `KeepAlive`'s spinner stays in `handle_stream_frame`; one extra test. All accepted.
- **Nits (not filed):** `held_code_keeps_its_block_open` carries an unused-looking `code_rows` filter, and `text_line_tests.rs` sets a `scripts` approval its `read_file` call does not need.
- **Calibration:** none
