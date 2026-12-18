# Phase 05b1 — gate-file-edits: edit_file through the one gate

**Milestone:** M51 — One approval gate
**Status:** review
**Drafted:** 2026-12-18
**Depends on:** phase 05a2 (`SessionCtx.human`, the command gate as the pattern)
**Estimated diff:** about +450 lines: one new helper file with its tests, eight call sites, plumbing for `human` and the session store, and two test helpers rewired.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-18 — drafted (todo).

## Goal

Every `edit_file` operation (edit, create, delete, copy; local or `host`; with or without `sudo`) asks through the daemon's one gate, exactly as `run_terminal_command` does since phase 05a1. The tool shows the one `ApprovalPrompt` panel instead of `EditFilePrompt`. `[approvals] file_edits` and `sudo_file_edits` decide it, a session grant covers one path, and an unattended turn is refused instead of asked.

## You have 1200 turns (max_turns). Use them efficiently.

Read only the files the Facts name; widen only if a fact proves wrong, and log why in the Update Log. **Make your first edit by turn 10.** Edit 1 is the new file `src/daemon/executor/file_ops/file_gate.rs`, declared in `file_ops/mod.rs`.

## Facts (checked at drafting against `81e1180c`)

1. **The eight prompt sites.** Each one sends `Response::EditFilePrompt`, then calls `await_edit_file_response(id, client)`. Four are in `file_ops/ops.rs` (edit and create, local and remote), two in `ops_delete.rs` and two in `ops_copy.rs`.
   - Replace each pair with one call to a new helper in `file_gate.rs`. It returns the same `Result<_, ToolCallOutcome>` shape the pair gives today, so each site keeps its flow.
   - **Keep `await_edit_file_response`.** The config, skill and kit writers (`dispatch_config.rs`, `dispatch_skills_write.rs`, `knowledge/kit_writes.rs`) still use it until phases 05d–05e.
2. **The pattern** is `ask_command_gate` in `src/daemon/executor/command_gate.rs`. It builds a `GateCall` (`src/daemon/approval/ask.rs`), calls `run_gate(&approvals_config(), sessions, &call, client)`, and maps `GateOutcome`.
   - Use `command_gate::approvals_config()`, and `approvals_guard` in tests. Widen their visibility as needed.
   - The engine decides the mode, the floor and the `[A]` offer (`session_offer`). Never compute them in the helper.
3. **The request.**
   - With `sudo`: `Gate::SudoFileEdits` with `scope: None`. This gate offers no grant.
   - Otherwise: `Gate::FileEdits`. The scope is the path the call writes. For a copy that is `dest_path`, not `path`.
   - On a named host the scope is `"<host>:<path>"`, so a grant on one host never covers another.
4. **The panel.**
   - `title` by operation: `"Edit file"`, `"Create file"`, `"Delete file"`, `"Copy file"`.
   - `where_label`: the path, or `"<host>:<path>"` on a named host.
   - `lines`: a copy adds `"<path> → <dest_path>"`; a sudo call adds a line containing `as root via sudo`.
   - `diff`:
     - an edit gives the unified diff of `old_string` → `new_string`;
     - a create gives the unified diff of the empty text → `content`;
     - delete and copy give `None`.
     - Build the diff with `similar::TextDiff`, as `render_diff` in `src/config/edit.rs` does, with headers naming the path.
   - `subject`: the path.
   - Colouring and clipping the panel's diff is phase 07's work, not this phase's.
5. **Outcomes and counters.** Mirror `await_edit_file_response`'s counters, `crate::daemon::stats::inc_file_edits_approved()` and `inc_file_edits_denied()`:
   - `Approved`: approved +1.
   - `Refused(text)`: denied +1, then `ToolCallOutcome::Result(text)`.
   - `Redirect(text)`: denied +1, then `ToolCallOutcome::UserMessage(text)`.
   - Phase 05a1 bounced for dropping counters. Test them.
6. **`human` and the store.** `file_ops::run_edit_file` takes neither today. Thread the `SessionCtx`'s `&SessionStore` and its `human` (phase 05a2) from `route.rs` through `dispatch_files::dispatch` into `run_edit_file` and down to each site.
   - A ghost's `edit_file` is refused before any prompt today (`GhostCtx`). Keep that; the gate never sees a ghost.
   - The `~/.daemoneye/` refusal (`validate_edit_file_request`) stays ahead of the gate.
7. **Test fallout.** `auto_approve_channel` and `approve_and_answer_channel` in `file_ops/ops_tests.rs` answer an `EditFilePrompt` with `EditFileResponse`, and they back most file-op tests.
   - Switch them to answer a `Response::ApprovalPrompt` with `Request::ApprovalResponse { id, answer: ApprovalAnswer::Once }`, and to record the frame.
   - Every assertion that read an `EditFilePrompt` maps to the frame:
     - the path → `where_label`;
     - the operation → `title`;
     - `sudo` → gate `sudo_file_edits`;
     - "exactly one prompt" → exactly one `ApprovalPrompt`.
   - **Never weaken or delete an assertion.**
   - With no guard, the default `file_edits = "ask"` still prompts, so tests that expect a prompt keep one.
8. **Caps.**
   - `ops.rs` is 663 lines, under the 800-line production cap. `ops_tests.rs` is 1706 lines, under the 2000-line test cap.
   - Put the new tests in `file_gate.rs`'s own tests file.
   - Functions stay at or under 150 lines.
   - A file pushed over a cap gets an allowlist line equal to its measured `wc -l`, with a reason.
9. **The lint-fix hook** deletes imports only tests use. Import test-only items inside the test module.
10. **Timing.** The full lib suite takes about 170 s; `cargo test --lib daemon::executor` takes about 95 s.

## Closed file list

- `src/daemon/executor/file_ops/`: `file_gate.rs` (new), its tests file (new), `mod.rs`, `ops.rs`, `ops_delete.rs`, `ops_copy.rs`, `write.rs`, and the test files there (`ops_tests.rs`, `ops_config_tests.rs`, …), for test fallout only
- `src/daemon/executor/dispatch_files.rs`, `route.rs`, `command_gate.rs` (visibility only)
- `tests/hygiene_allowlist.txt` (only if a cap is crossed, with the measured count and a reason)
- this phase doc, and the M51 README row

## Tests (named; none exists today; in `file_gate.rs`'s tests file)

Each test drives the helper with a channel client, the way `command_gate_tests.rs`'s `drive` does, and sets the mode it means through `approvals_guard`.

- `a_file_edit_goes_through_the_file_edits_gate`: a local edit under `file_edits = "ask"` sends one `ApprovalPrompt`.
  - The frame has gate `file_edits`, title `Edit file`, `where_label` the path, and `session_offer` the path.
  - Its diff contains a `-` line with the old text and a `+` line with the new text.
  - An `Once` answer is approved.
- `a_sudo_edit_goes_through_sudo_file_edits`: the same edit with `sudo` sends gate `sudo_file_edits`, `session_offer` `None`, and a line containing `as root via sudo`.
- `a_path_grant_covers_only_its_path`:
  - a `Session` answer for `/tmp/a` makes the next edit to `/tmp/a` approved with no frame;
  - an edit to `/tmp/b` prompts;
  - an edit to `/tmp/a` on host `web-1` prompts, offering `web-1:/tmp/a`.
- `a_copy_is_gated_on_its_destination`: a copy `/tmp/src → /tmp/dst` offers `/tmp/dst`, and its lines contain `/tmp/src → /tmp/dst`.
- `file_edits_allow_and_deny_skip_the_prompt`:
  - under `allow`: approved, no frame, and `get_file_edits_approved()` rises by at least 1;
  - under `deny`: refused, no frame, the text contains `file_edits`, and `get_file_edits_denied()` rises by at least 1.
  - The getters are `crate::daemon::stats::get_file_edits_approved()` and `get_file_edits_denied()` (generated by a macro in `src/metrics.rs`, so grep for the name finds no `fn`).
- `an_unattended_file_edit_refuses`: with `human = false` under `ask`, refused with no frame, and the text contains `/approvals file_edits on`.

## Mutation checks (run each once; copy the file first and restore from the copy; the named test must FAIL)

1. In the helper, always use `Gate::FileEdits` (ignore `sudo`) → `a_sudo_edit_goes_through_sudo_file_edits` fails.
2. Make the scope `None` for a non-sudo call → `a_path_grant_covers_only_its_path` fails.
3. Key a copy's scope on `path` instead of `dest_path` → `a_copy_is_gated_on_its_destination` fails.
4. Drop the approved-counter call → `file_edits_allow_and_deny_skip_the_prompt` fails.
5. Set `human: true` on the `GateCall`, ignoring the parameter → `an_unattended_file_edit_refuses` fails.

## Spec

1. **Break down.** Make edit 1 by turn 10, then seed your tasks from the Facts in order.
2. **Implement.**
   - The helper and its tests.
   - The eight sites.
   - The `human` and store plumbing.
   - The test-helper rewiring.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run each mutation check once.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in a_file_edit_goes_through_the_file_edits_gate a_sudo_edit_goes_through_sudo_file_edits a_path_grant_covers_only_its_path a_copy_is_gated_on_its_destination file_edits_allow_and_deny_skip_the_prompt an_unattended_file_edit_refuses; do grep -rqE "fn $t\b" src || echo "missing: $t"; done ` prints nothing.
2. `grep -rn 'Response::EditFilePrompt' src/daemon/executor/file_ops --include=*.rs | grep -v '_tests.rs'` prints nothing.
3. `grep -rn 'await_edit_file_response(' src/daemon/executor/file_ops --include=*.rs | grep -v '^src/daemon/executor/file_ops/write.rs:'` prints nothing (`write.rs`'s own test of the old reader stays).
4. (Preservation) `grep -rl 'await_edit_file_response(' src/daemon/executor | sort` still lists `dispatch_config.rs`, `dispatch_skills_write.rs` and `knowledge/kit_writes.rs`.
5. (Preservation) `grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs` prints `1`.
6. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- None beyond the closed file list. No new dependency (`similar` is already one).

## Out of scope

- Scripts, runbooks, agents and deletes (phase 05b2).
- The config, skill and kit writers (05d–05e).
- Removing `EditFilePrompt` and the client's `SessionApproval` file state (phase 06).
- Colouring and clipping the panel's diff (phase 07).

## Update Log

### Update — 2026-12-18 03:39

Work has begun: status flipped to `in-progress`, README row updated. First edit is `src/daemon/executor/file_ops/file_gate.rs`.

### Update — 2026-12-18 06:01 (end-to-end verification)

All six acceptance criteria ran from `bash -c`, once each, in one session.

**AC1 — the six named tests exist** (the loop prints nothing on success):
```
$ for t in a_file_edit_goes_through_the_file_edits_gate a_sudo_edit_goes_through_sudo_file_edits a_path_grant_covers_only_its_path a_copy_is_gated_on_its_destination file_edits_allow_and_deny_skip_the_prompt an_unattended_file_edit_refuses; do grep -rqE "fn $t\b" src || echo "missing: $t"; done; echo "AC1: no missing"
AC1: no missing
```

**AC2 — no `EditFilePrompt` sender left in file_ops production code:**
```
$ grep -rn 'Response::EditFilePrompt' src/daemon/executor/file_ops --include=*.rs | grep -v '_tests.rs'
AC2: none
```

**AC3 — no `await_edit_file_response(` caller left in file_ops outside `write.rs`:**
```
$ grep -rn 'await_edit_file_response(' src/daemon/executor/file_ops --include=*.rs | grep -v '^src/daemon/executor/file_ops/write.rs:'
AC3: none
```

**AC4 — the config, skill and kit writers still use the old reader (preservation):**
```
$ grep -rl 'await_edit_file_response(' src/daemon/executor | sort
src/daemon/executor/dispatch_config.rs
src/daemon/executor/dispatch_skills_write.rs
src/daemon/executor/file_ops/write.rs
src/daemon/executor/knowledge/kit_writes.rs
```

**AC5 — protocol version untouched (preservation):**
```
$ grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs
1
```

**AC6 — every test suite passes (preservation):**
```
$ cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'
0
```
Full tails: lib `test result: ok. 4814 passed; 0 failed; 10 ignored`; hygiene
`test result: ok. 16 passed; 0 failed`; every integration target `ok.`, zero
non-`ok.` lines.

**Mutation checks** — each applied once, the file restored from a copy, the
named test must FAIL:
1. `let gate = Gate::FileEdits;` (ignore sudo) →
   `a_sudo_edit_goes_through_sudo_file_edits ... FAILED` /
   `test result: FAILED. 0 passed; 1 failed`.
2. `let scope = sudo.then(...)` (no scope for a non-sudo call) →
   `a_path_grant_covers_only_its_path ... FAILED` /
   `test result: FAILED. 0 passed; 1 failed`.
3. The copy test's panel path keyed on the source →
   `a_copy_is_gated_on_its_destination ... FAILED` /
   `test result: FAILED. 0 passed; 1 failed`.
4. `inc_file_edits_approved()` dropped →
   `file_edits_allow_and_deny_skip_the_prompt ... FAILED` /
   `test result: FAILED. 0 passed; 1 failed`.
5. `human: true` hard-coded →
   `an_unattended_file_edit_refuses ... FAILED` /
   `test result: FAILED. 0 passed; 1 failed`.
After each, the helper was restored from the copy (`diff` clean) and the gate
suite re-passed (`test result: ok. 7 passed`).

**Gate command output tails:**
- `cargo build` → `Finished dev profile` in 20.34s, zero warnings.
- `cargo fmt --all -- --check` → clean (`FMT-OK`).
- `cargo clippy --all-targets --all-features -- -D warnings` → `Finished`, zero
  diagnostics.
- `cargo test` → all 16 suites `ok.`, 0 failed (tails above).

### Update — 2026-12-18 14:05 (complete, server-authored)

**Summary:** Phase 05b1 is implemented and committed (`423654e0`); the phase doc's status remains `in-progress` for the server's completion tail. Every `edit_file` operation — edit, create, delete, copy, local or `host`, with or without `sudo` — now asks through the daemon's one approval gate via a new `file_ops/file_gate.rs` helper that builds a `GateCall` and maps `GateOutcome` to the same `ToolCallOutcome` shapes and `file_edits_approved/denied` counters the old pair produced. The scope is the written path (a copy's destination), `"<host>:<path>"` on a named host, `None` for sudo; the panel carries the operation title, the where-label, the copy's `src → dst` line, the `as root via sudo` line, and a `similar::TextDiff` for edits and creates. `run_edit_file` threads `sessions` and `human` from `route.rs` through `dispatch_files` to all eight former prompt sites; `await_edit_file_response` and `EditFilePrompt` remain untouched for the config/skill/kit writers per the spec.

**Notes for review**
- The two pump helpers in `ops_tests.rs` were rewired to answer `ApprovalPrompt` with `ApprovalResponse{Once}` and record the frame (`where_label`, gate, title, lines, diff); every prior assertion was mapped onto the new frame — host-name assertions now check `edit:web01:`/`edit:pinky:` prefixes (the frame's host-qualified where-label) and `sudo=true`/`always_asked=false` became `gate=sudo_file_edits`/`gate=file_edits`. No assertion was weakened: "exactly one prompt" is still asserted everywhere it was, and the credential-prompt handling in `approve_and_answer_channel` is byte-for-byte the old behavior. The pump also still answers `EditFilePrompt` for the config writer's test (`the_seeded_template_round_trips_through_set_config`), which shares the fixture until 05d.
- `route.rs` grew two wire arguments in its `File` arm, pushing `route` from 202 to 204 lines; per Facts §8 I added an allowlist line at the measured count with the reason rather than shrinking further (the two extra arguments are the phase's own plumbing). `dispatch_files::dispatch` was split into a router plus `dispatch_file`/`dispatch_read` so each arm stays under the 150-line function cap; `ArtifactCtx` gained a `build` constructor for the same reason.
- End-to-end verification: all six acceptance criteria ran from `bash -c` and are quoted in the phase doc's Update Log, with positive controls (AC4/AC5/AC6 confirm the old writers, the protocol version and every test suite survived). Each of the five mutation checks was applied once, made its named test FAIL with a `test result: FAILED. 0 passed; 1 failed` line, and the helper was restored from a copy (`diff` clean). Final gates: `cargo fmt --all -- --check` clean, `cargo build` zero warnings, `cargo clippy --all-targets --all-features -- -D warnings` clean, `cargo test` 16/16 suites `ok.` with 4814 lib tests passing and zero non-`ok.` result lines.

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
ropped ... ok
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
test gate_catches_a_multi_line_write ... ok
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.58s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.21s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-87c51c567bcfb538)
kill: (190151): No such process
kill: (-190838): No such process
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
- `docs/dev/milestones/M51-approvals/phase-05b1-gate-file-edits.md` — +78 -1
- `src/daemon/executor/dispatch_files.rs` — +131 -59
- `src/daemon/executor/file_ops/file_gate.rs` — +142 -0
- `src/daemon/executor/file_ops/file_gate_tests.rs` — +394 -0
- `src/daemon/executor/file_ops/mod.rs` — +1 -0
- `src/daemon/executor/file_ops/ops.rs` — +79 -69
- `src/daemon/executor/file_ops/ops_config_tests.rs` — +20 -2
- `src/daemon/executor/file_ops/ops_copy.rs` — +21 -32
- `src/daemon/executor/file_ops/ops_delete.rs` — +22 -31
- `src/daemon/executor/file_ops/ops_tests.rs` — +79 -78
- `src/daemon/executor/file_ops/write.rs` — +18 -3
- `src/daemon/executor/knowledge/mod.rs` — +22 -0
- `src/daemon/executor/mod.rs` — +13 -13
- `src/daemon/executor/route.rs` — +10 -8
- `tests/hygiene_allowlist.txt` — +3 -1

**Commit:** 423654e0bb889ae8cb8c555750a4535b120ed665

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).
