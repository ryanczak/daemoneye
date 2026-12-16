# Bug 1 on phase-04a: a run whose exec returns no exit code is reported as timed out

**Severity:** major
**Status:** fixed (cae6299c, architect takeover)
**Filed:** 2026-12-16

## What's wrong

`src/daemon/executor/sandbox_run.rs`, `run_in_sandbox`, the `Ok` arm of the exec match, line 163:

```rust
        Ok(executed) => {
            report.exit_code = executed.code;
            report.timed_out = executed.code.is_none();
```

The runner answers `code: None` for several things that are not the engine's timeout. `run_command` in `src/shell/sbx_backend.rs` returns it for a spawn error, a wait error, and an `sbx exec` killed by a signal (`output.status.code()` is `None`). Each of those now sets `timed_out`, and `render` prints `result: timed out after <timeout_secs> s`, which names the caller's timeout. So a run that died after 2 s of a 60 s budget is reported as `timed out after 60 s`. No test drives a `None` code through the `Ok` arm, so the suite is green.

## What should happen

The phase doc, Edit order step 3, **Exec**: "Elapsed → `timed_out: true`, `exit_code: None`. Otherwise copy `code` …". Only the engine's own `tokio::time::timeout` elapsing makes a run `timed_out`. A run whose exec returns with no code keeps `timed_out: false` and `exit_code: None`. Its stderr, which says why, is kept, masked, as on any other path. Its result line must not claim a timeout.

## Root cause

The `Ok` arm derives `timed_out` from the runner's code instead of leaving it to the `Err(_elapsed)` arm, as the spec does.

## Definition of done

- [ ] A test named `a_run_with_no_exit_code_is_not_a_timeout` exists. It drives `run_in_sandbox` with the fake runner (ready preflight, ok create, an exec answering `run(None, "", "running sbx: killed\n")`) and asserts `timed_out == false`, `exit_code == None`, `teardown == Some(Teardown::Removed)`, and that `render()` contains no `timed out`. Today `grep -rqE "fn a_run_with_no_exit_code_is_not_a_timeout\b" src/ || echo missing` prints `missing`.
- [ ] `grep -c "timed_out = executed.code.is_none()" src/daemon/executor/sandbox_run.rs` prints `0`. Today it prints `1`.
- [ ] Mutation, run once after the fix: put back `report.timed_out = executed.code.is_none();` in the `Ok` arm. The new test FAILS. Paste its `test result:` line, then restore.
- [ ] `cargo test` passes, and so do the four gates.
