# Bug 4 on phase-08a: an executor whose gate hangs is polled for ever, and nothing stops it

**Severity:** major
**Status:** fixed (07d099ac, takeover)
**Filed:** 2026-12-28

## What's wrong

`drive` (`src/daemon/factory/role_runner/dispatch.rs`) polls for as long as rexyMCP says `running`. rexyMCP runs the four gate commands itself when the model says it is done, with no time limit (`RealCommandRunner` in its `executor/src/agent/command.rs`). A test that never ends, a deadlock in the code the executor just wrote for instance, keeps the run at `running`. No turn passes, so the turn budget does not end it, and no token is used, so the cost cap does not either.

Measured with the installed rexymcp 0.9.1 and the scripted endpoint of the live check, with `test = "sleep 98765"` in `factory.toml`:

```
after 45 s ended: Err(Elapsed(()))
gate: 1013396 sleep 98765
stop: wrote stop sentinel: .../.rexymcp/stop
60 s after the stop ended: Err(Elapsed(()))
gate after stop: 1013396 sleep 98765
```

So the way out that § Known limits gives does not work here: "`rexymcp stop --repo <worktree>` ends the executor at once" is wrong. rexyMCP looks at a cancel between turns and while the model answers, not while a gate runs. A person's `factory stop` waits for the step, so it waits for ever too. Only a daemon restart ends it, and the step then runs again and can meet the same test.

By reading only: a rexyMCP run whose task panics stays `running` in its registry, with the same result. And a `stop_phase` that fails is tried again at each poll without a limit, so `STOP_WAIT` never begins.

## What should happen

A dispatch ends. The driver's own gates have a limit of 30 minutes each (`DEFAULT_GATE_TIMEOUT`), and the step that runs the same commands through rexyMCP needs one that works while they run.

## Root cause

The loop has a limit for failed polls and for a run that was told to stop, and none for one that makes no progress. `[budget] wall_clock_secs` in the generated config would not be enough: rexyMCP looks at it at a turn boundary only.

## Constraints on the fix

- A run that makes progress is not cut off. A real phase can take hours, and a real gate many minutes.
- The run is told to stop first, and the connection is closed when it does not. That ends the gate's processes: they were gone within 15 seconds after the probe's connection was dropped.
- What the executor left is kept, as at every end, and the outcome says why.
- § Known limits says what `rexymcp stop` does and does not end.

## Definition of done

- [x] `an_executor_that_makes_no_progress_is_ended` in `src/daemon/factory/role_runner/dispatch_tests.rs` passes, on paused time: a run that says `running` for ever, with no cost cap and a log that does not grow, ends, with its work committed and the connection closed. On `3aca8a4f` it does not end, so give it a limit of its own.
- [x] The same test, or one beside it, holds that a run whose log goes on growing is not ended.
- [x] § Known limits is right about `rexymcp stop`.
