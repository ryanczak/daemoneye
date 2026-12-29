# Bug 2 on phase-07e3c: the daemon panics at start when its environment holds a value that is not UTF-8

**Severity:** major
**Status:** fixed (58551abe, takeover)
**Filed:** 2026-12-28

## What's wrong

`src/daemon/factory/role_runner.rs:106` reads the environment with `std::env::vars()`, which panics on a name or value that is not UTF-8. Until this phase no daemon built a `RoleRunner`. Now `DaemonState::new` does, at every start, whether or not anyone uses the factory.

Measured on the test binary, since this review starts no daemon:

```
$ BADVAR=$'\xff' <the lib test binary> the_daemon_runs_the_role_steps
panicked at library/std/src/env.rs:162:83:
called `Result::unwrap()` on an `Err` value: "\xFF"
```

The same test passes without `BADVAR`. By the code, `run_daemon` (`src/daemon/startup.rs:582`) reaches the same call. It is the only `env::vars()` there: the other one in `src` is the default of `src/factory/gates.rs:31`, which nothing in the daemon calls yet and which has the same fault for 08a.

## What should happen

The daemon starts. A variable that is not UTF-8 is left out of what a step's commands get, or passed on as it is.

## Root cause

`std::env::vars()` unwraps each entry. `std::env::vars_os()` does not.

## Definition of done

- [x] `grep -rn 'env::vars()' src --include=*.rs | wc -l` prints 0 (2 at the bounce).
- [x] `an_odd_environment_does_not_stop_the_runner` passes. It gives the function that reads the environment a value that is not UTF-8, without changing the environment of the test process, which other tests share.
