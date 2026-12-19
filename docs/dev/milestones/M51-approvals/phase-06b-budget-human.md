# Phase 06b — budget-human: the budget exemption only for a human answer

**Milestone:** M51 — One approval gate
**Status:** todo
**Drafted:** 2026-12-19
**Depends on:** phase 06a (the one gate everywhere)
**Estimated diff:** about +300 lines, most of it tests. One new module and two changed functions.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-19 — drafted (todo).

## Goal

Milestone decision 5: **the budget exemption applies only to a human answer.**

Today every call to an approval-gated tool (`APPROVAL_GATED_TOOLS`) skips the per-turn and per-session tool-call caps, on the grounds that a person approved it. Since M51, the gate can approve without a person (`allow`, a session grant, `safe`, YOLO). A YOLO session could therefore run gated tools without limit.

After this phase:

1. A gated call that the gate approves **without** a person counts against the caps: `TurnLoopState.total_turn_call_count` and the session ledger's `tool_calls_this_session`. A person's answer still exempts it.
2. Once a cap is reached, the gate **withholds auto-approval** for a gated call. It asks the person instead. With nobody to answer, the call is refused, and the refusal names the spent budget.
3. Non-gated calls, `deny` and the floor are unchanged. Per-tool caps on gated tools stay ignored; the `[limits] per_tool` warning stays true.

## You have 1200 turns (max_turns). Use them efficiently.

Every fact below is already verified, so do not re-derive any of it. **Make edit 1 by turn 5.**

**Edit 1 — `src/daemon/approval/budget.rs`** (new; declare it in `src/daemon/approval/mod.rs`). One gated call's budget state is carried in a `tokio::task_local!`, so no gate site needs a new argument:
- `with_call_budget(spent: bool, fut) -> (fut's output, auto_approved: bool)` runs `fut` inside the scope and reports whether the gate noted an auto-approval.
- `budget_spent() -> bool` is `false` outside any scope.
- `note_auto_approved()` is a no-op outside any scope.

Carry the flag in an `Arc<AtomicBool>` that the caller keeps a clone of. The conversation loop's future is spawned, so everything held across an `.await` must be `Send`. `tokio`'s `task_local!` needs only the `rt` feature, which `rt-multi-thread` already enables.

Then run `cargo build`.

**Edit 2 — `run_gate`** (`src/daemon/approval/ask.rs`). In the `Decision::Allow(source)` arm:
- When `budget::budget_spent()`, do not approve. Go the ask way with `floor: false` and `not_safe: None`:
  - With nobody to answer (`!call.human`), refuse with `budget_spent_text(call)`: `"Error: <tool> is refused: the tool-call budget for this turn or session is spent ([limits]), and only a person can approve more calls."` Audit it with `decision` `"refused"` and `source` `"budget"`.
  - With a person there, prompt as usual.
- Otherwise call `budget::note_auto_approved()`, then audit and approve as today.

A person's `Once` or `Session` answer is never noted.

**Edit 3 — the conversation loop** (`src/daemon/stream/conversation_helpers.rs`).
- Add `caps_reached(session_count: usize, session_limit: Option<usize>, turn_count: u32, turn_limit: Option<u32>) -> bool`. It is pure and true when either limit is set and its count is at or past it.
- `check_tool_call_budgets` keeps returning `Allowed` at once for an exempt call, but now carries `spent`. Change the enum to `Allowed { hint, spent }`. Compute `spent` with `caps_reached` from the same limits the non-exempt branch reads (`LimitsConfig::cap_usize(max_tool_calls_per_session)`, `LimitsConfig::cap_u32(total_tool_calls_per_turn)`), the session ledger's count, and `state.total_turn_call_count`. A non-exempt call's `spent` is `false`.
- `execute_chat_tool_batch` runs `executor::execute_tool_call(…)` inside `budget::with_call_budget(spent, …)`.
- When the call `is_budget_exempt` and `auto_approved` is true, call a new helper `count_auto_approved(state, sessions, session_id)`. It adds 1 to `state.total_turn_call_count` and, when the session exists, to its ledger's `tool_calls_this_session`.
- A non-exempt call is already counted before it runs. Never count it twice.

**Edit 4 — doc comments.** Update `is_budget_exempt`'s (`src/daemon/stream.rs`) and `APPROVAL_GATED_TOOLS`'s (`src/ai/tools/defs.rs`) to say the exemption holds only when a person answers. Do not change their behaviour, or `doc_truth`.

## Facts (checked at drafting against `e8bd71af`)

1. **Every approval goes through `run_gate`.** `GateOutcome::Approved(ApprovedBy)` already tells `User` apart from `Config` / `Session` / `Safe` / `Yolo` (`ApprovedBy::is_human`).
2. **`run_gate` is awaited inline** in the tool call's own task, under `execute_tool_call`, so a task-local set around `execute_tool_call` is visible to it. Background readers spawn tasks, but they never gate.
3. **Ghost turns** do not go through `execute_chat_tool_batch`, so they never set the scope. Outside a scope the budget is never spent and nothing is noted, so ghost runs are unchanged.
4. **Test seams.**
   - `src/daemon/stream.rs`'s tests already build a `ConversationLoopCtx` with `DaemonState::new_for_test(Config::default())` (`the_chat_tool_call_carries_the_turns_human`), and a `RunLogGuard::start(…)` under `crate::daemon::run::cancel::test_support::HomeGuard` (`record_model_call_logs_the_active_model`).
   - `TurnLoopState` is `Default`.
   - `crate::daemon::executor::command_gate::approvals_guard(cfg)` sets `[approvals]` for the test thread.
   - `write_script` asks the `scripts` gate (`ApprovalsConfig.scripts`) and writes under the test HOME's `~/.daemoneye/scripts/`.
   - **Take exactly one HOME guard per test**; the guards are not reentrant. A test that does not return within 60 s is deadlocked on a second guard, not slow.
5. **Limits.** `ctx.config.limits.max_tool_calls_per_session` and `total_tool_calls_per_turn` are read through `LimitsConfig::cap_usize` / `cap_u32`; read those for what `0` and unset mean. A test that needs a cap sets it on a `Config` it builds itself.
6. **Lint fix.** The hook deletes imports only tests use. Import test-only items inside the test module.
7. **Caps.**
   - `conversation_helpers.rs`: 656 lines.
   - `approval/ask.rs`: 298.
   - `stream.rs`: 667.

   All are under 800. Put the new batch tests in a test file of their own if `stream.rs` would pass 800.
8. **Timing.** `cargo test --lib daemon::stream` takes about 60 s; the full suite takes about 4 minutes.

## Closed file list

- `src/daemon/approval/budget.rs` (new) and `src/daemon/approval/mod.rs`, `ask.rs`, `ask_tests.rs`
- `src/daemon/stream/conversation_helpers.rs`, and `src/daemon/stream.rs` (doc comment and tests)
- `src/ai/tools/defs.rs` (doc comment only)
- A new test file under `src/daemon/stream/` if needed (Fact 7)
- This phase doc, and the M51 README row

## Tests (named; none exists today)

- `an_allowed_call_is_noted_as_auto_approved` (`ask_tests.rs`). Under `scripts = "allow"`, `with_call_budget(false, run_gate(…))` returns `Approved(ApprovedBy::Config)` with `auto_approved` true. A person's `Once` answer under `scripts = "ask"` returns `Approved(ApprovedBy::User)` with `auto_approved` false. `run_gate` outside any scope still approves under `allow`.
- `a_spent_budget_withholds_auto_approval` (`ask_tests.rs`). Under `scripts = "allow"`, and again under `yolo = true`, `with_call_budget(true, …)`:
  - With `human` false, it returns `Refused` with text containing `budget` and sends no frame.
  - With `human` true and a `Once` reply, it sends one `ApprovalPrompt` and returns `Approved(ApprovedBy::User)` with `auto_approved` false.
- `the_caps_are_reached_at_their_limits`. `caps_reached`:
  - true at `(5, Some(5), 0, None)` and at `(0, None, 3, Some(3))`;
  - false at `(4, Some(5), 2, Some(3))` and at `(9, None, 9, None)`.
- `a_gated_call_past_a_cap_is_marked_spent`. `check_tool_call_budgets` for a gated call (`write_script`), on a `Config` with `max_tool_calls_per_session` 1:
  - session ledger at 1 → `Allowed { spent: true, .. }`;
  - ledger at 0 → `spent: false`;
  - a non-gated call (`read_file`) always → `spent: false`.
- `the_batch_counts_an_auto_approved_gated_call`. `execute_chat_tool_batch` with one `write_script` call under `scripts = "allow"` (session `s1`, ledger at 0, no caps) writes the script. Afterwards `state.total_turn_call_count == 1` and the ledger's `tool_calls_this_session == 1`.
- `the_batch_refuses_a_gated_call_once_the_budget_is_spent`. The same call, under `scripts = "allow"`, with `human` false, `max_tool_calls_per_session` 1 and the ledger at 1. The tool result contains `budget`, no script is written, and the ledger stays at 1.

## Mutation checks (run each once; copy the file first, restore from the copy, and confirm with `cmp`; the named, kept test must FAIL)

1. `run_gate` ignores `budget_spent()` → `a_spent_budget_withholds_auto_approval` fails.
2. `run_gate` never calls `note_auto_approved()` → `an_allowed_call_is_noted_as_auto_approved` fails.
3. `caps_reached` compares with `>` instead of `>=` → `the_caps_are_reached_at_their_limits` fails.
4. `check_tool_call_budgets`'s exempt branch always returns `spent: false` → `a_gated_call_past_a_cap_is_marked_spent` fails.
5. `execute_chat_tool_batch` passes `false` to `with_call_budget` → `the_batch_refuses_a_gated_call_once_the_budget_is_spent` fails.
6. `count_auto_approved` is not called → `the_batch_counts_an_auto_approved_gated_call` fails.

**Do not report a mutation as failing unless the kept, named test is what failed.**

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed tasks per edit.
2. **Implement** edits 1–4 and the six tests.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run every mutation check.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in an_allowed_call_is_noted_as_auto_approved a_spent_budget_withholds_auto_approval the_caps_are_reached_at_their_limits a_gated_call_past_a_cap_is_marked_spent the_batch_counts_an_auto_approved_gated_call the_batch_refuses_a_gated_call_once_the_budget_is_spent; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `grep -c 'task_local' src/daemon/approval/budget.rs` prints at least `1`.
3. `grep -c 'with_call_budget' src/daemon/stream/conversation_helpers.rs` prints at least `1`.
4. (Preservation) `grep -c 'APPROVAL_GATED_TOOLS' src/config/shells.rs` prints `1`.
5. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- The new module `src/daemon/approval/budget.rs`.
- No new dependency.

## Out of scope

- `SessionApproval`, `/approvals`, the status bar and the panel's diff styling (phase 07).
- `CLAUDE.md`, `README.md` and `docs/` (phase 08).
- The ghost turn loop's budgets.

## Update Log
