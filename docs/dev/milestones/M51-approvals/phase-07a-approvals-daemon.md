# Phase 07a — approvals-daemon: `/approvals` against the daemon's state

**Milestone:** M51 — One approval gate
**Status:** in-progress
**Drafted:** 2026-12-19
**Depends on:** phase 06b
**Estimated diff:** about +450 lines, most of it tests. Two new modules, one IPC pair and one handler. No client change.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-19 — drafted (todo).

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
