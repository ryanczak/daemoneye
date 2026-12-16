# Phase 02b — shell-sandbox-lifecycle: a sandbox shell's sandbox lives exactly as long as its shell

**Milestone:** M50 — Live sandboxes
**Status:** in-progress
**Drafted:** 2026-12-16
**Depends on:** phase 02a (`open_sandbox_shell`, `de-shell-*` names)
**Estimated diff:** about +300 lines: one reaper with an injected liveness probe, the open holding the lifecycle lock, one startup adoption helper, two call sites, six tests
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-16 — drafted (todo).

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
