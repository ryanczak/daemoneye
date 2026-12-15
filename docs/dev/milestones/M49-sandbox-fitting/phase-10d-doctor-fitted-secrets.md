# Phase 10d — doctor-fitted-secrets: a global secret a fitted kit's binding names is expected

**Milestone:** M49 — Sandbox fitting
**Status:** done
**Drafted:** 2026-12-14
**Depends on:** phase 09a (the binding file's parser), 09b3 (`apply_sandbox_fit` writes the binding)
**Estimated diff:** about +150 lines: one pure parser, one reader, two `DoctorInputs` fields, the split in `secrets_check`, five tests, two doc sentences
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-14 — drafted (todo).
- 2026-12-14 — in-progress, then review (executor complete, commit 9242620c).
- 2026-12-14 — done (approved first try).

## Why

The PE ruled on 2026-12-14 that **fitted secrets are global** (M49 README § Decisions): the user stores each one with `sbx secret set <service>`, with no `--sandbox`.

doctor's `secrets` row warns on **every** global secret (`src/cli/doctor_secrets.rs:26–32`). So each secret a fit asks for becomes a doctor warning, and the warning trains the user to ignore the row.

**The fix.** A global secret whose label is a service that sbx's credential binding file names is the one a fitted kit asked for. doctor reports it as fitted, not as a problem. The binding file is `~/.config/sbx/credentials.yaml`, which `apply_sandbox_fit` writes. Every other global secret still warns, as today. doctor **reads** the binding file and never writes it.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts below first. Widen your reading only if a fact proves wrong, and log why in the Update Log. **Make your first edit by turn 10.** It is edit 1 below.

## Facts (checked at drafting against 85650e2c, the preservation base)

1. **The binding parser.** `src/config/fit_apply.rs:117–136` holds three private serde structs with `deny_unknown_fields`:
   - `CredentialsFile { bindings: BTreeMap<String, SbxServiceBinding> }`;
   - `SbxServiceBinding { #[serde(rename = "apiKey")] api_key }`;
   - `SbxApiKeyBinding { domains: Vec<String> }`.

   `merge_bindings` (line 144) parses with `serde_saphyr::from_str(text)`, treats empty or whitespace-only text as no bindings, and refuses text it does not understand. Its message is `~/.config/sbx/credentials.yaml holds what DaemonEye does not understand, so it was left alone: {e}`.
2. **The secrets row.** `doctor_secrets.rs:10–57`, `secrets_check(inputs: &DoctorInputs) -> Check`:
   - it returns early with `sandbox disabled` and with `not checked: …`;
   - it collects `problems`, warning with them joined by `"; "`;
   - otherwise it returns OK with `"{n} declared, no global secrets"`.

   The test `secrets_check_warns_on_global_secrets` (line 144) pins the global-secret wording **exactly**. Keep that sentence for the unbound secrets, so the test keeps passing unchanged.
3. **`DoctorInputs`** is `src/cli/doctor.rs:80`, with `#[derive(Debug, Clone, PartialEq, Eq)]` and no `Default`. It is built literally at three places, lines ~189, ~637 and ~805 (`inputs_base` in its tests). Add the two new fields to all three.
4. **`gather`.** At `doctor.rs:671`, inside the preflight-ok branch, it fills `inputs.global_secrets = doctor_secrets::global_secret_labels(&run).await;`. Fill the new fields right after, from the binding file under `crate::daemon::executor::sbx_lifecycle::mount_home()`. That is the same home `FitPaths` uses (`dispatch_fit.rs:43`).
5. **The binding file's path** is `<home>/.config/sbx/credentials.yaml` (`dispatch_fit_apply.rs:279–282`).
6. **Hygiene.** `doctor.rs` is 1392 lines in total and is not on the allowlist, so its production lines are under 800. `fit_apply.rs` and `doctor_secrets.rs` are well under. A cap breach takes an allowlist line with its reason.
7. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write, and it deletes imports that only tests use. Import test-only items inside `mod tests`.
8. **Tests never touch the real `~/.config/sbx`.** A test that reads a binding file writes it under a `tempfile::tempdir()` and passes that directory as the home.

## Closed file list

- `src/config/fit_apply.rs`
- `src/cli/doctor.rs`
- `src/cli/doctor_secrets.rs`
- `CLAUDE.md` (the `src/cli/doctor.rs` key-files row's secrets sentence)
- `README.md` (the "Sandboxed Agents" **Secrets** bullet's doctor sentence)
- this phase doc, and the M49 README row

## Edit order

1. `fit_apply.rs`: add `pub fn bound_services(text: &str) -> Result<Vec<String>, String>`. It parses with the same `CredentialsFile` and returns the binding's service names in key order. Empty or whitespace-only text gives `Ok(vec![])`. Text it does not understand gives `Err` with the same message `merge_bindings` uses.
2. `doctor_secrets.rs`: add `pub(super) fn read_bound_services(home: &std::path::Path) -> Result<Vec<String>, String>`:
   - a missing file gives `Ok(vec![])`;
   - an unreadable file gives `Err` naming the path;
   - otherwise it returns `bound_services(&text)`.

   It never writes and never creates the directory.
3. `doctor.rs`: add the fields `bound_services: Vec<String>` and `bound_services_error: Option<String>` to `DoctorInputs` (Fact 3), as `Vec::new()` and `None` in all three literals. Fill them in `gather` from `read_bound_services` (Fact 4): `Ok` fills `bound_services`, and `Err` fills `bound_services_error`.
4. `doctor_secrets.rs` `secrets_check`:
   1. split `global_secrets` into `fitted`, the labels in `bound_services`, and `unbound`, the rest;
   2. `unbound` keeps today's problem sentence, word for word, counting only the unbound ones;
   3. a `bound_services_error` is a problem too;
   4. with no problems, the OK detail is today's `"{n} declared, no global secrets"` when `fitted` is empty, else `"{n} declared, {k} global secret(s) a fitted kit's binding names: {fitted joined by ", "}"`.

   A row that warns on other problems does not list `fitted`.
5. The docs:
   - CLAUDE.md, the `src/cli/doctor.rs` row: change "warns on global secrets (every sandbox, ghosts included, gets them through the proxy)" to say it warns on a global secret **no fitted kit's binding names** (`~/.config/sbx/credentials.yaml`, read only).
   - README, **Secrets**: after "so `daemoneye doctor` warns about them", add one sentence. A secret you stored for a fitted kit, which the sbx credential binding names, is expected and is not warned about.

   Each of the two sentences must contain the words `binding names`.

## Tests (named; none exists today)

- `bound_services_reads_the_binding_file` (`fit_apply.rs`):
  - the text `"bindings:\n    github:\n        apiKey:\n            domains:\n                - \"api.github.com\"\n"` gives `["github"]`;
  - `"  \n"` gives `[]`;
  - `"other: 1\n"` is `Err` containing `does not understand`.
- `read_bound_services_answers_empty_without_a_file` (`doctor_secrets.rs`): a fresh `tempdir` with no `.config` gives `Ok(vec![])`, and the directory still has no `.config` afterwards.
- `a_global_secret_a_binding_names_is_not_a_warning` (`doctor_secrets.rs`):
  - sandbox enabled, preflight ok;
  - `global_secrets: ["github"]` and `bound_services: ["github"]`;
  - the row is `Level::Ok`, and the detail contains `github` and `fitted kit`.
- `an_unbound_global_secret_still_warns` (`doctor_secrets.rs`):
  - `global_secrets: ["DE_PROBE_GLOBAL", "github"]` and `bound_services: ["github"]`;
  - the row is `Level::Warn`;
  - the detail is exactly `"1 global secret(s) every sandbox, ghosts included, gets through the proxy: DE_PROBE_GLOBAL"`.
- `an_unreadable_binding_file_is_a_warning` (`doctor_secrets.rs`): `bound_services_error: Some("…does not understand…")` gives `Level::Warn` with that text in the detail.

## Mutation checks (run each once; restore with `git checkout -- <file>`; each named test must FAIL)

1. In `secrets_check`, treat every global secret as unbound → `a_global_secret_a_binding_names_is_not_a_warning` fails.
2. In `secrets_check`, drop `bound_services_error` from the problems → `an_unreadable_binding_file_is_a_warning` fails.
3. In `read_bound_services`, call `std::fs::create_dir_all(home.join(".config/sbx"))` first → `read_bound_services_answers_empty_without_a_file` fails.

## Spec

1. **Break down** — Read the Facts and make edit 1 by turn 10. Seed your tasks from the edit order.
2. **Implement** — Edits 1–5 in order, with the five named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass (`cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`). Run the three mutation checks, each once.
4. **Evidence** — Paste into the Update Log: each acceptance criterion's output, each mutation's `test result:` line, and the gates' `test result:` summary lines. Pin only the `test result:` lines.

## Acceptance criteria (each fails today; run each from `bash -c '…'`, once)

1. `for t in bound_services_reads_the_binding_file read_bound_services_answers_empty_without_a_file a_global_secret_a_binding_names_is_not_a_warning an_unbound_global_secret_still_warns an_unreadable_binding_file_is_a_warning; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done` prints nothing.
2. `grep -c 'bound_services' src/cli/doctor.rs` prints `4` or more: the field and the three literals.
3. `cargo test --lib secrets 2>&1 | grep 'test result'` shows `0 failed`.
4. `grep -c 'binding names' CLAUDE.md README.md` shows at least 1 for each file (today both print `0`).
5. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
6. `test ! -e ~/.config/sbx && echo absent` prints `absent`, both before and after the full test run.

## Update Log

### Update — 2026-12-14 17:36

Work begun: status flipped to in-progress (this doc and the M49 README row). Executing edits 1–5 from the Spec's edit order, with the five named tests, then the mutation checks and gates.

### Update — 2026-12-14 (end-to-end verification)

All commands run from `bash -c`, output captured mechanically.

**Acceptance criteria:**

1. Named tests exist — `for t in bound_services_reads_the_binding_file read_bound_services_answers_empty_without_a_file a_global_secret_a_binding_names_is_not_a_warning an_unbound_global_secret_still_warns an_unreadable_binding_file_is_a_warning; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done` printed nothing (no `missing:` lines).
2. `grep -c 'bound_services' src/cli/doctor.rs` → `12` (field + three literals + gather wiring; ≥ 4).
3. `cargo test --lib secrets 2>&1 | grep 'test result'` → `test result: ok. 45 passed; 0 failed; 0 ignored; 0 measured; 4452 filtered out; finished in 0.18s` — `0 failed`.
4. `grep -c 'binding names' CLAUDE.md README.md` → `CLAUDE.md:1` / `README.md:1`.
5. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0`.
6. `test ! -e ~/.config/sbx && echo absent` → `absent`, before and after the full test run (tests write only under `tempfile::tempdir()`).

**Mutation checks (each run once, then restored; the named test must FAIL):**

1. `secrets_check` treats every global secret as unbound (`fitted` hardcoded empty) → `test result: FAILED. 11 passed; 1 failed; ...` — `a_global_secret_a_binding_names_is_not_a_warning` FAILED.
2. `secrets_check` drops `bound_services_error` from the problems (`if false && let Some(e) = …`) → `test result: FAILED. 0 passed; 1 failed; ...` — `an_unreadable_binding_file_is_a_warning` FAILED.
3. `read_bound_services` calls `create_dir_all` first → `test result: FAILED. 0 passed; 1 failed; ...` — `read_bound_services_answers_empty_without_a_file` FAILED.

All three mutations were reverted by re-applying the production lines; the final tree is the un-mutated code, confirmed by the clean gates below.

**Gates (after restoration, final tree):**

- `cargo fmt --all -- --check` → clean.
- `cargo clippy --all-targets --all-features -- -D warnings` → `Finished 'dev' profile`, no warnings.
- `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0` (every `test result:` line is `ok.`).

**One incident, fixed:** my first append of the `bound_services_reads_the_binding_file` test landed *after* the closing `}` of the `mod tests` block in `fit_apply.rs` (unexpected closing delimiter at line 819). Re-nested it inside the module; the build and the test have been clean since.

### Update — 2026-12-15 02:06 (complete, server-authored)

**Summary:** Implemented phase 10d. `fit_apply.rs` gained `pub fn bound_services(text)` reusing the existing `CredentialsFile` serde structs with `merge_bindings`' exact error message; `doctor_secrets.rs` gained `pub(super) fn read_bound_services(home)` (missing file → `Ok(vec![])`, unreadable → `Err` naming the path, never writes or creates directories); `DoctorInputs` gained `bound_services` / `bound_services_error`, defaulted in all three literals and filled in `gather` from `mount_home()`; `secrets_check` now splits global secrets into fitted (bound) and unbound — unbound keeps the pinned warning sentence word-for-word, a `bound_services_error` is a warning, and the OK detail reports fitted secrets as `"{n} declared, {k} global secret(s) a fitted kit's binding names: …"`. CLAUDE.md and the README Secrets bullet each gained their `binding names` sentence, the phase doc and M49 README row show `in-progress`, and all five named tests plus the three mutation checks (each failed once, then restored) and all gates pass; acceptance criteria 1–6 verified, with AC6 (`~/.config/sbx` absent) checked before and after the full test run.

**Notes for review:** (1) One self-inflicted incident, logged in the Update Log: my first test append landed after `mod tests`' closing brace and broke the build; re-nested and clean since. (2) AC2's `grep -c 'bound_services'` prints 12, not 4 — the count includes the gather wiring and doc-comment mentions, which exceeds the spec's ≥4 minimum. (3) The lint-fix hook renamed nothing and no imports were test-only beyond the expected `read_bound_services` test import. (4) Commit `9242620c` contains all 7 files; `git status --short` is clean; phase status left at `in-progress` for the server's completion tail.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.20.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 7.34s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


TEST
 ok
test a_non_text_block_is_named_not_dropped ... ok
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


running 1 test
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.47s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-0e36f5998d8cdd7e)
kill: (2302476): No such process
kill: (-2303235): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-0079646fae3c3e8d)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-ae0cc3ee389208ab)
     Running tests/config_cli.rs (target/debug/deps/config_cli-0877d604e5414e2e)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-7f708cbf8d7d6c58)
     Running tests/hygiene.rs (target/debug/deps/hygiene-06a1b4777a488eb4)
     Running tests/integration.rs (target/debug/deps/integration-ba6e6ae9d0066c76)
     Running tests/isolation.rs (target/debug/deps/isolation-01f22c17fbe8caaf)
     Running tests/layering.rs (target/debug/deps/layering-6ef2fb41de485501)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-c453a9950a51c26e)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-578f401994b1c648)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-35736a58feb0abee)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-a2e48419c8314727)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-7e3bd7f7a6ff746d)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-239034f17280cac9)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +1 -1
- `README.md` — +4 -1
- `docs/dev/milestones/M49-sandbox-fitting/README.md` — +1 -1
- `docs/dev/milestones/M49-sandbox-fitting/phase-10d-doctor-fitted-secrets.md` — +34 -1
- `src/cli/doctor.rs` — +19 -0
- `src/cli/doctor_secrets.rs` — +118 -4
- `src/config/fit_apply.rs` — +33 -0

**Commit:** 9242620ca4cb4cea64b75c0c9cdebce90a8f53f1

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-14

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** none
- **Calibration:** Fact 3 was wrong: `DoctorInputs` has an `impl Default` (the "~189" literal is its body), not "no `Default`". Harmless here, since the spec only asked for the fields in all three literals.

Reviewer re-runs (independent, from `bash -c`):

- Gates: `cargo fmt --all -- --check` clean; `cargo clippy --all-targets --all-features -- -D warnings` clean; `cargo test` → every `test result:` line `ok.` (`grep -vc 'ok\.'` → `0`), lib `test result: ok. 4487 passed; 0 failed; 10 ignored`. `hygiene` 16, `layering` 13, `doc_truth` 14 passed; no allowlist line added or grown. The new edge `cli` → `config::fit_apply` points down a layer.
- AC1 printed nothing; AC2 `12`; AC3 `test result: ok. 45 passed; 0 failed`; AC4 `CLAUDE.md:1` / `README.md:1`; AC5 `0`; AC6 `absent` before and after the full run.
- Mutations (each restored with `git checkout`, tree clean after): 1 (both filters forced to "unbound") → `a_global_secret_a_binding_names_is_not_a_warning` FAILED; 2 (the `bound_services_error` push removed) → `an_unreadable_binding_file_is_a_warning` FAILED; 3 (`create_dir_all(home.join(".config/sbx"))` first) → `read_bound_services_answers_empty_without_a_file` FAILED.
- Leak check: nothing new under `~/.daemoneye` past the marker; `~/.config/sbx` absent. Shim check: `cargo test --lib` under the refusing `sbx` shim ok, shim log 0 lines, `pgrep -fc '^/usr/bin/sbx daemon start'` 0.
- Diff read: `read_bound_services` only reads (`NotFound` → `Ok(vec![])`, other errors name the path); production resolves it under `mount_home()` = the parent of `~/.daemoneye`, the same home `FitPaths` uses; tests use a `tempdir`. The unbound sentence is unchanged apart from counting only unbound labels; a parse or read error is a WARN problem, never a FAIL; only labels are handled, no value. New `expect` calls are test-only.
- Session: `grep -c update_task` → 25.

Nits (not bounced): the "does not understand … so it was left alone" message is now duplicated between `merge_bindings` and `bound_services` (the spec asked for the same text; a shared helper would keep them in step), and "so it was left alone" reads a little oddly in doctor, which never writes the file.
