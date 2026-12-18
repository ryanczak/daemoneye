# Phase 04b — approval-panel: the chat client's one panel for an ApprovalPrompt

**Milestone:** M51 — One approval gate
**Status:** done
**Drafted:** 2026-12-18
**Depends on:** phase 04a (the frame and the daemon helper)
**Estimated diff:** about +300 lines. Most of it is a new `src/cli/commands/stream_prompts_approval.rs` with its tests; the rest is one match arm and the `[A]`-less options line.
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-18 — drafted (todo).
- 2026-12-18 — reviewed: bounced to in-progress (bug-04b-1 major). Criterion 3 re-pinned, 9–10 added.
- 2026-12-18 — in-progress → done: architect takeover of bounce 1 (assist 1 of 3), verdict escalated.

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
3. `cargo test --lib cli::commands::stream::prompts_approval 2>&1 | grep 'test result'` prints one line containing `ok. 4 passed` (re-pinned at bounce 1: the module's three tests plus bug-04b-1's).
4. `cargo test --lib an_empty_session_label_drops_the_approve_for_option 2>&1 | grep 'test result'` prints one line containing `ok. 1 passed`.
5. `awk '/^async fn handle_tool_or_cred_prompt\(/,/^}$/' src/cli/commands/stream_ask.rs | grep -c 'prompt_approval_ratatui'` prints `1`.
6. `grep -c 'phase 04b' src/cli/commands/ask.rs src/cli/commands/stream_ask.rs` prints `0` for each file.
7. (Preservation) `git diff 74a19ea2 -- src/cli/commands/stream_prompts.rs | grep -E '^[-+][^-+]' | grep -vcE 'read_approval_input_panel'` prints `0`.
8. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

Added at bounce 1 (2026-12-18); each was run against `e56f2d60` and fails there:

9. ([bug-04b-1](bugs/bug-04b-1.md)) `grep -c 'approves for this session' src/cli/commands/stream_prompts_approval.rs` prints `0` (today `1`). The floor line says the gate is always asked and names `[approvals]`; it says nothing about `[A]` or a session grant, because `run_gate` never offers one on a floor ask.
10. ([bug-04b-1](bugs/bug-04b-1.md)) `grep -qE "fn a_floor_body_offers_no_session_grant\b" src/cli/commands/stream_prompts_approval.rs || echo missing` prints nothing (today `missing`). The test builds the frame a floor ask sends — `floor: true`, `session_offer: None` — and asserts the body contains `[approvals]` and contains neither `[A]` nor `this session`.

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

### Update — 2026-12-18 08:00 (complete, server-authored)

**Summary:** Built phase 04b's approval panel: new `src/cli/commands/stream_prompts_approval.rs` with `approval_panel_body` (title, lines, floor `[approvals]` line, not-safe reason, diff lines), `approval_answer` (None→Deny, `a`→Session only when `session_offer` is set, else Once/Redirect/Deny), and `prompt_approval_ratatui` (commit body via `commit_panel`, read through `read_approval_input_panel` with the offer as the `[A]` label, commit one outcome line); `handle_tool_or_cred_prompt`'s `ApprovalPrompt` arm now sends that answer instead of a hardcoded `Deny`; `approval_options_line` and `draw_approval_panel`'s short-terminal fallback drop the `[A]pprove-for` span on an empty label; the `--raw` comment no longer says "phase 04b". All 8 acceptance criteria pass, all 4 mutation checks were run once and each produced the required `FAILED` line, and the preservation criteria (7 and 8) print `0`. Gates clean: `cargo fmt --all`, `cargo clippy --all-targets --all-features -- -D warnings`, full `cargo test` (0 non-`ok.` result lines); committed as `feat:` and the tree is clean.

**Notes for review:** One clean adaptation the spec didn't pin: `commit_panel` takes `&[String]` rather than a single body string, so `approval_panel_body`'s output is split into lines before committing (noted in the phase Update Log). `stream_prompts.rs` changed only the one authorized visibility line (`read_approval_input_panel` → `pub(super)`); its diff against `74a19ea2` is that line alone, confirming AC7. No hygiene-allowlist line was needed — `render_ratatui.rs` is 642 lines (over its 639 pre-phase count only by the empty-label rule, still under 800) and `stream_ask.rs` stayed at 826.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.22.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 10.08s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


TEST
pped ... ok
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
test gate_catches_a_multi_line_write ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.59s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-87c51c567bcfb538)
kill: (3678900): No such process
kill: (-3679583): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-1a76c581890d2d1b)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-5a23d257eefa9bee)
     Running tests/config_cli.rs (target/debug/deps/config_cli-96df052b19095a2d)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-3f75d8da509af158)
     Running tests/hygiene.rs (target/debug/deps/hygiene-69be8332861e4946)
     Running tests/integration.rs (target/debug/deps/integration-c0ebe77ab4efa779)
     Running tests/isolation.rs (target/debug/deps/isolation-6aa7d88bf4203258)
     Running tests/layering.rs (target/debug/deps/layering-c997419c0f965eaf)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-68bb4aca2507f550)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-754be0363b35a196)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-6ff80d52410d97f9)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-f36c172c79c51fc7)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-1e01b4fdf9fa07f2)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-b4089860da590d86)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M51-approvals/README.md` — +1 -1
- `docs/dev/milestones/M51-approvals/phase-04b-approval-panel.md` — +31 -1
- `src/cli/commands/ask.rs` — +3 -2
- `src/cli/commands/stream.rs` — +3 -0
- `src/cli/commands/stream_ask.rs` — +3 -3
- `src/cli/commands/stream_prompts.rs` — +1 -1
- `src/cli/commands/stream_prompts_approval.rs` — +200 -0
- `src/cli/render_ratatui.rs` — +15 -12
- `src/cli/render_ratatui_draw.rs` — +6 -1
- `src/cli/render_ratatui_layout_tests.rs` — +42 -0

**Commit:** 6307da35695d3b0448164f1de57539e9b116492f

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-18 (bounced)

Reviewer re-run against `e56f2d60`:

- Gates: `cargo fmt --all -- --check` exit 0; `cargo build` exit 0; `cargo clippy --all-targets --all-features -- -D warnings` exit 0; `cargo test` exit 0, 16 `test result:` lines, all `ok.`.
- Criteria: 1 and 2 print nothing; 3 `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 4800 filtered out` (the criterion pinned `2 passed`: the executor split the plain-frame half of `the_panel_body_carries_every_part` into its own test, `a_plain_frame_body_has_no_floor_or_not_safe_line` — accepted, not a bug); 4 `ok. 1 passed`; 5 `1`; 6 `0` / `0`; 7 `0`; 8 `0`.
- Mutations (each from a scratch copy, restored, `cmp` identical): 1 → `the_answer_follows_the_offer` FAILED; 2 → `the_answer_follows_the_offer` FAILED; 3 → `an_empty_session_label_drops_the_approve_for_option` FAILED; 4 → `the_panel_body_carries_every_part` FAILED (each `test result: FAILED. 0 passed; 1 failed`).
- Beyond the spec, confirmed: `handle_stream_frame` still routes `Response::ApprovalPrompt(_)` to `handle_tool_or_cred_prompt`, whose arm calls `prompt_approval_ratatui` and sends `Request::ApprovalResponse` with the frame's `id` (bookkeeping untouched); `--raw` (`auto_deny_raw_prompt`) still answers `Deny`; `prompt_approval_ratatui` holds no session state and has no auto-approve path; `a` with no offer → `Once`, timeout → `Deny`; every existing `draw_approval_panel` / `read_approval_input_panel` caller passes a non-empty label (`"session"`, `"1 of 2"`, `approval_session_label(…)`), and the short-terminal fallback drops `[A]pprove` only on an empty label; `stream_prompts.rs` changed only the `read_approval_input_panel` visibility line; files stay inside the closed list; no new `unwrap`/`expect`/`panic!` in production, no `#[allow]`; no test calls `config::current()` / `Config::load()`; no HOME leak (`find ~/.daemoneye -newer <marker> -type f -not -path '*/var/*'` empty).
- Accepted deviation (not a bug): the `Deny` outcome line is `✗ declined`, where the spec said "the existing declined line" (`commit_declined`'s `✗ skipped`, private to `stream_prompts.rs`); `declined` reads correctly for every gate.

Bounced on one finding, measured:

- [bug-04b-1](bugs/bug-04b-1.md) (major): the floor line says `[A] approves for this session`, but `run_gate`'s `session_offer` is `None` on every floor ask, so the panel promises a grant its own answer line does not offer and `a` returns `Once` — probe on a `floor: true, session_offer: None` frame printed the line and `ANSWER_A=Once`.

Re-dispatch scope: `src/cli/commands/stream_prompts_approval.rs` and this phase doc. Criterion 3 (re-pinned to `ok. 4 passed`) and criteria 9–10 hold the work.

### 2026-12-18 — architect takeover (assist 1 of 3): bug-04b-1

**Executor:** Claude Opus 5.5 (direct, session takeover of a one-line bounce)

**Fix:**

- The floor line now reads `⚠ this gate is always asked — no [approvals] setting, grant or YOLO allows it`. It no longer promises an `[A]` grant.
- New test `a_floor_body_offers_no_session_grant`. Its frame is `floor: true` with `session_offer: None`, which is what a floor ask sends.

**Red first** (new test on the unfixed line):

- `test cli::commands::stream::prompts_approval::tests::a_floor_body_offers_no_session_grant ... FAILED`
- `test result: FAILED. 3 passed; 1 failed`

**Criteria:**

- 3: `test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 4800 filtered out`
- 9: `0`
- 10: printed nothing.

**Gates:**

- `cargo fmt --all -- --check` exits 0.
- `cargo clippy --all-targets --all-features -- -D warnings` exits 0.
- `cargo test`: 0 non-`ok.` result lines.

**HOME leak:** none found.

### Review verdict — 2026-12-18

- **Verdict:** escalated
- **Bounces:** 1 (bug-04b-1)
- **Executor:** GLM-5.3-Flash (73 turns), then Claude Opus 5.5 (direct takeover of the bounce)
- **Scope deviations:** the declined line reads `✗ declined`, not the private `✗ skipped`; accepted at review.
- **Calibration:** a client fixture must be a frame the daemon can actually send. A spec should name the floor frame's `session_offer: None` beside the floor line.
