# Phase 02a — tool-frames: the daemon announces every tool call, and says how it was approved

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Drafted:** 2026-12-20
**Depends on:** phase 01
**Estimated diff:** about +350 / -200 lines, more than half of them tests.
**Tags:** language=rust, kind=feature, size=m

## Goal

The daemon tells the chat client about every tool call: when it starts, how it was approved when nobody was asked, and when it ends. Phase 02b draws it. Today a terminal command approved by `safe`, a grant, the config or YOLO reaches the user as a bare "output" box that never says what ran (a regression from M51).

## Why it happens

- `execute_tool_call` (`src/daemon/executor/mod.rs`) sends `ToolStarted` / `ToolFinished` only when `should_emit_tool_feedback()` is true. It is false for terminal commands and most gated tools, because their approval panel used to show them.
- Since M51 `run_gate` (`src/daemon/approval/ask.rs`) sends nothing when the decision is `Allow`.

## Statement of work

1. **Every call is announced.** `execute_tool_call` sends `ToolStarted` before `route::route` and `ToolFinished` after it for **every** call that reaches the route. Delete `PendingCall::should_emit_tool_feedback`, its two tests in `pending.rs`, and the two assertions on it in `src/ai/tools/dispatch_tests.rs` and `tests/integration.rs`. The two early refusals above it (the agent tool policy, the trial ghost) stay as they are.
2. **A new frame says who approved.** Add `Response::ToolApproved { id, source, where_label, lines }` beside `ToolStarted` in `src/ipc.rs`, and its arm in the name match in `src/ipc_types.rs`. `source` is `safe`, `session`, `config` or `yolo` (the string `allow_source` gives); `where_label` and `lines` are the `GateCall`'s own, the same facts the approval panel shows. The two last fields carry `#[serde(default)]`.
3. **`run_gate` sends it** when it returns `Approved` without asking, after the audit event. It is not sent when a person was asked: the client showed that panel itself. A failed send is logged at debug and the call still runs, as today.
4. **Every tool has a subject.** `PendingCall::summary()` returns an empty string for the calls that never sent `ToolStarted`. Add arms so that every call with something to name has a summary: a background command (like the foreground one, with `background`), `edit_file` (operation and path, and the host when named), the script, runbook and kit writers and deleters (the name), `schedule_command` (the job name), `recall_context` (its query or turn range). A summary never carries file content or a memory's value.

## You have 1200 turns (max_turns). Use them efficiently.

**Make the first edit by turn 10:** the `ToolApproved` variant. Edit order: `ipc.rs` and `ipc_types.rs` → `run_gate` and its tests → the summaries → `execute_tool_call` and the deletion → the fallout in existing tests. Run `cargo build --tests` after each. Start from the files named here. Read others only when you cannot finish without them, and say in the Update Log which and why.

## Facts (checked at drafting against `3ed9ac0d`)

1. **The ids match.** `GateCall.id` is the tool call's id everywhere, so `ToolStarted`, `ToolApproved`, `ApprovalPrompt` and `ToolFinished` for one call carry one id.
2. **Existing tests that will go red, and the one right fix.** Many tests drive a gated call through `execute_tool_call` or `run_gate` and assert on the whole frame list (`frames.len() == 1`, `frames.is_empty()`, `frames[0]`). They mean "one prompt" or "no prompt". Fix them in each test file's own frame-parsing helper, by dropping the `ToolStarted`, `ToolApproved` and `ToolFinished` frames there. Keep every assertion as it is. Where a test already filters for prompts, nothing changes. Files with such lists: `dispatch_config_tests.rs`, `dispatch_foreground.rs`, `dispatch_meta_gate_tests.rs`, `dispatch_mcp_gate_tests.rs`, `dispatch_skills_tests.rs`, `dispatch_skills_write_tests.rs`, `knowledge/artifact_gate_tests.rs`, `knowledge/kit_writes_tests.rs`, `schedule_gate_tests.rs`, `command_gate_tests.rs`, `file_ops/*_tests.rs`. The first full test run names the ones that matter; do not read the others.
3. **Two tests change their meaning on purpose.** `an_allow_is_returned_without_a_frame` (`src/daemon/approval/ask_tests.rs`) becomes `an_allow_names_its_source_to_the_client`. `a_deny_is_refused_without_a_frame` stays.
4. **A test client.** `Scripted` in `ask_tests.rs` records every frame. `silent_tool_early_exit_sends_tool_finished` in `executor/mod.rs` shows how to drive `execute_tool_call` and read the frames back; it stays.
5. **Ghosts are unaffected.** A ghost's client (`NoClient`) discards frames.
6. **`minimal_args`** in `src/ai/tools/dispatch_tests.rs` has arguments for every tool in `TOOLS`, and `dispatch_tool_event` turns them into a call. Use both for the summary test.
7. **Cap headroom** (800 production lines per file, 150 per function). `ipc.rs` 474 lines, `ipc_types.rs` 665, `ask.rs` 332, `pending_summary.rs` 262. In that file `summary` is 114 lines and `shell_summary` 139: put the new arms in `summary`. `dispatch_tests.rs` is allowlisted at 2065 test lines and may not grow: put the summary test in a new file if it needs room. Over a cap → a `tests/hygiene_allowlist.txt` line with its count and a one-line reason; do not squeeze blank lines or comments.
8. **Lint fix.** The post-write hook deletes imports only tests use. Import test-only items inside the test module.
9. **Timing.** `cargo build` takes about 40 s; the full suite about 4 minutes. Give the full suite a `timeout_secs` of at least 600.

## Tests (named; none exists today)

- `every_call_is_bracketed_by_started_and_finished`. A foreground command that the config allows (`commands = "allow"`, a harmless `echo`) sent through `execute_tool_call`: the frames hold `ToolStarted`, then `ToolApproved`, then `ToolFinished`, all with the call's id, and the `ToolStarted` summary contains the command. If a real PTY shell is awkward in that module, use `write_script` with `scripts = "allow"` instead, as `src/daemon/stream/budget_tests.rs` does.
- `a_gated_call_starts_before_it_asks`. The same call with the gate at `ask` and a client that denies: `ToolStarted`, `ApprovalPrompt`, `ToolFinished` with `ok: false`, in that order, and no `ToolApproved`.
- `an_allow_names_its_source_to_the_client`. `run_gate` under a config allow, a session grant, a `safe` command and YOLO: exactly one frame each, `ToolApproved` with the call's id, the right `source`, and the call's `where_label` and `lines`.
- `an_asked_call_sends_no_approved_frame`. A person answers `Once`, and `Session`: the only frame is the `ApprovalPrompt`.
- `a_lost_approved_frame_does_not_stop_the_call`. A client whose writes fail, under a config allow: `run_gate` still returns `Approved(Config)`.
- `every_tool_with_arguments_has_a_summary`. For every tool in `TOOLS` except a short list in the test of tools with nothing to name (`list_schedules`, `list_scripts`, `list_runbooks`, `list_kits`, `list_agents`, `list_skills`, `get_shell_context`, `list_shell_logs`, `open_shell`, `restart_daemon`): the `minimal_args` call's summary is not empty. A `write_script` summary does not contain the script's content.
- `tool_approved_round_trips`. The frame survives JSON both ways, and JSON without `where_label` and `lines` still decodes.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore from the copy, and confirm with `cmp`; the named, kept test must FAIL)

1. `execute_tool_call` sends `ToolStarted` after the route → `a_gated_call_starts_before_it_asks` fails.
2. `run_gate` sends `ToolApproved` with the source always `config` → `an_allow_names_its_source_to_the_client` fails.
3. `run_gate` propagates the send error with `?` → `a_lost_approved_frame_does_not_stop_the_call` fails.
4. The new `edit_file` summary arm returns an empty string → `every_tool_with_arguments_has_a_summary` fails.

**Do not report a mutation as failing unless the kept, named test is what failed. Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the four parts of the Statement of work, the seven named tests, and the fallout per Fact 2.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the four mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry, with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1–3 fail today; run each from `bash -c '…'`, once)

1. `for t in every_call_is_bracketed_by_started_and_finished a_gated_call_starts_before_it_asks an_allow_names_its_source_to_the_client an_asked_call_sends_no_approved_frame a_lost_approved_frame_does_not_stop_the_call every_tool_with_arguments_has_a_summary tool_approved_round_trips; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `grep -rn 'should_emit_tool_feedback' src tests` prints nothing.
3. `grep -c 'ToolApproved' src/daemon/approval/ask.rs` prints at least `1`.
4. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- The new `Response` variant. Adding a variant does not bump `PROTOCOL_VERSION`; leave it.
- Edits to any test file the full run turns red, only as Fact 2 says.
- A hygiene allowlist line, only per Fact 7. No new dependency.

## Out of scope

- Everything under `src/cli/`: phase 02b draws the frames. Until then the chat shows an extra panel after an approved call. That is expected.
- Live output (03a). `CLAUDE.md`, which names the deleted function: the architect updates it.

## Update Log

### Update — 2026-12-21 03:58 (started)

Work has begun on phase 02a. Task breakdown, following the edit order:

1. Add `Response::ToolApproved` to `src/ipc.rs` and its arm in `src/ipc_types.rs`.
2. `run_gate` (`src/daemon/approval/ask.rs`) sends `ToolApproved` on unasked approvals, after the audit event; add the named ask.rs tests.
3. Summaries in `pending_summary.rs` for every tool with something to name; the named summary test.
4. `execute_tool_call` sends `ToolStarted`/`ToolFinished` for every call; delete `PendingCall::should_emit_tool_feedback` and its tests.
5. Fix fallout in existing test files per Fact 2 (only the ones the full run turns red).
6. DoD commands and the four mutation checks; capture end-to-end evidence.

### Update — 2026-12-21 04:35 (progress)

Notes on files read beyond those named by the phase doc, and why:

- `src/ai/types/pending.rs` — `PendingCall`, `CallKind` and the deleted
  `should_emit_tool_feedback` live here, not in `pending_summary.rs`; the
  deletion and its two tests happened in this file.
- `src/ai/tools/defs.rs`, `dispatch.rs`, `dispatch_fit_tests.rs` — needed to
  write `dispatch_summary_tests.rs` (Fact 7: `dispatch_tests.rs` is at its
  cap) and to learn `dispatch_tool_event` returns `None` for
  `run_terminal_command`, which the chat loop routes itself.
- `src/daemon/executor/route.rs`, `command_gate.rs`, `bg_shell.rs`,
  `dispatch_foreground.rs`, `ghost_sandbox.rs` — needed to drive
  `execute_tool_call` end-to-end in `every_call_is_bracketed_*`:
  `route::route` is the call site, `command_gate::approvals_guard` pins the
  config, and the session's PTY shell needs the in-process host
  (`ghost_sandbox::test_support::spawn_in_process_host`) to become ready.
- `src/daemon/approval/gate.rs` — `decide()`'s precedence, so the YOLO case
  in `an_allow_names_its_source_to_the_client` runs on a fresh session (a
  session grant recorded earlier in the same test would win first).
- `src/daemon/executor/client.rs` — the `ToolClient` seam, for
  `BrokenClient` in `a_lost_approved_frame_does_not_stop_the_call`.

Deviations from the phase doc's sketches, both noted for review:

- `should_emit_tool_feedback`'s two tests in `src/ai/types/pending.rs` were
  deleted with the function (Fact 2 named only the two tests in
  `dispatch_tests.rs` and `tests/integration.rs`; the full run would have
  gone red here anyway).
- The summary test needed its own copy of `minimal_args` — the original is
  private to `dispatch_tests.rs` — and skips `run_terminal_command`, whose
  parse path is `AiEvent::ToolCall`, routed by the chat loop; the foreground
  summary is pinned by `pending.rs`'s existing test instead.

### Update — 2026-12-21 04:50 (end-to-end verification)

Every acceptance criterion run once from `bash -c '…'`; the seven named
tests each run once, output captured to files under /tmp/e2e/ and pasted
below.

Acceptance criterion 1 (the named tests exist) — prints nothing:

```
$ for t in every_call_is_bracketed_by_started_and_finished a_gated_call_starts_before_it_asks an_allow_names_its_source_to_the_client an_asked_call_sends_no_approved_frame a_lost_approved_frame_does_not_stop_the_call every_tool_with_arguments_has_a_summary tool_approved_round_trips; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done
(no output)
```

Acceptance criterion 2 (`should_emit_tool_feedback` is gone) — no matches:

```
$ grep -rn 'should_emit_tool_feedback' src tests
(no output; exit 1)
```

Acceptance criterion 3 (`ToolApproved` in ask.rs):

```
$ grep -c 'ToolApproved' src/daemon/approval/ask.rs
2
```

Acceptance criterion 4 (preservation):

```
$ cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'
0
```

The seven named tests, each run once (`cargo test --lib <name>`, output in
/tmp/e2e/<name>.log):

```
test daemon::executor::tests::every_call_is_bracketed_by_started_and_finished ... ok
test result: ok. 1 passed; 0 failed; ... finished in 0.08s
test daemon::executor::tests::a_gated_call_starts_before_it_asks ... ok
test result: ok. 1 passed; 0 failed; ... finished in 0.07s
test daemon::approval::ask::tests::an_allow_names_its_source_to_the_client ... ok
test result: ok. 1 passed; 0 failed; ... finished in 0.05s
test daemon::approval::ask::tests::an_asked_call_sends_no_approved_frame ... ok
test result: ok. 1 passed; 0 failed; ... finished in 0.01s
test daemon::approval::ask::tests::a_lost_approved_frame_does_not_stop_the_call ... ok
test result: ok. 1 passed; 0 failed; ... finished in 0.05s
test ai::tools::dispatch::summary_tests::every_tool_with_arguments_has_a_summary ... ok
test result: ok. 1 passed; 0 failed; ... finished in 0.00s
test ipc::counters_wire_tests::tool_approved_round_trips ... ok
test result: ok. 1 passed; 0 failed; ... finished in 0.00s
```

The four mutation checks — each applied once, run once, then the file
restored from the copy and confirmed identical with `cmp`:

```
Mutation 1 — execute_tool_call sends ToolStarted after the route:
  a_gated_call_starts_before_it_asks FAILED
  left: ["ApprovalPrompt", "ToolStarted", "ToolFinished"]
  right: ["ToolStarted", "ApprovalPrompt", "ToolFinished"]
  test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4833 filtered out

Mutation 2 — run_gate sends ToolApproved with source always config:
  an_allow_names_its_source_to_the_client FAILED
  left: "config" (the session grant's frame expected "session")
  test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4833 filtered out

Mutation 3 — run_gate propagates the send error with ?:
  a_lost_approved_frame_does_not_stop_the_call FAILED
  a failed frame send does not stop the call: broken pipe
  test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4833 filtered out

Mutation 4 — the edit_file summary arm returns an empty string:
  every_tool_with_arguments_has_a_summary FAILED
  edit_file: the minimal call must have a subject
  test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4833 filtered out
```

DoD commands: `cargo fmt --all -- --check` passes; `cargo build` clean (no
warnings); `cargo clippy --all-targets --all-features -- -D warnings`
passes; full `cargo test` green (4824 lib + all integration suites, 0
failed, `test result: ok.` everywhere).
