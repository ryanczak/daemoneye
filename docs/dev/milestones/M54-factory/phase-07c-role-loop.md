# Phase 07c: the role loop core

**Milestone:** M54 — Factory foundations
**Status:** done
**Depends on:** 07a, 07b
**Estimated diff:** ~650 lines, more than half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

An architect or reviewer step is one headless conversation with a model. The loop calls `AiClient::chat`, runs the role's tool calls, and ends when the role submits its result through its result tool (07a) or when something stops it. This phase builds that loop in the `factory` layer, plus a scripted test client. It runs no real tool: the calls go through a trait that 07d implements. Nothing calls the loop yet; 07e wires it into the runner.

## Behaviour

### The surface (`src/factory/role_loop.rs`, new)

- **`#[async_trait] pub trait RoleTools: Send + Sync { async fn run(&self, call: &PendingCall) -> String; }`** runs one call and returns the text the model sees as that call's result.
- **`pub struct RoleStep`** holds:
  - `role: Role`, `system_prompt: String`, `brief: String` (the first user message);
  - `tools: Vec<String>`, the `TOOLS` names the step renders;
  - `max_turns: usize`, `cost_left_usd: Option<f64>` (what the run's cap leaves), `milestone_dir: String` (for `parse_architect_result`).
- **`pub struct RoleCost<'a>`** holds:
  - `model_entry: &'a ModelEntry`, `spend: &'a SpendLedger`, `config: &'a Config`;
  - `run_id: &'a str`, the factory run id.
- **`pub enum StepEnd`** has these variants:
  - `Architect(ArchitectResult)` and `Review(ReviewResult)`;
  - `InvalidResult(String)` and `NoResult`;
  - `TurnBudget`, `CostCap { spent_usd: f64 }` and `DailyCap(String)`;
  - `Quota(String)`, `Infra(String)` and `Rejected(String)`.
- **`pub struct StepReport { pub end: StepEnd, pub turns: usize, pub cost_usd: f64 }`**.
- **`pub async fn run_role_step(client: &dyn AiClient, tools: &dyn RoleTools, step: &RoleStep, cost: &RoleCost<'_>) -> StepReport`**.

The loop only reports how the step ended. 07e maps each end to a ledger outcome or a park.

### One turn

A turn is one `chat` call. The history starts as one user message holding the brief.

1. **The daily cap.** Call `cost.spend.cost_gate(cost.config, SpendPath::Factory)` before the call. `Err(m)` ends the step `DailyCap(m)`, and the model is not called. Add `SpendPath::Factory` with the label `"factory"`.
2. **Compaction.** Run `compact_history` (below) on the history.
3. **The call.** Call `chat(system_prompt, history, tx, true, selection)`:
   - `selection` is `ToolSelection { loaded: vec![], dynamic: result_tools(role), only: Some(step.tools.clone()) }`;
   - await `chat`, then drain the unbounded receiver: the events are buffered, and nothing streams to a person.
4. **How a call fails.**
   - `chat` returns `Err(e)`. Read `provider_failure(&e)`:
     - `Quota` or `RateLimited` ends the step `Quota`;
     - `Unavailable`, or no `ProviderFailure` at all (transport, circuit open), ends it `Infra`;
     - `Rejected` ends it `Rejected`.
     - Each end carries the error's text.
   - An `AiEvent::Error(m)` ends the step `Infra(m)`.
   - `Ok` with no `Done` ends it `Infra`, with a message saying the stream ended without finishing.
5. **The cost.** `Done(usage)` goes through `emit_cost`:
   - the attribution is `agent_name` `factory-architect` or `factory-reviewer`, `is_ghost: false`, no parent;
   - `session_id` is `"-"`, `run_id` is `cost.run_id`, `now` is `Utc::now()`;
   - the record's `total_cost_usd` adds to `StepReport.cost_usd`.
6. **The reply.** The `Token` text is the assistant content. The calls are:
   - every `AiEvent::Tool(call)`;
   - every `AiEvent::ToolCall`, as a `CallKind::Foreground` call with no shell and no host. With `interactive: true`, it becomes an `InvalidArgs` call whose error says a factory step cannot launch a program that does not exit.
   - `Notice` is logged at info.

   Push the assistant message with its `tool_calls` (`to_tool_call`), in the shape a ghost turn uses: `persist_ghost_turn_message` in `src/daemon/ghost/turn_helpers.rs`.
7. **The calls, in order.**
   - **The role's own result tool:** parse it with `parse_architect_result(&arguments, &milestone_dir)` or `parse_review_result(&arguments)`.
     - `Ok` ends the step with the result. Calls after it in the same reply are not run.
     - The first `Err(e)` in the step becomes that call's result, `Error: {e}`, and the loop goes on.
     - A second `Err` in the step ends it `InvalidResult(e)`.
   - **A name that is neither in `step.tools` nor the role's result tool**, the other role's result tool included: not run. The result says `{name}` is not available in this step.
   - **Any other call:** `tools.run(&call).await`.

   Push one user message carrying one `ToolResult` per call, in call order.
8. **A reply with no calls.** Push a user message telling the role to call its result tool (`submit_phase_doc` or `submit_review`, by name) to end the step. A second call-free reply in a row ends the step `NoResult`. A reply with calls resets that count.
9. **The run's cap.** After the turn, when `cost_left_usd` is `Some(left)` and `cost_usd >= left`, the step ends `CostCap { spent_usd: cost_usd }`. A valid result in the same turn wins over the cap.
10. **The turn budget.** When `turns` reaches `max_turns` with no end, the step ends `TurnBudget`.

### Compaction (`compact_history`, `pub(crate)`)

`pub(crate) const ROLE_HISTORY_CAP: usize = 600_000` bytes. `compact_history(history: &mut [Message], cap: usize)` measures each message's `content`, each tool call's `arguments` and each tool result's `content`.
- While the total is over `cap`, it replaces the oldest tool result's content with `[elided: N bytes of earlier output; run the call again if you need it]`.
- The brief (message 0) and the last two messages are never touched, and an elided result is not elided again.
- When nothing more can be elided, the history is left as it is.

### `classify` reads a numeric code (`src/ai/retry_class.rs`)

07b's `classify` ignores a numeric `error.code`. `is_transient` uses one when there is no status, as in a Gemini frame `{"code": 503}`. Make `classify` fall back to it the same way: such a frame with code 503 gives `Unavailable`, 429 gives `RateLimited`, and 400 gives `Rejected`. `is_transient` must not change.

## Scope

**Scoping hints.** The closed file list:
- `src/factory/role_loop.rs` and `src/factory/role_loop_tests.rs`, both new, wired like `roles.rs` and its `#[path]` test module;
- `src/factory/mod.rs`: one `pub mod` line;
- `src/cost/spend.rs`: the `SpendPath::Factory` variant and its label;
- `src/ai/retry_class.rs`: the numeric-code fallback and one test;
- this phase doc.

**File caps.** `role_loop.rs` should stay well under the 800-line production cap and the 150-line function cap, so split `run_role_step` into helpers at the seams above. If a file goes over, add an allowlist line with the reason. Edit an existing count in place; never add a second line for the same file.

Make your first edit by turn 10, then work in this order:
1. `SpendPath::Factory`, and `classify`'s fallback with its test;
2. the types and `compact_history` with its test;
3. `run_role_step`;
4. the scripted client and the loop tests.

Run `cargo build` after each step. You have 1200 turns; use them efficiently.

**Facts, so you need not look them up.**
- **Layers.** `factory` is layer 4 and `cost` is in that layer too. `ai` (1) and `config` (3) are below it. `src/factory` must not name `crate::daemon`; `tests/layering.rs` fails if it does. So do not call ghost helpers: copy the shape.
- **APIs.**
  - `AiClient::chat(&self, system_prompt: &str, messages: Vec<Message>, tx: UnboundedSender<AiEvent>, use_tools: bool, tools: ToolSelection) -> Result<()>`;
  - `crate::ai::retry_class` is a `pub mod`: `provider_failure`, `FailureKind` and `ProviderFailure::new(kind, status, message)` (`pub(crate)`) are reachable at that path;
  - `emit_cost(CostCall { model_entry, usage, attribution, session_id, run_id, now, spend }) -> CostRecord` and `CostAttribution` are in `src/cost.rs`;
  - `SpendLedger::new()` and `cost_gate(&self, config, path)` are in `src/cost/spend.rs`. `[budget] max_cost_per_day` is an `f64`, and 0 means no cap.
- **Calls.**
  - `CallKind::Mcp { name: String, arguments: serde_json::Value }` is what 07b gives a result-tool call.
  - `PendingCall::wire_name()` is the name a call was made under; compare it with `step.tools`. `PendingCall::from_tool_event` unwraps `AiEvent::Tool`, and `CallKind::Foreground { cmd, shell, host, timeout_secs, interactive }` is `run_terminal_command`.
  - `result_tools(role)`, `parse_architect_result` and `parse_review_result` are in `src/factory/roles.rs`.
- **The test HOME.** `emit_cost` and `cost_gate` write events, and `SpendLedger::new()` seeds from the event log, so every loop test takes `crate::test_home_guard()` once, at its start. It is non-reentrant, so never take it twice in one test. `#[tokio::test]` runs on the test's own thread, which the guard needs.
- **Prices in tests.** A `ModelEntry` with per-Mtok prices set gives a known cost. `src/config/factory_rexymcp_tests.rs`'s `entry` helper shows how to build one.
- **The lint_fix hook** deletes test-only imports from production files after each write. Keep test imports in `role_loop_tests.rs`.
- **The real daemon:** never stop, start or restart the real daemon. Nothing here needs one.

## Spec

1. **Break down** the work: the spend path, the `classify` fallback, the types, compaction, the loop, the scripted client, the tests.
2. **Implement** it. The scripted client lives in `role_loop_tests.rs`:
   - it holds a queue of scripted replies, each either a list of `AiEvent`s to send or an error to return;
   - it records the `messages` and `ToolSelection` of each call;
   - a fake `RoleTools` records the calls it runs and answers each with a fixed text.

   The tests have fixed names. All but the last two are in `role_loop_tests.rs`:
   - `a_valid_result_ends_the_step`:
     - a reviewer step whose first reply calls `read_file`, and whose second calls `submit_review` with a valid approval, ends `Review` with that verdict after 2 turns;
     - the fake ran `read_file` once;
     - the second call's messages hold the assistant's `read_file` call and its result text;
     - each call's selection had `only == Some(step.tools)`, empty `loaded`, and `dynamic` named exactly `submit_review`.
   - `a_refused_result_gets_one_retry`:
     - an invalid `submit_review` (verdict `"maybe"`) and then a valid one ends `Review`, and the second call's last message carries a tool result starting `Error:`;
     - two invalid ones end `InvalidResult`.
   - `a_tool_outside_the_step_is_refused_unrun`:
     - a reviewer reply calling `list_shells` (not in `step.tools`) and `submit_phase_doc` runs neither through the fake;
     - each result names its tool and says it is not available.
   - `text_without_a_result_is_reminded_then_ends`:
     - two call-free replies end `NoResult` after 2 turns;
     - the second call's last message is a user message naming `submit_review`.
   - `the_turn_budget_ends_the_step`: with `max_turns: 3` and every reply calling `read_file`, the step ends `TurnBudget` with `turns == 3` and three client calls.
   - `the_cost_cap_ends_the_step`:
     - with prices set and each reply's `Done` carrying usage, a `cost_left_usd` below one turn's cost ends `CostCap` after one turn, with `cost_usd > 0`;
     - the same cap with a valid result in that first reply ends `Review`.
   - `provider_failures_end_the_step_by_kind`:
     - `chat` errors carrying a `ProviderFailure` of each kind end: `Quota` → `Quota`, `RateLimited` → `Quota`, `Unavailable` → `Infra`, `Rejected` → `Rejected`;
     - a plain `anyhow!` error ends `Infra`;
     - an `Ok` reply with no `Done` ends `Infra`.
   - `the_daily_cap_refuses_before_the_call`: with `max_cost_per_day` set and the ledger already past it (`record` a cost first), the step ends `DailyCap` and the client was never called.
   - `old_tool_output_is_elided_over_the_cap` (pure `compact_history`):
     - over the cap, the oldest tool result is elided first, the brief and the last two messages are untouched, and the total ends at or under the cap;
     - a history with nothing elidable is unchanged.
   - `classify_reads_a_numeric_code` in `retry_class.rs`'s tests: no status with `{"code": 503}` gives `Unavailable`, `{"code": 429}` gives `RateLimited`, and `{"code": 400}` gives `Rejected`.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, paste the output of two production mutations, pinning only the `test result:` lines:
   - ending the step `InvalidResult` on the first refused result, which fails `a_refused_result_gets_one_retry`;
   - mapping `RateLimited` to `Infra`, which fails `provider_failures_end_the_step_by_kind`.

   Restore each and paste the test passing. Paste the output itself, not a description of it. Then give the four gate tails.

## Acceptance criteria

- [ ] `grep -rhoE 'fn (a_valid_result_ends_the_step|a_refused_result_gets_one_retry|a_tool_outside_the_step_is_refused_unrun|text_without_a_result_is_reminded_then_ends|the_turn_budget_ends_the_step|the_cost_cap_ends_the_step|provider_failures_end_the_step_by_kind|the_daily_cap_refuses_before_the_call|old_tool_output_is_elided_over_the_cap|classify_reads_a_numeric_code)\b' src | sort -u | wc -l` prints 10.
- [ ] `grep -c 'SpendPath::Factory' src/factory/role_loop.rs` prints at least 1.
- [ ] `grep -rn 'crate::daemon' src/factory/role_loop.rs` prints nothing.
- [ ] `git diff ceca9c2a -- tests/layering_allowlist.txt` prints nothing.
- [ ] All four gates pass.
- [x] bug-07c-1: `grep -c 'fn an_oversized_brief_alone_is_left_as_it_is' src/factory/role_loop_tests.rs` prints 1, and that test passes. It covers a one-message and a two-message history, each over the cap, each left unchanged with no panic.

## Out of scope

- The real tool runner, command placement, the factory prompt and the seeded agents (07d).
- Building the briefs, mapping step ends to outcomes and parks, and calling the loop from the runner (07e).
- Streaming a step's text anywhere.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-27 22:05 (started)

Work begun on 07c's five seams: `SpendPath::Factory`, the numeric-code
fallback in `classify`, the loop types and `compact_history`,
`run_role_step` with its turn helpers, and the scripted client plus the ten
named tests in `role_loop_tests.rs`. Order per the spec; `cargo build` after
each step.

### Update — 2026-12-27 23:10 (end-to-end verification)

Two production mutations, each run and restored in the same session, pinning
the `test result:` lines only.

**Mutation 1 — end the step `InvalidResult` on the first refused result
(`refuse_result`: `*result_errors >= 2` → `>= 1`):**

```
thread 'factory::role_loop::tests::a_refused_result_gets_one_retry' panicked at src/factory/role_loop_tests.rs:254:5:
expected Review after one retry, got InvalidResult("invalid result: unknown variant `maybe`, expected `approved` or `bounced`")
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5280 filtered out; finished in 0.05s
```

Restored (`>= 2`), the test passes:

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5280 filtered out; finished in 0.05s
```

**Mutation 2 — map `RateLimited` to `Infra` (`call_model`'s match arm):**

```
thread 'factory::role_loop::tests::provider_failures_end_the_step_by_kind' panicked at src/factory/role_loop_tests.rs:434:9:
RateLimited ends Quota, got Infra("the provider refused")
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5280 filtered out; finished in 0.01s
```

Restored (`Quota | RateLimited` → `Quota`), the test passes:

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5280 filtered out; finished in 0.01s
```

**The four gate tails:**

`cargo fmt --all -- --check` — no output, exit 0.

```
cargo build:
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s
```

```
cargo clippy --all-targets --all-features -- -D warnings:
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s
```

```
cargo test (lib, the big tail):
test result: ok. 5271 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 267.27s
```

**Acceptance-criteria checks:**

```
$ grep -rhoE 'fn (a_valid_result_ends_the_step|…|classify_reads_a_numeric_code)\b' src | sort -u | wc -l
10
$ grep -c 'SpendPath::Factory' src/factory/role_loop.rs
1
$ grep -rn 'crate::daemon' src/factory/role_loop.rs
(no matches)
$ git diff ceca9c2a -- tests/layering_allowlist.txt | wc -l
0
```

### Update — 2026-12-27 23:13 (complete, server-authored)

**Summary:** Phase 07c is implemented and committed (`06f0555` code, `4a51bdea` evidence). `src/factory/role_loop.rs` (481 lines, under the 800-line production cap) ships the `RoleTools` trait, `RoleStep`/`RoleCost`/`StepEnd`/`StepReport` exactly as specced, and `run_role_step` split into `call_model`, `finish_turn` (emit_cost with `factory-architect`/`factory-reviewer` attribution), `run_calls` (result-tool interception with one retry, outside-tool refusal, foreground/InvalidArgs handling copied from the ghost shape — no `crate::daemon` reference), and `compact_history` over `ROLE_HISTORY_CAP = 600_000`. `SpendPath::Factory` (label `"factory"`) landed in `src/cost/spend.rs`, and `classify` gained the numeric-`code` fallback matching `is_transient` (503→Unavailable, 429→RateLimited, 400→Rejected) with the `classify_reads_a_numeric_code` test. The scripted client and fake `RoleTools` live in `role_loop_tests.rs` with all nine named tests passing; the acceptance greps all hold (10 test names, `SpendPath::Factory` present, no `crate::daemon` in the loop, no layering-allowlist diff). Both production mutations (`InvalidResult` on first refusal; `RateLimited`→`Infra`) failed the pinned tests as required and were restored, with the `test result:` lines pasted in the end-to-end Update Log entry alongside the four gate tails — `cargo fmt --all`, `cargo build`, `cargo clippy -D warnings`, and `cargo test` all pass (5271 lib tests, 0 failed).

**Notes for review:** One adaptation from the spec's letter: the loop tests use `crate::test_home()` (guard + temp HOME) rather than bare `test_home_guard()`, because `emit_cost`/`cost_gate` write `ai_cost`/`budget_refused` events and the event writer hard-fails a test whose `HOME` is not redirected (issue #10) — the phase doc's "take `test_home_guard()`" guidance is satisfied by the same non-reentrant lock. The call-free-remind path counts reminders across turns exactly as specced, and a valid result in the same turn as cap-exceeding cost still wins (`the_cost_cap_ends_the_step` covers both branches). Nothing calls the loop yet, per scope; 07d and 07e remain.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


TEST
est http_sends_the_bearer_token_from_the_environment ... ok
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

running 6 tests
test prompt_eval_live ... ignored
test the_first_call_decides ... ok
test route_constraints_judge_the_first_call ... ok
test the_report_compares_with_a_baseline ... ok
test load_tools_passes_only_for_an_accepted_group ... ok
test every_case_names_a_real_tool_or_group ... ok

test result: ok. 5 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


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
test gate_catches_an_abbreviated_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.95s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-3c7b1007bc0c11ba)
kill: (2552461): No such process
kill: (-2553279): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-96637e594ee9d315)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-3f33b4506b7845b3)
     Running tests/config_cli.rs (target/debug/deps/config_cli-ea372f20b9643f55)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-301651d38a447d98)
     Running tests/hygiene.rs (target/debug/deps/hygiene-ad3ee0504063145c)
     Running tests/integration.rs (target/debug/deps/integration-99b3ee85a71f1520)
     Running tests/isolation.rs (target/debug/deps/isolation-e93bb47c15da6cfb)
     Running tests/layering.rs (target/debug/deps/layering-fb7d8700321308b0)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-5642605bfd90a871)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-669249bc0b95c15e)
     Running tests/prompt_eval.rs (target/debug/deps/prompt_eval-2c37c0e540853b66)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-b748ce201a49960b)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-922b5ab611791dd9)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-1b5c93861339116c)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-018cf2534ef21825)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M54-factory/phase-07c-role-loop.md` — +74 -0
- `src/ai/retry_class.rs` — +22 -1
- `src/cost/spend.rs` — +2 -0
- `src/factory/mod.rs` — +1 -0
- `src/factory/role_loop.rs` — +481 -0
- `src/factory/role_loop_tests.rs` — +543 -0

**Commit:** 4a51bdea82df579fb47e91f093e38a538c645a41

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Takeover — 2026-12-27 (bug-07c-1)

Reviewer took over the one-bug bounce. `compact_history` now takes the
elidable window with `history.get_mut(1..last)` and stops when there is
none, so a history of one or two messages over the cap is left as it is.
New test `an_oversized_brief_alone_is_left_as_it_is` covers a lone 700 000-byte
brief and the brief plus a reminder. Fix commit `161d7d1d`.

Mutation (the unguarded `history[1..last]` slice restored):

```
thread 'factory::role_loop::tests::an_oversized_brief_alone_is_left_as_it_is' panicked at src/factory/role_loop.rs:460:25:
slice index starts at 1 but ends at 0
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5281 filtered out; finished in 0.00s
```

Restored: `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5281 filtered out`.
Gates: fmt clean, build and clippy clean, `cargo test` lib
`test result: ok. 5272 passed; 0 failed; 10 ignored`, every other result line ok.
Leak check against the 07c marker printed nothing; daemon PIDs unchanged.

### Review verdict — 2026-12-27

- **Verdict:** escalated
- **Bounces:** 1 (bug-07c-1, major: `compact_history` panicked on a one- or two-message history over the cap). Taken over by the reviewer.
- **Executor:** GLM-5.3-Flash (204 turns); fix by Claude Code (direct)
- **Scope deviations:** none. The tests use `crate::test_home()` instead of `test_home_guard()`. It takes the same lock and also redirects HOME, which the cost events need, so it is accepted.
- **Calibration:** (1) Range-slicing helpers over "everything but the first and last N" need a short-input test in the spec. The spec named the "nothing elidable" case but not a history shorter than the protected window. (2) For 07e: a call-free reply's text is not pushed to the history, only the reminder, so the role loses what it said and the history has two user turns in a row. Spec rule 8 allowed it; 07e should decide whether to keep the text.
