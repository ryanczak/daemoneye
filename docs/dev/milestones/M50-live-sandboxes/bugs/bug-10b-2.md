# Bug 2 on phase-10b: a second `run_sandbox_runs_as_the_profiles_user` in dispatch_open_shell.rs passes when run_sandbox ignores the profile

**Severity:** minor
**Status:** fixed (24755d9e, architect takeover)
**Filed:** 2026-12-17

## What's wrong

The spec names one test 8, `run_sandbox_runs_as_the_profiles_user`. Two tests now carry that name:

- `src/daemon/executor/sandbox_run_tests.rs:118`. Its profile `runp` has `user = "root"` and `workdir = "/srv"`, and it is a real test.
- `src/daemon/executor/dispatch_open_shell.rs:1451`, added to `run_tool_tests` (the +62 test lines in that file). It runs `profile: "default"` against `sandbox_profiled_config()`, and the `config.toml` it runs under (`enable_sandbox_config`) holds only `[sandbox] enabled = true`. Neither has a profile with a `user` or `workdir`. Its expected argv, `command_exec_args(&name, …, &ExecOpts::for_profile_name(&cfg, Some("default")))` (`:1497-1501`), is therefore the same as `exec_args`, so the test cannot detect the change it is named for.

This was measured at review with mutation 3 (`run_in_sandbox` back on `sbx::exec_args`) and `cargo test --lib run_sandbox_runs_as_the_profiles_user`:

```
test daemon::executor::shell_sandbox::run::tests::run_sandbox_runs_as_the_profiles_user ... FAILED
test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 4695 filtered out
```

The `1 passed` is the dispatch_open_shell copy.

## What should happen

A test named for the profile's user and workdir must fail when they are dropped (STANDARDS §3: no test that passes with its subject broken). The spec's test 8 is one test, and mutation 3 names it by that name.

## Root cause

The copy reuses the dispatch harness's profile-less config, so the options it compares are empty on both sides.

## Definition of done

- [ ] Exactly one test is named `run_sandbox_runs_as_the_profiles_user`. `bash -c 'grep -rcE "fn run_sandbox_runs_as_the_profiles_user\b" src/daemon/executor/ | grep -vc ":0$"'` prints `1`. Today it prints `2`.
- [ ] Any test left in `dispatch_open_shell.rs` that claims to check `run_sandbox`'s exec options fails under mutation 3. With mutation 3 applied, `cargo test --lib run_sandbox_runs_as_the_profiles_user 2>&1 | grep 'test result'` shows `0 passed; 1 failed`. Today it shows `1 passed; 1 failed`.
