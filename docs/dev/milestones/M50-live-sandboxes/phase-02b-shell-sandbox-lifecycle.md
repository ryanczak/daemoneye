# Phase 02b — shell-sandbox-lifecycle: a sandbox shell's sandbox lives exactly as long as its shell

**Milestone:** M50 — Live sandboxes
**Status:** done
**Drafted:** 2026-12-16
**Depends on:** phase 02a (`open_sandbox_shell`, `de-shell-*` names)
**Estimated diff:** about +300 lines: one reaper with an injected liveness probe, the open holding the lifecycle lock, one startup adoption helper, two call sites, six tests
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-16 — drafted (todo).
- 2026-12-16 — review → in-progress: bounced on [bug-02b-1](bugs/bug-02b-1.md) (major: the production reaper re-checks a registry snapshot taken before the lifecycle lock, so it can tear down the sandbox of a shell that opened while it waited).
- 2026-12-16 — takeover → done: the architect fixed bug-02b-1 directly (d2be93d5), following the PE's standing rule to take small bounces over.

## Goal

Phase 02a opens a PTY shell in a fresh `de-shell-<12 hex>` sandbox, but nothing ever removes that sandbox. This phase ties the sandbox's life to its shell (M50 decision 4):

- once **no live shell** names a `de-shell-*` sandbox, the daemon reads its egress log and tears it down, within about a minute;
- a daemon restart **adopts** a sandbox shell that is still alive, and keeps its sandbox;
- the startup sweep removes a `de-shell-*` sandbox that no live shell names;
- the chat idle reaper never touches a `de-shell-*` sandbox.

"Live" means that a `ShellRecord` names the sandbox, that the record is not stamped exited (`exited_unix` is `None`), and that its host is alive (`host_is_alive(&lock_path(id))`). This covers `close_shell` (which stamps the record exited when it sees the host go), an owner's shells being closed, and a shell whose host died on its own. No close path needs a hook of its own.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts below first. Widen your reading only if a fact proves wrong, and log why in the Update Log. **Make your first edit by turn 8.** Edit 1 is the pure `shell_sandbox_in_use` function and its test.

## Facts (checked at drafting against `c231a110`)

1. **`src/daemon/executor/shell_sandbox.rs`** (phase 02a) holds `SandboxShell`, `open_sandbox_shell_with` (generic over the spawn) and the production `open_sandbox_shell`.
   - The open mints the name, calls `ghost_sandbox::ensure_sandbox(…, SandboxKind::Shell, …)`, then `crate::shell::spawn_for_in_sandbox` and `crate::shell::await_ready`.
   - On a spawn or ready failure it calls `forget_and_teardown`.
   - **It does not take `sandboxes.lifecycle` today**, so a reaper pass that runs between the create and the record's registration would see a `de-shell-*` name with no shell and tear it down. Edit 3 closes that window.
2. **`SandboxState`** (`ghost_sandbox.rs`) has these fields:
   - `created`: a `Mutex<HashSet<String>>` of the names this daemon made;
   - `last_used`: the chat stamps;
   - `lifecycle`: a `tokio::sync::Mutex<()>` that serialises create-and-register against a reaper.

   `ensure_sandbox` does not take `lifecycle` itself. Its caller does, as `chat_sandbox::ensure_chat_sandbox` shows. The pattern to mirror is `chat_sandbox::reap_idle_in`: it takes the candidates under the map's lock, then, per candidate, takes `lifecycle`, re-checks, reads the egress, and calls `forget_and_teardown`. It never holds the registry lock and a `SandboxState` mutex together.
3. **`ghost_sandbox::record_egress(state, run, name)`** reads `sbx policy log <name> --json` and logs a `sandbox_egress` event, but only when the name is in `created`. `forget_and_teardown(state, run, name)` removes the name from `created` and runs `sbx rm -f <name>`. `is_created(state, name)` reads the set.
4. **The registry.**
   - `crate::shell::with_shells(reg, |store| …)` gives a `HashMap<String, ShellRecord>` keyed by shell id.
   - `ShellRecord.sandbox: Option<String>` and `ShellRecord.exited_unix: Option<u64>`.
   - `crate::shell::host_is_alive(&crate::shell::lock_path(id))` is the flock probe.
5. **The periodic loop.** `spawn_session_cleanup_task` (`src/daemon/startup_tasks.rs`) sleeps 60 s per iteration and runs `run_hourly_cleanup_sweep` every 60th. `run_hourly_cleanup_sweep` is where the chat reaper runs, with `crate::shell::real_runner(which_sbx…)` as the runner. The new reaper runs on **every** 60 s iteration, not only on the hourly one.
6. **Startup.** In `src/daemon/startup.rs`, after adopting surviving shells, the `if sandbox_enabled` block collects `live`, the `sandbox` of every registry record, closes the gate, and spawns `startup_sandbox_sweep(runner, live, sandboxes)`. The sweep's `sbx::stale_daemon_sandboxes(listed, live)` already matches `de-shell-*`, through phase 02a's `is_daemon_sandbox`. Adopted `de-shell-*` names are **not** in `created` after a restart, so without edit 4 `record_egress` would skip them.
7. **Test support** (`ghost_sandbox::test_support`):
   - `fake()` returns `(runner, recorded argv, canned)`;
   - `ok_run` and `run` build canned answers;
   - `#[cfg(test)] mark_created(state, name)` puts a name into a state's `created` set. The production `adopt_created` (edit 4) may replace it: make `mark_created` call `adopt_created`, or remove it and update its callers.

   Each test uses its **own** `SandboxState::default()`. `crate::test_home()` is non-reentrant: take it once per test. No test reaches a real sbx.
8. **Hygiene.** `startup.rs` (714 lines in total), `startup_tasks.rs` (195) and `shell_sandbox.rs` have headroom under the 800 production-line cap. A breach takes an allowlist line with its reason.
9. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside `mod tests`.
10. **Calibration from phase 02a.** Its two bugs passed a green suite because the tests checked only a prefix or a substring. Every assertion below on a name, a list or a sentence compares the **whole** value: `assert_eq!` on the exact list or string, never `starts_with` or `contains` alone.

## Closed file list

- `src/daemon/executor/shell_sandbox.rs`
- `src/daemon/executor/ghost_sandbox.rs` (one production helper, edit 4)
- `src/daemon/executor/chat_sandbox.rs` (one test only)
- `src/daemon/startup.rs`, `src/daemon/startup_tasks.rs` (one call each)
- `src/shell/sbx_names.rs` or `src/shell/sbx.rs`'s test module (one sweep test)
- this phase doc, and the M50 README row

## Edit order

1. **The pure liveness check, in `shell_sandbox.rs`:**

   ```
   pub fn shell_sandbox_in_use(
       records: &[(ShellId, Option<String>, Option<u64>)],
       name: &str,
       alive: &dyn Fn(&ShellId) -> bool,
   ) -> bool
   ```

   The tuples are `(id, sandbox, exited_unix)`. It returns true when some record's sandbox equals `name`, its `exited_unix` is `None`, and `alive(id)` is true. Add its test.
2. **The reaper, in `shell_sandbox.rs`.**
   - `pub async fn reap_shell_sandboxes_in(sandboxes, run, in_use: &(dyn Fn(&str) -> bool + Send + Sync)) -> Vec<ReapedShellSandbox>`. The struct carries the name and the `Teardown` outcome.
   - Candidates are the names in `created` for which `is_shell_sandbox` is true, sorted.
   - For each candidate:
     - take `sandboxes.lifecycle`, and re-check `in_use`;
     - if the sandbox is unused, call `record_egress` and then `forget_and_teardown`;
     - log one `shell_sandbox_teardown` event, `{ "sandbox": name, "outcome": format!("{:?}", teardown) }`.
   - The production `pub async fn reap_shell_sandboxes(sandboxes, run, reg)` passes a closure that snapshots the registry records with `with_shells`, releases the registry lock, and then calls `shell_sandbox_in_use` with `|id| crate::shell::host_is_alive(&crate::shell::lock_path(id.as_str()))`.
3. **The open holds the lifecycle lock.** `open_sandbox_shell_with` takes `sandboxes.lifecycle` after its refusals (they stay lock-free) and before `ensure_sandbox`. It holds the lock until the shell's record is registered and ready, or until its failure teardown has run. No other behaviour of the open changes.
4. **Adoption.** A production `pub fn adopt_created(state: &SandboxState, name: &str)` in `ghost_sandbox.rs` inserts the name into `created`. In `startup.rs`'s `if sandbox_enabled` block, every `live` name for which `is_shell_sandbox` is true is passed to `adopt_created` before the sweep is spawned. Chat and ghost names are not touched.
5. **The 60 s call.** In `spawn_session_cleanup_task`'s loop, on every iteration, call `reap_shell_sandboxes(&state.sandboxes, &real_runner(…), &state.shells)`. Build the runner as `run_hourly_cleanup_sweep` does. The call does nothing when no `de-shell-*` name is in `created`, so a daemon with the sandbox off makes no sbx call.

## Tests (named; none exists today)

- `a_shell_sandbox_is_in_use_only_with_a_live_unexited_shell` (`shell_sandbox.rs`). For the name `de-shell-aaaaaaaaaaaa`:
  - true when a record names it with `exited_unix: None` and `alive` is true;
  - false when that record's `exited_unix` is `Some(1)`;
  - false when `alive` is false;
  - false when only a record naming `de-shell-bbbbbbbbbbbb` exists.

  Use one assertion message per case.
- `reap_tears_down_only_unused_shell_sandboxes` (`shell_sandbox.rs`):
  - `created` holds `de-shell-aaaaaaaaaaaa`, `de-shell-bbbbbbbbbbbb` and `de-chat-x`;
  - `in_use` is true only for `bbbb…`;
  - the returned names `assert_eq!` `vec!["de-shell-aaaaaaaaaaaa"]`;
  - the recorded argv `assert_eq!` exactly, in order, the `policy log de-shell-aaaaaaaaaaaa --json` argv and then the `rm -f de-shell-aaaaaaaaaaaa` argv. Build each with the `sbx` argv builders, never hand-written;
  - `created` afterwards is exactly `{bbbb…, de-chat-x}`.
- `open_holds_the_lifecycle_lock_across_the_spawn` (`shell_sandbox.rs`): open through `open_sandbox_shell_with` (fake runner, ready preflight, an ok create) with a spawn closure that first asserts `sandboxes.lifecycle.try_lock().is_err()` and then serves the socket in-process. The open succeeds.
- `startup_adopts_live_shell_sandboxes_as_created` (`ghost_sandbox.rs`, or wherever the helper the startup block calls lives): after `adopt_created` for `de-shell-cccccccccccc`, `is_created` is true for it and false for an un-adopted `de-chat-y`. If you factor the startup filter into a function, test that it passes exactly the `de-shell-*` names of a mixed `live` list.
- `the_startup_sweep_removes_an_unowned_shell_sandbox` (the `sbx` naming or sweep tests): `stale_daemon_sandboxes(listed, live)`, with `listed` = `de-shell-aaaaaaaaaaaa`, `de-shell-bbbbbbbbbbbb` and the operator's `mybox`, and `live` = `["de-shell-bbbbbbbbbbbb"]`, `assert_eq!` `vec!["de-shell-aaaaaaaaaaaa"]`.
- `the_chat_reaper_never_reaps_a_shell_sandbox` (`chat_sandbox.rs`):
  - `last_used` holds `de-shell-aaaaaaaaaaaa` stamped long ago, and `created` holds it;
  - `reap_idle_in` with `in_use` always false returns an empty list;
  - the runner recorded no argv.

## Mutation checks (run each once; restore with `git checkout -- <file>`; each named test must FAIL)

1. In `reap_shell_sandboxes_in`, skip the `in_use` re-check → `reap_tears_down_only_unused_shell_sandboxes` fails.
2. In `open_sandbox_shell_with`, drop the lifecycle guard before the spawn → `open_holds_the_lifecycle_lock_across_the_spawn` fails.
3. In `shell_sandbox_in_use`, ignore `exited_unix` → `a_shell_sandbox_is_in_use_only_with_a_live_unexited_shell` fails.

## Spec

1. **Break down.** Make edit 1 by turn 8, then seed your tasks from the edit order.
2. **Implement.** Make edits 1–5 in order, with the six named tests.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass: `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name together with its `test result:` line. Pin only the `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in a_shell_sandbox_is_in_use_only_with_a_live_unexited_shell reap_tears_down_only_unused_shell_sandboxes open_holds_the_lifecycle_lock_across_the_spawn startup_adopts_live_shell_sandboxes_as_created the_startup_sweep_removes_an_unowned_shell_sandbox the_chat_reaper_never_reaps_a_shell_sandbox; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done` prints nothing.
2. `grep -c "reap_shell_sandboxes" src/daemon/startup_tasks.rs` prints `1` or more.
3. `grep -c "adopt_created" src/daemon/startup.rs` prints `1` or more.
4. `grep -c "shell_sandbox_teardown" src/daemon/executor/shell_sandbox.rs` prints `1` or more.
5. `grep -c "lifecycle.lock()" src/daemon/executor/shell_sandbox.rs` prints `2` or more: the open and the reaper (today `0`).
6. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
7. No test reached a real sbx: `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).
8. **Bounce 1 ([bug-02b-1](bugs/bug-02b-1.md)): the production reaper re-checks the live registry under the lifecycle lock.**
   - `grep -rqE "fn the_reaper_keeps_a_sandbox_whose_shell_registered_while_it_waited\b" src/ || echo missing` prints nothing. Today it prints `missing`.
   - The test lives in `shell_sandbox.rs`'s tests and drives the **production** `reap_shell_sandboxes` (a real `ShellRegistry`, the fake runner, its own `SandboxState`, `crate::test_home()` taken once). It holds `sandboxes.lifecycle`, adopts `de-shell-dddddddddddd` with `adopt_created`, then `tokio::join!`s the reaper with a future that yields once (`tokio::task::yield_now`), registers a shell naming that sandbox through `crate::shell::spawn_for_in_sandbox` with `spawn_in_process_host` (its host holds the per-id flock, so `host_is_alive` is true), and then drops the lifecycle guard. It `assert_eq!`s the returned list to `vec![]` and the recorded argv to an empty list.
   - `cargo test --lib the_reaper_keeps_a_sandbox_whose_shell_registered_while_it_waited 2>&1 | grep 'test result: ok. 1 passed'` prints one line.
   - Mutation, run once after you commit the fix: take the `with_shells` snapshot once before `reap_shell_sandboxes_in`, as `e66fd26d` does. The new test FAILS. Paste its `test result:` line, and restore with `git checkout -- src/daemon/executor/shell_sandbox.rs`.
   - Re-run criteria 1–7 once and paste their output.

## Out of scope

- Any AI tool, IPC, prompt or docs change. These are phase 03.
- Keeping a sandbox after its shell closes. That is phase 11's `keep`.

## Update Log
### Update — 2026-12-16 06:15 (started)

Work on phase 02b has begun: the status is flipped to `in-progress`, and the
edits follow the phase doc's edit order (pure liveness check first).

### Update — 2026-12-16 07:05 (progress)

All five edits are in: `shell_sandbox_in_use` and the reaper pair
(`reap_shell_sandboxes_in` / `reap_shell_sandboxes`) in `shell_sandbox.rs`,
the open's lifecycle-lock hold, `adopt_created` (with `mark_created` now
delegating to it) and the six named tests, the startup adoption loop, and the
60 s reaper call in `spawn_session_cleanup_task`. `tests/hygiene_allowlist.txt`
needed its `sbx_tests.rs` line raised (2236 → 2266) for the new sweep test.
Mutation checks ran once each: all three named tests FAILED under the
mutation and pass with the code restored.

### Update — 2026-12-16 07:20 (end-to-end verification)

Acceptance criteria, run once each from the repo root:

- AC1 (all six test fns exist): the loop printed nothing —
  `AC1: (no missing lines above)`.
- AC2: `grep -c "reap_shell_sandboxes" src/daemon/startup_tasks.rs` → `1`.
- AC3: `grep -c "adopt_created" src/daemon/startup.rs` → `1`.
- AC4: `grep -c "shell_sandbox_teardown" src/daemon/executor/shell_sandbox.rs`
  → `1`.
- AC5: `grep -c "lifecycle.lock()" src/daemon/executor/shell_sandbox.rs` → `2`
  (the open and the reaper; was `0`).
- AC6: `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0`
  (16 `test result: ok.` lines; 4521 lib tests passed, 0 failed).
- AC7: `sbx ls --json` printed `[]` immediately before and immediately after
  the full `cargo test` run — no test reached a real sbx.

Mutation checks (each run once, then the file restored and the test re-run
green):

- Mutation 1 (skip the `in_use` re-check in `reap_shell_sandboxes_in`):
  `test daemon::executor::shell_sandbox::tests::reap_tears_down_only_unused_shell_sandboxes ... FAILED`
  — `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4530 filtered out`.
- Mutation 2 (drop the lifecycle guard before the spawn):
  `test daemon::executor::shell_sandbox::tests::open_holds_the_lifecycle_lock_across_the_spawn ... FAILED`
  — `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4530 filtered out`.
- Mutation 3 (ignore `exited_unix` in `shell_sandbox_in_use`):
  `test daemon::executor::shell_sandbox::tests::a_shell_sandbox_is_in_use_only_with_a_live_unexited_shell ... FAILED`
  — `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4530 filtered out`.

Gate set: `cargo fmt --all -- --check` clean; `cargo build` finishes with no
warnings; `cargo clippy --all-targets --all-features -- -D warnings` reports
zero warnings/errors; full `cargo test` green (0 non-`ok.` result lines).

### Update — 2026-12-16 07:03 (complete, server-authored)

**Summary:** Phase 02b is implemented and committed (`e66fd26d`); the working tree is clean and the phase doc is left at `in-progress` with no hand-written completion entry.

- **Edit 1** — pure `shell_sandbox_in_use(records, name, alive)` in `shell_sandbox.rs`: true only when a record's sandbox matches, `exited_unix` is `None`, and the flock probe says the host is alive.
- **Edit 2** — `reap_shell_sandboxes_in` (candidates = sorted `de-shell-*` names in `created`; per candidate: take `lifecycle`, re-check `in_use`, `record_egress`, `forget_and_teardown`, one `shell_sandbox_teardown` event) plus the production `reap_shell_sandboxes`, which snapshots the registry via `with_shells`, releases the lock, and probes `host_is_alive(&lock_path(id))`.
- **Edit 3** — `open_sandbox_shell_with` takes `sandboxes.lifecycle` after its refusals and holds it across create-and-register / failure teardown.
- **Edit 4** — production `adopt_created` in `ghost_sandbox.rs` (`mark_created` now delegates to it); `startup.rs`'s `sandbox_enabled` block adopts every `de-shell-*` name in the post-adoption `live` list before the sweep is spawned.
- **Edit 5** — `spawn_session_cleanup_task` calls `reap_shell_sandboxes` on **every** 60 s iteration with `real_runner(which_sbx())`, matching how `run_hourly_cleanup_sweep` builds its runner.

All six named tests exist and pass; all three mutation checks were run once each and each made its named test FAIL (`reap_tears_down…`, `open_holds_the_lifecycle_lock…`, `a_shell_sandbox_is_in_use_only…`), then passed after restore. Acceptance criteria 1–5 verified by grep (AC5 = 2 `lifecycle.lock()` hits), AC6 `grep -vc 'ok\.'` = `0`, AC7 `sbx ls --json` = `[]` before and after the full test run. `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` (0 diagnostics) and the full `cargo test` all pass. Full evidence is in the phase doc's Update Log.

**Notes for review**

- The first `open_sandbox_shell_with` test asserted the lifecycle lock by wrapping the spawn closure; the assertion lives inside the spawn closure the production open invokes, so it pins the real call path, not a copy.
- `tests/hygiene_allowlist.txt`'s `sbx_tests.rs` line was raised 2236 → 2266 with a reason comment (the new sweep test); `test_files_fit_the_cap` passes.
- The startup adoption test (`startup_adopts_live_shell_sandboxes_as_created`) tests `adopt_created` directly plus the un-adopted negative case; the de-shell-*/de-chat-*/ghost filtering itself is the `is_shell_sandbox` predicate already covered by `sbx_names` tests, and the startup call site is a straight loop over that predicate (verified by AC3's grep).
- Adjacent observation, not fixed: `run_hourly_cleanup_sweep`'s chat-reaper block and the new shell-reaper call each build a runner from `which_sbx()`, so `which_sbx` is now called twice per 60 s tick — trivial cost, left as-is to keep the diff minimal.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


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
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.44s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-9a8ec87f6f1f8559)
kill: (3204265): No such process
kill: (-3204952): No such process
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
- `docs/dev/milestones/M50-live-sandboxes/phase-02b-shell-sandbox-lifecycle.md` — +50 -1
- `src/daemon/executor/chat_sandbox.rs` — +21 -0
- `src/daemon/executor/ghost_sandbox.rs` — +27 -1
- `src/daemon/executor/sbx_tests.rs` — +30 -0
- `src/daemon/executor/shell_sandbox.rs` — +215 -0
- `src/daemon/startup.rs` — +9 -0
- `src/daemon/startup_tasks.rs` — +11 -0
- `tests/hygiene_allowlist.txt` — +3 -2

**Commit:** e66fd26df33f5e0134474fc7b63fd768220c52f8

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-16 (bounce 1)

- **Gates (reviewer re-run, once each):** `cargo fmt --all -- --check` clean. `cargo build` 0 warnings. `cargo clippy --all-targets --all-features -- -D warnings` clean. `cargo test` gave 16 `test result: ok.` lines and 0 non-ok lines (4521 lib passed, 10 ignored).
- **Criteria 1–7:** all met. `sbx ls --json` printed `[]` before and after the reviewer's test run. `find ~/.daemoneye -newer <marker>`, excluding `var/log`, `var/run` and `var/index`, listed nothing.
- **Mutation evidence:** accepted from the Update Log. All three mutations show the named test `FAILED` with its `test result:` line.
- **Lock review:** `lifecycle` is taken only by `ensure_chat_sandbox`, the chat reaper, the shell reaper and the shell open. `ensure_sandbox`, `forget_and_teardown`, `record_egress`, `spawn_for_in_sandbox` and the startup-gate wait never take it, so the open cannot deadlock on itself. The open holds it across the gate wait in `ensure_sandbox`, as `ensure_chat_sandbox` already does.
- **Bounced on:** [bug-02b-1](bugs/bug-02b-1.md) (major). Criterion 8 is new and fails on `e66fd26d`.
- **Nits (no bounce):**
  - `tests/hygiene_allowlist.txt`: the `sbx_tests.rs` line was raised from 2236 to 2266 for the sweep test, with a reason. That is acceptable under the PE's rule. Putting the test in `src/shell/sbx_names.rs`'s test module (139 lines in all, no allowlist entry), which the closed file list allowed, would have avoided the raise.
  - `startup_adopts_live_shell_sandboxes_as_created` tests `adopt_created` only. The `is_shell_sandbox` filter in `startup.rs` (lines 250–254) is inline and untested. The spec made that test conditional on factoring the filter out.
  - `the_chat_reaper_never_reaps_a_shell_sandbox` uses `assert!(….is_empty())`. For an empty list that is a whole-value check, so it is acceptable.

### Review verdict — 2026-12-16

- **Verdict:** escalated. The executor built the phase, and its one bounce was taken over by the architect.
- **Bounces:** 1. [bug-02b-1](bugs/bug-02b-1.md) (major): the production reaper re-checked a registry snapshot taken before it waited on the lifecycle lock, so it could tear down the sandbox of a shell that had just opened.
- **Executor:** GLM-5.3-Flash built the phase in 163 turns. Claude Opus 5.5 (direct) wrote the bounce fix, `d2be93d5`.
- **Scope deviations:** `tests/hygiene_allowlist.txt` raised `sbx_tests.rs` from 2236 to 2266, with a reason, for the sweep test. This is accepted. `sbx_names.rs`'s test module would have avoided it.
- **Calibration:**
  - The spec's named tests all drove `reap_shell_sandboxes_in` with a hand-made `in_use`, so nothing exercised the production closure's snapshot timing.
  - When a spec moves a check under a lock, name a test that drives the **production** function across the lock wait (`tokio::join!` with the lock held).
- **Takeover evidence:**
  - fmt and clippy `-D warnings` are clean.
  - `cargo test` gave 16 `test result:` lines, all `ok.`, with lib at `4522 passed; 0 failed; 10 ignored`.
  - `sbx ls --json` printed `[]` before and after the run.
  - `the_reaper_keeps_a_sandbox_whose_shell_registered_while_it_waited` printed `test result: ok. 1 passed`.
  - Mutation: hoisting the snapshot out of the closure makes the test FAIL with `left: [ReapedShellSandbox { name: "de-shell-dddddddddddd", teardown: Removed }]` and `test result: FAILED. 0 passed; 1 failed`. It was restored and passes again.
