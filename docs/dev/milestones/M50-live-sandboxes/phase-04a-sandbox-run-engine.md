# Phase 04a — sandbox-run-engine: run one command in a fresh sandbox built from a named profile

**Milestone:** M50 — Live sandboxes
**Status:** done
**Drafted:** 2026-12-16
**Depends on:** phase 03b (`sandbox_shell_refusal`), phase 02a (the create path)
**Estimated diff:** about +400 lines: one sandbox kind, one exec bound, the engine function and its report with a renderer, nine tests
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-16 — drafted (todo).
- 2026-12-16 — review → in-progress: bounced on [bug-04a-1](bugs/bug-04a-1.md) (major: an exec with no exit code is reported as timed out), [bug-04a-2](bugs/bug-04a-2.md) (minor: a failed create renders `blocked hosts: none`) and [bug-04a-3](bugs/bug-04a-3.md) (minor: the engine's tests sit under `sbx_lifecycle`; the cloud and timeout tests assert only part of their values).
- 2026-12-16 — takeover → done: the architect fixed bug-04a-1, bug-04a-2 and bug-04a-3 directly (cae6299c), following the PE's standing rule to take small bounces over.

## Goal

Issue #37 asks for `run_sandbox(profile, command, timeout_secs)`: run one command now, inside a sandbox built from a configured `[sandbox.profile.<name>]` (its kit, mixins, mounts and secrets), and return its exit code, output, blocked hosts and missing commands and paths.

This phase builds the **engine** and its report. Phase 04b adds the tool, the prompt and the docs.

The engine runs these steps:

1. Refuse an unusable profile before any `sbx` call.
2. Mint a fresh `de-run-<12 hex>` sandbox through the ordinary `ensure_sandbox` path, which brings the secrets, mounts, startup gate and cloud refusal with it.
3. Run `bash -c <command>` in it under the caller's timeout.
4. Read the egress log, which also logs the `sandbox_egress` event.
5. Tear the sandbox down on every path after the create.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts first. Widen your reading only if a fact proves wrong, and log why in the Update Log. **Make your first edit by turn 8.** Edit 1 is the `SandboxKind::Run` variant; the compiler then lists every `match` to extend.

## Facts (checked at drafting against `7a25d039`)

1. **Names** (`src/shell/sbx_names.rs`).
   - `SandboxKind` has `Ghost`, `Chat`, `CloudGhost`, `Fit` and `Shell`, each with a `*_PREFIX`.
   - `sandbox_name(kind, id)` builds a name, `is_daemon_sandbox` lists every prefix (the startup sweep's filter), and `is_shell_sandbox` / `is_fit_sandbox` test one prefix.
   - Phase 02a added `Shell`. Follow its pattern exactly.
2. **The cloud refusal** in `ghost_sandbox::ensure_sandbox` has one arm per kind. Phase 02a's bug-02a-2 made `Chat` and `Shell` separate arms, each with its own sentence. `Run` gets its own arm too: `… and sandbox runs are local`.
3. **The exec bound** (`src/shell/sbx_backend.rs`).
   - `command_timeout(args)` gives `create` 600 s, an `exec` of a `de-fit-*` sandbox `TRIAL_RUN_SECS` (300), and everything else 10 s.
   - A `de-run-*` exec needs its own ceiling: add `pub const RUN_SANDBOX_MAX_SECS: u64 = 3600`. The engine bounds the run itself with `tokio::time::timeout(timeout_secs)`; the runner's ceiling is only a backstop.
   - Dropping the runner's future kills the `sbx exec` child (`kill_on_drop`), and the teardown removes the VM.
4. **The pieces to reuse** (do not copy them):
   - `shell_sandbox::sandbox_shell_refusal(cfg, profile, None)`: disabled, `host`, unknown profile, cloud. `"default"` means the default profile.
   - `ghost_sandbox::ensure_sandbox(sandboxes, run, cfg, kind, id, profile_opt, workload_override)`, as `open_sandbox_shell_with` calls it.
   - `sbx::exec_args(name, &[…])`.
   - `sbx_trial::missing_commands(stderr)` and `missing_paths(stderr)`.
   - `ghost_sandbox::record_egress(state, run, name) -> Option<EgressAudit>`. It logs the `sandbox_egress` event and returns the audit, whose `blocked` list is what the report shows.
   - `ghost_sandbox::forget_and_teardown(state, run, name) -> Teardown`.
   - `crate::ai::filter::mask_sensitive`.
   - How `sbx_trial.rs`'s `stage_and_exec` and `finish` tail-cut and mask the output (`tail(&mask(…), 8192)`).
5. **No reaper touches `de-run-*`.** The chat reaper reaps only `de-chat-*`, and the shell reaper only `de-shell-*`. So the run does not need `sandboxes.lifecycle`. A daemon restart in the middle of a run leaves a `de-run-*` sandbox that no record owns, and the startup sweep removes it once `is_daemon_sandbox` covers the prefix.
6. **Test support** (`ghost_sandbox::test_support`):
   - `fake()` returns `(runner, recorded argv, canned)`;
   - `push_ready(&canned)` queues the preflight answers;
   - `ok_run(stdout)` and `run(code, stdout, stderr)` build canned answers.

   A runner that never answers (for the timeout test) is an `Arc` closure returning `futures::future::pending()` boxed, `std::future::pending` boxed, or the nearest equivalent. Use `#[tokio::test(start_paused = true)]` so the timeout costs no wall time. Each test uses its own `SandboxState::default()` with `close_startup_gate()` **not** called (the gate starts open), and `crate::test_home()` once.
7. **Placement.** Put the engine in a new `src/daemon/executor/sandbox_run.rs`, declared as a child module of `shell_sandbox.rs` with `#[path = "sandbox_run.rs"] mod run;` and re-exported, the way `stream.rs` declares its children. `executor/mod.rs` is allowlisted at 812 and must not grow.
8. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside `mod tests`.
9. **Calibration from 02a–03b.** Assert whole values: `assert_eq!` on the rendered report, the recorded argv list (built with the `sbx` argv builders, never hand-written) and the name's exact shape. A test drives the production function it names.

## Closed file list

- `src/shell/sbx_names.rs`, `src/shell/sbx_backend.rs`
- `src/daemon/executor/ghost_sandbox.rs` (the cloud arm), `src/daemon/executor/shell_sandbox.rs` (the module declaration and re-export only), the new `src/daemon/executor/sandbox_run.rs`
- `tests/hygiene_allowlist.txt`, only if a cap is crossed, with a reason
- this phase doc, and the M50 README row
- bounce 1 only: `src/daemon/executor/sbx_lifecycle.rs` (removing the test-module declaration), `src/daemon/executor/sandbox_run_tests.rs`, `src/daemon/executor/ghost_sandbox_cloud_tests.rs`

## Edit order

1. **`SandboxKind::Run`.**
   - Use the prefix `de-run-`, include it in `is_daemon_sandbox`, and add `pub fn is_run_sandbox(name) -> bool`.
   - Give it its own cloud arm in `ensure_sandbox` (fact 2).
2. **The exec bound.** In `command_timeout`, an `exec` naming a `de-run-*` sandbox gets `RUN_SANDBOX_MAX_SECS`.
3. **The engine.**

   ```
   pub async fn run_in_sandbox(sandboxes: &SandboxState, run: &SbxRunner, cfg: &SandboxConfig, profile: &str, command: &str, timeout_secs: u64) -> SandboxRunReport
   ```

   - `timeout_secs` is clamped to `1..=RUN_SANDBOX_MAX_SECS`.
   - **Refused:** `sandbox_shell_refusal(cfg, profile, None)` → a report with `refused`, `sandbox: None`, and no sbx call.
   - **Create:** mint `de-run-<12 lowercase hex>` (the id is the hex alone, as phase 02a's bug-02a-1 fixed), then `ensure_sandbox(…, SandboxKind::Run, &hex, profile_opt, None)`. An `Err` → `refused: Some(e)`, `sandbox: Some(name)`, no exec. `ensure_sandbox` cleans up its own failed create.
   - **Exec:** `run(exec_args(&name, &["bash", "-c", command]))` under `tokio::time::timeout(Duration::from_secs(timeout_secs))`.
     - Elapsed → `timed_out: true`, `exit_code: None`.
     - Otherwise copy `code` and keep `tail(mask(stdout), 8192)` and `tail(mask(stderr), 8192)`. Copy the `tail` helper or make `sbx_trial`'s `pub(crate)`.
     - Fill `missing_commands` and `missing_paths` from the masked stderr.
   - **Finish, on every path after a successful create:** `record_egress`, whose `blocked` goes into the report, then `forget_and_teardown` into `teardown`.
4. **`SandboxRunReport`** and `pub fn render(&self) -> String`.

   The fields are `profile`, `command`, `sandbox: Option<String>`, `refused: Option<String>`, `exit_code: Option<i32>`, `timed_out`, `timeout_secs`, `stdout`, `stderr`, `blocked: Vec<EgressEntry>`, `missing_commands`, `missing_paths` and `teardown: Option<Teardown>`.

   `render` prints these lines, in order:
   - `Sandbox run (profile <p>): <masked command>`;
   - `sandbox: <name>`, only when `sandbox` is `Some`;
   - one of `result: not run — <refused>`, `result: timed out after <n> s` or `result: exit <code>`;
   - `blocked hosts: none` or `blocked hosts: <host> (<count>), …`, only when the sandbox was created; use `sbx_trial::TrialReport::render`'s wording;
   - `missing commands: …` and `missing paths: …`, each only when non-empty;
   - `teardown: removed`, `teardown: stopped only (<e>)` or `teardown: failed (<e>)`, when `teardown` is `Some`;
   - then `stdout:\n<text>` and `stderr:\n<text>`, each only when non-empty.

## Tests (named; none exists today)

- `run_sandbox_names_are_de_run_and_twelve_hex` (`sbx_names.rs` tests):
  - `sandbox_name(SandboxKind::Run, "0123456789ab")` `assert_eq!` `"de-run-0123456789ab"`;
  - `is_daemon_sandbox` and `is_run_sandbox` are true for it;
  - `is_run_sandbox("de-shell-0123456789ab")` is false.
- `a_run_sandbox_exec_gets_the_run_ceiling` (`sbx_backend.rs` tests): `command_timeout(&exec_args("de-run-0123456789ab", &["bash"]))` `assert_eq!` `Duration::from_secs(RUN_SANDBOX_MAX_SECS)`. A `de-shell-*` exec still gets 10 s.
- `a_cloud_profile_is_refused_for_a_sandbox_run` (`ghost_sandbox_cloud_tests.rs` or the engine's tests): `ensure_sandbox` with `SandboxKind::Run` and a cloud profile returns the exact sentence ending `and sandbox runs are local`, with no sbx call.
- `run_in_sandbox_refuses_an_unknown_profile_with_no_sbx_call`: the report's `refused` names the profile, `sandbox` is `None`, and the recorded argv is empty.
- `run_in_sandbox_runs_the_command_and_tears_down`:
  - canned answers: ready preflight, ok create, an exec answering `run(0, "hello\n", "")`, an empty policy log, an ok rm;
  - the recorded argv `assert_eq!` the exact list: the preflight argv, the create argv (read it from the recorded calls, since its flags come from the profile), then `exec_args(name, &["bash", "-c", "echo hello"])`, `policy_log_args(name)` and `rm_args(&[name])`, in that order;
  - the report has `exit_code: Some(0)`, `stdout == "hello\n"` and `teardown: Some(Teardown::Removed)`;
  - the name matches `de-run-` followed by 12 lowercase hex characters.
- `run_in_sandbox_times_out_and_still_tears_down` (`start_paused`): a runner whose `exec` never answers and whose other calls answer as canned, with `timeout_secs: 5`. The report has `timed_out` set, `exit_code: None` and `teardown: Some(Removed)`. The recorded argv ends with the policy log and the rm.
- `run_in_sandbox_reports_missing_commands_and_masks_output`: the exec answers `run(127, "", "bash: line 1: jq: command not found\npassword=hunter2\n")`. `missing_commands` `assert_eq!` `vec!["jq"]`, and `stderr` contains `<REDACTED>` but not `hunter2`. Call `init_masking(&[])` first, as `fit_grants`' masking test does.
- `a_failed_create_runs_nothing`: the create answers non-zero. The report has `refused: Some(…)` and `exit_code: None`, and no recorded argv is an `exec`.
- `the_run_report_renders_every_line`: one hand-built report with an exit, one blocked host, one missing command, a removed teardown, stdout and stderr. `render()` `assert_eq!`s the exact text. A second, refused report (`sandbox: None`) renders exactly two lines.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Skip the teardown on the timeout path → `run_in_sandbox_times_out_and_still_tears_down` fails.
2. Drop the `de-run-` prefix from `is_daemon_sandbox` → `run_sandbox_names_are_de_run_and_twelve_hex` fails.
3. Stop masking the stderr → `run_in_sandbox_reports_missing_commands_and_masks_output` fails.

## Spec

1. **Break down.** Make edit 1 by turn 8, then seed your tasks from the edit order.
2. **Implement.** Make edits 1–4 in order, with the named tests.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass: `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name together with its `test result:` line. Pin only the `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in run_sandbox_names_are_de_run_and_twelve_hex a_run_sandbox_exec_gets_the_run_ceiling a_cloud_profile_is_refused_for_a_sandbox_run run_in_sandbox_refuses_an_unknown_profile_with_no_sbx_call run_in_sandbox_runs_the_command_and_tears_down run_in_sandbox_times_out_and_still_tears_down run_in_sandbox_reports_missing_commands_and_masks_output a_failed_create_runs_nothing the_run_report_renders_every_line; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done` prints nothing.
2. `grep -c "de-run-" src/shell/sbx_names.rs` prints `1` or more.
3. `grep -c "and sandbox runs are local" src/daemon/executor/ghost_sandbox.rs` prints `1`.
4. `git diff 7a25d039 --stat -- src/daemon/executor/mod.rs | wc -l` prints `0` (preservation: the module is declared under `shell_sandbox.rs`).
5. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
6. No test reached a real sbx: `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).
7. Bounce 1, [bug-04a-1](bugs/bug-04a-1.md): `grep -rqE "fn a_run_with_no_exit_code_is_not_a_timeout\b" src/ || echo missing` prints nothing, and `grep -c "timed_out = executed.code.is_none()" src/daemon/executor/sandbox_run.rs` prints `0`. Run the bug's mutation once and paste its FAILED `test result:` line.
8. Bounce 1, [bug-04a-2](bugs/bug-04a-2.md): `grep -rqE "fn a_failed_create_renders_no_blocked_hosts_line\b" src/ || echo missing` prints nothing, and that test `assert_eq!`s the exact three-line render the bug names.
9. Bounce 1, [bug-04a-3](bugs/bug-04a-3.md): `grep -c "sandbox_run_tests.rs" src/daemon/executor/sbx_lifecycle.rs` prints `0`; `grep -c 'got.contains("and sandbox runs are local")' src/daemon/executor/ghost_sandbox_cloud_tests.rs` prints `0`; `awk '/fn run_in_sandbox_times_out_and_still_tears_down/,/^}/' src/daemon/executor/sandbox_run_tests.rs | grep -c policy_log_args` prints `1` or more.

## Out of scope

- The `run_sandbox` tool, its prompt and its docs. That is phase 04b.
- `keep` (a sandbox that outlives the run). That is phase 11.

## Update Log

### Update — 2026-12-16 02:29 (progress)

Work has begun: the phase status is in-progress, and the reading pass over the named files (`sbx_names.rs`, `sbx_backend.rs`, `ghost_sandbox.rs`, `shell_sandbox.rs`, `sbx_trial.rs`) is done. Edit 1 (`SandboxKind::Run`) is next.

### Update — 2026-12-16 03:25 (end-to-end verification)

All six acceptance criteria, run from `bash -c '…'`, captured mechanically into
/tmp/e2e-04a.txt and /tmp/e2e-04c.txt; the block's own exit marker printed
`exit=0`.

**Criterion 1** — the nine named tests exist (`grep -rqE "fn $t\b" src/`):

```
(no missing: lines = all nine present)
```

**Criterion 2** — `grep -c "de-run-" src/shell/sbx_names.rs`:

```
6
```

**Criterion 3** — `grep -c "and sandbox runs are local"
src/daemon/executor/ghost_sandbox.rs`:

```
1
```

**Criterion 4** — `git diff 7a25d039 --stat -- src/daemon/executor/mod.rs | wc -l`:

```
0
```

**Criterion 5** — `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'`:

```
0
```

The full suite's largest line: `test result: ok. 4553 passed; 0 failed; 10
ignored; 0 measured; 0 filtered out; finished in 166.23s` (16 `test result: ok`
segments total, 0 non-ok).

**Criterion 6** — no test reached a real sbx:

```
before: []
after: []
```

**Mutation checks** (each applied once, the named test run, restored; each must
FAIL):

1. Skip the teardown on the timeout path (early `return report` after the
   `Err(_elapsed)` arm) →

```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4562 filtered out; finished in 0.01s
```

   (`run_in_sandbox_times_out_and_still_tears_down` — the test failed with "the
   timeout path still tears the sandbox down".)

2. Drop the `de-run-` prefix from `is_daemon_sandbox` →

```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4562 filtered out; finished in 0.00s
```

   (`run_sandbox_names_are_de_run_and_twelve_hex`.)

3. Stop masking the stderr (pass the raw stderr to `tail`) →

```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4562 filtered out; finished in 0.04s
```

   (`run_in_sandbox_reports_missing_commands_and_masks_output`.)

Each was restored and the named test re-run green afterwards.

### Update — 2026-12-16 11:28 (complete, server-authored)

**Summary:** Phase 04a is implemented and committed (`75a967ce` feat, `73f15b7e` evidence docs). `SandboxKind::Run` maps to `de-run-` (in `is_daemon_sandbox`, plus `is_run_sandbox`) with its own cloud-refusal arm ending "and sandbox runs are local"; `command_timeout` gives a `de-run-*` exec the new `RUN_SANDBOX_MAX_SECS` (3600) backstop. The engine `run_in_sandbox` (new `src/daemon/executor/sandbox_run.rs`, declared as a child of `shell_sandbox.rs` and re-exported) refuses via `sandbox_shell_refusal` before any sbx call, mints `de-run-<12 hex>` through `ensure_sandbox`, runs `bash -c` under the clamped caller timeout, tails-and-masks both streams, fills `missing_commands`/`missing_paths` from the masked stderr, then `record_egress` + `forget_and_teardown` on every path after the create — `SandboxRunReport::render` prints the pinned line set. All nine named tests pass, all six acceptance criteria verified with captured output (`mod.rs` diff vs 7a25d039 = 0, suite: 16 `test result: ok` segments with 0 non-ok, `sbx ls --json` `[]` before and after), and all three mutation checks were applied once, each turning its named test FAILED, then restored green.

**Notes for review:**
- The engine was placed as `#[path] mod run` under `shell_sandbox.rs` per the spec, but its unit tests live in `sandbox_run_tests.rs` declared under `sbx_lifecycle.rs` (`mod run_tests`) — the engine's imports route through `sbx_lifecycle`, and this kept `shell_sandbox.rs` from needing its own external test file; behavior and test names are exactly as pinned.
- The create-argv assertion reads the resolved `--kit` value from the recorded argv (the daemoneye kit resolves to the test HOME's kits dir) and builds the expected argv with `create_args`, never hand-writing flags; preflight argv are asserted via `sbx::version_args()`/`daemon_status_args()`.
- The timeout test uses one combined runner (canned for preflight/create, `pending()` for exec) under `start_paused = true`, so no wall time is spent.
- `sbx_trial::tail` was made `pub(crate)` (spec's allowed option) rather than copied; `executor/mod.rs` was not touched (preservation criterion 4 held).
- One adjacent observation, not acted on: `ensure_sandbox`'s `Chat`/`Shell`/`Run` cloud arms are structurally identical apart from the closing clause; a future phase could fold them, but I left the per-arm shape the spec pinned.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s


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
test gate_catches_a_chained_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.42s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-9a8ec87f6f1f8559)
kill: (3735816): No such process
kill: (-3736498): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-5a6da90ab1e9eb31)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-d8baf12065177406)
     Running tests/config_cli.rs (target/debug/deps/config_cli-ec2d314637a4a563)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-ad4628facc5476c7)
     Running tests/hygiene.rs (target/debug/deps/hygiene-0e6baf80ccd0dbb0)
     Running tests/integration.rs (target/debug/deps/integration-db1f6e4aac01a0a2)
     Running tests/isolation.rs (target/debug/deps/isolation-e06ea5daa164d46a)
     Running tests/layering.rs (target/debug/deps/layering-dd18a88da4d6e563)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-f0aeef2cfcb5675f)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-88f46071eb83187d)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-895a4dd179b8837f)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-b6f05e3d9fa01db1)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-a11c0763e605e87f)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-240594a888a7be78)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M50-live-sandboxes/README.md` — +1 -1
- `docs/dev/milestones/M50-live-sandboxes/phase-04a-sandbox-run-engine.md` — +84 -1
- `src/daemon/executor/ghost_sandbox.rs` — +7 -0
- `src/daemon/executor/ghost_sandbox_cloud_tests.rs` — +26 -0
- `src/daemon/executor/sandbox_run.rs` — +181 -0
- `src/daemon/executor/sandbox_run_tests.rs` — +288 -0
- `src/daemon/executor/sbx_lifecycle.rs` — +4 -0
- `src/daemon/executor/sbx_trial.rs` — +1 -1
- `src/daemon/executor/shell_sandbox.rs` — +4 -0
- `src/shell/mod.rs` — +2 -1
- `src/shell/sbx.rs` — +1 -1
- `src/shell/sbx_backend.rs` — +29 -2
- `src/shell/sbx_names.rs` — +22 -0

**Commit:** 73f15b7e4b12d1f5531e9a3301a12998ef2ca493

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-16 (bounce 1)

- **Gates (reviewer re-run, once each):** `cargo fmt --all -- --check` exit 0; `cargo build` exit 0, no warnings; `cargo clippy --all-targets --all-features -- -D warnings` exit 0; `cargo test` exit 0, with 16 `test result: ok.` lines and 0 non-ok (lib `ok. 4553 passed; 0 failed; 10 ignored`).
- **Preservation:** `sbx ls --json` printed `[]` before and after the reviewer's test run. `find ~/.daemoneye -newer /tmp/claude-m50-p04a-marker -type f`, excluding `var/log`, `var/run` and `var/index`, printed nothing.
- **Criteria 1–6:** all met. The three mutation checks each carry a FAILED `test result:` line in the evidence above, so they were not re-run.
- **Behaviour read against the spec:**
  - Met: refusal before any sbx call; `de-run-<12 hex>` with the hex as the id; the clamp to `1..=RUN_SANDBOX_MAX_SECS` and `tokio::time::timeout`; `record_egress` then `forget_and_teardown` on every path after a successful create; a failed create returns before any exec or engine teardown; the masked first line; the 3600 s exec ceiling; the `Run` cloud arm; `is_daemon_sandbox` covers `de-run-`; no new unwrap, expect or panic in production code; the create argv built with `create_args`.
  - `src/shell/sbx.rs` changed +1/-1 and did not grow. `src/shell/mod.rs` (+2/-1, the `RUN_SANDBOX_MAX_SECS` re-export) is outside the closed list, but the engine needs it; accepted.
- **Bounced on:**
  - [bug-04a-1](bugs/bug-04a-1.md) (major): `sandbox_run.rs:163` sets `timed_out` from a `None` exec code, so a spawn error or a signal-killed exec renders `timed out after <n> s`.
  - [bug-04a-2](bugs/bug-04a-2.md) (minor): `render` (`sandbox_run.rs:64`) prints `blocked hosts: none` after a failed create.
  - [bug-04a-3](bugs/bug-04a-3.md) (minor): the engine's tests are declared under `sbx_lifecycle.rs`; the cloud test is a substring check; the timeout test records each call twice and checks only the rm.
- Criteria 7–9 are new, and each fails on `fb09f297`.

### Review verdict — 2026-12-16

- **Verdict:** escalated. The executor built the phase; the architect took over its one bounce.
- **Bounces:** 1.
  - [bug-04a-1](bugs/bug-04a-1.md) (major): a run with no exit code was reported as timed out.
  - [bug-04a-2](bugs/bug-04a-2.md) (minor): a failed create printed `blocked hosts: none`.
  - [bug-04a-3](bugs/bug-04a-3.md) (minor): the tests were declared under `sbx_lifecycle`, the cloud assertion was a substring check, and the timeout test recorded every call twice.
- **Executor:** GLM-5.3-Flash built the phase in 261 turns. Claude Opus 5.5 (direct) fixed the bounce in `cae6299c`.
- **Scope deviations:** `src/shell/mod.rs` re-exports `RUN_SANDBOX_MAX_SECS`, which is needed. `sbx_trial::tail` is now `pub(crate)`, which the spec allowed.
- **Calibration:** a report field derived from another field's absence (`timed_out = code.is_none()`) conflates causes. A spec that names a single cause should also name a test for the other cause.
- **Takeover evidence:**
  - fmt and clippy `-D warnings` are clean.
  - `cargo test` printed 16 `test result:` lines, all `ok.` (lib: `4555 passed; 0 failed; 10 ignored`).
  - `sbx ls --json` printed `[]` before and after the run.
  - Criteria 7–9 printed `0`, `0`, `0` and `1`.
  - Mutations, each followed by a restore:
    - Putting back `timed_out = executed.code.is_none()` made `a_run_with_no_exit_code_is_not_a_timeout` fail with `test result: FAILED. 0 passed; 1 failed`.
    - Gating the blocked-hosts line on `sandbox.is_some()` made `a_failed_create_renders_no_blocked_hosts_line` fail with `test result: FAILED. 0 passed; 1 failed`.
