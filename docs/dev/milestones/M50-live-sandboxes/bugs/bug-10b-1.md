# Bug 1 on phase-10b: a runbook trial's ghost shell runs with the ghost's profile options, not the draft's, in a sandbox built from the draft

**Severity:** major
**Status:** fixed (24755d9e, architect takeover)
**Filed:** 2026-12-17

## What's wrong

`src/daemon/executor/ghost_exec_helpers.rs:321-328`, the spawn closure in `run_ghost_sandbox_branch`:

```rust
let ghost_profile =
    ghost_sandbox::ghost_profile(ghost.as_ref(), sandbox_cfg)
        .ok()
        .flatten();
let exec = crate::shell::sbx::ExecOpts::for_profile_name(
    sandbox_cfg,
    ghost_profile.as_deref(),
);
```

This is correct for an ordinary ghost, whose sandbox `ensure_ghost_sandbox` creates from `ghost_profile(…)`. It is wrong for a **runbook fit trial's ghost**, which runs through the same branch but in a sandbox that was not created from that profile:

- `ensure_ghost_sandbox` returns the trial's sandbox first: `ghost_sandbox.rs:385`, `if let Some(name) = super::fit_ghost::sandbox_of(sandboxes, session) { return Ok(name); }`.
- That sandbox is the `de-fit-*` one `run_trial` prepared from the **draft's** profile (`sbx_trial.rs:530-532`, `TrialGhostStart { sandbox: prepared.name.clone(), … }`; `fit_trial_ghost.rs:133` registers it).
- The trial ghost's config has `sandbox_profile` cleared (`fit_trial_ghost.rs:59`, `gc.sandbox_profile = None`), so `ghost_profile` gives `None` and `for_profile_name` gives `ExecOpts::default()`.

So a draft with `user = "root"` and `workdir = "/srv"` builds the trial sandbox, but the trial ghost's commands run as sbx's default `agent` user in `/home/agent/workspace`. After `apply_sandbox_fit` writes the profile and the runbook's `profile:`, the real run takes the ordinary branch and runs as `root` in `/srv`. The trial therefore does not exercise what the applied fit will run, and `fit: works` can be reported for a run that will behave differently.

## What should happen

Goal 6: each spawn passes the options of **the profile the sandbox was created from**. The goal's opening paragraph also counts a fit trial among the work that runs as the profile's user, in its workdir. For a trial ghost, that profile is the draft's (the one `run_trial` prepared the `de-fit-*` sandbox from). Ordinary ghosts keep `ghost_profile`'s options.

The phase spec told the executor to use `ghost_profile` at this site and missed the `fit_ghost::sandbox_of` short-circuit, so this is a spec gap, not an executor error.

## Root cause

The trial registration (`fit_ghost::register(sandboxes, session, sandbox)`) carries only the sandbox name, not the draft profile's exec options. The spawn closure has no way to learn them, so it falls back to the ghost's own (cleared) profile.

## Constraint on the fix

- `spawn_sbx_host` cannot run under a test (Fact 3). The options the spawn closure passes must therefore come from one function that a unit test can call directly, given the `SandboxState`, the session id, the ghost config and the `SandboxConfig`.
- No `ExecOpts::default()` at the six spawn sites (criterion 3 still prints `0` six times).
- No `unwrap` or `expect` in production code.

## Definition of done

- [ ] A new test, `a_trial_ghosts_shell_takes_the_drafts_exec_opts`, in `src/daemon/executor/`. It covers two cases, each compared whole with `assert_eq!`:
  - A session registered as a trial ghost, whose draft profile has `user = "root"` and `workdir = "/srv"`, resolves to `ExecOpts { user: Some("root"), workdir: Some("/srv") }`.
  - An unregistered ghost, whose `sandbox_profile` names a configured profile with other options, resolves to that profile's options.

  The test passes. `bash -c 'grep -rqE "fn a_trial_ghosts_shell_takes_the_drafts_exec_opts\b" src/daemon/executor/ || echo "missing: a_trial_ghosts_shell_takes_the_drafts_exec_opts"'` prints nothing. Today it prints `missing: a_trial_ghosts_shell_takes_the_drafts_exec_opts`.
- [ ] Mutation: make the resolution ignore the trial registration, so every ghost takes `ghost_profile`'s options. `a_trial_ghosts_shell_takes_the_drafts_exec_opts` must then fail. Paste its `FAILED` line and `test result:` line.
- [ ] `a_trial_runs_the_script_with_the_drafts_exec_opts` and the fit-ghost tests in `fit_ghost.rs` still pass unchanged.
