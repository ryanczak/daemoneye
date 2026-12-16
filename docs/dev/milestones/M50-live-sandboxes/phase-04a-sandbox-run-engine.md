# Phase 04a — sandbox-run-engine: run one command in a fresh sandbox built from a named profile

**Milestone:** M50 — Live sandboxes
**Status:** in-progress
**Drafted:** 2026-12-16
**Depends on:** phase 03b (`sandbox_shell_refusal`), phase 02a (the create path)
**Estimated diff:** about +400 lines: one sandbox kind, one exec bound, the engine function and its report with a renderer, nine tests
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-16 — drafted (todo).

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
