# Phase 05a2 — gate-commands-human: the no-human signal, and commands defaults to "safe"

**Milestone:** M51 — One approval gate
**Status:** in-progress
**Drafted:** 2026-12-18
**Depends on:** phase 05a1 (commands go through the gate)
**Estimated diff:** about +250 lines: one wire field, one `SessionCtx` field threaded to the command gate, the default flip, a reference regen, and test guards.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-18 — drafted (todo).

## Goal

1. **No human, no prompt.** A turn nobody can answer is marked so: today that is `daemoneye ask --raw`. In such a turn the gate never opens a panel. An `ask` decision becomes phase 04a's no-human refusal, which names the gate and how to allow it.
   - An attached chat answers its own prompts, auto-turns included: the panel shows, and the client's timeout denies it.
   - `daemoneye ask` without `--raw` draws the panel, so it is attended.
2. **`commands` defaults to `"safe"`** (milestone decision 3). Read-only commands are approved without a prompt; every other command asks.

## You have 1200 turns (max_turns). Use them efficiently.

Read only the files the Facts name; widen only if a fact proves wrong, and log why in the Update Log. **Make your first edit by turn 8.** Edit 1 is the `unattended` field on `Request::Ask`.

## Facts (checked at drafting against `4b4c40ab`)

1. **The wire.** `Request::Ask` lives in `src/ipc.rs`. Add `#[serde(default)] unattended: bool` beside `auto`. A `#[serde(default)]` field does not bump `PROTOCOL_VERSION`.
   - The two client builders are `run_ask_raw` in `src/cli/commands/ask.rs`, which sends `true`, and `initial_ask_request` in `src/cli/commands/stream_ask.rs` (chat, plain `ask` and auto-turns), which sends `false`.
   - Lift the raw request into a pure `fn raw_ask_request(query: String) -> Request`, the way `initial_ask_request` is pure, so it can be tested without a socket.
   - Every other `Request::Ask { … }` literal the compiler names (`src/daemon/server/ingress.rs` tests, …) gets `unattended: false`.
2. **Why the session cannot carry it.** The raw `ask` sends `session_id: None`, and so does a plain `ask`. The signal therefore travels with the turn, not on a session entry:
   - `Request::Ask` → `ask::AskRequest` (built in `src/daemon/server/mod.rs`) → `handle_ask` → the `ConversationLoopCtx` the turn runs with (`src/daemon/stream.rs`) → the `SessionCtx` the turn builds for each tool call.
   - Add `pub human: bool` to `SessionCtx` (`src/daemon/executor/mod.rs`). It is `!unattended` in the chat turn. Every other `SessionCtx { … }` literal the compiler names gets `true`: tests, the nested `execute_tool_call` sites, and the ghost turn, where the ghost branch decides before the gate is reached.
3. **The command gate** is `ask_command_gate` in `src/daemon/executor/command_gate.rs`. It sets `human: true` on its `GateCall` today. Pass the `SessionCtx`'s `human` through `prompt_and_await_approval`, which already takes `&SessionStore`, as one more parameter. Its callers are `dispatch_foreground.rs`, `dispatch_background.rs`, `dispatch_send_input.rs` and `ghost_exec.rs`.
   - `run_gate` (phase 04a) already turns an ask without a human into `Refused` with the no-human text, and writes no frame.
4. **The default.** `ApprovalsConfig` (`src/config/approvals.rs`) has `commands` default to `default_gate_allow`. Make it `"safe"`. Then:
   - Update the test that pins the defaults (`default_approvals_match_current_behavior` in `src/config/approvals_tests.rs`): change its expectation, keep its name.
   - Regenerate the reference with `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::`, which rewrites `assets/memory/knowledge/config-reference.md`.
   - The client's `SessionApproval::from_config` reads `commands == Allow`. With the new default it starts `false`. Commands no longer reach that client state, so leave it alone.
5. **Test fallout from the default.** Under `#[cfg(test)]`, `command_gate::approvals_config()` returns `ApprovalsConfig::default()` when no guard is set. After the flip, a test that runs a command the classifier does not call safe, with no guard, gets a prompt; a test that expected a prompt for a safe command (`echo`, `ls`) gets none.
   - Fix each failing test by setting the mode it means through `command_gate::approvals_guard`: `ask` where it scripts an answer, `allow` where it only needs the command to run.
   - **Never weaken an assertion** to make a test pass, and never delete one.
   - The full lib suite takes about 170 s; `cargo test --lib daemon::executor` takes about 95 s.
6. **The lint-fix hook** deletes imports only tests use. Import test-only items inside the test module.

## Closed file list

- `src/ipc.rs`, `src/ipc_tests.rs`
- `src/cli/commands/ask.rs`, `src/cli/commands/stream_ask.rs`
- `src/daemon/server/mod.rs`, `src/daemon/server/ask.rs`, `src/daemon/server/ingress.rs`, `src/daemon/stream.rs`, `src/daemon/stream/conversation.rs`
- `src/daemon/executor/mod.rs`, `command_gate.rs`, `command_gate_tests.rs`, and every executor file with a `SessionCtx` literal or a `prompt_and_await_approval` call
- the ghost turn's `SessionCtx` site
- `src/config/approvals.rs`, `src/config/approvals_tests.rs`, `assets/memory/knowledge/config-reference.md`
- any test file the default flip breaks (Fact 5), for its guard only
- `tests/hygiene_allowlist.txt` (only if a cap is crossed, with a reason)
- this phase doc, and the M51 README row

## Tests (named; none exists today)

- `the_ask_request_carries_unattended` (`src/ipc_tests.rs`): `Request::Ask` JSON without `unattended` reads as `false`, and one with `true` round-trips.
- `raw_ask_is_unattended` (`src/cli/commands/ask.rs` tests): `raw_ask_request("q")` carries `unattended: true`, and `initial_ask_request` carries `false`, both for a typed turn and for an `auto: true` turn.
- `an_unattended_turn_refuses_instead_of_asking` (`command_gate_tests.rs`), driving `prompt_and_await_approval`:
  - with `human = false` and `commands = "ask"`, it returns a refusal containing `/approvals commands on` and writes no frame;
  - with `human = false` and `commands = "allow"`, it is approved with no frame (no human does not block an allow);
  - with `human = false`, a call to a host the `[hosts]` table does not configure (the `new_hosts` floor gate) refuses with text that does not contain `/approvals`.
- `the_commands_default_is_safe` (`src/config/approvals_tests.rs`): `ApprovalsConfig::default().commands.mode()` is `ApprovalMode::Safe`, and a config with no `[approvals]` table loads it as `Safe`.

## Mutation checks (run each once; copy the file first and restore from the copy; the named test must FAIL)

1. In `ask_command_gate`, set `human: true` again (ignore the parameter) → `an_unattended_turn_refuses_instead_of_asking` fails.
2. In `raw_ask_request`, send `unattended: false` → `raw_ask_is_unattended` fails.
3. Restore `default_gate_allow` for `commands` → `the_commands_default_is_safe` fails.

## Spec

1. **Break down.** Make edit 1 by turn 8, then seed your tasks from the Facts in order.
2. **Implement.**
   - The wire field and the two client builders.
   - The turn's path to `SessionCtx.human`.
   - The parameter into the command gate.
   - The default flip and the reference regen.
   - The test fallout.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run each mutation check once.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in the_ask_request_carries_unattended raw_ask_is_unattended an_unattended_turn_refuses_instead_of_asking the_commands_default_is_safe; do grep -rqE "fn $t\b" src || echo "missing: $t"; done ` prints nothing.
2. `grep -B1 'unattended: bool' src/ipc.rs | grep -c 'serde(default)'` prints `1`.
3. `grep -c 'pub human: bool' src/daemon/executor/mod.rs` prints `1`.
4. `grep -c 'human: true,' src/daemon/executor/command_gate.rs` prints `0`: the gate takes the turn's signal, not a constant.
5. `grep -E '^\| .approvals\.commands.' assets/memory/knowledge/config-reference.md | grep -c 'safe'` prints `1`.
6. (Preservation) `grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs` prints `1`.
7. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- None beyond the closed file list. No new dependency.

## Out of scope

- The other tools' gates (phases 05b–05e). They read `SessionCtx.human` when they move.
- Removing the old frames and `SessionApproval` (phase 06).
- `/approvals` (phase 07).

## Update Log

### Update — 2026-12-18 10:10 (started)

Work has begun: the `unattended` wire field is on `Request::Ask`, `run_ask_raw` now
sends it as `true` via the new pure `raw_ask_request`, and `initial_ask_request`
sends `false`. Threading `SessionCtx.human` to the command gate and the `commands`
default flip are next.

### Update — 2026-12-18 10:45 (end-to-end verification)

Acceptance criteria, each run once via `bash -c`:

1. Named tests exist — `for t in the_ask_request_carries_unattended
   raw_ask_is_unattended an_unattended_turn_refuses_instead_of_asking
   the_commands_default_is_safe; do grep -rqE "fn $t\b" src || echo
   "missing: $t"; done` prints nothing (no output, exit 0).
2. `grep -B1 'unattended: bool' src/ipc.rs | grep -c 'serde(default)'` → `1`.
3. `grep -c 'pub human: bool' src/daemon/executor/mod.rs` → `1`.
4. `grep -c 'human: true,' src/daemon/executor/command_gate.rs` → `0`.
5. `grep -E '^\| .approvals\.commands.' assets/memory/knowledge/config-reference.md
   | grep -c 'safe'` → `1` (row: `| `approvals.commands` | `GateSetting` |
   `safe` | reload | ... |`, regenerated with `DAEMONEYE_BLESS_REFERENCE=1`).
6. (Preservation) `grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs` → `1`.
7. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0`
   (exit 1 from the `grep -vc` count of zero — no failing suites).

Named tests, one run each:

```
test ipc::tests::the_ask_request_carries_unattended ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4814 filtered out
test cli::commands::stream::ask::tests::raw_ask_is_unattended ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4814 filtered out
test daemon::executor::command_gate::tests::an_unattended_turn_refuses_instead_of_asking ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4806 filtered out
test config::approvals::tests::the_commands_default_is_safe ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4814 filtered out
```

Mutation checks, one run each (file copied first, restored from the copy after):

1. `ask_command_gate` sets `human: true` again (ignoring the parameter) →
   `test daemon::executor::command_gate::tests::an_unattended_turn_refuses_instead_of_asking ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4814 filtered out`.
2. `raw_ask_request` sends `unattended: false` →
   `test cli::commands::stream::ask::tests::raw_ask_is_unattended ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4814 filtered out`.
3. `default_gate_safe` restored to `default_gate_allow` (Allow) →
   `test config::approvals::tests::the_commands_default_is_safe ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4814 filtered out`.

Gate set: `cargo fmt --all -- --check` clean; `cargo clippy --all-targets
--all-features -- -D warnings` clean; `cargo build` zero new warnings;
`cargo test` — `4805 passed; 0 failed` (lib), integration `45 passed; 0 failed`,
hygiene `16 passed; 0 failed` after raising the `src/ipc_tests.rs` allowlist
count 2110 → 2160 for the new wire test (reason: the phase's named test grew
the file past its cap; no assertion weakened).
