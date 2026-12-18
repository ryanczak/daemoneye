# Phase 04b — approval-panel: the chat client's one panel for an ApprovalPrompt

**Milestone:** M51 — One approval gate
**Status:** in-progress
**Drafted:** 2026-12-18
**Depends on:** phase 04a (the frame and the daemon helper)
**Estimated diff:** about +300 lines. Most of it is a new `src/cli/commands/stream_prompts_approval.rs` with its tests; the rest is one match arm and the `[A]`-less options line.
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-18 — drafted (todo).

## Goal

The chat client answers an `ApprovalPrompt` with a real panel instead of phase 04a's placeholder `Deny`. The panel has one layout for every gate:

- a title naming the gate;
- where the call runs;
- the subject lines, or the diff;
- an "always asked" line on a floor prompt;
- the reason `"safe"` asked;
- one answer line: `[Y]es`, then `[A]pprove for <offer>` only when the frame offers a grant, then `[N]o` and the typed redirect.

It returns one `ApprovalAnswer`. Nothing in the daemon sends the frame yet; phases 05a–05e route the tools through it.

## You have 1200 turns (max_turns). Use them efficiently.

Read only the files named in the Facts; widen only if a fact proves wrong, and log why in the Update Log. **Make your first edit by turn 8.** Edit 1 is creating `stream_prompts_approval.rs` with its `#[path]` module line in `stream.rs`.

## Facts (checked at drafting against `74a19ea2`)

1. **The frame** is `crate::ipc::ApprovalPromptFrame` (`src/ipc_types.rs`). Its fields:
   - `id`, `gate`, `tool`, `title`
   - `where_label`, `lines`, `diff`
   - `floor`, `not_safe`, `session_offer`

   The reply is `Request::ApprovalResponse { id, answer }`, and `ApprovalAnswer` is one of `Once`, `Session`, `Deny` or `Redirect { text }`.
2. **Where it arrives.** `handle_stream_frame` (`src/cli/commands/stream_ask.rs`) routes `Response::ApprovalPrompt(_)` into `handle_tool_or_cred_prompt`. That function's `ApprovalPrompt` arm sends `Deny` today; replace that arm's body with a call to the new prompt function and send its answer.
   - Keep the function's `status.blocked` / `prompt_opened` / `reply` bookkeeping as it is.
   - `daemoneye ask` without `--raw` runs the same `ask_with_session_ratatui`, so it gets the panel too. `--raw` (`auto_deny_raw_prompt` in `src/cli/commands/ask.rs`) has nobody to ask and keeps `Deny`: update only its comment, which still says "phase 04b".
3. **The pieces to reuse** are all in `src/cli/commands/stream_prompts.rs`. That file is at its hygiene allowlist count (811), so **add nothing to it**; call its `pub(super)` items from the new module (the siblings `stream_prompts_mcp.rs` and `stream_prompts_sandbox.rs` do the same through `use super::*` and `use super::prompts::…`). The pieces:
   - `prompt_tool_call_ratatui` is the analogue. It commits the body with `renderer.commit_panel(where, body, false)`, then reads with `read_approval_input_panel(renderer, stdin, title, session_label, status, deadline)`. That call draws `draw_approval_panel`, and its deadline is `CLIENT_APPROVAL_TIMEOUT`.
   - `parse_approval_response(input) -> (approved, is_session, user_message)` reads the typed answer: `y`/`yes`, `a`, `n`/`no`/empty, or any other text as a redirect. If `read_approval_input_panel` is not visible from the new module, widen its visibility to `pub(super)`. That is the one line you may change in `stream_prompts.rs`.
4. **The options line**: `approval_options_line(session_label, red, yellow)` in `src/cli/render_ratatui.rs` always shows `[A]pprove for <label>`.
   - Make an **empty** label drop the `[A]` span and its separator, so the line reads `[Y]es  [N]o  or type to redirect`.
   - Every existing caller passes a non-empty label, so their panels stay byte-identical.
   - `draw_approval_panel`'s short-terminal fallback text (`"Approve? [Y]es [A]pprove [N]o › "`) does the same: no `[A]pprove` when the label is empty.
5. **Diff text.** `frame.diff` is ready-made unified diff text. Commit it under the body, one line at a time, indented like the body.
   - If `crate::cli::diff` already has a function that colours ready unified text, use it.
   - Otherwise plain lines are fine. Do not add code to `diff.rs`.
6. **Hygiene.** `render_ratatui.rs` is 639 lines and `stream_ask.rs` 826 lines in total, neither on the allowlist. Keep each file's production lines at 800 or under; if one goes over, add an allowlist line with the reason. The new file is small.
7. **The lint-fix hook** deletes imports only tests use. Import test-only items inside the test module.

## What to build

In `src/cli/commands/stream_prompts_approval.rs` (`#[path = "stream_prompts_approval.rs"] mod prompts_approval;` in `stream.rs`, beside the siblings):

- **`pub(super) fn approval_panel_body(frame: &ApprovalPromptFrame) -> String**` (pure). It builds:
  - the title line;
  - each of `lines`;
  - when `floor`, a line saying the gate is always asked, which names `[approvals]`;
  - when `not_safe` is set, a line `not auto-approved: <reason>`;
  - then the diff lines when `diff` is set.
- **`pub(super) fn approval_answer(input: Option<&str>, frame: &ApprovalPromptFrame) -> ApprovalAnswer`** (pure). It maps the typed answer:
  - `None` (timeout or EOF) → `Deny`;
  - an approval with `a` when `session_offer` is `Some` → `Session`;
  - `a` when no offer, or `y` → `Once`;
  - a typed message → `Redirect { text }`;
  - `n` / empty → `Deny`.
- **`pub(super) async fn prompt_approval_ratatui(renderer, stdin, status, frame: &ApprovalPromptFrame) -> ApprovalAnswer`**:
  1. Commit the panel: the where-label is `where_label`, else the gate key; the body is `approval_panel_body`.
  2. Read one answer through `read_approval_input_panel`. Its title is the gate key; its session label is the offer, or empty when there is none.
  3. Commit one outcome line:
     - `✓ approved`;
     - `✓ approved — <gate> approved for <offer> this session` on `Session`;
     - the timeout line on `None`;
     - the existing declined line otherwise.
  4. Return `approval_answer`'s result.

  It holds no session state. The daemon keeps the grants (phase 04a), so this function never auto-approves.

## Closed file list

- new: `src/cli/commands/stream_prompts_approval.rs` (inline `#[cfg(test)] mod tests`)
- `src/cli/commands/stream.rs` (the `#[path]` module line only)
- `src/cli/commands/stream_ask.rs` (the `ApprovalPrompt` arm in `handle_tool_or_cred_prompt`)
- `src/cli/commands/ask.rs` (the comment on the `--raw` `ApprovalPrompt` arm)
- `src/cli/render_ratatui.rs` and `src/cli/render_ratatui_draw.rs` (the empty-label rule), plus the test file that already tests `draw_approval_panel` (`src/cli/render_ratatui_layout_tests.rs`)
- `src/cli/commands/stream_prompts.rs` (at most the one visibility line in Fact 3)
- `tests/hygiene_allowlist.txt` (only if a cap is crossed, with a reason)
- this phase doc, and the M51 README row

## Tests (named; none exists today)

In `stream_prompts_approval.rs`'s tests. Pin substrings, never a whole rendered string:

- `the_panel_body_carries_every_part`: a frame with a title, two `lines`, `floor: true`, a `not_safe` reason and a two-line `diff`. The body contains the title, both lines, `[approvals]`, `not auto-approved:` with the reason, and both diff lines.
  - A frame with `floor: false`, no `not_safe` and no `diff` contains neither `[approvals]` nor `not auto-approved`.
- `the_answer_follows_the_offer`, run against a frame with an offer and a frame without one:
  - `Some("y")` → `Once` on both;
  - `Some("a")` → `Session` with the offer, `Once` without;
  - `Some("n")`, `Some("")` and `None` → `Deny`;
  - `Some("use ls instead")` → `Redirect { text: "use ls instead" }`.

In `render_ratatui_layout_tests.rs` (or wherever `draw_approval_panel` is tested today):

- `an_empty_session_label_drops_the_approve_for_option`: `draw_approval_panel` with an empty label renders a buffer that contains `[Y]es` and `[N]o` but not `pprove for`; with the label `"this session"` it contains `pprove for this session`.

## Mutation checks (run each once; copy the file first and restore from the copy; the named test must FAIL)

1. In `approval_answer`, return `Session` for `a` whether or not an offer exists → `the_answer_follows_the_offer` fails.
2. In `approval_answer`, map `None` to `Once` → `the_answer_follows_the_offer` fails.
3. In `approval_options_line`, always emit the `[A]` span → `an_empty_session_label_drops_the_approve_for_option` fails.
4. In `approval_panel_body`, drop the floor line → `the_panel_body_carries_every_part` fails.

## Spec

1. **Break down.** Make edit 1 by turn 8, then seed your tasks from What to build.
2. **Implement.** Write the new module and its tests, then the options-line rule and its test, then the stream_ask arm and the ask comment.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run each mutation check once.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `test -f src/cli/commands/stream_prompts_approval.rs || echo missing` prints nothing.
2. `for t in the_panel_body_carries_every_part the_answer_follows_the_offer an_empty_session_label_drops_the_approve_for_option; do grep -rqE "fn $t\b" src/cli || echo "missing: $t"; done; grep -q 'pub(super) async fn prompt_approval_ratatui' src/cli/commands/stream_prompts_approval.rs || echo "missing: prompt_approval_ratatui"` prints nothing.
3. `cargo test --lib cli::commands::stream::prompts_approval 2>&1 | grep 'test result'` prints one line containing `ok. 2 passed`.
4. `cargo test --lib an_empty_session_label_drops_the_approve_for_option 2>&1 | grep 'test result'` prints one line containing `ok. 1 passed`.
5. `awk '/^async fn handle_tool_or_cred_prompt\(/,/^}$/' src/cli/commands/stream_ask.rs | grep -c 'prompt_approval_ratatui'` prints `1`.
6. `grep -c 'phase 04b' src/cli/commands/ask.rs src/cli/commands/stream_ask.rs` prints `0` for each file.
7. (Preservation) `git diff 74a19ea2 -- src/cli/commands/stream_prompts.rs | grep -E '^[-+][^-+]' | grep -vcE 'read_approval_input_panel'` prints `0`.
8. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- None beyond the closed file list. No new dependency.

## Out of scope

- Routing any tool through `run_gate` (phases 05a–05e).
- Removing `SessionApproval` or the old prompts (phase 06).
- `/approvals` and the status-bar YOLO marker (phase 07).

## Update Log

### Update — 2026-12-18 07:40 (started)

Work begun: reading `stream_prompts.rs`, `stream_ask.rs`, `render_ratatui.rs`, `render_ratatui_draw.rs`, `render_ratatui_layout_tests.rs`, `ipc_types.rs` and the `stream.rs` module lines; all facts checked out (frame fields, the `Deny` arm in `handle_tool_or_cred_prompt`, `read_approval_input_panel` needing `pub(super)`, the `[A]`-always options line, `diff.rs` having no ready-unified-text colouring function so plain lines it is). Next: create `stream_prompts_approval.rs` with its `#[path]` module line, then the options-line rule, then the arm and the `--raw` comment.

### Update — 2026-12-18 08:10 (progress)

Implemented: new `stream_prompts_approval.rs` (`approval_panel_body`, `approval_answer`, `prompt_approval_ratatui`, 3 tests) with its `#[path]` module line; the one visibility widening in `stream_prompts.rs` (`read_approval_input_panel` to `pub(super)`, the allowed line); the empty-label rule in `approval_options_line` (no `[A]` span, no separator) and `draw_approval_panel`'s short-terminal fallback; the new layout test `an_empty_session_label_drops_the_approve_for_option`; the `ApprovalPrompt` arm in `handle_tool_or_cred_prompt` now calls `prompt_approval_ratatui` (bookkeeping untouched); the `--raw` comment in `ask.rs` no longer says "phase 04b". Adaptation: `commit_panel` takes `&[String]`, not a single body string, so the body is split into lines before committing — noted per the contract.

### Update — 2026-12-18 08:25 (end-to-end verification)

All eight acceptance criteria ran from `bash -c`, once each, in one session:

- AC1 `test -f src/cli/commands/stream_prompts_approval.rs || echo missing` → (no output).
- AC2 the three named-test greps + the `pub(super) async fn prompt_approval_ratatui` grep → (no output).
- AC3 `cargo test --lib cli::commands::stream::prompts_approval 2>&1 | grep 'test result'` → `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 4800 filtered out; finished in 0.00s`. (Positive control: the filter selects exactly this module's tests; the mutation checks below prove the same tests fail when the code is broken, so `3 passed` is not silence.)
- AC4 `cargo test --lib an_empty_session_label_drops_the_approve_for_option 2>&1 | grep 'test result'` → `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4802 filtered out; finished in 0.00s`.
- AC5 the awk/grep count in `handle_tool_or_cred_prompt` → `1`.
- AC6 `grep -c 'phase 04b' src/cli/commands/ask.rs src/cli/commands/stream_ask.rs` → `0` and `0`.
- AC7 (preservation) `git diff 74a19ea2 -- src/cli/commands/stream_prompts.rs | grep -E '^[-+][^-+]' | grep -vcE 'read_approval_input_panel'` → `0`.
- AC8 (preservation) full `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0`.

Mutation checks (each run once; copy saved, restore after; named test must FAIL):

1. `approval_answer` returns `Session` for `a` regardless of offer → `test cli::commands::stream::prompts_approval::tests::the_answer_follows_the_offer ... FAILED` / `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4802 filtered out; finished in 0.00s`.
2. `approval_answer` maps `None` to `Once` → `test cli::commands::stream::prompts_approval::tests::the_answer_follows_the_offer ... FAILED` / `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4802 filtered out; finished in 0.00s`.
3. `approval_options_line` always emits the `[A]` span → `test cli::render_ratatui::layout_tests::an_empty_session_label_drops_the_approve_for_option ... FAILED` / `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4802 filtered out; finished in 0.00s`.
4. `approval_panel_body` drops the floor line → `test cli::commands::stream::prompts_approval::tests::the_panel_body_carries_every_part ... FAILED` / `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4802 filtered out; finished in 0.00s`.

Gates: `cargo fmt --all` clean; `cargo clippy --all-targets --all-features -- -D warnings` → `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 21.76s`; full `cargo test` → 0 non-`ok.` `test result` lines. File sizes stayed within caps (no allowlist line added): `render_ratatui.rs` 642, `stream_ask.rs` 826, `stream_prompts.rs` unchanged at its allowlisted count.
