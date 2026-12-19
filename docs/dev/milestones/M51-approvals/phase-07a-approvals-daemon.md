# Phase 07a — approvals-daemon: `/approvals` against the daemon's state

**Milestone:** M51 — One approval gate
**Status:** done
**Drafted:** 2026-12-19
**Depends on:** phase 06b
**Estimated diff:** about +450 lines, most of it tests. Two new modules, one IPC pair and one handler. No client change.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-19 — drafted (todo).
- 2026-12-19 — reviewed: bounced to in-progress ([bug-07a-1](bugs/bug-07a-1.md) major). Criteria 6–7 and mutations 6–7 added.
- 2026-12-19 — architect takeover fixed bug-07a-1; done (escalated).

## Goal

Session grants already live in the daemon: `SessionEntry.approvals: SessionGrants` in `src/daemon/approval/gate.rs`. `/approvals` still edits the client's old `SessionApproval`, which the gate no longer reads. This phase gives the daemon what `/approvals` needs: a view of every gate, an interpreter for the command, and one IPC request. Phase 07b points the client at them.

After this phase:

1. **`view::approval_state(cfg, &SessionGrants) -> ApprovalState`** (new `src/daemon/approval/view.rs`) reports each gate in `Gate::ALL` order: its effective mode, where that mode comes from, and its granted scopes. The source is `config`, `session`, `yolo` or `floor`. It also reports whether YOLO is on and where that comes from.
2. **`command::run_approvals_command(cfg, &mut SessionGrants, args) -> ApprovalsOutcome { lines, yolo_turned_on }`** (new `src/daemon/approval/command.rs`) interprets the command's arguments and returns the panel lines.
3. **`Request::Approvals { session_id, args }`** is answered with **`Response::Approvals { lines, state }`** (new `src/daemon/server/approvals.rs`). The handler runs the command on that session's `approvals`, under the session store's lock, against the running config's `[approvals]`.

## You have 1200 turns (max_turns). Use them efficiently.

Every fact below is already verified, so do not re-derive it. **Make edit 1 by turn 5.** Edit order: 1 → 2 → 3 → 4 → 5, with a `cargo build` after each.

**Edit 1 — the wire types** (`src/ipc_types.rs`). Add two structs, each deriving `Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize`:
- `GateState { gate: String, mode: String, source: String, scopes: Vec<String> }`;
- `ApprovalState { yolo: bool, yolo_source: String, gates: Vec<GateState> }`.

`mode` is `ApprovalMode::as_str()` (`allow` / `ask` / `deny` / `safe`). `yolo_source` is `config`, `session` or `off`. In `src/ipc.rs`, add `Request::Approvals { session_id: String, args: String }` and `Response::Approvals { lines: Vec<String>, state: ApprovalState }`. This adds variants, so there is no `PROTOCOL_VERSION` bump (CLAUDE.md § Invariants).

**Edit 2 — `SessionGrants` read accessors** (`gate.rs`). Add:
- `pub fn scopes(&self, gate: Gate) -> Vec<Option<String>>`;
- `pub fn override_of(&self, gate: Gate) -> Option<Override>`;
- `pub fn yolo_setting(&self) -> Option<bool>`.

Make `yolo_effective` `pub`. Do not change `decide`.

**Edit 3 — `view.rs`.** One `GateState` per gate. The rules, in this order (they mirror `decide`'s precedence):
1. The config mode is `deny` → `deny` / `config`.
2. The gate is a floor gate → `ask` / `floor`.
3. The session overrides the gate → `allow` or `ask` / `session`.
4. A whole-gate grant (`None` scope) → `allow` / `session`.
5. The config mode is `allow` → `allow` / `config`.
6. YOLO is effective and the config mode is `ask` or `safe` → `allow` / `yolo`.
7. Otherwise → the config mode / `config`.

`scopes` lists the scoped grants by name, plus `*` for a whole-gate grant.

**Edit 4 — `command.rs`.** The grammar, with `args` trimmed and split on whitespace:
- empty or `list` → the list: one line per gate, `format!("{gate:<16} {mode} ({source})")`, plus ` — granted: a, b` when `scopes` is not empty. The last line reads `yolo: on (session)`, `yolo: on (config)` or `yolo: off`.
- `<gate> on` → `set_override(cfg, gate, Override::Allow)`. `<gate> ask` and `<gate> off` → `Override::Ask`. A `Refusal` comes back as one line, `Error: {refusal}` (its `Display` already names the gate and the reason), and the state is unchanged.
- `revoke <gate>` → `revoke`. `revoke all`, `all off` and `reset` → `revoke_all`.
- `yolo on` → `set_yolo(true)` and `yolo_turned_on: true`. The lines carry `YOLO_WARNING`, a `pub const` naming what YOLO still asks or refuses: the floor (`restart`, `new_hosts`, `sandbox_escape`), credentials, any `[approvals]` change, and every gate set to `deny`. `yolo off` → `set_yolo(false)`.
- An unknown gate → `Error: unknown gate '<name>'` followed by the gate names. Any other input → a one-line usage.

Every change answers with a confirmation line, then the list.

**Edit 5 — the handler** (`src/daemon/server/approvals.rs`, declared in `server/mod.rs`, dispatched beside `Request::McpList`):
- A ghost session id (`crate::daemon::is_ghost_session_id`) is refused with one line.
- An unknown session gets one line, `Error: no such session`, and `ApprovalState::default()`.
- Otherwise run the command under `with_sessions` against `crate::config::current().approvals`, then send the reply with `crate::daemon::utils::response::send_response_split` (as `mcp::handle_mcp_list` does).
- Never hold the session lock across an `.await`.

## Facts (checked at drafting against `6434d6bf`)

1. **Engine API.**
   - `Gate::ALL` (24 gates in table order), `Gate::key()`, `Gate::setting(cfg).mode()`, `Gate::is_floor()` and `Gate::grantable()`.
   - `SessionGrants::{grant, set_override, set_yolo, revoke, revoke_all}`.
   - `Refusal` implements `Display`.
   - All of these are in `src/daemon/approval/gate.rs` (434 lines). `ApprovalMode` and `ApprovalsConfig.yolo: bool` are in `src/config/approvals.rs`.
2. **Tests build state directly.** Use `ApprovalsConfig { scripts: GateSetting::new(ApprovalMode::Deny), ..ApprovalsConfig::default() }`, `SessionGrants::default()`, `DaemonState::new_for_test(Config::default())`, and `SessionEntry::new_interactive()` inserted through `with_sessions(&state.sessions, |s| s.insert(...))`. `src/daemon/server/mcp.rs`'s tests show a handler written to a `Vec<u8>` and its reply parsed back.
3. **The handler test needs no HOME guard** unless it reaches `log_event`. If one is needed, take `crate::test_home()` **once**: it is not reentrant, and a test that hangs is deadlocked on a second guard, not slow.
4. **Lint fix.** The hook deletes imports that only tests use. Import test-only items inside the test module.
5. **Caps.** Every file stays under 800 production lines: `gate.rs` 434, `server/mod.rs` 430, `ipc.rs` 545, `ipc_types.rs` 637. `ipc_tests.rs` is 1524 of its 2000 test lines.
6. **Timing.** `cargo build` takes about 40 s; the full suite takes about 4 minutes.

## Closed file list

- `src/ipc.rs`, `src/ipc_types.rs`, `src/ipc_tests.rs`
- `src/daemon/approval/gate.rs`, `mod.rs`, and the new `view.rs`, `command.rs` with their tests (inline or as `*_tests.rs`)
- `src/daemon/server/mod.rs` and the new `src/daemon/server/approvals.rs`
- This phase doc, and the M51 README row

## Tests (named; none exists today)

- `the_view_names_each_gates_mode_and_source`:
  - Under defaults, `commands` reads `safe` / `config` and `restart` reads `ask` / `floor`.
  - With `scripts = deny`, `scripts` reads `deny` / `config`.
  - A `file_edits` allow override reads `allow` / `session`.
  - A scoped `scripts` grant appears in `scopes`.
- `yolo_shows_in_the_view_but_not_on_the_floor_or_a_deny`. With the session's YOLO on:
  - an `ask` gate reads `allow` / `yolo`;
  - `restart` stays `ask` / `floor`;
  - a `deny` gate stays `deny`;
  - `yolo_source` is `session`.
- `approvals_list_names_every_gate`. The list has one line per gate key, plus the yolo line.
- `approvals_on_and_ask_set_a_session_override`. `file_edits on` and then `file_edits ask` change the view as the rules say.
- `approvals_refuses_the_floor_and_a_config_deny`. `restart on` and, with `scripts = deny`, `scripts on` each return an `Error:` line, and the view is unchanged.
- `approvals_revoke_clears_a_gate_and_all`. `revoke scripts` clears that gate's grant and override. `revoke all` also clears the session YOLO.
- `approvals_yolo_on_warns_and_names_the_floor`. The outcome has `yolo_turned_on` set, and the lines contain `restart`, `new_hosts`, `sandbox_escape` and `deny`.
- `approvals_rejects_an_unknown_gate_or_verb`.
- `the_approvals_request_acts_on_the_session`. On a test state with session `s1`, `yolo on` replies `Response::Approvals` with `state.yolo` true, and the session's `approvals.yolo_setting()` is `Some(true)`. An unknown session and a ghost id each get one `Error:` line.
- `approvals_request_and_reply_round_trip` (`ipc_tests.rs`).

## Mutation checks (run each once; copy the file first, restore from the copy, and confirm with `cmp`; the named, kept test must FAIL)

1. `view.rs` skips the floor rule → `yolo_shows_in_the_view_but_not_on_the_floor_or_a_deny` fails.
2. `view.rs` checks YOLO before `deny` → `yolo_shows_in_the_view_but_not_on_the_floor_or_a_deny` fails.
3. `command.rs` maps `<gate> on` to `Override::Ask` → `approvals_on_and_ask_set_a_session_override` fails.
4. `command.rs` leaves `yolo_turned_on` false on `yolo on` → `approvals_yolo_on_warns_and_names_the_floor` fails.
5. The handler runs the command on a fresh `SessionGrants::default()` instead of the session's own → `the_approvals_request_acts_on_the_session` fails.
6. (Bounce 1, [bug-07a-1](bugs/bug-07a-1.md)) `view.rs`: put back `7baedd92`'s `yolo_source` (`session` when the session's setting is `Some(true)`, else `config` when `cfg.yolo`, else `off`) → `the_view_reports_yolo_off_when_the_session_turns_it_off` fails.
7. (Bounce 1) `view.rs`: rule 4 tests the rendered scopes again (`scopes.iter().any(|s| s == "*")`) → `a_scope_named_star_is_not_a_whole_gate_grant` fails.

**Do not report a mutation as failing unless the kept, named test is what failed.**

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed tasks per edit.
2. **Implement** edits 1–5 and the ten tests.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run every mutation check.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in the_view_names_each_gates_mode_and_source yolo_shows_in_the_view_but_not_on_the_floor_or_a_deny approvals_list_names_every_gate approvals_on_and_ask_set_a_session_override approvals_refuses_the_floor_and_a_config_deny approvals_revoke_clears_a_gate_and_all approvals_yolo_on_warns_and_names_the_floor approvals_rejects_an_unknown_gate_or_verb the_approvals_request_acts_on_the_session approvals_request_and_reply_round_trip; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `grep -c 'Approvals {' src/ipc.rs` prints at least `2`.
3. `ls src/daemon/approval/view.rs src/daemon/approval/command.rs src/daemon/server/approvals.rs` lists all three.
4. (Preservation) `grep -c 'SessionApproval' src/cli/commands/approval.rs` prints at least `1`. The client is phase 07b's.
5. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
6. ([bug-07a-1](bugs/bug-07a-1.md)) `for t in the_view_reports_yolo_off_when_the_session_turns_it_off a_scope_named_star_is_not_a_whole_gate_grant; do grep -rqE "fn $t\b" src/daemon/approval || echo "missing: $t"; done` prints nothing. Today it prints two `missing:` lines. The two tests assert what bug-07a-1's Definition of done says: `yolo_source` is `off` whenever `yolo` is false, and a grant scoped `"*"` leaves the gate's mode at its config value, as `decide` does, while a `None` grant reads `allow` / `session`.
7. ([bug-07a-1](bugs/bug-07a-1.md)) Mutations 6 and 7 each make their named test FAIL. Paste each `FAILED` name and its `test result:` line.

## Authorizations

- The three new modules, and the two new `Request` / `Response` variants (no protocol bump).
- No new dependency.

## Out of scope

- The client: `/approvals`, `chat --yolo`, `SessionApproval` and the status bar (phases 07b–07c).
- The panel's diff styling (07d).
- Docs (08).

## Update Log

### Update — 2026-12-19 06:14 (started)

Work begun: wire types, `SessionGrants` accessors, the view, the command
interpreter, the IPC handler and the ten named tests.

### Update — 2026-12-19 07:32 (end-to-end verification)

All five edits landed and the ten named tests exist and pass. Evidence below is
pinned from real runs; each acceptance criterion was run as its own command.

**Acceptance criterion 1 — the ten named tests exist** (`for t in …; do grep
-rqE "fn $t\b" src || echo "missing: $t"; done`): no output — every name is
present.

**Acceptance criterion 2 — the IPC variants** (`grep -c 'Approvals {'
src/ipc.rs`): `2` (one on `Request`, one on `Response`).

**Acceptance criterion 3 — the three new modules** (`ls
src/daemon/approval/view.rs src/daemon/approval/command.rs
src/daemon/server/approvals.rs`): all three listed.

**Acceptance criterion 4 — the client untouched** (`grep -c 'SessionApproval'
src/cli/commands/approval.rs`): `42` — preserved for phase 07b.

**Acceptance criterion 5 — no failing suite** (`cargo test 2>&1 | grep 'test
result' | grep -vc 'ok\.'`): `0` — 16 `test result: ok.` lines, none failing.

**The named tests, from the live `cargo test --lib` run:**

```
test daemon::approval::command::tests::approvals_list_names_every_gate ... ok
test daemon::approval::command::tests::approvals_rejects_an_unknown_gate_or_verb ... ok
test daemon::approval::command::tests::approvals_on_and_ask_set_a_session_override ... ok
test daemon::approval::command::tests::approvals_refuses_the_floor_and_a_config_deny ... ok
test daemon::approval::command::tests::approvals_yolo_on_warns_and_names_the_floor ... ok
test daemon::approval::command::tests::approvals_revoke_clears_a_gate_and_all ... ok
test daemon::approval::view::tests::the_view_names_each_gates_mode_and_source ... ok
test daemon::approval::view::tests::yolo_shows_in_the_view_but_not_on_the_floor_or_a_deny ... ok
test daemon::server::approvals::tests::the_approvals_request_acts_on_the_session ... ok
test ipc::tests::approvals_request_and_reply_round_trip ... ok
```

**Mutation checks** (each applied once to the file, named test confirmed
FAILING, file restored and `cmp`-confirmed):

1. `view.rs` skips the floor rule → `test
   daemon::approval::view::tests::yolo_shows_in_the_view_but_not_on_the_floor_or_a_deny
   ... FAILED` — `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0
   measured; 4812 filtered out`.
2. `view.rs` checks YOLO before `deny` → same named test `FAILED` — `test
   result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4812 filtered
   out`.
3. `command.rs` maps `<gate> on` to `Override::Ask` → `test
   daemon::approval::command::tests::approvals_on_and_ask_set_a_session_override
   ... FAILED` — `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0
   measured; 4812 filtered out`.
4. `command.rs` leaves `yolo_turned_on` false on `yolo on` → `test
   daemon::approval::command::tests::approvals_yolo_on_warns_and_names_the_floor
   ... FAILED` — `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0
   measured; 4812 filtered out`.
5. The handler runs the command on a fresh `SessionGrants::default()` → `test
   daemon::server::approvals::tests::the_approvals_request_acts_on_the_session
   ... FAILED` — `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0
   measured; 4812 filtered out`.

**Positive control.** Mutation 5 is the positive control for the handler test:
running the command on a throwaway grants object — the state a broken handler
would report — turns `the_approvals_request_acts_on_the_session` red, so the
green run proves the handler acted on the session's own `SessionGrants` and the
reply's view is derived from it.

### Update — 2026-12-19 07:36 (complete, server-authored)

**Summary:** Phase 07a is implemented and committed (`7baedd9`, 14 files, +969). The three new modules are in place: `view.rs` builds an `ApprovalState` per gate in `Gate::ALL` order following `decide`'s precedence (deny → floor → session override → whole-gate grant → config allow → YOLO → config mode), `command.rs` interprets the `/approvals` grammar (list, `<gate> on/ask/off`, `revoke <gate>` / `revoke all` / `all off` / `reset`, `yolo on/off` with the `YOLO_WARNING` const and `yolo_turned_on`), and `server/approvals.rs` dispatches `Request::Approvals` beside `McpList` — ghost ids refused, unknown sessions get `Error: no such session` with `ApprovalState::default()`, and the command runs under `with_sessions` (off the `.await`, via `spawn_blocking`) against the running config's `[approvals]`. `SessionGrants` gained the three read accessors plus a public `yolo_effective`; the two wire structs landed in `ipc_types.rs` with the `Response` kind-name arm updated; `Request`/`Response::Approvals` variants added with no protocol bump.

**Notes for review**

- **Adaptation:** the spec said `src/daemon/approval/gate.rs` is 434 lines; it now carries the accessors inline (~455), well under the 800 cap. `server/approvals.rs` uses `spawn_blocking` around the lock section because `with_sessions` is a blocking std-mutex closure — this satisfies "never hold the session lock across an `.await`" while keeping the handler async.
- **Handler test config:** `approvals_sees_the_config_deny` pins the deny behavior through a temp-HOME config file rather than installing a global `ConfigHandle` — installing the process-wide handle leaked into unrelated HOME-based tests (sandbox_open, ask_skill, shell::session) and broke 7 of them; uninstalled `config::current()` re-reads the file per call, which is the documented test behavior.
- **Mutation checks:** all five ran; each named test FAILED under its mutation and passed after restore (`cmp`-verified). Mutation 5 doubles as the positive control for the handler test.
- **Verification:** `cargo fmt --all -- --check` clean, clippy `-D warnings` clean, full `cargo test` green (16 suites, all `ok.`, AC5 count 0). Status left `in-progress` per the lifecycle; completion bookkeeping is the server's.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.22.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 8.09s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.23s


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
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.70s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.24s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-87c51c567bcfb538)
kill: (3450804): No such process
kill: (-3451519): No such process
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
- `docs/dev/milestones/M51-approvals/phase-07a-approvals-daemon.md` — +72 -1
- `src/daemon/approval/command.rs` — +180 -0
- `src/daemon/approval/command_tests.rs` — +227 -0
- `src/daemon/approval/gate.rs` — +17 -1
- `src/daemon/approval/mod.rs` — +2 -0
- `src/daemon/approval/view.rs` — +69 -0
- `src/daemon/approval/view_tests.rs` — +95 -0
- `src/daemon/server/approvals.rs` — +76 -0
- `src/daemon/server/approvals_tests.rs` — +127 -0
- `src/daemon/server/mod.rs` — +4 -0
- `src/ipc.rs` — +16 -0
- `src/ipc_tests.rs` — +56 -0
- `src/ipc_types.rs` — +27 -0

**Commit:** 7baedd922a96de0fb9ed0282722882b30a7d5ed7

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-19 (bounced)

- Gates, re-run independently at `4d55d590`: `cargo fmt --all -- --check` clean; `cargo build` clean; `cargo clippy --all-targets --all-features -- -D warnings` exit 0; `cargo test` exit 0 (`ok. 4803 passed; 0 failed; 10 ignored` for the lib), 16 `test result:` lines, none of them non-`ok.`.
- Mutations 1–5, re-run by the reviewer. Each was made from a scratchpad copy, restored from it and confirmed with `cmp`. Each named test FAILED with `FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4812 filtered out`:
  - 1 (the floor branch removed) → `daemon::approval::view::tests::yolo_shows_in_the_view_but_not_on_the_floor_or_a_deny`.
  - 2 (`if yolo && !gate.is_floor()` ahead of the `deny` branch) → the same test.
  - 3 (`on` → `Override::Ask`) → `daemon::approval::command::tests::approvals_on_and_ask_set_a_session_override`.
  - 4 (`yolo_turned_on = false`) → `daemon::approval::command::tests::approvals_yolo_on_warns_and_names_the_floor`.
  - 5 (the command run on `&mut SessionGrants::default()`) → `daemon::server::approvals::tests::the_approvals_request_acts_on_the_session`.
- `view.rs` against `decide()`: `deny` → floor → override → whole-gate grant → config `allow` → YOLO on `ask`/`safe` → config mode, the order Edit 3 names. Safe+YOLO reads `allow` / `yolo`. `decide` allows that either as `Safe` or as `Yolo`, so the two agree. An `Ask` override beats YOLO in both. The two disagreements are bug-07a-1: `yolo_source` is `config` when the session turned YOLO off over `[approvals] yolo = true`, and a grant scoped `"*"` reads as a whole-gate grant. The per-request floor for a `Config` edit that touches `[approvals]` and `preapproved` cannot show in a per-gate view. `YOLO_WARNING` names the first; accepted.
- Handler: a ghost id is refused before any lock. The session lock is taken inside `spawn_blocking` through `with_sessions`, and nothing is awaited while it is held. An unknown session gets `Error: no such session` with `ApprovalState::default()`. `config::current()` is read before the blocking section. No `unwrap`/`expect`/`panic!` in production code, no `#[allow]`, no `unsafe`.
- Files: only the closed list plus the three new `*_tests.rs` files. `approvals_sees_the_config_deny` takes `test_home()` once and writes only to its temp HOME. The HOME-leak check (`find ~/.daemoneye -newer <marker> -type f -not -path '*/var/*'`) shows only the two `memory/knowledge/` files the user's own running daemon wrote; nothing from the suite.
- Tests: the named ten assert behaviour, mostly state and `decide`-visible modes, with few restated strings. Two nits, optional, which the executor may decline. `the_view_reports_an_override_and_a_grant` (`approvals_tests.rs`) seeds no grant, and its `!outcome.lines.is_empty()` adds nothing that `the_view_names_each_gates_mode_and_source` does not already hold. The Update Log pins per-test `… ok` lines, which the Spec's Evidence step says not to do.
- **Calibration:** the spec named no test for a session YOLO `off` over a config `on`. Its "`*` for a whole-gate grant" also invited the display-string check. Recorded as `spec_bug`.

### 2026-12-19 — architect takeover of bug-07a-1 (Claude Opus 5.5)

**Fixed** in `view.rs`:
- `yolo_source` now reads `off` whenever the YOLO in effect is off. Otherwise it reads `session` when the session turned YOLO on, else `config`.
- Rule 4 now tests for a `None` scope (`whole_gate`) rather than the rendered `*`, so a grant scoped literally `"*"` covers only that scope, as `decide` reads it.

**Tests** in `view_tests.rs`:
- `the_view_reports_yolo_off_when_the_session_turns_it_off`;
- `a_scope_named_star_is_not_a_whole_gate_grant`, which also checks that `decide` agrees.

**Criterion 6:** prints nothing.

**Mutations 6–7.** Each file was copied, mutated, restored and checked with `cmp`. Each failed with `test result: FAILED. 0 passed; 1 failed`:
- 6: `if !yolo {` → `if !yolo && !cfg.yolo {`, which brings back `config` for a session that turned YOLO off: `the_view_reports_yolo_off_when_the_session_turns_it_off ... FAILED`.
- 7: `whole_gate` → `scopes.iter().any(|s| s == "*")`: `a_scope_named_star_is_not_a_whole_gate_grant ... FAILED`.

**Gates.**
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --all-targets --all-features -- -D warnings`: clean.
- `cargo test`: exit 0, 16 `test result:` lines, all `ok.`; the lib suite reports `test result: ok. 4805 passed; 0 failed; 10 ignored`.

### Review verdict — 2026-12-19

- **Verdict:** escalated
- **Bounces:** 1 ([bug-07a-1](bugs/bug-07a-1.md), `spec_bug`), then a session takeover.
- **Executor:** GLM-5.3-Flash, then Claude Code (direct takeover).
- **Scope deviations:** none.
- **Calibration:**
  - When a spec gives a display form (`*` for a whole-gate grant), it must say the logic reads the underlying value, not the rendered string.
  - Name the "config on, session off" case for any value with two sources.
