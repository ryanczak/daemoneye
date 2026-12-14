# Bug 3 on phase-07a: the full-trial test does not pin the startup-log read's argv

**Severity:** minor
**Status:** fixed (architect takeover, 2026-12-14, b4fac77e)
**Filed:** 2026-12-14

## What's wrong

The phase doc requires `a_trial_creates_stages_runs_reports_and_tears_down` to assert the
recorded argv in order, including `exec … cat /var/log/sbx-kit-startup.log`. The test
(`src/daemon/executor/sbx_trial.rs:391`) asserts only each argv's first word
(`"kit", "version", "daemon", "ls", "create", "cp", "exec", "exec", "policy", "rm"`). It
checks the script exec's `bash -c /de/scripts/trial.sh`, but it never looks at the second
exec's arguments.

The reviewer changed the path in `run_after_create`:
```
-        &["cat", "/var/log/sbx-kit-startup.log"],
+        &["cat", "/var/log/WRONG.log"],
```
and ran `cargo test --lib sbx_trial`:
```
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 4411 filtered out; finished in 0.04s
```
The FIFO fake answers the wrong path with the canned `hook done\n`, so `startup_log` still
matches.

## What should happen

Phase doc § *The tests*: the verbs in the recorded argv, in order, include
`exec … cat /var/log/sbx-kit-startup.log`. A read of the wrong file must fail the test.
The live trial at review showed that the real file is `/var/log/sbx-kit-startup.log` and
that it holds the kit startup hooks' output.

## Root cause

The verb assertion compares `argv[0]` only. The test never inspects the second `exec` argv.

## Definition of done

- [x] With `"/var/log/sbx-kit-startup.log"` in `sbx_trial.rs`'s production half changed to
      any other path, `cargo test --lib a_trial_creates_stages_runs_reports_and_tears_down`
      fails. Today it passes.
- [x] Unmutated, `cargo test --lib sbx_trial` passes.
