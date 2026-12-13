# Phase 01 — sbx-056: DaemonEye on sbx v0.56.0

**Milestone:** M49 — Sandbox fitting
**Status:** done
**Drafted:** 2026-12-13
**Depends on:** none
**Estimated diff:** about +200 / −10 lines (mostly tests)
**Tags:** language=rust, kind=upgrade, size=s

## Status history

- 2026-12-13 — drafted (todo).
- 2026-12-13 — executor run complete (review); approved at review (done, approved_first_try). Both live contracts passed on v0.56.0.

## Goal

pinky now runs sbx v0.56.0, both the client and the daemon. The architect captured its output in `tests/fixtures/sbx/v0.56.0/` and measured it. The README there lists every file, the command that made it, and what changed. The local live contract passes on v0.56.0 with only its version pin moved.

This phase does three things:
- moves the pin;
- proves that every parser DaemonEye runs on sbx output reads the v0.56.0 captures;
- updates the two user-facing notes that name the sbx version of the known secret-injection limit.

No production behaviour changes, and the v0.54.1 and v0.55.0 tests stay.

## Architecture references

- `tests/fixtures/sbx/v0.56.0/README.md`: the captures and the measured changes. Read it first.
- CLAUDE.md § "Sandbox (Docker Sandboxes / sbx)".
- **The analogue test** is `classify_preflight_accepts_the_captured_v0_55_0_outputs` in `src/daemon/executor/sbx_tests.rs`, which feeds `include_str!` captures to the parser. Every new test here follows it.

## Required behaviour

1. **The live contract pins v0.56.0.** `tests/sbx_live.rs` asserts `"v0.56.0"` where it asserts `"v0.55.0"` today. Nothing else in that file changes.
2. **The parsers read the v0.56.0 captures.** One test per parser, each reading the files with `include_str!` from `tests/fixtures/sbx/v0.56.0/`:
   - `classify_preflight` accepts `version.txt` with `daemon-status-running.json`, and returns `v0.56.0`.
   - `parse_ls_json` reads `ls-one.json` as one sandbox named `m49-probe-a`, and `ls-empty.json` as none.
   - `parse_policy_log` reads `policy-log-one-blocked.json` for `m49-probe-a` and returns both blocked hosts, `example.com:443` and `example.org:443`.
   - `parse_kit_validate` gives the same verdict on each `kit-validate-*` capture as on its v0.55.0 twin:
     - `valid` is valid;
     - `invalid-arg`, `required-arg`, `schema-error`, `undeclared-arg` and `missing` are each invalid with a non-empty reason.
   - `parse_secret_ls` reads `secret-ls-sandbox.json` as one service secret (`github`) and one custom secret (env `DE_TEST_KEY`, target `httpbin.org`), both scoped `m49-probe-orphan`. The custom entry now carries a `header_binding` key, which must not stop it parsing. `secret-ls-empty.json` reads as no secrets.
   - `parse_diagnose` reads `diagnose-daemon-running.json` and reports no failed check.
3. **The known-limit notes name both versions.** Local custom-secret injection still fails on v0.56.0 (measured; see the fixture README). Two notes need updating:
   - the **Known limit** note in `README.md` § Sandbox;
   - the sandbox-facts bullet in `assets/prompts/sre.toml` that says "On sbx v0.55.0 that injection works only in a cloud sandbox".

   Each changes only its version wording, to cover v0.55.0 and v0.56.0. Nothing else in either file changes.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any other file.
- `tests/sbx_live.rs`: the pin only.
- The test modules next to each parser: `src/daemon/executor/sbx_tests.rs`, and the `mod tests` of `src/shell/sbx_kit.rs`, `src/shell/sbx_secret.rs` and `src/cli/doctor_diagnose.rs`.
- `README.md` and `assets/prompts/sre.toml`: the two notes only.
- This phase doc, and its row in the milestone README.

**Edit order. Your first file edit is step 1, by turn 10.**
1. Write the `parse_secret_ls` test and run it. Paste its `test result:` line as your tool output printed it. It may pass at once; say so if it does.
2. The other five parser tests.
3. The pin.
4. The two notes.

**Facts (verified at 1a7861ad):**
- Every v0.56.0 capture's top-level JSON keys match its v0.55.0 twin, except `secret-ls-sandbox.json`, whose custom entry adds `header_binding`.
- `tests/fixtures/sbx/v0.56.0/kits/` is a copy of the v0.55.0 kits.
- The `secret` field in `secret-ls-sandbox.json` holds a dummy value's prefix. Never assert on it, print it or copy it: `StoredSecret` has no value field, by design.

**Gotchas.**
- **`include_str!` paths are relative to the file holding them.** Copy the depth from the v0.55.0 tests in the same file (`../../tests/…` from `src/shell/`, `../../../tests/…` from `src/daemon/executor/`).
- **Do not run the live tests.** `tests/sbx_live.rs` is `#[ignore]` and needs the sbx daemon; the architect runs it at review. `cargo test` must still pass without it.
- **The `clippy --fix` hook** deletes imports only tests use. Put test-only imports inside the test module.
- **No new `#[allow]`.** No `unwrap`/`expect` outside tests.
- **Editing.** Do not use `sed -i`; the executor refuses it.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in classify_preflight_accepts_the_captured_v0_56_0_outputs parse_ls_json_reads_the_v0_56_0_captures parse_policy_log_reads_the_v0_56_0_capture parse_kit_validate_reads_the_v0_56_0_captures parse_secret_ls_reads_the_v0_56_0_capture parse_diagnose_reads_the_v0_56_0_capture; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
2. **The tests read v0.56.0.** `grep -rc 'fixtures/sbx/v0.56.0' src | grep -v ':0$'` lists at least `src/daemon/executor/sbx_tests.rs`, `src/shell/sbx_kit.rs`, `src/shell/sbx_secret.rs` and `src/cli/doctor_diagnose.rs`.
3. **The pin.** `grep -c '"v0.56.0"' tests/sbx_live.rs` prints `1`, and `grep -c '"v0.55.0"' tests/sbx_live.rs` prints `0`.
4. **The notes.** `grep -c 'v0.56.0' README.md assets/prompts/sre.toml` prints at least `1` for each file.
5. **Mutation check.** In `parse_secret_ls_reads_the_v0_56_0_capture`, change the expected custom-secret env to `WRONG_KEY`. The test fails. Restore it, and paste both `test result:` lines as your tool output printed them.
6. **Preservation:**
   - `git diff --stat 1a7861ad -- Cargo.toml Cargo.lock tests/fixtures/` prints nothing.
   - `git diff 1a7861ad -- src | grep '^-' | grep -v '^---'` prints nothing: no line of `src` is removed.
   - `cargo test --test hygiene --test layering --test doc_truth` passes.
7. **Evidence:** paste into the Update Log:
   - the line from edit step 1;
   - the lines from criterion 5;
   - the green lines for criteria 1 and 6.

## Test plan

- Six fixture-backed parser tests.
- At review, the architect runs both live contracts on v0.56.0:
  - `DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live -- --ignored --nocapture`;
  - `DAEMONEYE_SBX_CLOUD_LIVE=1 cargo test --test sbx_cloud_live -- --ignored --nocapture`, which bills, with the PE's go-ahead.
- **Also at review (the architect, not the executor):** measure the `credential@1` binding with dummy values. Record the findings in `tests/fixtures/sbx/v0.56.0/README.md`:
  - the `~/.config/sbx/credentials.yaml` format;
  - whether a bound credential is injected in a local sandbox;
  - how an unbound required credential is reported at create.

  Remove every probe binding, secret and sandbox afterwards.

## Authorizations

- The pin change, the tests, and the two note edits.

## Out of scope

- `sbx volume`, `volume@1` teardown, `credential@1`, kits with grants: later M49 phases, once measured.
- Re-capturing the cloud set: the cloud live contract covers it.
- Any production code change. If a parser fails on a capture, stop and say so in the Update Log; do not change the parser.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–3, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance criteria 1–6 hold.
4. **Evidence** — criterion 7: paste the outputs into the Update Log, then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-13 22:15 (started)

Work has begun on phase 01 (sbx-056). Status flipped to `in-progress` here and in the milestone README.

**Task breakdown:**
1. Write the `parse_secret_ls` test for the v0.56.0 capture; run it and record the result line.
2. Write the other five parser tests (`classify_preflight`, `parse_ls_json`, `parse_policy_log`, `parse_kit_validate`, `parse_diagnose`) against the v0.56.0 captures, following the v0.55.0 analogue tests.
3. Move the live-contract pin in `tests/sbx_live.rs` to `v0.56.0`.
4. Update the two known-limit notes (`README.md` § Sandbox, `assets/prompts/sre.toml`) to cover v0.55.0 and v0.56.0.
5. Run the gates (`fmt`, `build`, `clippy`, `test`), the acceptance-criteria checks, the mutation check, and the preservation checks; paste evidence.

### Update — 2026-12-13 22:40 (evidence)

**Edit step 1** — the `parse_secret_ls` test, first run:
```
test shell::sbx_secret::tests::parse_secret_ls_reads_the_v0_56_0_capture ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4357 filtered out; finished in 0.00s
```
It passed at once (the v0.56.0 custom entry's new `header_binding` key is ignored by serde, as designed).

**Criterion 5 — mutation check.** With the expected custom-secret env changed to `WRONG_KEY`:
```
test shell::sbx_secret::tests::parse_secret_ls_reads_the_v0_56_0_capture ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4363 filtered out; finished in 0.00s
```
Restored:
```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4363 filtered out; finished in 0.00s
```

**Criterion 1** — the missing-test loop printed nothing (all six `fn` names found in `src`), and:
```
cargo test --lib: test result: ok. 4354 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out
```

**Criterion 2** — files reading `fixtures/sbx/v0.56.0`:
```
src/shell/sbx_secret.rs:2
src/cli/doctor_diagnose.rs:1
src/daemon/executor/sbx_tests.rs:11
src/shell/sbx_kit.rs:3   (after the second kit-validate test)
```

**Criterion 3** — the pin: `grep -c '"v0.56.0"' tests/sbx_live.rs` → `1`; `grep -c '"v0.55.0"' tests/sbx_live.rs` → `0`.

**Criterion 4** — the notes: `grep -c 'v0.56.0' README.md assets/prompts/sre.toml` → `README.md:1`, `assets/prompts/sre.toml:1`.

**Criterion 6 — preservation:**
```
git diff --stat 1a7861ad -- Cargo.toml Cargo.lock tests/fixtures/   → empty
git diff 1a7861ad -- src | grep '^-' | grep -v '^---'               → empty (no src line removed)
cargo test --test hygiene --test layering --test doc_truth:
  test result: ok. 14 passed (layering)
  test result: ok. 16 passed (hygiene)
  test result: ok. 13 passed (doc_truth)
```

**Gates:** `cargo fmt --all` clean; `cargo build` zero warnings; `cargo clippy --all-targets --all-features -- -D warnings` clean; full `cargo test` green (4354 lib + all integration suites).

**Note on the hygiene allowlist:** the six v0.56.0 parser tests grew `src/daemon/executor/sbx_tests.rs` to 2181 test lines, past its allowlisted 2054, so `test_files_fit_the_cap` failed. The allowlist entry (`tests/hygiene_allowlist.txt`) is raised to 2181 with a phase note; production line counts are unchanged. That file is outside the closed list — logged here as the required reason: the hygiene gate itself demanded it, and the spec forbids masking the diagnostic any other way.

### Update — 2026-12-13 22:41 (complete, server-authored)

**Summary:** Phase 01 is implemented and committed (`d0cc003f`). The live contract's pin moved to `"v0.56.0"` (nothing else in `tests/sbx_live.rs` changed), six fixture-backed parser tests now feed the `tests/fixtures/sbx/v0.56.0/` captures through the real parsers — `classify_preflight` (returns `v0.56.0`), `parse_ls_json` (one sandbox `m49-probe-a` / empty), `parse_policy_log` (both blocked hosts `example.org:443` and `example.com:443` for `m49-probe-a`), `parse_kit_validate` in both `sbx_tests.rs` and `sbx_kit.rs` (valid/invalid verdicts matching the v0.55.0 twins), `parse_secret_ls` (one `github` service secret plus one custom `DE_TEST_KEY`→`httpbin.org` entry scoped `m49-probe-orphan`, parsed despite the new `header_binding` key, and the empty capture as none), and `parse_diagnose` (no failed check, summary 17/0/0/4) — and the two known-limit notes (README § Sandbox, `assets/prompts/sre.toml`) now name v0.55.0 and v0.56.0. Every parser passed the v0.56.0 captures with no production change, as the spec predicted.

**Notes for review:**
- **Adaptation (hygiene allowlist):** the new tests grew `src/daemon/executor/sbx_tests.rs` to 2181 test lines, past its allowlisted 2054, failing `test_files_fit_the_cap`. I raised the entry in `tests/hygiene_allowlist.txt` to 2181 with a phase note. That file is outside the closed list; the reason is logged in the Update Log — the gate itself demanded it and no other fix exists. No production line count changed.
- **Adaptation (kit-validate test shape):** `include_str!` cannot be built from a runtime name, so the invalid cases are matched per-file rather than read by path; all five captures are still read by `include_str!`.
- The mid-run syntax error the verifier caught (a dropped `);` in `sbx_secret.rs`) was fixed before commit; both mutation-check `test result:` lines are pasted in the Update Log.
- Preservation holds: no diff on `Cargo.toml`/`Cargo.lock`/`tests/fixtures/` from `1a7861ad`, no `src` line removed, `--test hygiene --test layering --test doc_truth` green. Full `cargo test` green (4354 lib + all suites), fmt/build/clippy clean. Live contracts on v0.56.0 left for the architect at review, per the test plan.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


TEST
 ... ok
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
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.29s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-0e36f5998d8cdd7e)
kill: (64317): No such process
kill: (-65002): No such process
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

- `README.md` — +1 -1
- `assets/prompts/sre.toml` — +2 -2
- `docs/dev/milestones/M49-sandbox-fitting/README.md` — +1 -1
- `docs/dev/milestones/M49-sandbox-fitting/phase-01-sbx-056.md` — +63 -1
- `src/cli/doctor_diagnose.rs` — +20 -0
- `src/daemon/executor/sbx_tests.rs` — +139 -0
- `src/shell/sbx_kit.rs` — +28 -0
- `src/shell/sbx_secret.rs` — +35 -0
- `tests/hygiene_allowlist.txt` — +3 -1
- `tests/sbx_live.rs` — +1 -1

**Commit:** d0cc003fabff092313a0c6e84fd86fbfe4bb841a

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-13

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** `tests/hygiene_allowlist.txt` was outside the closed file list. The executor raised the `sbx_tests.rs` test cap from 2054 to 2181 and logged the reason, which is true: the six new tests are the only growth, and that file holds tests only. The PE's rule accepts it.
- **Live:**
  - the local contract (`sbx_live`) passed on v0.56.0 in 20 s;
  - the cloud contract (`sbx_cloud_live`, PE go-ahead) passed in 168 s, leaving no `de-cloud-*` sandbox or cloud secret behind.
- **`credential@1` binding measured** (`tests/fixtures/sbx/v0.56.0/README.md`):
  - the format is `bindings: {<service>: {apiKey: {domains: [...]}}}` in `~/.config/sbx/credentials.yaml`;
  - with a binding, injection works in a local sandbox, including a `--no-input` create;
  - with no binding, the create warns and exits 0.
- **Calibration:** none
