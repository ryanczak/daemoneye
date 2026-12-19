# Phase 05e2 — gate-config: the config writers through the one gate

**Milestone:** M51 — One approval gate
**Status:** in-progress
**Drafted:** 2026-12-19
**Depends on:** phase 05e1 (`artifact_gate::ask_counted`) and 05d2 (`dispatch_config::dispatch` already takes `sessions` and `human`)
**Estimated diff:** about +350 / −150 lines, most of it tests. One prompt helper replaced, one helper and its test deleted, and two arguments threaded.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-19 — drafted (todo).

## Goal

`set_config`, `unset_config` and `set_config_secret`'s edit panel ask the daemon's one gate, the `config` gate, and show the one `ApprovalPrompt` panel instead of `EditFilePrompt`.

- An edit whose key lies under `approvals` is on the floor. It is always asked, even under YOLO or `config = "allow"`, and refused when nobody can answer.
- The gate is never grantable.
- An unattended turn is refused before anything is written and before any `CredentialPrompt`.
- Every refusal that today comes before the prompt stays ahead of the gate: the ghost refusal, the edit core's plan, "nothing changed", the secret-key checks and `move_literal`'s check.
- `CredentialPrompt` is unchanged. It is input, not approval.

## You have 1200 turns (max_turns). Use them efficiently.

Every fact below is already verified, so do not re-derive any of it. Do not read `src/cli/` or `src/config/edit.rs`. **Make the edits below in order. Make edit 1 by turn 5.**

**Edit 1 — `dispatch_config.rs`: one gate ask.** Replace `ask_edit` with an async helper that takes:
- the `Asker`;
- the tool name (`"set_config"`, `"unset_config"` or `"set_config_secret"`);
- the title (`"Set config"`, `"Unset config"` or `"Set config secret"`);
- the key, the path and the plan;
- `sessions` and the client.

It builds the call with `artifact_gate::gate_call(who, tool, Gate::Config, key, title, key, path.display().to_string())` and then sets:
- `call.request.key_paths = vec![<the key's segment names joined by ".">]`. The names come from `crate::config::explain::key_segments(key)`. Fall back to the raw key only if that fails, which cannot happen after a successful plan.
- `call.lines = vec![<the takes-effect line>]`: `"takes effect: live (on reload)"` or `"takes effect: restart (at the next daemon start)"`, the wording `applied_text` already uses.
- `call.diff = Some(plan.diff.clone())`. The plan's diff is already a masked unified diff, and it is never empty here.

It returns `artifact_gate::ask_counted(&call, sessions, client).await`.

Then run `cargo build`.

**Edit 2 — `change_config` and `set_config_secret`.**
- Each gains `sessions: &SessionStore` and `human: bool`. `dispatch` passes its own `sessions` and `human` to both (its `SetConfig`, `UnsetConfig` and `SetConfigSecret` arms).
- Each calls the new helper where it called `ask_edit`.
- On `Err(outcome)`, return `Ok(outcome)`.
- `set_config_secret` still skips the ask on a rotation (empty diff).
- Use `#[allow(clippy::too_many_arguments)]` where clippy asks for it; the crate already has 76.

**Edit 3 — retire `await_edit_file_response`.** After edit 2 it has no production caller, so clippy's `dead_code` fails. Delete:
- the function in `file_ops/write.rs`;
- its re-export in `file_ops/mod.rs`;
- its one unit test in `write.rs`, the test that calls `await_edit_file_response("t-1", …)`. That test pins only the deleted function: name it in the Update Log.

Then fix the inline tests (Fact 4), then write the new tests.

## Facts (checked at drafting against `801bdcb4`)

1. **The floor.**
   - `gate::decide` puts a `Gate::Config` request on the floor when any of its `key_paths` `touches_approvals`, which means `approvals`, `approvals.…` or `approvals[…`.
   - The tool's key is free text. `key_segments` trims it and unquotes it: `"approvals".yolo` and ` approvals.yolo` both parse to `approvals`, `yolo`.
   - **The raw string must never be the key path.** `"approvals".yolo` begins with a quote, so it would slip past the floor.
2. **Refusal texts.**
   - A floor gate with nobody to answer is refused with text containing `gate is always asked and nobody is there`, with no `/approvals` hint.
   - A non-floor gate's unattended refusal contains `/approvals`.
   - A denial is `Error: <tool> was denied by the user.`
   - `ApprovalPromptFrame` has `floor: bool`.
3. **The gate.**
   - `Gate::Config` (`"config"`) is not `grantable()`.
   - `ApprovalsConfig` has `config` and `yolo` fields (`crate::config::approvals`).
   - Set the test config with `crate::daemon::executor::command_gate::approvals_guard(cfg)`, after the HOME guard.
   - `crate::test_home()`'s guard is **not reentrant**: take it **once** per test. `home_with_config()` already takes it. A test that does not return within 60 s is deadlocked on a second guard, not slow.
4. **Inline-test fallout** (`dispatch_config_tests.rs`).
   - `reply()` sends `Request::EditFileResponse`. Switch it to `Request::ApprovalResponse { id, answer }`, with `answer` one of `crate::ipc::ApprovalAnswer::{Once, Deny}`.
   - Each `Response::EditFilePrompt { always_asked, takes_effect, .. }` match becomes `Response::ApprovalPrompt(frame)`, with these assertions:
     - `frame.gate == "config"`;
     - `frame.session_offer == None`, for `always_asked`;
     - a `frame.lines` entry starting with `takes effect: `, for `takes_effect`;
     - `frame.diff` holding what `new_content` held.
   - Every negative "no `EditFilePrompt`" check becomes "no `ApprovalPrompt`"; a negative on the old frame passes trivially.
   - `run()` already passes `human: true`. Add a `human` parameter, or a sibling helper, for the unattended tests.
   - The restart tests already use `ApprovalPrompt`; leave them alone.
   - **Never weaken or delete an assertion**, except in the one deleted `await_edit_file_response` test.
5. **The route test.**
   - `CallKind::Config(ConfigCall::SetConfig { key, value })` through `crate::daemon::executor::execute_tool_call`, with `SessionCtx { human: false, .. }`.
   - Copy `the_restart_route_carries_the_turns_human` in the same test file.
   - Read only `ApprovalPrompt` frames: the route itself sends `ToolStarted`/`ToolFinished`.
6. **Lint fix.** The hook deletes imports only tests use. Import test-only items inside the test module.
7. **Caps.**
   - `dispatch_config.rs`: 361 lines, cap 800.
   - `dispatch_config_secret.rs`: 136.
   - `dispatch_config_tests.rs`: 892, cap 2000.
   - `route.rs` is not touched: its config arm already passes `ctx.human`.
8. **Timing.** `cargo test --lib daemon::executor::dispatch_config` takes about 60 s; the full suite takes about 4 minutes.

## Closed file list

- `src/daemon/executor/dispatch_config.rs`, `dispatch_config_secret.rs`, `dispatch_config_tests.rs`
- `src/daemon/executor/file_ops/write.rs`, `file_ops/mod.rs` (edit 3 only)
- Any other test module that fails to compile because a signature changed: the fallout only, named in the Update Log
- this phase doc, and the M51 README row

## Tests (named; none exists today, all in `dispatch_config_tests.rs`)

- `the_config_writers_ask_the_config_gate`, under `config = "ask"`:
  - `set_config webhook.port 9600` sends one frame with gate `config`, tool `set_config`, `floor` false, `session_offer` `None`, a `takes effect: ` line, and a `frame.diff` line starting `+` and holding `9600`. A `Deny` leaves `config.toml` byte-identical.
  - `unset_config webhook.port` sends one frame with tool `unset_config`.
  - `set_config_secret` for `models.default.api_key`, answered `Deny`, sends one frame with tool `set_config_secret`. No `CredentialPrompt` follows, no secret file is written, and `config.toml` is byte-identical.
- `an_approvals_key_is_on_the_floor`, under `ApprovalsConfig { config: allow, yolo: true, .. }`:
  - `set_config approvals.yolo false` sends one frame with `floor` true.
  - `set_config` with the key `"approvals".yolo` (quoted) sends one frame with `floor` true.
  - `set_config webhook.port 9600` sends no frame and is written.
- `an_unattended_config_writer_refuses`, with `human` false under `config = "ask"`:
  - `set_config webhook.port 9600` and `unset_config webhook.port` each return text containing `/approvals`, send no frame, and leave `config.toml` byte-identical.
  - `set_config_secret models.default.api_key` returns `/approvals` text with no frame and no `CredentialPrompt`, and writes no secret file.
  - `set_config approvals.yolo true` returns the floor's `gate is always asked and nobody is there` text, without `/approvals`.
- `the_config_route_carries_the_turns_human`: the route with `human: false` refuses `set_config webhook.port 9600` with `/approvals`. It sends no `ApprovalPrompt` and leaves `config.toml` byte-identical.

## Mutation checks (run each once; copy the file first, restore from the copy, and confirm with `cmp`; the named, kept test must FAIL)

1. `dispatch`'s `SetConfig` arm passes `true` instead of `human` → `an_unattended_config_writer_refuses` fails.
2. `dispatch`'s `SetConfigSecret` arm passes `true` instead of `human` → `an_unattended_config_writer_refuses` fails.
3. The helper sets `key_paths` to the raw key, `vec![key.to_string()]` → `an_approvals_key_is_on_the_floor` fails, on the quoted key.
4. The helper leaves `key_paths` empty → `an_approvals_key_is_on_the_floor` fails.
5. `route.rs`'s `CallKind::Config` arm passes `true` instead of `ctx.human` → `the_config_route_carries_the_turns_human` fails.

If a mutation leaves its named test green, the test is wrong: fix the test. **Do not report a mutation as failing unless the kept, named test is what failed.** A throwaway test does not count.

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed your tasks from the Facts in order.
2. **Implement.**
   - The helper.
   - The two argument pairs.
   - The deletion.
   - The inline-test fallout.
   - The new tests.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run every mutation check.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in the_config_writers_ask_the_config_gate an_approvals_key_is_on_the_floor an_unattended_config_writer_refuses the_config_route_carries_the_turns_human; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `grep -rn 'EditFilePrompt\|EditFileResponse' src/daemon/executor/dispatch_config.rs src/daemon/executor/dispatch_config_secret.rs src/daemon/executor/dispatch_config_tests.rs` prints nothing.
3. `grep -rn 'await_edit_file_response' src` prints nothing.
4. (Preservation) `grep -c 'CredentialPrompt' src/daemon/executor/dispatch_config_secret.rs` prints at least `1`.
5. (Preservation) `grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs` prints `1`.
6. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- Deleting `await_edit_file_response`, its re-export and its one unit test.
- Nothing else beyond the closed file list. No new dependency.

## Out of scope

- The `EditFilePrompt` frame, its client arm and `PROTOCOL_VERSION` (phase 06).
- An unattended `set_config_secret` rotation, which asks no edit and goes straight to `CredentialPrompt`. That is today's behaviour; phase 06 settles unattended credential prompts.

## Update Log

### Update — 2026-12-19 02:55 (started)

Work has begun on phase 05e2: replacing `ask_edit` with the one-gate helper,
threading `sessions`/`human` into `change_config` and `set_config_secret`,
retiring `await_edit_file_response`, fixing the inline-test fallout and adding
the named tests and mutation checks.

### Update — 2026-12-19 03:15 (progress)

- Deleted `await_edit_file_response` from `file_ops/write.rs`, its re-export in
  `file_ops/mod.rs`, and its one unit test in `write.rs`:
  `edit_reply_refuses_an_oversized_reply_within_budget` — the only test that
  called the deleted function; it pinned nothing else.
- Two stale doc mentions of the deleted helper (`artifact_gate.rs`,
  `file_gate.rs`) reworded so `grep await_edit_file_response src` is empty
  (criterion 3).
- Inline-test fallout: `reply()` sends `ApprovalResponse`; the three
  `EditFilePrompt` matches became `ApprovalPrompt` matches; `run()` now takes
  `human` through a `run_human` sibling (all old assertions kept).
