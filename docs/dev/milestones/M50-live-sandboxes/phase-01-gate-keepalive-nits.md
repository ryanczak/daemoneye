# Phase 01 — gate-keepalive-nits: the startup gate's wait runs under the turn's keepalive (#35), and the M49 nits (#36)

**Milestone:** M50 — Live sandboxes
**Status:** todo
**Drafted:** 2026-12-15
**Depends on:** none (M49 closed as 2.21.0)
**Estimated diff:** about +200 lines: one wait moved and wrapped, one call wrapped, one message helper, six small wording and code nits, five tests
**Tags:** language=rust, kind=bugfix, size=m

## Status history

- 2026-12-15 — drafted (todo).

## Why

**#35.** Since 2.21.0, a sandbox creator that arrives before the startup sweep has finished waits up to 120 s (`STARTUP_SWEEP_WAIT`) for the gate and then refuses with `sandbox unavailable:`. The chat client gives up after 90 s of silence before a turn's first content. That wait sends no keepalive, so the user can see a dropped turn instead of the refusal. Every phase of M50 opens sandboxes, so it inherits whatever this path does. Fix it first.

**#36.** These are small wording and code nits carried from the M49 reviews. None changes behaviour except the wording of one doctor row and one refusal.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts below first. Widen your reading only if a fact proves wrong, and log why in the Update Log. **Make your first edit by turn 10.** It is edit 1 below.

## Facts (checked at drafting against `adbd8d22`)

1. **The trial's gate wait** is in `src/daemon/executor/route.rs`, in the `CallKind::TrialSandbox` arm. It calls `sandboxes.wait_for_startup_sweep(ghost_sandbox::STARTUP_SWEEP_WAIT)` *before* `dispatch_fit::trial_sandbox`, so a ghost, a call with no session, or a disabled sandbox waits up to 120 s before its instant refusal, and under no keepalive.
2. **`trial_sandbox`** (`src/daemon/executor/dispatch_fit.rs`) refuses in this order: ghost, no session, `!env.cfg.enabled`, then the target parse and the rest. `TrialEnv` does not carry the `SandboxState` today. Add it.
3. **The chat `wait: false` path.** `start_approved` in `src/daemon/executor/dispatch_background.rs` calls `bg_shell::start_background_sandboxed`, which reaches `ensure_chat_sandbox` → `ghost_sandbox::ensure_sandbox`. `ensure_sandbox` waits on the gate *before* the preflight, so no `sbx` runs while the gate is closed. Then it does the create, which can pull an image for minutes. None of it runs under a keepalive.
4. **The keepalive helper** is `client::with_keepalive_client(client, fut)` (`src/daemon/executor/client.rs`). It sends `Response::KeepAlive` every `KEEPALIVE_PERIOD_SECS` (15 s), and propagates a failed send as `Err`. Its own test (`with_keepalive_client_ticks_and_returns_the_output`) shows how to capture frames and count keepalives under `#[tokio::test(start_paused = true)]`.
5. **The gate.** A fresh `SandboxState` starts with the gate open. `close_startup_gate()` closes it (see `the_startup_gate_is_open_by_default` and its neighbours in `ghost_sandbox.rs`). A test closes the gate on **its own** `SandboxState`, never on the shared `test_sandboxes()`, or it stalls every parallel sandbox test.
6. **Config in tests.** `crate::config::current()` falls back to loading `config.toml` under the test HOME. `dispatch_fit.rs`'s tests write `[sandbox]\nenabled = true\n` into one (look for that string). Reuse that pattern. `test_home_guard` is **non-reentrant**, so take it once per test. A test must never write the real `~/.daemoneye`.
7. **The #36 sites:**
   - The "does not understand … so it was left alone" message is written out twice in `src/config/fit_apply.rs`, once in `merge_bindings` and once in `bound_services`.
   - doctor's secrets row (`src/cli/doctor_secrets.rs`) shows `bound_services`' error verbatim, so it says "so it was left alone", though doctor never writes the file.
   - `src/daemon/executor/dispatch_skills.rs` binds `let ghost = ghost_config_for(session_id, sessions);` and then calls `ghost_config_for(session_id, sessions)` again for `StagePlan.ghost`.
   - `src/daemon/workspace_check.rs`'s test `a_host_profile_is_not_a_dangling_reference` writes a `[hosts.db01]` that nothing uses, and has a second runbook, `names-agent`, that the test does not need.
   - `assets/prompts/sre.toml` has one line, starting `host, outside every sandbox). A note that no binding authorizes a service is expected: \`, that runs past the wrap width of its paragraph.
   - `apply_sandbox_fit`'s refusal (`src/daemon/executor/dispatch_fit_apply.rs`, "has not passed a trial in this session (fit: works)") names only `fit: works`.
   - `fit_works`'s doc comment (`src/daemon/executor/sbx_trial.rs`) says a `works once bound` draft "is not applied by `fit_works` checks". That reads as if such a draft is never applied. It is applied, through the verdict.
8. **Hygiene.** `route` in `route.rs` is on `tests/hygiene_allowlist.txt` at 200 lines. This phase shrinks it, which is allowed. Its count may not grow. `dispatch_fit.rs` (1019 lines in total) and `dispatch_background.rs` have production headroom under 800. A cap breach takes an allowlist line with its reason.
9. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside `mod tests`.

## Closed file list

- `src/daemon/executor/route.rs`
- `src/daemon/executor/dispatch_fit.rs`
- `src/daemon/executor/dispatch_background.rs`
- `src/config/fit_apply.rs`
- `src/cli/doctor_secrets.rs`
- `src/daemon/executor/dispatch_skills.rs`
- `src/daemon/workspace_check.rs`
- `assets/prompts/sre.toml`
- `src/daemon/executor/dispatch_fit_apply.rs`
- `src/daemon/executor/sbx_trial.rs`
- this phase doc, and the M50 README row

## Edit order

1. **`dispatch_fit.rs`.**
   - Add the `SandboxState` to `TrialEnv`.
   - In `trial_sandbox`, right after the `!env.cfg.enabled` refusal, wait for the startup sweep under `with_keepalive_client(client, …)`. A gate that runs out returns `Ok(ToolCallOutcome::Result(format!("Error: {reason}")))`, as `route.rs` does today. A `with_keepalive_client` error propagates.
2. **`route.rs`.** Drop the wait from the `TrialSandbox` arm, and pass `sandboxes` into `TrialEnv`.
3. **`dispatch_background.rs`.** In `start_approved`, run the `start_background_sandboxed` call under `with_keepalive_client(client, …)`. Keep the plain `start_background` branch as it is. A keepalive error propagates.
4. **`fit_apply.rs`.**
   - One private helper builds the "holds what DaemonEye does not understand: {e}" sentence.
   - `merge_bindings` uses it and keeps ", so it was left alone", because the apply really does leave the file alone.
   - `bound_services` uses it without "left alone".
   - Keep the existing `merge_bindings` "left alone" tests passing.
5. **`doctor_secrets.rs`.** The secrets row's binding-file problem no longer contains "left alone". Update the test input that carries it (it contains `so it was left alone: unknown`) to the new wording.
6. **The remaining #36 nits** (Fact 7):
   - `dispatch_skills.rs`: reuse `ghost` (clone it if the borrow needs it).
   - `workspace_check.rs`: drop the unused `[hosts.db01]` and the `names-agent` runbook from `a_host_profile_is_not_a_dangling_reference`. The test must still pass.
   - `sre.toml`: rewrap that paragraph so that no line is longer than the paragraph's longest line before the phase-10b edit. The text must stay word-for-word the same.
   - `dispatch_fit_apply.rs`: the refusal names both verdicts, `fit: works` and `fit: works once bound (<service>)`.
   - `sbx_trial.rs`: `fit_works`'s doc comment says it is true only for a full `fit: works`, and that a `works once bound` draft is applied through its verdict.

## Tests (named; none exists today)

- `a_trial_waiting_on_the_gate_sends_keepalives` (`dispatch_fit.rs`, `start_paused = true`):
  - the test's own `SandboxState` has its gate closed;
  - sandbox enabled, a session, not a ghost;
  - the result is an `Error:` containing `startup sandbox sweep`;
  - the captured frames hold at least one `KeepAlive`.
- `a_ghost_trial_does_not_wait_for_the_gate` (`dispatch_fit.rs`, `start_paused = true`):
  - gate closed, `is_ghost: true`;
  - the ghost refusal comes back;
  - no `KeepAlive` was sent;
  - `tokio::time::Instant::now()` advanced less than 1 s across the call.
- `a_disabled_sandbox_trial_does_not_wait_for_the_gate` (`dispatch_fit.rs`): the same as the ghost test, but with `enabled = false` and the disabled refusal.
- `a_background_start_waiting_on_the_gate_sends_keepalives` (`dispatch_background.rs`, `start_paused = true`):
  - sandbox enabled, the test's own `SandboxState` with its gate closed;
  - `start_approved` sends at least one `KeepAlive`, then the start-error reply, whose text contains `startup sandbox sweep`;
  - no `sbx` process is started. The gate wait comes before the preflight (Fact 3), and the test proves it by never reaching a runner.
- `bound_services_error_does_not_say_left_alone` (`fit_apply.rs`): `bound_services("other: 1\n")` is `Err`, contains `does not understand`, and does not contain `left alone`.

## Mutation checks (run each once; restore with `git checkout -- <file>`; each named test must FAIL)

1. Remove the `with_keepalive_client` wrapper around the trial's gate wait, and await the wait bare. → `a_trial_waiting_on_the_gate_sends_keepalives` fails.
2. Move the trial's gate wait above the ghost refusal. → `a_ghost_trial_does_not_wait_for_the_gate` fails.
3. Remove the `with_keepalive_client` wrapper in `start_approved`. → `a_background_start_waiting_on_the_gate_sends_keepalives` fails.

## Spec

1. **Break down.** Read the Facts, and make edit 1 by turn 10. Seed your tasks from the edit order.
2. **Implement.** Make edits 1–6 in order, with the five named tests.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass: `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, each mutation's `test result:` line, and the gates' `test result:` summary lines. Pin only the `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in a_trial_waiting_on_the_gate_sends_keepalives a_ghost_trial_does_not_wait_for_the_gate a_disabled_sandbox_trial_does_not_wait_for_the_gate a_background_start_waiting_on_the_gate_sends_keepalives bound_services_error_does_not_say_left_alone; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done` prints nothing.
2. `grep -c wait_for_startup_sweep src/daemon/executor/route.rs` prints `0`.
3. `grep -c "left alone" src/cli/doctor_secrets.rs` prints `0`.
4. `grep -c "ghost_config_for(session_id, sessions)" src/daemon/executor/dispatch_skills.rs` prints `2` (today `3`: the policy helper, the `let ghost` and the duplicate).
5. `grep -c "db01" src/daemon/workspace_check.rs` prints a number one lower than before the phase. Record both numbers.
6. `grep -c "works once bound" src/daemon/executor/dispatch_fit_apply.rs` prints `4` or more (today `3`). Keep the words `works once bound` on one source line of the refusal.
7. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
8. The real home is untouched. Before the phase, run `touch /tmp/claude-m50-p01-marker`. After the full test run, `find ~/.daemoneye/etc -newer /tmp/claude-m50-p01-marker` prints nothing (preservation).

## Out of scope

- Any other keepalive gap. Only the two paths in Facts 1 and 3 change.
- The sandbox shell work, which starts in phase 02.

## Update Log
