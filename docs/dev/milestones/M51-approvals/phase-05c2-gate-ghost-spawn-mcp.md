# Phase 05c2 — gate-ghost-spawn-mcp: `spawn_ghost_shell` and MCP calls through the one gate

**Milestone:** M51 — One approval gate
**Status:** in-progress
**Drafted:** 2026-12-18
**Depends on:** phase 05c1 (the shared helper `knowledge/artifact_gate.rs` is already visible to the executor)
**Estimated diff:** about +450 lines, most of it tests. Two sites, one engine field, one argument threaded down, and the last `reply_approval` caller removed.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-18 — drafted (todo).

## Goal

`spawn_ghost_shell` from a chat and MCP tool calls ask through the daemon's one gate and show the one `ApprovalPrompt` panel instead of `GhostSpawnPrompt` / `McpCallPrompt`.

- `[approvals] ghost_spawn` decides a spawn. A session grant covers one runbook.
- `[approvals] mcp` decides an MCP call. A session grant covers one `server/tool`.
- An MCP server's `auto_approve` entry stays a per-tool allow: the engine reads it at its `allow` step, so `deny` still wins.
- An unattended turn is refused instead of asked.
- A ghost is unchanged: a nested spawn is never asked, and a ghost's MCP call still needs its agent's tool policy.

## You have 1200 turns (max_turns). Use them efficiently.

Every fact below is already verified, so do not re-derive any of it. Do not read `src/cli/`: the client already shows `ApprovalPrompt`. **Make the edits below in order. Make edit 1 by turn 5.**

**Edit 1 — the engine field.**
- Add `pub preapproved: bool` to `GateRequest` (`src/daemon/approval/gate.rs`). Doc comment: an allow the config states outside `[approvals]` (an MCP server's `auto_approve` entry); read at the allow step, so `deny`, the floor and a session ask-override still win.
- `GateRequest::new` sets it `false`.
- In `decide`, change the allow step to `if mode == ApprovalMode::Allow || req.preapproved`. Leave every other step alone.
- Run `cargo build` and add `preapproved: false` to each `GateRequest { … }` literal the compiler names. Literals that use `..GateRequest::new(gate)` need nothing.

**Edit 2 — spawn.**
- Add `human: bool` as the last parameter of `dispatch_meta::dispatch`.
- `route.rs`'s meta arm passes `ctx.human,` after `&mcp.catalog(),`.
- Rewrite `ask_chat_approval` (`dispatch_meta.rs`) to build the call with `super::knowledge::artifact_gate::gate_call` and answer with `…::ask`, returning `anyhow::Result<Result<(), ToolCallOutcome>>`. Its caller does `if let Err(outcome) = … { …event…; break 'arm Ok(outcome); }`.

**Edit 3 — MCP.**
- In `dispatch_mcp.rs`, replace `ask` with one function, `mcp_gate`. It takes `call`, `server`, `tool`, `arguments`, `info: Option<&crate::mcp::McpToolInfo>`, `preapproved: bool`, `ctx: &SessionCtx<'_>` and `client`, and returns `anyhow::Result<Result<(), ToolCallOutcome>>`.
- It reads `ctx.session_id`, `ctx.sessions` and `ctx.human` itself, so `dispatch` passes `&ctx` and no literal can stand in for `human`.
- `dispatch` calls it on the chat path in place of the `!auto_approved(…)` block, with `preapproved: auto_approved(entry, &tool)`. The ghost path (`ghost_gate`) is unchanged.

Then fix the inline tests the compiler and `cargo test --lib daemon::executor` name (Fact 6), then delete what is now dead (Fact 7), then write the new tests.

## Facts (checked at drafting against `b39de6bf`)

1. **The helper.** `src/daemon/executor/knowledge/artifact_gate.rs` provides three items, all `pub(in crate::daemon::executor)`:
   - `Asker { id, session_id, human }`;
   - `gate_call(who, tool, gate, scope, title, name, where_label) -> GateCall`, with `lines` and `diff` empty;
   - `ask(&call, sessions, client) -> anyhow::Result<Result<(), ToolCallOutcome>>`, which maps `Refused` to `Result` and `Redirect` to `UserMessage`.

   `schedule.rs` is the worked example. `call.request` is a `GateRequest`, so set `call.request.preapproved` after `gate_call`. **Write no new gate helper.**
2. **Spawn request and panel.**
   - The gate is `Gate::GhostSpawn`, the scope is the runbook name, and the tool is `"spawn_ghost_shell"`.
   - The title is `"Spawn Ghost Shell"`. The name and the `where_label` are both the runbook.
   - `lines`: `agent: <agent>` when given, `host: <host>` when given, then `message: <message>`.
   - Keep the `ghost_spawn_approval` event, with `decision` `approved` or `denied`.
   - A ghost caller (`ghost_policy.is_some()`) still skips the gate.
   - The depth check stays first.
3. **MCP request and panel.**
   - The gate is `Gate::Mcp`, the scope is `format!("{server}/{tool}")`, and the tool is the mangled name.
   - The title is `"Call MCP tool"`, the `where_label` is the server, and the name is the server's own tool name.
   - `lines`:
     - `arguments:`, then the pretty JSON, **masked** with `crate::ai::mask_sensitive` and cut to `PROMPT_ARGUMENT_BYTES` as `ask` does today, one entry per line;
     - then `read-only hint: yes|no` and `destructive hint: yes|no`, each only when the server declared it.
   - On `Err(outcome)`, log the `mcp_call` event with outcome `declined` as today, then return the outcome.
4. **`human`.**
   - Spawn takes it as one new plain parameter of `dispatch_meta::dispatch`, passed by `route.rs` as `ctx.human`.
   - MCP needs no new parameter: `mcp_gate` reads `ctx.human`.
   - **Add no struct or argument-grouping type, and move no other arm.**
   - `route` grows by one line. Set its `tests/hygiene_allowlist.txt` count to the measured length (216 today), with an M51 phase-05c2 reason in the comment above it.
5. **Ghosts.** `spawn_ghost_from_a_ghost_sends_no_prompt` and the `ghost_gate` tests must pass unchanged.
6. **Inline-test fallout.**
   - `dispatch_meta.rs`'s `run_spawn` answers `GhostSpawnPrompt` with `GhostSpawnResponse`. Switch it to read `Response::ApprovalPrompt(frame)`, assert `frame.gate == "ghost_spawn"` where it asserted the runbook, and answer with `Request::ApprovalResponse { id, answer: ApprovalAnswer::Once | Deny }` (`crate::ipc`).
   - The denied leg's expected text becomes the gate's (`denied`).
   - **Never weaken or delete an assertion** except under Fact 7.
7. **Dead code.** After edits 2 and 3, nothing calls `reply_approval`, `approval_reply_decision`, `McpReply` or `parse_mcp_reply`.
   - Delete `src/daemon/executor/prompt_reply.rs` (those two functions and their own tests), its `mod` line and the `pub(crate) use prompt_reply::reply_approval;` in `executor/mod.rs`.
   - Delete `McpReply` and `parse_mcp_reply`, and the one test in `dispatch_mcp.rs` that exercises only `parse_mcp_reply` (`a_declined_prompt_and_a_typed_message`).
   - Delete nothing else. The old frames and their `Request` variants stay until phase 06.
8. **Test seam.**
   - `crate::daemon::executor::command_gate::approvals_guard(cfg)` sets the `[approvals]` config for the test thread; call it after `crate::test_home()`.
   - `ApprovalsConfig { ghost_spawn: GateSetting::new(mode), mcp: GateSetting::new(mode), ..ApprovalsConfig::default() }` (`crate::config::approvals`).
   - A Session grant needs the session in the store: `with_sessions(&store, |s| { s.insert("sess".into(), SessionEntry::new_interactive()); })`.
   - A `SessionCtx` literal for tests is in `dispatch_mcp.rs`'s `an_unknown_mcp_tool_is_named`.
   - `McpToolInfo` (`crate::mcp`) is a plain struct with public fields: `name`, `description`, `input_schema`, `read_only_hint`, `destructive_hint`.
   - The models are `src/daemon/executor/schedule_gate_tests.rs` (a `Cursor` client with one scripted reply, frames read back from the written bytes) and its route test.
9. **Caps.**
   - Put the new spawn tests in `src/daemon/executor/dispatch_meta_gate_tests.rs`, declared from `dispatch_meta.rs` as `#[cfg(test)] #[path = "dispatch_meta_gate_tests.rs"] mod gate_tests;`.
   - Put the new MCP tests in `dispatch_mcp_gate_tests.rs`, declared from `dispatch_mcp.rs` the same way.
   - Put the engine test in the existing `src/daemon/approval/gate_tests.rs`.
10. **The lint-fix hook** deletes imports that only tests use. Import test-only items inside the test module.
11. **Timing.** `cargo test --lib daemon::executor` takes about 95 s; the full suite takes about 4 minutes.

## Closed file list

- `src/daemon/approval/gate.rs` (the field, `new`, the allow step) and `gate_tests.rs` (one new test, plus `preapproved: false` in any literal)
- `src/daemon/executor/command_gate.rs` and `file_ops/file_gate.rs` (`preapproved: false` in their literals only)
- `src/daemon/executor/dispatch_meta.rs`, `dispatch_meta_gate_tests.rs` (new), `dispatch_mcp.rs`, `dispatch_mcp_gate_tests.rs` (new)
- `src/daemon/executor/route.rs` (the meta arm's one argument only), `executor/mod.rs` (the `prompt_reply` lines only), `prompt_reply.rs` (deleted)
- `tests/hygiene_allowlist.txt` (`route`'s count, measured, with a reason)
- this phase doc, and the M51 README row

## Tests (named; none exists today)

Each test drives the **real** function. It uses a client that records every `ApprovalPrompt` frame and answers with the test's scripted reply. It sets its mode through `approvals_guard`, and moves HOME first (`crate::test_home()`).

- In `gate_tests.rs`, `a_preapproved_request_is_a_config_allow`:
  - Under `mcp = "ask"`, a preapproved request is `Allow(AllowSource::Config)`.
  - Under `"deny"` it is `Deny`.
  - With a session `Override::Ask` on the gate, it is asked.
- `a_ghost_spawn_asks_the_ghost_spawn_gate_per_runbook`: under `ghost_spawn = "ask"`, a chat spawn sends one frame.
  - The frame has gate `ghost_spawn`, offer the runbook, and a `lines` entry `message: …`.
  - After a `Session` answer, the call goes on to `spawn_ghost` (an unknown runbook gives `Failed to load runbook`).
  - A second spawn of the same runbook sends no frame.
  - A spawn of another runbook sends one.
- `ghost_spawn_follows_allow_and_deny`:
  - Under `"allow"`, no frame is sent and the call reaches `spawn_ghost`.
  - Under `"deny"`, it is refused with no frame, the text contains `ghost_spawn`, and it never reaches `spawn_ghost`.
- `an_unattended_ghost_spawn_refuses`: with `human = false` under `ask`, it is refused with no frame, the text contains `/approvals`, and it never reaches `spawn_ghost`.
- `the_spawn_route_carries_the_turns_human`: `spawn_ghost_shell` through `execute_tool_call`, with a `SessionCtx` whose `human` is `false` under `ask`, is refused with no frame.
- `an_mcp_call_asks_the_mcp_gate_per_server_tool`: `mcp_gate` under `mcp = "ask"` sends one frame.
  - The frame has gate `mcp`, offer `srv/echo`, a `read-only hint: yes` line for an info with `read_only_hint: Some(true)`, and the arguments.
  - An argument holding `postgres://u:secretpw@h/db` shows masked: no line contains `secretpw`.
  - A `Session` answer gives `Ok(())`.
  - The same tool again sends no frame.
  - Another tool on the same server sends one.
- `auto_approve_is_a_per_tool_allow`:
  - With `preapproved = true` under `"ask"`, the result is `Ok(())` with no frame.
  - Under `"deny"`, the call is refused with no frame.
- `an_unattended_mcp_call_refuses`: with `ctx.human = false` under `ask`, the call is refused with no frame and the text contains `/approvals`.
- `an_mcp_redirect_becomes_a_user_message`: a `Redirect { text }` answer gives `Err(ToolCallOutcome::UserMessage(text))`.

## Mutation checks (run each once; copy the file first, restore from the copy, and confirm with `cmp`; the named test must FAIL)

1. The spawn scope is the message instead of the runbook → `a_ghost_spawn_asks_the_ghost_spawn_gate_per_runbook` fails.
2. The spawn `Asker` gets `human: true` → `an_unattended_ghost_spawn_refuses` fails.
3. `route.rs`'s meta arm passes `true` instead of `ctx.human` → `the_spawn_route_carries_the_turns_human` fails.
4. `decide` drops `|| req.preapproved` → `a_preapproved_request_is_a_config_allow` and `auto_approve_is_a_per_tool_allow` fail.
5. `decide` checks `req.preapproved` before the `deny` step → `a_preapproved_request_is_a_config_allow` fails.
6. The MCP scope is the server alone → `an_mcp_call_asks_the_mcp_gate_per_server_tool` fails.
7. `mcp_gate` uses `human: true` instead of `ctx.human` → `an_unattended_mcp_call_refuses` fails.
8. `mcp_gate` drops the masking → `an_mcp_call_asks_the_mcp_gate_per_server_tool` fails.

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed your tasks from the Facts in order.
2. **Implement.**
   - The engine field.
   - Spawn.
   - MCP.
   - The inline-test fallout.
   - The dead-code deletions.
   - The new tests.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run every mutation check.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in a_preapproved_request_is_a_config_allow a_ghost_spawn_asks_the_ghost_spawn_gate_per_runbook ghost_spawn_follows_allow_and_deny an_unattended_ghost_spawn_refuses the_spawn_route_carries_the_turns_human an_mcp_call_asks_the_mcp_gate_per_server_tool auto_approve_is_a_per_tool_allow an_unattended_mcp_call_refuses an_mcp_redirect_becomes_a_user_message; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `grep -rnE 'Response::(GhostSpawnPrompt|McpCallPrompt)|reply_approval|parse_mcp_reply' src/daemon/executor` prints nothing.
3. `test -e src/daemon/executor/prompt_reply.rs && echo still-there` prints nothing.
4. `grep -c 'req.preapproved' src/daemon/approval/gate.rs` prints `1`.
5. (Preservation) `grep -c 'fn ghost_gate' src/daemon/executor/dispatch_mcp.rs` prints `1`, and `grep -c 'fn spawn_ghost_from_a_ghost_sends_no_prompt' src/daemon/executor/dispatch_meta.rs` prints `1`.
6. (Preservation) `grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs` prints `1`.
7. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- Deleting `src/daemon/executor/prompt_reply.rs` (Fact 7). No new dependency.

## Out of scope

- The client's `McpCallPrompt` / `GhostSpawnPrompt` arms and the `Request` response variants (phase 06).
- The `auto_approve` config key itself (unchanged).
- Sandbox, fit and restart tools (phase 05d).

## Update Log
### Update — 2026-12-18 11:37 (started)

Work has begun: edit 1 (the `preapproved` engine field) first, then spawn, MCP, test fallout, dead-code deletions and the new tests.

### Update — 2026-12-18 12:40 (end-to-end verification)

All nine named tests exist and drive the real functions (`dispatch`, `mcp_gate`, `decide`, `execute_tool_call`); the missing-name loop printed nothing.

**Acceptance criteria:**

- AC1 (test names present): loop printed nothing (all nine `fn <name>` found under `src/`).
- AC2 (`grep -rnE 'Response::(GhostSpawnPrompt|McpCallPrompt)|reply_approval|parse_mcp_reply' src/daemon/executor`): 0 matches.
- AC3 (`test -e src/daemon/executor/prompt_reply.rs`): no `still-there` — the file is deleted.
- AC4 (`grep -c 'req.preapproved' src/daemon/approval/gate.rs`): `1` (exactly one read, at the allow step: `if mode == ApprovalMode::Allow || req.preapproved {`).
- AC5 preservation: `grep -c 'fn ghost_gate' src/daemon/executor/dispatch_mcp.rs` → `1`; `grep -c 'fn spawn_ghost_from_a_ghost_sends_no_prompt' src/daemon/executor/dispatch_meta.rs` → `1`.
- AC6 preservation: `grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs` → `1`.
- AC7: `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0` (every suite passed; 4855 lib tests among them).

**Mutation checks** (each run once, file restored and `cmp`-confirmed; the named test FAILED):

1. Spawn scope = message → `a_ghost_spawn_asks_the_ghost_spawn_gate_per_runbook` — `test result: FAILED. 0 passed; 1 failed`.
2. Spawn `Asker` gets `human: true` → `an_unattended_ghost_spawn_refuses` — `test result: FAILED. 0 passed; 1 failed`.
3. Route arm passes `true` → `the_spawn_route_carries_the_turns_human` — `test result: FAILED. 0 passed; 1 failed`.
4. `decide` drops `|| req.preapproved` → `a_preapproved_request_is_a_config_allow` AND `auto_approve_is_a_per_tool_allow` both — `test result: FAILED. 0 passed; 1 failed` each.
5. `decide` checks `req.preapproved` before the deny step → `a_preapproved_request_is_a_config_allow` — `test result: FAILED. 0 passed; 1 failed`.
6. MCP scope = server alone → `an_mcp_call_asks_the_mcp_gate_per_server_tool` — `test result: FAILED. 0 passed; 1 failed`.
7. `mcp_gate` uses `human: true` → `an_unattended_mcp_call_refuses` — `test result: FAILED. 0 passed; 1 failed`.
8. `mcp_gate` drops the masking → `an_mcp_call_asks_the_mcp_gate_per_server_tool` — `test result: FAILED. 0 passed; 1 failed`.

**Gate commands:** `cargo fmt --all -- --check` clean; `cargo clippy --all-targets --all-features -- -D warnings` clean; `cargo test` all suites `ok.` (16/16 result lines, 0 failures).

**Positive control:** every mutation above is a positive control — the same tests that pass on the real tree fail the moment the guarded line changes, in the same session.

**Notes for review:** the `route.rs` hygiene count moved 216 → 217 (measured after the one-argument change, reason added). `dispatch`'s two internal test clients (background/foreground/open_shell/meta) needed `Request` imports after the `prompt_reply` deletion removed the re-export; no behaviour change.
