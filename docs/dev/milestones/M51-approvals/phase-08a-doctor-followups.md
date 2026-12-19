# Phase 08a — doctor-followups: the doctor approvals row, and two fixes to the 07d diff view

**Milestone:** M51 — One approval gate
**Status:** done
**Drafted:** 2026-12-19
**Depends on:** phases 03 (`[approvals]` config) and 07d (`src/cli/diff.rs`)
**Estimated diff:** about +250 lines, most of them tests.
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-19 — drafted (todo).
- 2026-12-19 — reviewed: approved_first_try (done).

## Goal

1. **`daemoneye doctor` gets an `approvals` row**, in a new `src/cli/doctor_approvals.rs` (the same pattern as `doctor_skills.rs`). It is the last row, after `sudo scripts`. A pure `approvals_check(cfg: &crate::config::ApprovalsConfig) -> Check` reads `[approvals]`; `gather()` fills a new `DoctorInputs.approvals` from the loaded config, and `inputs_base()` uses the default.
   - **WARN** while `yolo = true`. Detail: `yolo = true — every chat session starts in YOLO (the floor still asks)`. Fix: `set [approvals] yolo = false and turn YOLO on per session with \`daemoneye chat --yolo\` or /approvals yolo on`.
   - **OK** otherwise. Detail: `commands <mode>; allow: <gates>; deny: <gates>`. `<mode>` is `commands`'s mode (`safe`, `ask`, `allow` or `deny`). The two lists name, comma-separated in `ApprovalsConfig::gates()` order, every **other** gate whose mode is `allow` or `deny`, or read `none`. Under the default config the detail is exactly `commands safe; allow: none; deny: none`.
   - **Never a FAIL.** A bad `[approvals]` is already an Error on the `config` row.
2. **07d follow-up: a content line that starts with `--` or `++`.** `render_unified_text` (`src/cli/diff.rs`) treats any `---` / `+++` line as a file header, so removing a SQL `-- comment` (the diff line `--- comment`) is drawn bold and left out of the count. Only a `---` / `+++` line **before the first `@@` line** is a header. After it, such a line is a removed or added line: red or green, and counted in the summary.
3. **07d follow-up: indentation in the Ctrl+O view.** `open_diff_viewer` (`src/cli/commands/stream_prompts_approval.rs`) builds the viewer text with `trim_start_matches("  ")`. That strips **every** leading pair of spaces, so a context line loses its own indent. Strip the one `INDENT` the row carries (`strip_prefix`) and keep the rest. Move the text-building into a pure `fn viewer_text(view: &DiffView) -> String` so it can be tested.

## You have 1200 turns (max_turns). Use them efficiently.

**Make the first edit by turn 5:** create `src/cli/doctor_approvals.rs` with `approvals_check`. Edit order: `doctor_approvals.rs` and its tests → the `doctor.rs` wiring → the `diff.rs` header rule → `viewer_text`. Run `cargo build` after each.

## Facts (checked at drafting against `b93570b1`)

1. **Config API.**
   - `ApprovalsConfig::gates() -> Vec<(&'static str, &GateSetting)>` lists every gate in table order, `commands` included.
   - `GateSetting::mode()` returns an `ApprovalMode` whose `as_str()` gives `ask` / `allow` / `deny` / `safe`.
   - `ApprovalsConfig.yolo: bool`.
   - The type is re-exported from `crate::config`; check `src/config/mod.rs` for the exact path.
2. **Doctor seams.**
   - `Check::ok(name, detail)` and `Check::warn(name, detail, fix)` live in `src/cli/doctor.rs`.
   - `evaluate()` lists the rows in a fixed order, and `doctor_orders_the_checks` pins that order. Add `"approvals"` last there; that is the one change allowed to an existing assertion.
   - `doctor_skills.rs` is declared with `#[path = "doctor_skills.rs"] mod doctor_skills;`. Copy that.
3. **Cap headroom.** `src/cli/doctor.rs` has about 795 production lines (its `mod tests` starts near line 796), and the cap is 800. Keep its additions to the wiring. If `tests/hygiene.rs` still reports it over, add a `tests/hygiene_allowlist.txt` line for it with its count and a one-line reason. That is acceptable; do not squeeze blank lines or comments to fit.
4. **The diff module** is `src/cli/diff.rs`: `render_unified_text`, `added_lines`, `removed_lines` and `diff_row`. Its tests are in its own `mod tests`.
5. **Lint fix.** The hook deletes imports that only tests use. Import test-only items inside `mod tests`.
6. **Timing.** `cargo build` takes about 40 s; the full suite takes about 4 minutes.

## Closed file list

`src/cli/doctor_approvals.rs` (new), `src/cli/doctor.rs`, `src/cli/diff.rs`, `src/cli/commands/stream_prompts_approval.rs`, `tests/hygiene_allowlist.txt` (only per Fact 3), this phase doc, and the M51 README row.

## Tests (named; none exists today)

- `doctor_approvals_warns_while_yolo_is_set`. `yolo = true` gives `Level::Warn`, with `yolo` in the detail and `--yolo` in the fix.
- `doctor_approvals_summarises_the_gates`:
  - the default config gives `Level::Ok` with exactly `commands safe; allow: none; deny: none`;
  - `scripts = "allow"`, `runbooks = "allow"` and `deletes = "deny"` (built in code or parsed from TOML) give exactly `commands safe; allow: scripts, runbooks; deny: deletes`.
- `doctor_approvals_never_fails`. `yolo = true` with `commands = "deny"` is not `Level::Fail`.
- `a_content_line_starting_with_dashes_is_a_removed_line`. The diff `--- a\n+++ a\n@@ -1,2 +1,2 @@\n--- comment\n+++ added\n ctx\n`:
  - the `--- comment` row is red and the `+++ added` row green;
  - the summary row contains `+1 -1`;
  - the first `--- a` row is still bold.
- `the_viewer_keeps_a_context_lines_own_indent`. For a diff whose context line is `     indented` (a space, then four spaces of indent), `viewer_text` holds `     indented` with all five leading spaces.

## Mutation checks (run each once under `timeout 180`; copy the file first, restore from the copy, and confirm with `cmp`; the named, kept test must FAIL)

1. `approvals_check` ignores `yolo` → `doctor_approvals_warns_while_yolo_is_set` fails.
2. The summary leaves out the `deny` list (always `none`) → `doctor_approvals_summarises_the_gates` fails.
3. The header rule goes back to any `---` / `+++` line → `a_content_line_starting_with_dashes_is_a_removed_line` fails.
4. `viewer_text` goes back to `trim_start_matches` → `the_viewer_keeps_a_context_lines_own_indent` fails.

**Do not report a mutation as failing unless the kept, named test is what failed.**

## Spec

1. **Break down.** Make the first edit by turn 5, then seed tasks per the edit order.
2. **Implement** the row, the two fixes and the five tests.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run every mutation check.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in doctor_approvals_warns_while_yolo_is_set doctor_approvals_summarises_the_gates doctor_approvals_never_fails a_content_line_starting_with_dashes_is_a_removed_line the_viewer_keeps_a_context_lines_own_indent; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `grep -c 'trim_start_matches' src/cli/commands/stream_prompts_approval.rs` prints `0`.
3. `grep -c '"approvals"' src/cli/doctor.rs` prints at least `1`.
4. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- The new file `src/cli/doctor_approvals.rs`.
- A hygiene allowlist line for `src/cli/doctor.rs`, only per Fact 3.
- No new dependency.
- No IPC change.

## Out of scope

- The README, CLAUDE.md, `sre.toml` and `architecture.md` text. That is phase 08b, done by the architect.
- Keeping text typed before Ctrl+O. The reader starts a fresh line after the viewer, as the pre-M51 panel did.

## Update Log

### Update — 2026-12-19 12:15 (started)

Work has begun: `src/cli/doctor_approvals.rs` (the `approvals` row), the
`doctor.rs` wiring, the `diff.rs` header rule, and the `viewer_text` fix in
`stream_prompts_approval.rs`, then the five named tests and the mutation
checks.

### Update — 2026-12-19 12:45 (end-to-end verification)

The five named tests run against the real production functions
(`approvals_check` in `src/cli/doctor_approvals.rs`, `render_unified_text`
in `src/cli/diff.rs`, `viewer_text` in
`src/cli/commands/stream_prompts_approval.rs`); the doctor wiring is pinned
by `doctor_orders_the_checks`, which now ends `..., "sudo scripts",
"approvals"`.

**Mutation checks.** Each mutation was applied to a copy-then-restore cycle
(restore confirmed with `cmp`); each kept, named test FAILED:

1. `approvals_check` ignoring `yolo`:
   `test cli::doctor::doctor_approvals::tests::doctor_approvals_warns_while_yolo_is_set ... FAILED`
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4813 filtered out`
2. The summary hard-coding `deny: none`:
   `test cli::doctor::doctor_approvals::tests::doctor_approvals_summarises_the_gates ... FAILED`
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4813 filtered out`
3. `diff_row` styling any `---`/`+++` line as a header again:
   `test cli::diff::tests::a_content_line_starting_with_dashes_is_a_removed_line ... FAILED`
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4813 filtered out`
4. `viewer_text` back on `trim_start_matches`:
   `test cli::commands::stream::prompts_approval::tests::the_viewer_keeps_a_context_lines_own_indent ... FAILED`
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4813 filtered out`

**Acceptance criteria.**

1. The five `grep -rqE "fn $t\b" src` probes printed nothing (all present).
2. `grep -c 'trim_start_matches' src/cli/commands/stream_prompts_approval.rs`
   → `0`.
3. `grep -c '"approvals"' src/cli/doctor.rs` → `1`.
4. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0` (full
   suite green, one run).

**Gates.** `cargo fmt --all -- --check` clean; `cargo build` finished with
zero warnings; `cargo clippy --all-targets --all-features -- -D warnings`
finished clean; `cargo test` all green (AC 4's count covers it). The hygiene
gate's `file src/cli/doctor.rs 807` allowlist line was added per Fact 3.

### Update — 2026-12-19 12:51 (complete, server-authored)

**Summary:** All committed and the tree is clean. Phase 08a is complete.

**Summary:** Implemented all three goals: (1) a new `src/cli/doctor_approvals.rs` with the pure `approvals_check` (WARN while `yolo = true` with the pinned detail and fix text; OK otherwise with the `commands <mode>; allow: <gates>; deny: <gates>` summary in `gates()` order), wired into `DoctorInputs.approvals`, `gather()` and `evaluate()` as the last row, with `doctor_orders_the_checks` extended; (2) `render_unified_text`/`diff_row`/`added_lines`/`removed_lines` now treat only `---`/`+++` lines before the first `@@` as file headers, so a removed SQL comment is red/green and counted; (3) the Ctrl+O viewer's text-building moved into a pure `viewer_text` that strips only the row's one `INDENT` via `strip_prefix`.

**Notes for review:**
- `DoctorInputs` dropped `Eq` (it now holds `ApprovalsConfig`, which derives `PartialEq` but not `Eq` because of `GateSetting`'s legacy-boolean field); `Check`'s own `Eq` was untouched.
- Added the authorized `file src/cli/doctor.rs 807` hygiene allowlist line per Fact 3 — the check lives in the new module; only wiring is in `doctor.rs`.
- All four mutation checks ran once each under `timeout 180` with copy-restore confirmed by `cmp`; each kept named test FAILED, and evidence (FAILED names + `test result:` lines, AC outputs, gate results) is in the end-to-end verification Update Log entry. All four acceptance criteria pass from a single full `cargo test` run; `cargo fmt --all -- --check`, `cargo build`, and clippy are clean.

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
test gate_catches_a_chained_write ... ok
test gate_catches_an_abbreviated_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.58s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-87c51c567bcfb538)
kill: (4047869): No such process
kill: (-4048596): No such process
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
- `docs/dev/milestones/M51-approvals/phase-08a-doctor-followups.md` — +47 -1
- `src/cli/commands/stream_prompts_approval.rs` — +28 -9
- `src/cli/diff.rs` — +61 -6
- `src/cli/doctor.rs` — +15 -2
- `src/cli/doctor_approvals.rs` — +103 -0
- `tests/hygiene_allowlist.txt` — +5 -0

**Commit:** 9b64026010ce6fb227da2e3a8a4019fde530a7b9

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-19

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** none. The diff touches only the closed file list; the one hygiene allowlist line (`file src/cli/doctor.rs 807`) is Fact 3's — with it removed the gate reports `file src/cli/doctor.rs 807 # over the cap of 800 and not allowlisted`, and `doctor.rs`'s added production lines are wiring only (the `mod`/`use`, the `DoctorInputs.approvals` field and its default, the `gather` tuple arm, the `evaluate` entry). `DoctorInputs` dropped `Eq` (`ApprovalsConfig` is `PartialEq` only); nothing needed it.
- **Calibration:** `render_unified_text`, `added_lines` and `removed_lines` each carry their own `seen_hunk` loop. The three agree for every input (green ⇔ `+` and not a header ⇔ counted; the same for `-`), and mutating the styling alone or the counts alone each fails `a_content_line_starting_with_dashes_is_a_removed_line`, so drift is caught; a shared helper would make it one rule. Not filed.

Reviewer re-runs (2026-12-19): `cargo fmt --all -- --check` exit 0; `cargo build` clean; `cargo clippy --all-targets --all-features -- -D warnings` exit 0; `cargo test` exit 0, `grep 'test result' | grep -vc 'ok\.'` → `0`. Mutations, each under `timeout 180`, file copied first and restored (`cmp` exit 0):

1. `approvals_check` ignores `yolo` → `doctor_approvals_warns_while_yolo_is_set ... FAILED`, `test result: FAILED. 0 passed; 1 failed`.
2. The deny list always `none` → `doctor_approvals_summarises_the_gates ... FAILED`, `test result: FAILED. 0 passed; 1 failed`.
3. The header rule back to any `---`/`+++` line (styling and counts) → `a_content_line_starting_with_dashes_is_a_removed_line ... FAILED`; the styling alone fails at the red assertion (diff.rs:269), the counts alone at the `+1 -1` summary (diff.rs:285).
4. `viewer_text` back on `trim_start_matches` → `the_viewer_keeps_a_context_lines_own_indent ... FAILED`, `test result: FAILED. 0 passed; 1 failed`.

No existing test was renamed or removed (`fn` names compared with `git show` per file); the only changed existing assertion is `"approvals"` appended to `doctor_orders_the_checks`. HOME-leak check: `find ~/.daemoneye -newer m51-p08a-marker -type f -not -path '*/var/*'` empty.
