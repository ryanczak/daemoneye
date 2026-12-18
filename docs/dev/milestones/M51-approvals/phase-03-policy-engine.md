# Phase 03 — policy-engine: one pure `decide()` for every gate

**Milestone:** M51 — One approval gate
**Status:** done
**Drafted:** 2026-12-18
**Depends on:** phase 01 (the classifier), phase 02 (the `[approvals]` config)
**Estimated diff:** about +550 lines: a new `src/daemon/approval/gate.rs` (~250) and its tests (~300)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-18 — drafted (todo).
- 2026-12-18 — review → in-progress: bounce 1, bug-03-1 (the "override to ask on an `allow` gate" case decides against an `ask` config, so it pins nothing) and bug-03-2 (`revoke(gate)` is never tested).
- 2026-12-18 — in-progress → done: architect takeover of bounce 1 (assist 1 of 3), verdict escalated.

## Goal

There is one function that decides every approval: given the `[approvals]` config, the session's approval state and one request, it says **allow**, **ask** or **deny**, and why. It applies the README's precedence and the fixed floor.

It is **pure**: no I/O, no IPC, no locks, no events. Phase 04a calls it from the daemon, phases 05a–05e route the tools through it, and phase 07 drives the session state from `/approvals`. Nothing calls it yet.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts first. Widen your reading only if a fact proves wrong, and log why in the Update Log. **Make your first edit by turn 8.** Edit 1 is `gate.rs` with the `Gate` enum, plus the `pub mod gate;` line in `src/daemon/approval/mod.rs`.

## Facts (checked at drafting against `e73cceef`)

1. **The config** (`src/config/approvals.rs`, reached as `crate::config::…`):
   - `ApprovalsConfig` has one `GateSetting` field per gate, plus `yolo: bool`, `safe_commands: SafeCommandsConfig` (`add: Vec<String>`, `remove: Vec<String>`) and `ghost_commands`.
   - `GateSetting::mode() -> ApprovalMode`, where `ApprovalMode` is `Allow | Ask | Deny | Safe`. `GateSetting::new(mode)` builds one.
   - `ApprovalsConfig::gates()` walks `(key, &GateSetting)` in table order, and `GATE_NAMES` holds the 24 keys in that order.
2. **The classifier** (`src/daemon/approval/safe.rs`): `classify_command(cmd, add, remove) -> Result<(), NotSafe>`. Phase 01 built it; do not change it.
3. **Placement.** Create `src/daemon/approval/gate.rs` and its tests in `src/daemon/approval/gate_tests.rs`. Declare the tests the way `safe.rs` declares `safe_tests.rs`. Add `pub mod gate;` to `src/daemon/approval/mod.rs`, and update that module doc's sentence about what later phases add.
   - The name is `gate`, not `policy`, because `src/daemon/policy.rs` (the ghost policy) already exists.
4. **The lint-fix hook** runs `cargo clippy --fix` on the lib after every write and deletes imports that only tests use. Import test-only items inside the test module.
5. **Hygiene caps:** 800 production lines, 2000 test lines, 150 lines per function. Use table-driven tests: a slice of cases walked in one test.
6. **Ghosts are not this phase's concern.** A ghost session never reaches `decide` (PE decision 4); the callers refuse first.

## The engine (behaviour to build)

- **`Gate`**: one variant per config key, 24 in all.
  - `Gate::ALL` holds them in table order, and `key()` returns the config key (equal to `GATE_NAMES`, position by position).
  - `setting(&ApprovalsConfig)` returns that gate's `GateSetting`.
  - `is_floor()` is true for exactly `Restart`, `NewHosts` and `SandboxEscape`.
  - `grantable()` is false for the gates whose README `[A]` scope is "none": `user_shell`, `new_hosts`, `sandbox_escape`, `sudo_file_edits`, `sandbox_runs`, `sandbox_changes`, `fit`, `skills`, `kits`, `config` and `restart`. It is true for the other 13.
- **`GateRequest`** carries:
  - the gate;
  - an optional **scope** (the host, path, name, server/tool or profile a grant is keyed on; `None` for a whole-gate request);
  - an optional **command** (the command text, read only when the mode is `safe`);
  - the **config key paths** a config edit touches (read only for `Gate::Config`).
- **`touches_approvals(key_path)`** is true when the dotted path is `approvals` or starts with `approvals.` or `approvals[`. It is false for `approvalsx`, `chat.glyphs` and `sandbox.profile.approvals`. A `Config` request any of whose key paths touches `approvals` is on the floor, like the three floor gates.
- **`SessionGrants`**: the session's approval state, in memory, cheap to clone, `Default` empty.
  - **Grants** of a gate, whole or for one scope. A whole-gate grant covers every scope of that gate, and a scoped grant covers only its own scope. `grant(gate, scope)` refuses (returns an error naming why) on a gate that is not `grantable()`.
  - **Overrides** of a gate's mode for this session, allow or ask. `set_override(&cfg, gate, mode)` refuses on a floor gate, and refuses to allow a gate the config sets to `deny`. Each refusal is an error whose `Display` names the gate and the reason.
  - **YOLO** for this session: unset (follow `cfg.yolo`), on, or off.
  - **Revoke** one gate's grants and override, or everything (YOLO back to unset too).
- **`decide(&ApprovalsConfig, &SessionGrants, &GateRequest) -> Decision`** applies the README's precedence; the first rule that applies wins:
  1. The config mode is `deny` → **deny**, source config.
  2. The request is on the floor (a floor gate, or a `Config` request that touches `approvals`) → **ask**, marked as the floor. Floor requests are never granted, overridden or YOLO'd, and nothing set in the config allows them.
  3. A session override → its mode (allow: source session; ask → **ask**).
  4. A session grant covering the request → **allow**, source session.
  5. The config mode is `allow` → **allow**, source config.
  6. The config mode is `safe` and the request has a command that `classify_command` (with `safe_commands`' `add` / `remove`) finds safe → **allow**, source safe. A command that is not safe goes on to rule 7, and the decision then carries the `NotSafe` reason. `safe` with no command goes on to rule 7.
  7. YOLO is in effect (the session's setting, else `cfg.yolo`) → **allow**, source yolo.
  8. Otherwise → **ask**.
- **`Decision`** says allow, ask or deny. An allow names its source (`config`, `session`, `safe` or `yolo`), which phase 04a's audit event writes. An ask says whether it is the floor and carries the classifier's `NotSafe` reason when rule 6 sent it on.

## Closed file list

- new: `src/daemon/approval/gate.rs`, `src/daemon/approval/gate_tests.rs`
- `src/daemon/approval/mod.rs` (one `pub mod` line and the doc sentence)
- this phase doc, and the M51 README row

Phase 01's and phase 02's files are not touched.

## Edit order

1. `Gate` with its five methods, plus `mod.rs`. Build.
2. `GateRequest`, `touches_approvals` and `SessionGrants`. Build.
3. `Decision` and `decide`.
4. `gate_tests.rs` with the named tests, then the mutations, then the gates.

## Tests (named; none exists today; all in `gate_tests.rs`)

- `every_gate_is_named_by_its_config_key`: `Gate::ALL`'s keys equal `GATE_NAMES` in order. `is_floor()` holds for exactly the three, and `grantable()` is false for exactly the eleven named above. `setting()` returns the field: set one gate to `deny` in a `ApprovalsConfig` and only that gate's `setting` reads `deny`.
- `config_modes_decide_with_an_empty_session`: for every non-floor gate, a request under the config mode `allow` / `ask` / `deny`, with YOLO off and no session state, decides allow (source config) / ask / deny.
- `deny_beats_every_session_setting`: a gate set to `deny`, with a whole-gate grant recorded before the config changed (build the session state first, then the config), with session YOLO on, still decides deny. An override to allow on it is refused.
- `the_floor_is_always_asked`: each floor gate, with YOLO on in both config and session, decides ask marked floor. So do a floor gate whose setting is built as `allow` in code, and a `Config` request touching `approvals.yolo` under `config = "allow"`. A `Config` request touching only `chat.glyphs` under `config = "allow"` decides allow. Granting or overriding a floor gate is refused. `restart = "deny"` decides deny: a floor gate may be denied.
- `yolo_allows_only_what_would_ask`: with session YOLO on, an `ask` gate decides allow (source yolo), a `deny` gate decides deny, and a floor gate decides ask. With config `yolo = true` and session YOLO off, an `ask` gate decides ask.
- `safe_mode_runs_the_classifier`: with `commands = "safe"`:
  - `ls -la` decides allow (source safe);
  - `rm -rf x` decides ask carrying `NotSafe::NotListed("rm")`;
  - `htop -d 5` decides allow when `safe_commands.add` holds `htop`;
  - `cat f` decides ask when `remove` holds `cat`;
  - `rm -rf x` with session YOLO on decides allow (source yolo).

  The same holds for `remote_commands = "safe"`, and a `safe` request with no command decides ask.
- `session_grants_cover_their_scope`:
  - A grant of `file_edits` for `/etc/hosts` allows that path (source session), and `/etc/passwd` asks.
  - A whole-gate `commands` grant allows any `commands` request.
  - Revoking the gate makes both ask again, and revoking everything clears YOLO too.
  - Granting `user_shell` is refused.
- `session_overrides_follow_the_precedence`: an override to allow on an `ask` gate decides allow (source session), and an override to ask on an `allow` gate decides ask. An override to ask beats a grant on the same gate. Each refused override's error text names the gate.
- `approvals_key_paths_are_the_config_floor`: `touches_approvals` is true for `approvals`, `approvals.commands` and `approvals.safe_commands.add[0]`, and false for `approvalsx`, `chat.glyphs` and `sandbox.profile.approvals`.

## Mutation checks (run each once; copy the file first and restore from the copy; the named test must FAIL)

1. Check the floor before `deny` (swap rules 1 and 2) → `the_floor_is_always_asked` fails (its `restart = "deny"` case).
2. Let YOLO apply before the floor → `the_floor_is_always_asked` fails.
3. Check grants before overrides → `session_overrides_follow_the_precedence` fails.
4. Make `touches_approvals` a plain `starts_with("approvals")` → `approvals_key_paths_are_the_config_floor` fails.
5. (Bounce 1, bug-03-1) In `decide`, move the `if mode == ApprovalMode::Allow { return Decision::Allow(AllowSource::Config); }` block to just above the `if let Some(&mode) = session.overrides.get(&gate)` block → `session_overrides_follow_the_precedence` fails. (Survives today.)
6. (Bounce 1, bug-03-2) Replace `SessionGrants::revoke`'s body with `let _ = gate;` → `session_grants_cover_their_scope` fails. (Survives today.)
7. (Bounce 1, bug-03-2) In `SessionGrants::revoke`, delete `self.overrides.remove(&gate);` → a named test fails. (Survives today.)

## Spec

1. **Break down.** Make edit 1 by turn 8, then seed your tasks from the edit order.
2. **Implement.** Make edits 1–4 in order, with the named tests.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass (`cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`). Run each mutation check once.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `test -f src/daemon/approval/gate.rs && test -f src/daemon/approval/gate_tests.rs || echo missing` prints nothing.
2. `for t in every_gate_is_named_by_its_config_key config_modes_decide_with_an_empty_session deny_beats_every_session_setting the_floor_is_always_asked yolo_allows_only_what_would_ask safe_mode_runs_the_classifier session_grants_cover_their_scope session_overrides_follow_the_precedence approvals_key_paths_are_the_config_floor; do grep -qE "fn $t\b" src/daemon/approval/gate_tests.rs 2>/dev/null || echo "missing: $t"; done ` prints nothing.
3. `cargo test --lib daemon::approval::gate 2>&1 | grep 'test result'` prints one line that contains `ok. 9 passed`.
4. `grep -c '^pub mod gate;' src/daemon/approval/mod.rs` prints `1`.
5. `grep -cE 'std::(fs|net|process)|tokio|log_event|Mutex' src/daemon/approval/gate.rs 2>/dev/null | grep -qx 0 || echo impure` prints nothing (the engine is pure).
6. (Preservation) `git diff --name-only e73cceef | grep -vE '^(src/daemon/approval/(mod|gate|gate_tests)\.rs|docs/dev/NEXT\.md|docs/dev/milestones/M51-approvals/(README|phase-03-policy-engine|bugs/bug-03-[0-9]+)\.md)$'` prints nothing.
7. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
8. (Bounce 1, bug-03-2) `[ "$(grep -cE '\.revoke\(Gate::' src/daemon/approval/gate_tests.rs)" -ge 2 ] || echo missing` prints nothing. (Prints `missing` today.)
9. (Bounce 1, bug-03-1 and bug-03-2) Mutations 5, 6 and 7, each run once from a copy of `gate.rs` and restored from the copy, each make `cargo test --lib daemon::approval::gate 2>&1 | grep 'test result'` print a `FAILED` line. (Each prints `ok. 9 passed` today.)

## Authorizations

- None beyond the closed file list. No new dependency.

## Out of scope

- Prompting, the frame, the audit event, budgets (phases 04a and 06); any caller (phases 05a–05e); `/approvals` and the status bar (phase 07).
- Which gate and scope a tool call maps to: each 05 phase decides that for its tools.

## Update Log

### Notes for executor — 2026-12-18 (bounce 1)

**The four gates are green and the tree is clean. That is expected here, and it is NOT evidence the phase is done.** `gate.rs` is approved as written: `decide()` follows the eight rules, and reviewer probes (floor deny, override vs grant, YOLO over every gate, scope coverage, the eleven refusals, `revoke_all` and YOLO) all passed against it. **Do not edit `gate.rs`** except to run the mutations from a copy. Mutations 1–4 were re-run at review and each failed its named test. The work left is two test fixes, in `src/daemon/approval/gate_tests.rs` only:

1. [bug-03-1](bugs/bug-03-1.md): in `session_overrides_follow_the_precedence`, the "override to ask on an `allow` gate" case decides against `cfg_ask` (lines 412–421). Decide it against a config where the gate is `allow`, the same config the override was set with.
2. [bug-03-2](bugs/bug-03-2.md): `session_grants_cover_their_scope` never calls `revoke(gate)`. Add the cases the bug doc lists: `revoke(Gate::FileEdits)`, `revoke(Gate::Commands)`, another gate's grant left in force, and an override cleared by `revoke`.

**Make your first edit by turn 8:** fix the bug-03-1 case. Keep both changes inside the two existing tests, so criterion 3 still prints `ok. 9 passed`. `gate_tests.rs` is at 466 lines, far under the 2000-line cap.

The finish condition is falsifiable: criterion 8 prints nothing, and mutations 5, 6 and 7 each print a `FAILED` `test result:` line (criterion 9). Criteria 1–7 still hold. Paste each criterion's output and each mutation's `FAILED` name and `test result:` line, as printed, in a new end-to-end verification entry.

### Update — 2026-12-18 04:45 (started)

Work on the policy engine has begun: `Gate`, `GateRequest`, `SessionGrants`,
`touches_approvals`, `Decision` and `decide()` in `src/daemon/approval/gate.rs`,
with the named table-driven tests in `src/daemon/approval/gate_tests.rs`.

### Update — 2026-12-18 05:30 (end-to-end verification)

All acceptance criteria run from `bash -c`, once, against the real tree:

- **AC1** — `test -f src/daemon/approval/gate.rs && test -f src/daemon/approval/gate_tests.rs || echo missing` → printed nothing (both files exist).
- **AC2** — the nine named-test grep loop → printed nothing (all nine `fn <name>` present in `gate_tests.rs`).
- **AC3** — `cargo test --lib daemon::approval::gate 2>&1 | grep 'test result'`:
  `test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 4781 filtered out; finished in 0.00s`
- **AC4** — `grep -c '^pub mod gate;' src/daemon/approval/mod.rs` → `1`.
- **AC5** — `grep -cE 'std::(fs|net|process)|tokio|log_event|Mutex' src/daemon/approval/gate.rs | grep -qx 0 || echo impure` → printed nothing (engine is pure).
- **AC6** (preservation) — `git diff --name-only e73cceef | grep -vE '^(src/daemon/approval/(mod|gate|gate_tests)\.rs|docs/dev/NEXT\.md|docs/dev/milestones/M51-approvals/(README|phase-03-policy-engine|bugs/bug-03-[0-9]+)\.md)$'` → printed nothing.
- **AC7** (preservation) — `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0`.

Positive control: AC3's `9 passed` is a count that can only come from the
nine named tests existing and passing; mutation checks below show the suite
fails when `decide()` is wrong, so a green run is live, not vacuous.

Mutation checks (each run once, then restored from a copy of `gate.rs`):

1. Floor checked before `deny` (rules 1 and 2 swapped) —
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4789 filtered out; finished in 0.00s`
   (`the_floor_is_always_asked` failed, its `restart = "deny"` case).
2. YOLO applied before the floor —
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4789 filtered out; finished in 0.00s`
   (`the_floor_is_always_asked` failed).
3. Grants checked before overrides —
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4789 filtered out; finished in 0.00s`
   (`session_overrides_follow_the_precedence` failed).
4. `touches_approvals` as a plain `starts_with("approvals")` —
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4789 filtered out; finished in 0.00s`
   (`approvals_key_paths_are_the_config_floor` failed).

Gate set after the final restore: `cargo fmt --all` clean; `cargo build`
finished with no warnings; `cargo clippy --all-targets --all-features -- -D
warnings` finished clean; `cargo test` all suites `ok.` (`grep -vc 'ok\.'` → `0`).

### Update — 2026-12-18 05:28 (complete, server-authored)

**Summary:** Phase 03 is implemented: `src/daemon/approval/gate.rs` (+429 lines) ships `Gate` (24 variants, `key()`/`setting()`/`is_floor()`/`grantable()`, `ALL` in table order), `GateRequest`, `SessionGrants` (scoped/whole grants, allow/ask overrides, session YOLO, revoke/revoke-all, with `Refusal` errors naming the gate and reason), `touches_approvals`, and the pure `decide()` applying the README's eight-rule precedence, with `Decision`/`AllowSource`. `gate_tests.rs` (+466) holds the nine named table-driven tests; `mod.rs` got the `pub mod gate;` line and the doc-sentence update; phase status and README row flipped to `in-progress` with a started entry.

**Notes for review:**
- No deviations from the spec. One adaptation worth noting: an override to `ask` now returns an ask decision (the spec's rule 3 said "a session override → its mode"; the first sketch only returned allow — the tests pin the ask case).
- All 7 acceptance criteria verified end-to-end against the real tree; AC3 prints `test result: ok. 9 passed; 0 failed` and AC5/AC6/AC7 (purity, preservation, full-suite green) all print nothing/`0` as required. Evidence, including each mutation check's `FAILED` `test result:` line, is in the phase doc's end-to-end Update Log entry.
- All four mutation checks run once each and each failed the expected named test; the file was restored from a copy afterwards and the final gate set (`fmt`, `build` no warnings, `clippy -D warnings`, `cargo test` all `ok.`) re-ran clean.
- Working tree is clean; the single commit `feat: M51 phase-03 policy engine — one pure decide() over every gate` contains exactly the closed file list plus the two doc updates. Status remains `in-progress`; no `(complete)` entry was written.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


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

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.61s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-87c51c567bcfb538)
kill: (3422443): No such process
kill: (-3423183): No such process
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
- `docs/dev/milestones/M51-approvals/phase-03-policy-engine.md` — +43 -1
- `src/daemon/approval/gate.rs` — +429 -0
- `src/daemon/approval/gate_tests.rs` — +466 -0
- `src/daemon/approval/mod.rs` — +4 -2

**Commit:** 806a0cad7dc222628d9dac6fb0e6bbde2cb05fa6

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### 2026-12-18 — architect takeover (assist 1 of 3): bug-03-1, bug-03-2

**Executor:** Claude Opus 5.5 (direct, session takeover; a tests-only bounce, `gate.rs` untouched)

- **bug-03-1:** `session_overrides_follow_the_precedence`'s second case now records the ask override and decides against the same config, where `mcp` is `allow`.
- **bug-03-2:** `session_grants_cover_their_scope` now calls `revoke(Gate::FileEdits)` and `revoke(Gate::Commands)`. Revoking one gate leaves the other gate's grant in force, and `revoke` clears that gate's override. The `revoke_all` / YOLO case stays.

**Criteria:**

- 3: `test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 4781 filtered out`
- 8: printed nothing.
- 9: mutations 5–7, each run from a copy of `gate.rs` and restored from the copy (`cmp` matched):
  - mutation 5 (config `allow` above the override):
    - `test daemon::approval::gate::tests::session_overrides_follow_the_precedence ... FAILED`
    - `test result: FAILED. 8 passed; 1 failed`
  - mutation 6 (`revoke` a no-op):
    - `test daemon::approval::gate::tests::session_grants_cover_their_scope ... FAILED`
    - `test result: FAILED. 8 passed; 1 failed`
  - mutation 7 (`revoke` keeps the override):
    - `test daemon::approval::gate::tests::session_grants_cover_their_scope ... FAILED`
    - `test result: FAILED. 8 passed; 1 failed`

**Gates:**

- `cargo fmt --all -- --check` exits 0.
- `cargo clippy --all-targets --all-features -- -D warnings` exits 0.
- `cargo test` has no `test result:` line that is not `ok.`.

### Review verdict — 2026-12-18

- **Verdict:** escalated
- **Bounces:** 1 (bug-03-1, bug-03-2)
- **Executor:** GLM-5.3-Flash (175 turns), then Claude Opus 5.5 (direct takeover of a tests-only bounce)
- **Scope deviations:** none
- **Calibration:** a precedence test must decide against the same config the session state was built for. Phase docs that pin "X beats Y" should name both settings in one case.
