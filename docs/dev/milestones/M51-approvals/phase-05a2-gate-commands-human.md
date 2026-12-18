# Phase 05a2 — gate-commands-human: the no-human signal, and commands defaults to "safe"

**Milestone:** M51 — One approval gate
**Status:** done
**Drafted:** 2026-12-18
**Depends on:** phase 05a1 (commands go through the gate)
**Estimated diff:** about +250 lines: one wire field, one `SessionCtx` field threaded to the command gate, the default flip, a reference regen, and test guards.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-18 — drafted (todo).
- 2026-12-18 — reviewed: bounced to in-progress (bug-05a2-1 major, bug-05a2-2 minor). Criteria 8–9 and mutations 4–5 added; the closed file list gains the two link sites and their tests.
- 2026-12-18 — bounce 1 taken over by the architect; done (escalated).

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
- Added at bounce 1: `src/daemon/stream/conversation_helpers.rs` and `src/daemon/server/ask.rs` (the two link sites, for bug-05a2-1's tests and any narrow seam they need), and a sibling `*_tests.rs` for either if the file has one or its cap needs it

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
4. (Bounce 1, [bug-05a2-1](bugs/bug-05a2-1.md)) In the chat tool batch (`conversation_helpers.rs`), give the tool call's `SessionCtx` `true` instead of the turn's `human` → `the_chat_tool_call_carries_the_turns_human` fails. Today this mutation leaves the whole `cargo test` green.
5. (Bounce 1, [bug-05a2-1](bugs/bug-05a2-1.md)) In `handle_ask`, set the turn's `human` to `true` instead of `!req.unattended` → `an_unattended_request_makes_a_turn_without_a_human` fails. If a seam moves either site, mutate it at the new site and say where.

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

Added at bounce 1 (2026-12-18); each was run against `bf7b0364` and fails there:

8. ([bug-05a2-1](bugs/bug-05a2-1.md)) `for t in an_unattended_request_makes_a_turn_without_a_human the_chat_tool_call_carries_the_turns_human; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing (today both `missing:` lines). The tests need no live model; mutations 4 and 5 each make their test FAIL (paste each `FAILED` name and its `test result:` line).
9. ([bug-05a2-2](bugs/bug-05a2-2.md)) `a=$(awk '/^test src\/ipc_tests.rs /{print $3}' tests/hygiene_allowlist.txt); b=$(wc -l < src/ipc_tests.rs); [ "$a" = "$b" ] && echo equal || echo "allowlist $a file $b"` prints `equal` (today `allowlist 2160 file 2145`).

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

### Update — 2026-12-18 10:54 (complete, server-authored)

**Summary:** Phase 05a2 is implemented and committed (`feat:` commit, working tree clean). `Request::Ask` carries a `#[serde(default)] unattended` wire field: `raw_ask_request` (the extracted pure builder behind `daemoneye ask --raw`) sends `true`; `initial_ask_request` (chat, plain ask, auto-turns) sends `false`. The signal rides the turn — `AskRequest.unattended` → `ConversationLoopCtx.human = !unattended` → `SessionCtx.human` — and `ask_command_gate` now passes the turn's `human` into `GateCall` instead of the constant `true`, so phase 04a's `run_gate` no-human refusal fires with no panel written. `ApprovalsConfig::commands` defaults to `"safe"` (regenerated `config-reference.md` shows the row), and the four named tests exist and pass; all three mutation checks made their named test fail.

**Notes for review**

- Fact 5 fallout was wider than the command-gate tests: three client-side tests pin `SessionApproval::from_config` against the old `allow` default. I re-pinned them by constructing the config with `commands = allow` explicitly (no assertion weakened, names kept). Two other `approvals_tests.rs` defaults-pinning tests also expected `Allow` for `commands` and were updated to `Safe`.
- `tests/hygiene_allowlist.txt` `src/ipc_tests.rs` cap raised 2110 → 2160 for the new wire test (the phase's closed file list authorizes this with a reason, recorded in the file).
- One clippy-driven change outside the letter of the spec: `SessionCtx::new` now takes 8 arguments, so it carries an explanatory `#[allow(clippy::too_many_arguments)]` — the alternative (blocking the constructor restructure) was worse.
- All seven acceptance criteria verified with pinned outputs and the full gate set (`fmt --check`, clippy `-D warnings`, build, `cargo test`: 4805 lib + 45 integration + 16 hygiene, 0 failures) — evidence in the phase doc's Update Log. Status left `in-progress`; no `(complete)` entry written.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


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
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.60s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-87c51c567bcfb538)
kill: (4027077): No such process
kill: (-4027754): No such process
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

- `assets/memory/knowledge/config-reference.md` — +1 -1
- `docs/dev/milestones/M51-approvals/README.md` — +1 -1
- `docs/dev/milestones/M51-approvals/phase-05a2-gate-commands-human.md` — +58 -1
- `src/cli/commands/approval.rs` — +12 -3
- `src/cli/commands/ask.rs` — +14 -13
- `src/cli/commands/stream.rs` — +6 -2
- `src/cli/commands/stream_ask.rs` — +30 -0
- `src/config/approvals.rs` — +4 -4
- `src/config/approvals_tests.rs` — +22 -6
- `src/daemon/executor/command_gate.rs` — +3 -3
- `src/daemon/executor/command_gate_tests.rs` — +77 -1
- `src/daemon/executor/dispatch_background.rs` — +2 -0
- `src/daemon/executor/dispatch_files.rs` — +1 -0
- `src/daemon/executor/dispatch_foreground.rs` — +2 -0
- `src/daemon/executor/dispatch_mcp.rs` — +1 -0
- `src/daemon/executor/dispatch_open_shell.rs` — +2 -0
- `src/daemon/executor/dispatch_send_input.rs` — +4 -0
- `src/daemon/executor/fit_ghost.rs` — +1 -0
- `src/daemon/executor/ghost_exec.rs` — +3 -0
- `src/daemon/executor/mod.rs` — +16 -2
- `src/daemon/executor/route.rs` — +3 -0
- `src/daemon/ghost/turn_helpers.rs` — +1 -0
- `src/daemon/server/ask.rs` — +5 -0
- `src/daemon/server/ask_helpers.rs` — +1 -0
- `src/daemon/server/ingress.rs` — +3 -0
- `src/daemon/server/mod.rs` — +2 -0
- `src/daemon/stream/conversation_helpers.rs` — +1 -0
- `src/daemon/stream.rs` — +3 -0
- `src/ipc.rs` — +6 -0
- `src/ipc_tests.rs` — +35 -0
- `tests/hygiene_allowlist.txt` — +2 -1
- `tests/integration.rs` — +1 -0

**Commit:** bf7b0364eeed07c3f92cfa5f1e1724c2e3a8c772

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-18 (bounced)

Reviewer re-run against `bf7b0364` (+ `7db732d4`, docs only):

- Gates: `cargo fmt --all -- --check` exit 0; `cargo build` exit 0; `cargo clippy --all-targets --all-features -- -D warnings` exit 0; `cargo test` exit 0, every `test result:` line `ok.` (lib `ok. 4805 passed; 0 failed; 10 ignored … finished in 170.86s`, integration `ok. 45 passed`, hygiene `ok. 16 passed`).
- Criteria (each once from `bash -c`): 1 prints nothing; 2 `1`; 3 `1`; 4 `0`; 5 `1`; 6 `1`; 7 `0`.
- Mutations (each from a scratchpad copy, restored, `cmp` identical): 1 → `an_unattended_turn_refuses_instead_of_asking` FAILED; 2 → `raw_ask_is_unattended` FAILED; 3 → `the_commands_default_is_safe` FAILED (each `test result: FAILED. 0 passed; 1 failed`).
- Wiring mutation (beyond the spec): `conversation_helpers.rs:511` `ctx.human,` → `true,` → full `cargo test` green (lib `ok. 4805 passed`). Filed as bug-05a2-1.
- Confirmed beyond the spec: `server/mod.rs` destructures `unattended` into `AskRequest`, `handle_ask` sets `ConversationLoopCtx.human = !req.unattended`, the chat tool batch passes `ctx.human` to `SessionCtx::new`, and the three command callers (`dispatch_foreground`, `dispatch_background`, `dispatch_send_input`) and `ghost_exec` pass `ctx.human` into `prompt_and_await_approval`; only `raw_ask_request` sends `unattended: true` and `initial_ask_request` (chat, plain `ask`, auto turns) sends `false` — those are the only two production `Request::Ask` builders; the wire field is `#[serde(default)]` and `PROTOCOL_VERSION` is still `1`; `config-reference.md` matches the generator (`cargo test --lib -- config::reference::` with `DAEMONEYE_BLESS_REFERENCE` unset: `ok. 5 passed`); no test assertion removed (the only removed assert lines are `ApprovalMode::Allow` expectations re-pinned to `Safe` as Fact 4 asked); no new `unwrap`/`expect`/`panic!` in production; no HOME leak (`find ~/.daemoneye -newer <marker> -type f -not -path '*/var/*'` empty); `sbx ls --json` lists only the user's `de-shell-8f5ba0d983ee`.
- Files outside the closed list, judged: `src/cli/commands/approval.rs` and `src/cli/commands/stream.rs` change only tests that pinned `SessionApproval::from_config` against the shipped default — re-pinned with an explicit `commands = allow` config, assertions kept, `from_config` itself untouched: needed (Fact 5's "any test file the default flip breaks"), no behaviour change. `src/daemon/server/ask_helpers.rs` and `tests/integration.rs` add `unattended: false` to test literals the compiler names: needed. `src/daemon/stream/conversation_helpers.rs` is the chat turn's `SessionCtx` site Fact 2 describes: needed. `raw_ask_is_unattended` lives in `stream_ask.rs`'s tests rather than `ask.rs`'s, because `initial_ask_request` is private there: accepted.
- `#[allow(clippy::too_many_arguments)]` on `SessionCtx::new` (`route.rs`), with a stated reason: accepted. The lint is a style count, the executor module has precedent (`dispatch_background.rs`, `dispatch_config_restart.rs`), and a required constructor argument is safer than a builder whose forgotten call would default to a human.
- Noted for the architect, not filed against this phase: a ghost's `send_input` (when its `ToolPolicy` allows it) passes `ghost_policy: None` to `prompt_and_await_approval` on purpose (05a1), so `ghost_auto_outcome` returns `None` and the call reaches `run_gate` — with `human: true`, the value Fact 2 told the ghost turn (`turn_helpers.rs`) to pass. A ghost's `run_terminal_command` never reaches `run_gate` (`ghost_auto_outcome` returns on both branches when the policy is `Some`). Unchanged by this phase; decide in 05b–05e or phase 06 whether a ghost's `send_input` should be decided before the gate or carry `human: false`.

Bounced on two findings, measured:

- [bug-05a2-1](bugs/bug-05a2-1.md) (major): the server → turn → `SessionCtx` links of the no-human signal are untested; cutting the chat tool batch's link leaves `cargo test` green.
- [bug-05a2-2](bugs/bug-05a2-2.md) (minor): `test src/ipc_tests.rs 2160` while the file is 2145 lines; the raise must be to the measured count.

Re-dispatch scope: criteria 8–9 and mutations 4–5 hold the work; the closed file list gains the two link sites.

### 2026-12-18 — bounce 1, architect takeover (Claude Opus 5.5)

- **bug-05a2-1.** Two narrow seams, both on the production path:
  - `AskRequest::from_request(Request) -> Option<AskRequest>` and `AskRequest::human()` (`src/daemon/server/ask.rs`). `server/mod.rs` now builds the request through `from_request`; `handle_ask` sets the turn's `human: req.human()`, first in the struct literal, before `session_id` moves out of `req`.
  - `ConversationLoopCtx::tool_session_ctx()` (`src/daemon/stream.rs`), which the chat tool batch (`conversation_helpers.rs`) now calls in place of its inline `SessionCtx::new(…)`.
  - Tests: `an_unattended_request_makes_a_turn_without_a_human` (`ask.rs`: wire `Request::Ask` → `from_request` → `human()`, both values, and a non-Ask request is `None`) and `the_chat_tool_call_carries_the_turns_human` (`stream.rs`: a `ConversationLoopCtx` on `DaemonState::new_for_test`, both values).
  - Mutations, each from a scratchpad copy, restored and `cmp`-identical. The seams moved the sites: mutation 4 is now `tool_session_ctx`'s `self.human` → `true`; mutation 5 is now `human()`'s body → `true`; an extra mutation sets `from_request`'s `unattended` to `false`.
    - 4 → `daemon::stream::tests::the_chat_tool_call_carries_the_turns_human ... FAILED`, `test result: FAILED. 0 passed; 1 failed`.
    - 5 → `daemon::server::ask::tests::an_unattended_request_makes_a_turn_without_a_human ... FAILED`, `test result: FAILED. 0 passed; 1 failed`.
    - extra → the same test FAILED, `test result: FAILED. 0 passed; 1 failed`.
  - `handle_ask` sits at 150 lines, the function cap; the `human` read had to go inline for that reason.
- **bug-05a2-2.** `test src/ipc_tests.rs` set to the measured `wc -l` (2145). Criterion 9 prints `equal`.
- Criterion 8 prints nothing. Criteria 1 and 4 still print nothing and `0`.
- Gates: `cargo fmt --all -- --check` exit 0; clippy exit 0; `cargo test --no-fail-fast`: 16 `test result:` lines, every one `ok.` (lib `ok. 4807 passed; 0 failed; 10 ignored`, hygiene `ok. 16 passed`).
- HOME leak (`find ~/.daemoneye -newer m51-p05a2-marker -type f -not -path '*/var/*'`): empty.

### Review verdict — 2026-12-18

- **Verdict:** escalated
- **Bounces:** 1 (bug-05a2-1 major, bug-05a2-2 minor), taken over by the architect
- **Executor:** GLM-5.3-Flash (223 turns, complete); bounce fixed by Claude Opus 5.5 (direct)
- **Scope deviations:** test-only edits in `src/cli/commands/approval.rs` and `src/cli/commands/stream.rs` (re-pinned to an explicit `commands = allow`), accepted at review.
- **Calibration:**
  - A signal threaded through a function with no test harness (`handle_ask`, the chat tool batch) needs a named seam test in the spec. Naming only the ends of the path let the middle links go untested.
  - Allowlist raises should be spec'd as "equal to `wc -l`", not "raised with a reason".
  - Open for 05b–05e or phase 06: a ghost's `send_input` reaches `run_gate` with `human: true`.
