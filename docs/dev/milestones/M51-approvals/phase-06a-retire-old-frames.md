# Phase 06a — retire-old-frames: delete the fourteen approval frames and bump the protocol

**Milestone:** M51 — One approval gate
**Status:** in-progress
**Drafted:** 2026-12-19
**Depends on:** phases 05a1–05e2. Every approval now goes through `ApprovalPrompt`, and no daemon code sends an old frame.
**Estimated diff:** about −2500 / +80 lines. Deletion driven by the compiler, plus one fix and three tests.
**Tags:** language=rust, kind=refactor, size=l

## Status history

- 2026-12-19 — drafted (todo).

## Goal

The fourteen per-tool approval frames and their fourteen response requests are gone from the wire, the client, `ask --raw` and the tests.

- `ipc::PROTOCOL_VERSION` goes from `1` to `2`.
- A pending `ApprovalPrompt` reports the program state `blocked` and the kind `permission` over OSC 7501, as the old prompt frames did. Today it reports nothing: that is a regression from phase 05.
- `CredentialPrompt` / `CredentialResponse` and `ApprovalPrompt` / `ApprovalResponse` stay.

## You have 1200 turns (max_turns). Use them efficiently.

This phase is deletion, and **the compiler drives it**. Delete the variants first, then run `cargo build --all-targets`. Each error names a match arm, a test, a function or a file that now refers to something gone: delete it. Repeat until the build is clean, then let `cargo clippy --all-targets --all-features -- -D warnings` name what became dead, and delete that too.

Do not rewrite or "improve" anything that still compiles and is still used. **Make edit 1 by turn 5.**

**Edit 1 — `src/ipc.rs`.**
- Delete these `Response` variants: `ToolCallPrompt`, `ScriptWritePrompt`, `ScriptDeletePrompt`, `ScheduleWritePrompt`, `ScheduleRemovePrompt`, `GhostSpawnPrompt`, `RunbookWritePrompt`, `RunbookDeletePrompt`, `EditFilePrompt`, `McpCallPrompt`, `SandboxShellPrompt`, `RestartPrompt`, `TrialPrompt`, `ApplyFitPrompt`.
- Delete these `Request` variants: `ToolCallResponse`, `ScriptWriteResponse`, `ScriptDeleteResponse`, `ScheduleWriteResponse`, `ScheduleRemoveResponse`, `GhostSpawnResponse`, `RunbookWriteResponse`, `RunbookDeleteResponse`, `EditFileResponse`, `McpCallResponse`, `SandboxShellResponse`, `RestartResponse`, `TrialResponse`, `ApplyFitResponse`.
- Set `PROTOCOL_VERSION` to `2`.
- Delete the inline test modules in `ipc.rs` that only round-trip those variants (the trial, apply-fit and sandbox-shell ones).

**Edit 2 — the client.**
- In `src/cli/commands/stream_ask.rs`, delete every arm and handler for a deleted frame: `handle_script_or_schedule_prompt`, `handle_mcp_call_prompt`, `handle_runbook_or_file_prompt`, and the `ToolCallPrompt` arm. The `ApprovalPrompt` and `CredentialPrompt` arms stay.
- Delete these files and their `#[path]` module lines in `stream.rs`:
  - `stream_prompts_mcp.rs`
  - `stream_prompts_restart.rs`
  - `stream_prompts_trial.rs`
  - `stream_prompts_apply_fit.rs`
  - `stream_prompts_sandbox.rs`

  Every item in them serves a deleted frame.
- In `stream_prompts.rs`, `stream.rs`, `slash.rs` and `approval.rs`, delete what the compiler and clippy then name as unused, with the tests of those items.
- **`SessionApproval` itself stays.** `/approvals` and the status bar still read it until phase 07. Delete only the methods clippy reports as dead.

**Edit 3 — `ask --raw`** (`src/cli/commands/ask.rs`, `auto_deny_raw_prompt`).
- Only the `ApprovalPrompt` arm (answer `Deny`), the `CredentialPrompt` arm (empty credential) and `_ => None` remain.
- Delete the five `raw_mode_denies_*` tests of deleted frames.

**Edit 4 — `src/cli/program_status_emit.rs`.** Where the deleted frames mapped to `State::Blocked` and `Kind::Permission`, `Response::ApprovalPrompt(_)` now maps to both. `CredentialPrompt` keeps `Blocked` / `Auth`. Fix `program_status_emit_tests.rs`'s fallout.

**Edit 5 — tests and leftovers.**
- `src/ipc_tests.rs`: delete each test that only round-trips a deleted variant. A test that also checks something that stays keeps that part.
- Types in `src/ipc_types.rs` that only a deleted variant carried go too. Check each with `grep -rn '<Type>' src tests` after the variants are gone.
- Reword the doc comments that still name a deleted frame. Today they are at `src/daemon/server/mod.rs` (the `ToolCallPrompt` lifecycle line), `src/daemon/executor/mod.rs` (`ToolCallPrompt, EditFilePrompt`) and `src/ai/types/pending.rs` (`richer ToolCallPrompt UI`). They should say `ApprovalPrompt`.

Then write the three tests below.

## Facts (checked at drafting against `e766551f`)

1. No production code under `src/daemon` or `src/ai` constructs any deleted `Response` variant. `grep -rnE 'Response::(ToolCallPrompt|…|ApplyFitPrompt)' src/daemon src/ai` outside `_tests.rs` prints nothing.
2. The client's `ApprovalPrompt` path is `stream_prompts_approval.rs` (`prompt_approval_ratatui`), called from `stream_ask.rs`. It stays untouched, along with the shared primitives it uses from `stream_prompts.rs`: `approval_step`, the diff viewer and `read_approval_input_panel`.
3. **Hygiene allowlist.** `tests/hygiene_allowlist.txt` lists `test src/ipc_tests.rs 2145` and `file src/cli/commands/stream_prompts.rs 811`.
   - When a file shrinks, set its number to the new count.
   - When it falls within its cap (2000 test lines, 800 production lines), delete its line and the comment lines above it that describe only that entry.
   - `cargo test --test hygiene` fails with "remove it" until you do.
4. **Docs.** `CLAUDE.md` rows that name the deleted files are fixed in phase 08. Do not edit `CLAUDE.md`, `README.md` or anything under `docs/` except this phase doc.
5. **`tests/`.** No integration test names a deleted variant.
6. **The lint-fix hook** deletes imports that only tests use. Import test-only items inside the test module.
7. **Timing.** `cargo build --all-targets` takes about 40 s; the full suite takes about 4 minutes.

## Closed file list

- `src/ipc.rs`, `src/ipc_types.rs`, `src/ipc_tests.rs`
- `src/cli/commands/stream_ask.rs`, `stream.rs`, `stream_prompts.rs`, `slash.rs`, `approval.rs`, `ask.rs`
- The five deleted `stream_prompts_*.rs` files
- `src/cli/program_status_emit.rs`, `program_status_emit_tests.rs`
- The three doc comments in Edit 5: `src/daemon/server/mod.rs`, `src/daemon/executor/mod.rs`, `src/ai/types/pending.rs`
- `tests/hygiene_allowlist.txt`
- Any other file that fails to compile because a deleted item was used there: the fallout only, named in the Update Log
- This phase doc, and the M51 README row

## Tests (named; none exists today)

- `an_approval_prompt_reports_blocked_permission` (`program_status_emit_tests.rs`): `Response::ApprovalPrompt(frame)` maps to `State::Blocked` and `Kind::Permission` through the module's existing mapping functions.
- `raw_mode_denies_an_approval_prompt` (`ask.rs` tests): `auto_deny_raw_prompt` answers an `ApprovalPrompt` with `Request::ApprovalResponse { id: <the frame's id>, answer: ApprovalAnswer::Deny }`, and a `CredentialPrompt` with an empty credential.
- `the_retired_frames_no_longer_decode` (`ipc_tests.rs`):
  - `PROTOCOL_VERSION == 2`.
  - `serde_json::from_str::<Response>(r#"{"EditFilePrompt":{"id":"x"}}"#)` is an `Err`.
  - `serde_json::from_str::<Request>(r#"{"ToolCallResponse":{"id":"x","approved":true}}"#)` is an `Err`.
  - An `ApprovalPrompt` / `ApprovalResponse` pair still round-trips.

## Mutation checks (run each once; copy the file first, restore from the copy, and confirm with `cmp`; the named, kept test must FAIL)

1. `program_status_emit.rs`: drop `ApprovalPrompt` from the `Blocked` arm → `an_approval_prompt_reports_blocked_permission` fails.
2. `ask.rs`: the `ApprovalPrompt` arm answers `ApprovalAnswer::Once` → `raw_mode_denies_an_approval_prompt` fails.
3. `ipc.rs`: `PROTOCOL_VERSION` back to `1` → `the_retired_frames_no_longer_decode` fails.

**Do not report a mutation as failing unless the kept, named test is what failed.**

## Spec

1. **Break down.** Make edit 1 by turn 5. Then seed tasks per edit; the compiler's error list is your task list.
2. **Implement** edits 1–5 and the three tests.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass.
   - Run every mutation check.
   - List each deleted test by name in the Update Log, with the deleted variant it pinned.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in an_approval_prompt_reports_blocked_permission raw_mode_denies_an_approval_prompt the_retired_frames_no_longer_decode; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `grep -rnwE 'ToolCallPrompt|ScriptWritePrompt|ScriptDeletePrompt|ScheduleWritePrompt|ScheduleRemovePrompt|GhostSpawnPrompt|RunbookWritePrompt|RunbookDeletePrompt|EditFilePrompt|McpCallPrompt|SandboxShellPrompt|RestartPrompt|TrialPrompt|ApplyFitPrompt|ToolCallResponse|ScriptWriteResponse|ScriptDeleteResponse|ScheduleWriteResponse|ScheduleRemoveResponse|GhostSpawnResponse|RunbookWriteResponse|RunbookDeleteResponse|EditFileResponse|McpCallResponse|SandboxShellResponse|RestartResponse|TrialResponse|ApplyFitResponse' src tests --include=*.rs | grep -v '^src/ipc_tests.rs'` prints nothing.
3. `grep -cwE 'EditFilePrompt|ToolCallResponse' src/ipc_tests.rs` prints `2` (the two strings in `the_retired_frames_no_longer_decode`).
4. `ls src/cli/commands/stream_prompts_mcp.rs src/cli/commands/stream_prompts_restart.rs src/cli/commands/stream_prompts_trial.rs src/cli/commands/stream_prompts_apply_fit.rs src/cli/commands/stream_prompts_sandbox.rs 2>/dev/null` prints nothing.
5. `grep -c 'PROTOCOL_VERSION: u32 = 2;' src/ipc.rs` prints `1`.
6. (Preservation) `grep -c 'ApprovalPrompt' src/cli/commands/stream_ask.rs` prints at least `1`, and `grep -c 'CredentialPrompt' src/cli/commands/stream_ask.rs` prints at least `1`.
7. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- Deleting the five files and the tests of deleted variants and items.
- No new dependency.

## Out of scope

- `SessionApproval` as a whole, `/approvals` and the status bar's grants (phase 07).
- The budget exemption and `APPROVAL_GATED_TOOLS` (phase 06b).
- `CLAUDE.md`, `README.md` and `docs/` (phase 08).

## Update Log

### Update — 2026-12-19 04:10 (started)

Work on phase 06a has begun: status flipped to in-progress, phase-table row in the M51 README updated to match. Starting with edit 1 (`src/ipc.rs`): deleting the fourteen `Response` variants and their fourteen `Request` variants, bumping `PROTOCOL_VERSION` to 2, then letting the compiler and clippy drive the rest.

### Update — 2026-12-19 05:10 (progress)

Compiler-driven deletion complete. Edit 1 (14 `Response` variants, 14 `Request`
variants, `PROTOCOL_VERSION` 1→2, the three inline round-trip test modules in
`ipc.rs`), edit 2 (the client arms and handlers in `stream_ask.rs`, the five
`stream_prompts_{mcp,restart,trial,apply_fit,sandbox}.rs` files and their
module lines in `stream.rs`), edit 3 (`ask --raw` down to `ApprovalPrompt` /
`CredentialPrompt` / `_`), edit 4 (`program_status_emit.rs`: `ApprovalPrompt`
maps to `Blocked` / `Permission`), edit 5 (ipc_tests round-trip tests, doc
comments in `server/mod.rs`, `executor/mod.rs`, `ai/types/pending.rs`).

Fallout the compiler named beyond the closed file list (all named in the spec's
"any other file that fails to compile" clause):
- `tests/integration.rs` — deleted `ipc_tool_call_response_round_trip` (pinned `Request::ToolCallResponse`).
- `src/daemon/executor/file_ops/ops_tests.rs` — the fake client answered both `EditFilePrompt` and `ApprovalPrompt`; the `EditFilePrompt` arm deleted, tests reworded to `ApprovalPrompt`.
- `src/cli/commands/approval.rs` — `PromptKind`, `prompt_auto_approves`, `mcp_key`, `mcp_tools`, `sandbox_profiles` and their tests deleted (clippy: dead after the frames went); `auto_approves` kept, `#[cfg(test)]`, for the `send_input` test seam.
- `src/cli/commands/slash.rs` — `error_line_names_unexpected_variant_without_dump` rebuilt on `ApprovalPrompt`.
- `src/cli/commands/stream.rs` — `tool_call_panel_{body,label}`, `approval_session_label` and their tests deleted (dead); the `approval_for_tests` shim kept for `dispatch_send_input.rs`'s tests.
- `src/cli/diff.rs` — deleted whole; its only consumer was the deleted write/edit prompts.
- `src/cli/render_ratatui_tests.rs` — the `approval_diff` wrap test drove `render_diff`; deleted with it.
- `src/cli/status_sections.rs`, `src/daemon/server/ingress.rs` — test strings pinned `protocol 1`; updated to 2.
- `tests/hygiene_allowlist.txt` — `ipc_tests.rs` (1523 lines) and `stream_prompts.rs` (236 lines) now fit under their caps; both entries deleted.

Deleted tests, by pinned variant:
- `request_tool_call_response_roundtrip`, `request_tool_call_response_with_user_message_roundtrip`, `request_tool_call_response_backward_compat_no_user_message` — `ToolCallResponse`
- `response_tool_call_prompt_roundtrip`, `tool_call_prompt_round_trips_its_classification`, `tool_call_prompt_without_a_classification_defaults_to_command`, `tool_call_prompt_without_shell_label_parses_as_none`, `tool_call_prompt_without_interactive_parses_as_false` — `ToolCallPrompt`
- `request_script_write_response_roundtrip`, `response_script_write_prompt_roundtrip` — `ScriptWriteResponse` / `ScriptWritePrompt`
- `response_runbook_write_prompt_roundtrip` — `RunbookWritePrompt`
- `request_schedule_write_response_roundtrip` — `ScheduleWriteResponse`
- `ghost_spawn_prompt_round_trips` — `GhostSpawnPrompt`
- `ipc_mcp_call_prompt_round_trips` — `McpCallPrompt`
- `response_schedule_write_prompt_roundtrip` — `ScheduleWritePrompt`
- `schedule_remove_prompt_round_trips` — `ScheduleRemovePrompt`
- `edit_file_prompt_root_flag_defaults_to_false`, `edit_file_prompt_without_the_flag_decodes` — `EditFilePrompt`
- `ipc_restart_prompt_round_trips`, `ipc_restart_response_round_trips`, `restart_prompt_and_response_carry_kind_names` — `RestartPrompt` / `RestartResponse`
- `trial_prompt_and_response_round_trip`, `apply_fit_prompt_and_response_round_trip`, `a_sandbox_shell_prompt_round_trips`, `a_sandbox_prompt_with_a_command_round_trips`, `a_sandbox_prompt_with_an_action_round_trips`, `a_sandbox_shell_response_round_trips` (inline `ipc.rs` modules) — `TrialPrompt`/`TrialResponse`, `ApplyFitPrompt`/`ApplyFitResponse`, `SandboxShellPrompt`/`SandboxShellResponse`
- `ipc_tool_call_response_round_trip` (integration) — `ToolCallResponse`
- `approvals_cmd_agent_flag_round_trips`, `approvals_cmd_new_categories_auto_approve_their_prompts`, `an_mcp_session_grant_is_per_server_and_tool`, `approvals_cmd_host_grants_on_off`, `user_shell_is_always_asked` — `PromptKind` / the session-grant sets the deleted frames recorded
- `raw_mode_denies_a_restart_prompt`, `raw_mode_denies_a_trial_prompt`, `raw_mode_denies_an_apply_fit_prompt`, `raw_mode_denies_a_sandbox_shell_prompt`, `raw_mode_denies_an_mcp_call_prompt` — the five retired raw-mode arms
- `the_user_shell_panel_names_the_shell_and_is_always_asked`, `the_local_command_panel_is_unchanged`, `the_launch_panel_says_the_command_keeps_the_shell`, `a_remote_session_grant_records_against_the_host_not_the_daemon_flags`, `the_terminal_panel_names_user_host_and_shell` — `ToolCallPrompt`'s panel pieces
- `approval_diff_long_line_wraps_at_commit` — `render_diff` via the deleted write/edit prompts
- takes_effect / schedule_write_heading tests in `stream_prompts.rs` — the deleted edit-file and schedule-write prompts


### Update — 2026-12-19 05:30 (end-to-end verification)

Acceptance criteria, each run once from `bash -c` against the real tree:

```
### End-to-end verification — acceptance criteria run once from bash -c
AC1 exit: 0            # the three named tests all exist (no "missing:" lines)
AC2 exit: 1            # retired-variant grep outside src/ipc_tests.rs: no matches
2                      # AC3: ipc_tests.rs keeps exactly the 2 pinned strings
AC4 exit: 2            # the five stream_prompts_*.rs files are gone (ls found nothing)
1                      # AC5: PROTOCOL_VERSION: u32 = 2 appears exactly once
ApprovalPrompt=2 CredentialPrompt=2   # AC6: both arms survive in stream_ask.rs
```

AC7 (no failing test suites): `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
Full suite: `test result: ok. 4778 passed; 0 failed; 10 ignored` (lib) plus 14
further `ok.` suite lines, `0 failed` everywhere.

Mutation checks (each run once; file copied, mutated, restored, confirmed with `cmp`):

```
### Mutation 1 — program_status_emit.rs drops ApprovalPrompt from the Blocked arm
test cli::program_status_emit::tests::an_approval_prompt_reports_blocked_permission ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4787 filtered out; finished in 0.00s

### Mutation 2 — ask.rs answers ApprovalAnswer::Once
test cli::commands::ask::tests::raw_mode_denies_an_approval_prompt ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4787 filtered out; finished in 0.00s

### Mutation 3 — PROTOCOL_VERSION back to 1
test ipc::tests::the_retired_frames_no_longer_decode ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4787 filtered out; finished in 0.00s
```

Gate commands: `cargo fmt --all -- --check` clean; `cargo build --all-targets`
zero warnings; `cargo clippy --all-targets --all-features -- -D warnings` clean;
`cargo test` all green. Net diff: 31 files, +167 / −4943 lines.
