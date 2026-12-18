# Phase 05c1 — gate-schedules: the four schedule tools through the one gate

**Milestone:** M51 — One approval gate
**Status:** done
**Drafted:** 2026-12-18
**Depends on:** phase 05b2 (its helper `knowledge/artifact_gate.rs` is reused here; its tests file is the model)
**Estimated diff:** about +450 lines, most of it tests. There are three call sites, two arguments threaded down, and a new tests file.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-18 — drafted (todo).
- 2026-12-18 — dispatched: complete (214 turns); reviewed: done (approved_first_try).

## Goal

Four tools ask through the daemon's one gate and show the one `ApprovalPrompt` panel instead of `ScheduleWritePrompt` / `ScheduleRemovePrompt`: `schedule_command`, `update_schedule`, `cancel_schedule` and `delete_schedule`.

- `[approvals] schedules` decides them.
- A session grant covers one operation: `create`, `update`, `cancel` or `delete`.
- An unattended turn is refused instead of asked.

## You have 1200 turns (max_turns). Use them efficiently.

Every fact below is already verified, so do not re-derive any of it. Do not read `src/cli/`: the client already shows `ApprovalPrompt`. **Make the three edits below first, in order, before reading anything they do not name. Make edit 1 by turn 5.**

**Edit 1.**
- Add `sessions: &crate::daemon::session::SessionStore` and `human: bool` as the last two parameters of `dispatch_schedule::dispatch` (`src/daemon/executor/dispatch_schedule.rs`).
- In `route.rs`'s `CallKind::Schedule` arm, pass `sessions,` and `ctx.human,` after `schedule_store`. Its `Artifact` neighbour already passes the same two.
- Run `cargo build`.

**Edit 2.**
- In `src/daemon/executor/knowledge/mod.rs`, declare the helper module as `pub(in crate::daemon::executor) mod artifact_gate;`.
- In `knowledge/artifact_gate.rs`, widen `Asker` (and its fields), `gate_call` and `ask` to `pub(in crate::daemon::executor)`.
- Change nothing else in that file. **Write no new gate helper:** `schedule.rs` calls `gate_call` and `ask`.

**Edit 3.**
- Convert `run_schedule_command` (`src/daemon/executor/schedule.rs`): replace its send-prompt-and-read-reply block with `gate_call` + `ask`, in the 05b2 shape: `if let Err(outcome) = ask(&call, sessions, client).await? { …denied event…; return Ok(outcome); }`.
- Then thread `sessions` and `human` from `dispatch_schedule`.
- Run `cargo test --lib daemon::executor::schedule` and fix its inline tests (Fact 6).

Then do `update_schedule` and `remove_schedule` the same way, then write the new tests.

## Facts (checked at drafting against `f86a600a`)

1. **The three sites, all in `src/daemon/executor/schedule.rs`.** Each sends a frame, reads one line and judges it with `reply_approval`:
   - `run_schedule_command` sends `ScheduleWritePrompt`.
   - `update_schedule` sends `ScheduleWritePrompt` with `change`.
   - `remove_schedule` sends `ScheduleRemovePrompt`. It serves both `cancel_schedule` and `delete_schedule` through its `delete: bool`.
   - Replace each send-and-read with one `gate_call` + `ask`. The engine decides the mode, the offer and the floor; never compute them.
   - **Keep `reply_approval`.** `dispatch_meta.rs` (`spawn_ghost_shell`) still uses it until phase 05c2.
2. **The request.** The gate is `Gate::Schedules` for all four. The scope is the operation:

   | Tool | Scope | Title |
   |---|---|---|
   | `schedule_command` | `"create"` | `"Schedule job"` |
   | `update_schedule` | `"update"` | `"Update scheduled job"` |
   | `cancel_schedule` | `"cancel"` | `"Cancel scheduled job"` |
   | `delete_schedule` | `"delete"` | `"Delete scheduled job"` |
3. **The panel.** Every fact the old frame carried appears in the panel:
   - `where_label`: the job's name.
   - `name` (`gate_call`'s subject): the job's name.
   - `lines` (push onto `call.lines`):
     - `kind: <the kind's describe()>`;
     - `action: <the action text the old frame sent>`, with the sandbox clause for a create, as today;
     - for an update, `change: <the old frame's change text>`;
     - for a cancel or delete, `job: <job id>`.
4. **Outcomes.**
   - On `Ok(())` the site runs exactly as an approval does today.
   - On `Err(outcome)`, log the site's denied `command_approval` event as today, then return the outcome. `ask` already maps `Refused` to `Result` and `Redirect` to `UserMessage`.
   - Keep every success event (`job_scheduled`, `schedule_updated`, `job_deleted`, `job_canceled`) on the approved path only.
5. **`human` and the store.** Add exactly two parameters, `sessions` and `human`, as plain parameters:
   - to `dispatch_schedule::dispatch`;
   - to `run_schedule_command`, `update_schedule`, `cancel_schedule`, `delete_schedule` and `remove_schedule`.

   `gate_call`'s `Asker` takes `session_id` and `human` from them.
   - **Add no other struct or argument-grouping type, and move no other arm.**
   - One `#[allow(clippy::too_many_arguments)]` per function that crosses clippy's limit of 7 is acceptable.
   - `route.rs`'s `route` grows when `cargo fmt` splits the `Schedule` arm. Set its `tests/hygiene_allowlist.txt` count to the measured length, and add an M51 phase-05c1 reason to the comment above it.
6. **Inline-test fallout.** `schedule.rs`'s inline tests answer with `ScheduleWriteResponse` / `ScheduleRemoveResponse` and match the old frames.
   - Switch each to answer `Response::ApprovalPrompt(frame)` with `Request::ApprovalResponse { id, answer }`, where `answer` is `crate::ipc::ApprovalAnswer::{Once, Session, Deny, Redirect { text }}`.
   - Map what each assertion read to the frame's fields: `action`, `kind`, `change` and `name` become `lines` and `subject`; `delete` becomes the scope (`frame.session_offer`).
   - **Never weaken or delete an assertion.**
7. **Test seam.**
   - `crate::daemon::executor::command_gate::approvals_guard(cfg)` sets the `[approvals]` config for the test thread. Call it inside the test after `crate::test_home()`.
   - The `schedules` field of `ApprovalsConfig` is a `GateSetting`; build one with `GateSetting::new(ApprovalMode::Ask)` (`crate::config::approvals`).
   - A Session grant needs the session in the store: `with_sessions(&store, |s| { s.insert("sess".into(), SessionEntry::new_interactive()); })`.
   - The model to copy is `src/daemon/executor/knowledge/artifact_gate_tests.rs`, including its `run` helper (a `Cursor` client with one scripted reply, frames read back from the written bytes) and its route test.
8. **Caps.**
   - `schedule.rs` is 1823 lines, of which about 1140 are inline tests.
   - Put the new tests in a new file, `src/daemon/executor/schedule_gate_tests.rs`, declared from `schedule.rs` as `#[cfg(test)] #[path = "schedule_gate_tests.rs"] mod gate_tests;`.
9. **The lint-fix hook** deletes imports that only tests use. Import test-only items inside the test module.
10. **Timing.** `cargo test --lib daemon::executor` takes about 95 s; the full lib suite takes about 175 s.

## Closed file list

- `src/daemon/executor/schedule.rs`, `dispatch_schedule.rs`, `route.rs` (the `Schedule` arm's two arguments only), `schedule_gate_tests.rs` (new)
- `src/daemon/executor/knowledge/mod.rs` and `knowledge/artifact_gate.rs` (visibility only)
- `tests/hygiene_allowlist.txt` (`route`'s count, measured, with a reason)
- this phase doc, and the M51 README row

## Tests (named; none exists today; in `schedule_gate_tests.rs`)

Each test drives the **real** function. It uses a client that records every `ApprovalPrompt` frame and answers with the test's scripted reply. It sets its mode through `approvals_guard`, and moves HOME first (`crate::test_home()`).

- `a_schedule_create_asks_the_schedules_gate_by_operation`: under `schedules = "ask"`, `schedule_command` sends one frame.
  - The frame has gate `schedules`, offer `create`, and a `lines` entry naming the action.
  - A `Session` answer creates the job.
  - A second `schedule_command` creates a job with no frame.
  - A `cancel_schedule` of a job sends a frame with offer `cancel`.
- `an_update_panel_names_its_change`: `update_schedule` of a script job from `inherit` to `host` sends one frame.
  - The frame has offer `update` and a `lines` entry containing `inherit` and `host`.
  - A `Deny` answer leaves the job's sandbox unchanged.
- `cancel_and_delete_ask_by_operation`: `cancel_schedule` and `delete_schedule` each send one frame.
  - The offers are `cancel` and `delete`, and `lines` names the job id.
  - A `Once` answer cancels or deletes as today.
  - A `Session` answer on a cancel covers the next cancel with no frame, and does not cover a delete.
- `schedule_gates_follow_allow_and_deny`:
  - Under `schedules = "allow"`, `schedule_command` creates with no frame.
  - Under `"deny"`, it is refused with no frame and the text contains `schedules`, and no job is added.
- `an_unattended_schedule_call_refuses`: each of the four tools, with `human = false` under `ask`, is refused with no frame. Nothing is added, changed, cancelled or deleted, and the text contains `/approvals`.
- `a_schedule_redirect_becomes_a_user_message`: a `Redirect { text }` answer to `schedule_command` returns `ToolCallOutcome::UserMessage(text)` and adds no job.
- `the_schedule_route_carries_the_turns_human`: each of the four tools through `execute_tool_call`, with a `SessionCtx` whose `human` is `false` under `ask`, is refused with no frame. Model it on `the_artifact_route_carries_the_turns_human`.

## Mutation checks (run each once; copy the file first, restore from the copy, and confirm with `cmp`; the named test must FAIL)

1. `run_schedule_command` uses scope `"update"` → `a_schedule_create_asks_the_schedules_gate_by_operation` fails.
2. `remove_schedule` uses `"cancel"` for a delete → `cancel_and_delete_ask_by_operation` fails.
3. At each of the three sites in turn, the `Asker` gets `human: true` → `an_unattended_schedule_call_refuses` fails, all three times.
4. `route.rs` passes `true` instead of `ctx.human` → `the_schedule_route_carries_the_turns_human` fails.
5. In each of `dispatch_schedule.rs`'s four gated arms in turn, pass `true` instead of `human` → `the_schedule_route_carries_the_turns_human` fails, all four times.

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed your tasks from the Facts in order.
2. **Implement.**
   - The two arguments.
   - The three sites.
   - The inline-test fallout.
   - The new tests.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run every mutation check.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in a_schedule_create_asks_the_schedules_gate_by_operation an_update_panel_names_its_change cancel_and_delete_ask_by_operation schedule_gates_follow_allow_and_deny an_unattended_schedule_call_refuses a_schedule_redirect_becomes_a_user_message the_schedule_route_carries_the_turns_human; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `grep -cE 'Response::Schedule(Write|Remove)Prompt|reply_approval\(' src/daemon/executor/schedule.rs | grep -v '^0$'` prints nothing.
3. `grep -c 'Gate::Schedules' src/daemon/executor/schedule.rs` prints a number of at least `3`.
4. `git diff f86a600a -- src/daemon/executor/knowledge/artifact_gate.rs | grep '^[+-][^+-]' | grep -v 'pub(in crate::daemon::executor)\|^-.*pub(super)\|^-    pub \|^+    pub(in'` prints nothing (visibility only).
5. (Preservation) `grep -rl 'reply_approval(' src/daemon/executor | sort` still lists `dispatch_meta.rs` and `prompt_reply.rs`.
6. (Preservation) `grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs` prints `1`.
7. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- None beyond the closed file list. No new dependency.

## Out of scope

- `spawn_ghost_shell` and MCP calls (phase 05c2).
- `list_schedules` (never asked).
- Removing the old frames, their responses and the client's arms (phase 06).

## Update Log

### Update — 2026-12-18 18:20 (started)

Work has begun on phase 05c1: threading `sessions` and `human` into the
schedule tools and converting the three prompt sites to `gate_call` + `ask`.

### Update — 2026-12-18 19:20 (end-to-end verification)

**End-to-end verification** (all seven acceptance criteria, run from `bash -c`, once):

- AC1 (all seven named tests exist):
  ```
  $ for t in a_schedule_create_asks_the_schedules_gate_by_operation an_update_panel_names_its_change cancel_and_delete_ask_by_operation schedule_gates_follow_allow_and_deny an_unattended_schedule_call_refuses a_schedule_redirect_becomes_a_user_message the_schedule_route_carries_the_turns_human; do grep -rqE "fn $t\b" src || echo "missing: $t"; done
  (no output)
  ```
- AC2 (no old prompt frames or `reply_approval` left in schedule.rs):
  ```
  $ grep -cE 'Response::Schedule(Write|Remove)Prompt|reply_approval\(' src/daemon/executor/schedule.rs | grep -v '^0$'
  (no output)
  ```
- AC3 (the gate literal landed): `grep -c 'Gate::Schedules' src/daemon/executor/schedule.rs` → `3`
- AC4 (artifact_gate.rs touched by visibility only):
  ```
  $ git diff f86a600a -- src/daemon/executor/knowledge/artifact_gate.rs | grep '^[+-][^+-]' | grep -v 'pub(in crate::daemon::executor)\|^-.*pub(super)\|^-    pub \|^+    pub(in'
  (no output)
  ```
- AC5 (preservation): `grep -rl 'reply_approval(' src/daemon/executor | sort` →
  `dispatch_meta.rs`, `prompt_reply.rs`
- AC6 (preservation): `grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs` → `1`
- AC7 (preservation): `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0`
  (exit status 1 from `grep -c` returning 0, i.e. zero failing suites)

Positive control for the end-to-end checks: the same grep shapes *fail* on the
pre-phase tree (AC2 printed `12`, AC1 printed all seven tests missing), so the
checks measure the change, not silence.

**Mutation checks** (each run once; named test must FAIL; file restored from a
copy and confirmed identical with `diff` after each):

1. `run_schedule_command` uses scope `"update"` →
   `a_schedule_create_asks_the_schedules_gate_by_operation` —
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4848 filtered out`
2. `remove_schedule` uses `"cancel"` for a delete →
   `cancel_and_delete_ask_by_operation` —
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4848 filtered out`
3. `Asker` gets `human: true` at each of the three sites in turn →
   `an_unattended_schedule_call_refuses` FAILED all three times —
   `test result: FAILED. 0 passed; 1 failed; …` (x3)
4. `route.rs` passes `true` instead of `ctx.human` →
   `the_schedule_route_carries_the_turns_human` —
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4848 filtered out`
5. Each of `dispatch_schedule.rs`'s four gated arms passes `true` instead of
   `human` → `the_schedule_route_carries_the_turns_human` FAILED all four times —
   `test result: FAILED. 0 passed; 1 failed; …` (x4)

**Gate commands:** `cargo fmt --all -- --check` clean; `cargo build` zero
warnings; `cargo clippy --all-targets --all-features -- -D warnings` clean;
`cargo test` all suites `ok.` (lib: `4839 passed; 0 failed; 10 ignored`).

### Update — 2026-12-18 19:23 (complete, server-authored)

**Summary:** Phase 05c1 is implemented and committed (`119da90e` code + `docs:` evidence commit). The four schedule tools — `schedule_command`, `update_schedule`, `cancel_schedule` and `delete_schedule` — now ask through the one gate (`Gate::Schedules`, scope = the operation: create/update/cancel/delete) via 05b2's `gate_call` + `ask`, replacing the `ScheduleWritePrompt`/`ScheduleRemovePrompt` send-and-read blocks. `sessions` and `human` are threaded from `route.rs`'s `Schedule` arm through `dispatch_schedule::dispatch` into all five schedule functions; `knowledge/artifact_gate.rs` was widened to `pub(in crate::daemon::executor)` with no other change; `reply_approval` and the old frames remain for `dispatch_meta.rs` (phase 05c2). The three inline-test sites were converted to answer `Response::ApprovalPrompt` / `Request::ApprovalResponse` with no assertion weakened, and the seven named tests live in the new `schedule_gate_tests.rs` (declared `#[cfg(test)] #[path = ...] mod gate_tests;` from `schedule.rs`).

**Notes for review**

- All 10 mutation checks fail their named test as required (scope mutation, delete-scope mutation, three `human: true` site mutations, the route mutation, and all four `dispatch_schedule` arm mutations).
- End-to-end verification: all seven acceptance criteria pass against the real tree (AC1 no missing tests, AC2 zero old-frame matches, AC3 `Gate::Schedules` count 3, AC4 visibility-only diff, AC5/AC6/AC7 preservation checks clean); a positive control confirms the greps fail on the pre-phase tree. Gate commands: fmt check clean, build zero warnings, clippy `-D warnings` clean, full `cargo test` all suites ok (lib 4839 passed, 0 failed).
- Adaptations worth noting: `route.rs`'s `Schedule` arm grew under `cargo fmt`, so `tests/hygiene_allowlist.txt`'s `route` count was raised 206 → 216 with an M51 phase-05c1 reason, as the spec anticipated. `update_schedule`'s ghost/no-change/unknown-id refusals all happen before any prompt, unchanged. The spec's example `Asker` field-set matched the 05b2 helper exactly; no deviations from the spec's API sketch were needed.
- Phase doc status left at `in-progress` with no `(complete)` entry, per the contract.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


TEST
e_server ... ok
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
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.81s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.22.0 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 10.06s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-87c51c567bcfb538)
kill: (1021453): No such process
kill: (-1022142): No such process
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
- `docs/dev/milestones/M51-approvals/phase-05c1-gate-schedules.md` — +59 -1
- `src/daemon/executor/dispatch_schedule.rs` — +11 -0
- `src/daemon/executor/knowledge/artifact_gate.rs` — +3 -3
- `src/daemon/executor/knowledge/mod.rs` — +1 -1
- `src/daemon/executor/route.rs` — +11 -1
- `src/daemon/executor/schedule.rs` — +282 -178
- `src/daemon/executor/schedule_gate_tests.rs` — +662 -0
- `tests/hygiene_allowlist.txt` — +3 -1

**Commit:** bdb35a0ec46608576d9140404e86dfbd940774dc

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-18

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash (214 turns, one run)
- **Scope deviations:** none
- **Independent re-run (reviewer):** `cargo fmt --all -- --check` clean; `cargo build` clean; `cargo clippy --all-targets --all-features -- -D warnings` clean; `cargo test` every suite `ok.` (lib `4839 passed; 0 failed; 10 ignored`). Acceptance criteria 1–7 re-run: as the Update Log records. Mutation checks 1, 2, 3 (the `update_schedule` site), 4 and 5 (the first arm) re-run from scratchpad copies: each named test FAILED (`test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4848 filtered out`), and each file was restored and confirmed identical with `cmp`. The real-HOME leak check (`find ~/.daemoneye -newer <marker> -type f -not -path '*/var/*'`) printed nothing.
- **Checks:** the inline tests keep all 97 assertions (97 before, 97 after); the old frames' fields map to `where_label`, `lines` (`kind:`, `action:`, `change:`, `job:`) and `session_offer`. The mismatched-id delete test now asserts the gate's own refusal text (`not approved`, `another prompt`) instead of `denied`. `artifact_gate.rs` changed by visibility only (three `pub(super)` → `pub(in crate::daemon::executor)`). The panels carry every fact `ScheduleWritePrompt` / `ScheduleRemovePrompt` carried. The production `#[allow]`s are the four `clippy::too_many_arguments` Fact 5 authorizes (`dispatch`, `cancel_schedule`, `delete_schedule`, `update_schedule`).
- **Nits (not bounced):**
  - The inline test helper `approval_frame` carries a leftover `#[allow(dead_code)]`. The helper is used, and clippy is clean without the attribute, so it masks nothing.
  - Two negative inline assertions (a ghost job names no sandbox; no clause when the sandbox is disabled) read the `action:` line through `.unwrap_or_default()`, so they would pass vacuously if that line went missing. The positive `action:` assertions elsewhere would catch a dropped line.
  - `an_unattended_schedule_call_refuses` asserts the `/approvals` text on the cancel, delete and update legs, but not on the create leg. That leg is checked by its frame and store assertions.
- **Calibration:**
  - A gate migration that dictates the helper's return shape and the first three edits went through in one run, with no stall. 05c2–05e should keep that shape.
  - When test fallout reads a panel line, say it must fail when the line is missing (`line_of` panics; `unwrap_or_default` does not).
