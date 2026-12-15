# Phase 10c — startup-sweep-race: no sandbox is made until the startup sweep has run

**Milestone:** M49 — Sandbox fitting
**Status:** in-progress
**Drafted:** 2026-12-14
**Depends on:** phase 04 (the workspace sweep); M45 (the startup sweep, the secret-scope sweep, the cloud sweep)
**Estimated diff:** about +220 lines: a gate on `SandboxState`, one wait in `ensure_sandbox` and one in the trial route arm, the sweep task moved into a function that opens the gate, five tests
**Tags:** language=rust, kind=concurrency, size=s

## Status history

- 2026-12-14 — drafted (todo).

## Why

The PE ruled on 2026-12-14: **fix the startup sweep race** (M49 README § Decisions).

At startup, `adopt_shells_and_sandboxes` (`src/daemon/startup.rs:217`) snapshots `live`, the sandboxes the adopted shells use, at line 240. It then spawns one task that does the following while the daemon is already serving (line 244–319):
- preflight;
- `sweep_daemon_sandboxes`: `sbx ls`, then tear down every `de-*` sandbox not in `live`, then remove every `de-*` secret scope whose sandbox is neither listed nor in `live`;
- `sweep_orphaned_workspaces`: remove every `de-*` scratch workspace not in `live`;
- `startup_cloud_sweep`: tear down every ledger name not in `live`.

A ghost, a chat `wait: false`, a scheduled script or a fit trial that starts inside that window makes state the snapshot never saw: a secret scope, a workspace directory, a sandbox, or a cloud ledger name. The sweep can then remove it from under the run.

**The fix is a gate.** Startup closes it before spawning the sweep task, and the task opens it on every path when it ends. Every path that makes sandbox state waits for the gate before its first `sbx` call. The wait is bounded, and a wait that runs out refuses with a `sandbox unavailable:` reason. That keeps the sandbox failing closed, and nothing runs on the host. A daemon whose sandbox is off at start spawns no sweep and never closes the gate. A fresh `SandboxState` (every test's) starts open.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts below first. Widen your reading only if a fact proves wrong, and log why in the Update Log. **Make your first edit by turn 10.** It is edit 1 below.

## Facts (checked at drafting against c7aef8cf, the preservation base)

1. **`SandboxState`** is at `src/daemon/executor/ghost_sandbox.rs:18–41`, with `#[derive(Default)]`. Its fields are all `Default` (std `Mutex`es, a `tokio::sync::Mutex<()>` named `lifecycle`). Add fields that are `Default` too, so no struct literal breaks. `tokio::sync::Notify` and `std::sync::atomic::AtomicBool` both are.
2. **`ensure_sandbox`** (`ghost_sandbox.rs:119`, `pub async fn ensure_sandbox(sandboxes, run, cfg, kind, id, profile) -> Result<String, String>`) is the one create path for ghost, chat and scheduled-script sandboxes:
   - `ensure_ghost_sandbox` calls it (line ~258);
   - `chat_sandbox::ensure_chat_sandbox` calls it at `chat_sandbox.rs:50`, holding `sandboxes.lifecycle`;
   - `scheduled.rs:715` calls it.

   Its first `sbx` call is the preflight, after the `created` fast path (line 162). Put the wait **after** the fast path and **before** the preflight. A sandbox this daemon already made needs no wait.
3. **The trial route arm** is `src/daemon/executor/route.rs:131` (`CallKind::TrialSandbox`). It has `sandboxes: &SandboxState` in scope and calls `dispatch_fit::trial_sandbox`. A trial makes a `de-fit-*` sandbox through `sbx_trial::run_trial`, not `ensure_sandbox`, so it needs its own wait. Put it in the arm, before `trial_sandbox`. When the wait runs out, the arm's result is `Error: ` followed by the reason, and no trial runs.
4. **The startup wiring** (`src/daemon/startup.rs`):
   - `run_daemon_after_lock` calls `adopt_shells_and_sandboxes(startup_config.sandbox.enabled)` at line ~527;
   - it builds the `SandboxState` in the `DaemonState::new(…)` call at line ~552–565, as `std::sync::Arc::new(…::SandboxState::default())`.

   Build that `Arc<SandboxState>` **before** `adopt_shells_and_sandboxes`, pass a clone to it, and pass the same `Arc` to `DaemonState::new`.
5. **The sweep task's body** is `startup.rs:244–319`, inside `tokio::spawn(async move { … })`. Move the body into `pub(crate) async fn startup_sandbox_sweep(runner: crate::shell::SbxRunner, live: Vec<String>, sandboxes: std::sync::Arc<SandboxState>)`. It runs today's steps unchanged, and its **last statement** opens the gate. Then `adopt_shells_and_sandboxes`:
   1. closes the gate;
   2. spawns `startup_sandbox_sweep(real_runner(program), live, sandboxes)`.

   "Every path" means:
   - the failed-preflight path, where the sweep is skipped;
   - the failed-listing path;
   - the failed-cloud-preflight path.

   Each must reach the final open. Write no early `return` before it.
6. **The test seam.** `ghost_sandbox::test_support` (`#[cfg(test)]`, line 464) has:
   - `fake() -> (SbxRunner, calls, canned)`, whose drained queue answers exit 0 with empty output;
   - `push_ready(&canned)`;
   - `ok_run`;
   - `run(code, stdout, stderr)`.

   The waiting-test pattern is `chat_sandbox.rs:571`, `ensure_chat_sandbox_waits_for_the_lifecycle_lock`: spawn the call, sleep 50 ms, assert `!task.is_finished()`, release, then await. Use a **fresh** `SandboxState::default()` in every gate test, never `test_sandboxes()`. The shared one must stay open for every other test.
7. **The `Notify` wait pattern** has no lost wakeup:

   ```rust
   let notified = self.startup_gate.notified();
   tokio::pin!(notified);
   notified.as_mut().enable();
   ```

   Check the flag only after that, then `tokio::time::timeout(remaining, notified).await`. Open is `closed.store(false, SeqCst)` followed by `notify_waiters()`.
8. **Hygiene.** None of `ghost_sandbox.rs`, `startup.rs` or `route.rs` is near its production cap.
   - `route.rs`'s `route` fn is on the allowlist at its current count (`fn src/daemon/executor/route.rs route …`). The trial arm's wait adds lines to `route`, so raise that count, with the reason `M49 phase-10c — the trial arm waits for the startup sweep`.
   - Any other cap breach takes an allowlist line with its reason.
9. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write, and it deletes imports that only tests use. Import test-only items inside `mod tests`.

## Closed file list

- `src/daemon/executor/ghost_sandbox.rs`
- `src/daemon/startup.rs`
- `src/daemon/executor/route.rs`
- `tests/hygiene_allowlist.txt` (only if a cap moves, with its reason)
- `CLAUDE.md` (the Sandbox section's **Startup** bullet, one sentence)
- this phase doc, and the M49 README row

## Edit order

1. `ghost_sandbox.rs`: add two `SandboxState` fields, `startup_gate_closed: std::sync::atomic::AtomicBool` and `startup_gate: tokio::sync::Notify`, with these methods:
   - `pub fn close_startup_gate(&self)`;
   - `pub fn open_startup_gate(&self)`;
   - `pub async fn wait_for_startup_sweep(&self, limit: std::time::Duration) -> Result<(), String>`. It returns `Ok` at once when the gate is open. When the limit runs out it returns `Err("sandbox unavailable: the startup sandbox sweep has not finished; try again shortly")`.

   Add `pub const STARTUP_SWEEP_WAIT: std::time::Duration = std::time::Duration::from_secs(120);`.
2. `ghost_sandbox.rs` `ensure_sandbox`: after the `created` fast path, do `sandboxes.wait_for_startup_sweep(STARTUP_SWEEP_WAIT).await?;`.
3. `route.rs` trial arm: the same wait before `trial_sandbox`. On `Err(reason)`, return `ToolCallOutcome::Result(format!("Error: {reason}"))`, sending the arm's usual result frame if the other refusals in it do. Follow the arm's existing shape.
4. `startup.rs`: build the `Arc<SandboxState>` early (Fact 4), add `startup_sandbox_sweep` (Fact 5), and have `adopt_shells_and_sandboxes` take the `Arc`, close the gate and spawn the sweep only when the sandbox is enabled.
5. `CLAUDE.md`: on the **Startup** bullet of the Sandbox section, add one sentence: no sandbox, secret scope or trial is made until the startup sweep has run. A creator waits up to 120 s for it, then refuses.

## Tests (named; none exists today)

- `the_startup_gate_is_open_by_default` (`ghost_sandbox.rs`): a fresh `SandboxState::default()`, `wait_for_startup_sweep(Duration::from_millis(1))` is `Ok`.
- `a_create_waits_for_the_startup_sweep` (`ghost_sandbox.rs`). With a fresh state, `close_startup_gate()`. Then:
  - spawn `ensure_sandbox(&state, …, SandboxKind::Ghost, "t-gate", None)` with a `fake()` runner, after `push_ready` and one `ok_run("")` for the create;
  - sleep 50 ms;
  - assert the task is not finished and the fake recorded **no** call;
  - `open_startup_gate()`, then await;
  - `Ok`, and the calls now include a `create`.
- `a_create_refuses_when_the_sweep_never_finishes` (`ghost_sandbox.rs`): a fresh, closed state; `wait_for_startup_sweep(Duration::from_millis(30))` is `Err` containing `sandbox unavailable` and `startup sandbox sweep`. The fake records no call.
- `a_known_sandbox_needs_no_wait` (`ghost_sandbox.rs`): a fresh, closed state whose `created` holds the name. `ensure_sandbox` returns `Ok(name)` at once, within a 1 s `tokio::time::timeout`, and makes no call.
- `the_startup_sweep_opens_the_gate_on_every_path` (`startup.rs`):
  - for a failed preflight, a fake whose first answer is `run(Some(1), "", "boom")`: close the gate, `startup_sandbox_sweep(runner, vec![], state.clone()).await`, then the gate is open;
  - for a good preflight with `push_ready` and an empty listing: the gate is open after the await too.

  Run this under `crate::test_home()`, because the sweep reads `workspace_root()` and the cloud ledger under HOME. **It must make no real `sbx` call:** use the fake runner only.

## Mutation checks (run each once; restore with `git checkout -- <file>`; each named test must FAIL)

1. In `ensure_sandbox`, delete the `wait_for_startup_sweep` line → `a_create_waits_for_the_startup_sweep` fails.
2. In `startup_sandbox_sweep`, put the open only inside the good-preflight branch → `the_startup_sweep_opens_the_gate_on_every_path` fails.
3. In `ensure_sandbox`, move the wait above the `created` fast path → `a_known_sandbox_needs_no_wait` fails.

## Spec

1. **Break down** — Read the Facts and make edit 1 by turn 10. Seed your tasks from the edit order.
2. **Implement** — Edits 1–5 in order, with the five named tests. **A test that hangs is a bug, not a slow test:** a gate never opened blocks forever. Bound each await with `tokio::time::timeout`.
3. **DoD** — `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass (`cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`). Run the three mutation checks, each once.
4. **Evidence** — Paste into the Update Log: each acceptance criterion's output, each mutation's `test result:` line, and the gates' `test result:` summary lines. Pin only the `test result:` lines.

## Acceptance criteria (each fails today; run each from `bash -c '…'`, once)

1. `for t in the_startup_gate_is_open_by_default a_create_waits_for_the_startup_sweep a_create_refuses_when_the_sweep_never_finishes a_known_sandbox_needs_no_wait the_startup_sweep_opens_the_gate_on_every_path; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done` prints nothing.
2. `grep -c 'wait_for_startup_sweep' src/daemon/executor/ghost_sandbox.rs src/daemon/executor/route.rs` shows at least 2 for `ghost_sandbox.rs` (the definition and the call) and 1 for `route.rs`.
3. `grep -c 'close_startup_gate\|open_startup_gate' src/daemon/startup.rs` prints `2` or more.
4. `cargo test --lib startup 2>&1 | grep 'test result'` shows `0 failed`.
5. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Update Log

### Update — 2026-12-15 00:34

Work has begun on the startup-sweep gate: `SandboxState` gains the gate
fields and the wait, `ensure_sandbox` and the trial route arm wait before
their first `sbx` call, and the sweep task moves into
`startup_sandbox_sweep`, which opens the gate on every path.

### Update — 2026-12-15 00:34 (end-to-end verification)

**Implementation.** `SandboxState` gained `startup_gate_closed: AtomicBool`
and `startup_gate: Notify` (both `Default`), with `close_startup_gate`,
`open_startup_gate` (store false + `notify_waiters`) and
`wait_for_startup_sweep` (registers `notified` + `enable()` before the flag
check, then a bounded `timeout`; `Err("sandbox unavailable: the startup
sandbox sweep has not finished; try again shortly")` past the limit).
`pub const STARTUP_SWEEP_WAIT: Duration = 120 s`. `ensure_sandbox` waits
after the `created` fast path and before the preflight. The route arm for
`CallKind::TrialSandbox` waits the same way before `trial_sandbox` and
returns `Error: {reason}` on refusal. `startup.rs` builds the
`Arc<SandboxState>` before `adopt_shells_and_sandboxes` (which takes it,
closes the gate, and spawns `startup_sandbox_sweep(real_runner, live,
sandboxes)` only when the sandbox is enabled); the same `Arc` goes to
`DaemonState::new`. The sweep body moved verbatim into
`pub(crate) async fn startup_sandbox_sweep`, whose last statement is the
open — no early return on any path. CLAUDE.md's Sandbox **Startup** bullet
gained the one-sentence gate rule. The hygiene allowlist `route` entry
moved 194 → 200 (M49 phase-10c reason recorded inline).

**Mutation checks** (each run once, then restored):
- wait line deleted in `ensure_sandbox` →
  `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4490 filtered out` (`a_create_waits_for_the_startup_sweep` fails).
- open moved inside the good-preflight branch only →
  `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4490 filtered out` (`the_startup_sweep_opens_the_gate_on_every_path` fails).
- wait moved above the `created` fast path →
  `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4490 filtered out` (`a_known_sandbox_needs_no_wait` fails —
  the mutated run reported
  `test result: ok. 1 passed …` for the *other* gate test, and the known
  name test elapsed past the 1 s bound, which is the failure the
  mutation predicts).

**Acceptance criteria** (each run once from `bash -c`):
1. `for t in …5 names…; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done`
   → no output (all five exist).
2. `grep -c 'wait_for_startup_sweep' src/daemon/executor/ghost_sandbox.rs
   src/daemon/executor/route.rs` → `5` and `1` (≥ 2 and ≥ 1).
3. `grep -c 'close_startup_gate\|open_startup_gate' src/daemon/startup.rs`
   → `4` (≥ 2).
4. `cargo test --lib startup 2>&1 | grep 'test result'` →
   `test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 4475 filtered out; finished in 0.11s`.
5. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0`.

**Gates:**
- `cargo fmt --all -- --check` → clean.
- `cargo build` → zero warnings.
- `cargo clippy --all-targets --all-features -- -D warnings` → clean.
- `cargo test` → every `test result:` line `ok.`, none failing
  (`grep -vc 'ok\.'` = 0).
- Five gate tests together:
  `test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 4486 filtered out; finished in 0.11s`.

**Positive control.** `the_startup_sweep_opens_the_gate_on_every_path`
asserts the gate was closed before the sweep (`close_startup_gate`) and
that the preflight actually ran through the fake runner
(`calls` non-empty), so an open-after result cannot come from a sweep that
never ran; and each named gate test fails under its mutation check.
