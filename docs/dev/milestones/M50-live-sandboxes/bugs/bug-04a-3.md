# Bug 3 on phase-04a: the engine's tests sit under `sbx_lifecycle` and two assertions are partial

**Severity:** minor
**Status:** fixed (cae6299c, architect takeover)
**Filed:** 2026-12-16

## What's wrong

1. **Placement.** `src/daemon/executor/sbx_lifecycle.rs` lines 810–812 declare the engine's tests:

   ```rust
   #[cfg(test)]
   #[path = "sandbox_run_tests.rs"]
   mod run_tests;
   ```

   The engine is `shell_sandbox::run` (`src/daemon/executor/sandbox_run.rs`), so a reader looking for its tests finds them under the wrong module. The Update Log says the engine's imports route through `sbx_lifecycle`, but they do not. The tests import `ghost_sandbox::test_support`, `sbx`, `sbx_lifecycle::Teardown` and `shell_sandbox`, none of which needs this parent.
2. **The cloud refusal is a substring check.** `src/daemon/executor/ghost_sandbox_cloud_tests.rs:469` asserts `got.contains("and sandbox runs are local")`. The phase doc's test list asks for "the exact sentence", and Fact 9 asks for whole values. Phase 02a's bug-02a-2 slipped through on exactly this kind of substring check.
3. **The timeout test half-checks its tail, and records each call twice.** In `run_in_sandbox_times_out_and_still_tears_down` (`src/daemon/executor/sandbox_run_tests.rs`, from line 113), the combined runner pushes every non-exec argv into `calls`, then calls the fake, and the fake records it again. So `calls` holds each preflight, create, policy-log and rm argv twice. The test then checks only that the last entry is the rm. The phase doc asks that "the recorded argv ends with the policy log and the rm". With the duplicates, the last two entries are both the rm, so the policy log is never checked.

## What should happen

- The engine's tests are declared under the engine's own module (`sandbox_run.rs`, or `shell_sandbox.rs` next to `mod run`), not under `sbx_lifecycle.rs`.
- The cloud test `assert_eq!`s the whole refusal: ``sandbox unavailable: profile "cloudy" is a cloud profile (it has a `cloud = { … }` table), and sandbox runs are local``.
- The timeout test records each sbx call exactly once. It asserts that the recorded argv's last two entries equal `[sbx::policy_log_args(name), sbx::rm_args(&[name])]`, and that an exec of `name` was recorded.

## Definition of done

- [ ] `grep -c "sandbox_run_tests.rs" src/daemon/executor/sbx_lifecycle.rs` prints `0`. Today it prints `1`.
- [ ] `grep -c 'got.contains("and sandbox runs are local")' src/daemon/executor/ghost_sandbox_cloud_tests.rs` prints `0`. Today it prints `1`.
- [ ] `awk '/fn run_in_sandbox_times_out_and_still_tears_down/,/^}/' src/daemon/executor/sandbox_run_tests.rs | grep -c policy_log_args` prints `1` or more. Today it prints `0`.
- [ ] Every test the phase named still exists and passes (criterion 1), and `cargo test` passes with the four gates.
