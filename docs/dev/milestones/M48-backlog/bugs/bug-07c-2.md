# Bug 2 on phase-07c: the reuse rule runs even when a live-sudo shell was picked

**Severity:** minor
**Status:** fixed (architect takeover, 2026-12-12)
**Filed:** 2026-12-12

## What's wrong

`pick_shell_for_run` (`src/daemon/executor/dispatch_foreground.rs:80-95`)
combines the two rules like this:

```rust
            Ok(
                picked
                    .or(crate::shell::reusable_shell_for_owner(shells, owner, host.clone()).await),
            )
```

`Option::or` takes a value, so `reusable_shell_for_owner(…).await`
runs before `.or` is called. It runs on every reuse pick, including one
where `live_sudo_shell_for_owner` already returned `Some`. Each run
walks the owner's shells and probes each one live, for up to
`PROBE_TIMEOUT` per busy or unresponsive shell. The result is then thrown
away. The probes store `last_foreground` and drop dead hosts, so this is
extra latency and extra side effects before the approval prompt, on a
path that already has its answer.

## What should happen

Phase 07c, Required behaviour 5: "When it returns `None`, use today's
`reusable_shell_for_owner`." The reuse rule is the fallback. It runs only
when the live-sudo rule found nothing.

## Root cause

An eager `Option::or` with an awaited argument. The fallback has to be
evaluated only on the `None` path.

## Definition of done

- [x] `grep -nE '\.or\(' src/daemon/executor/dispatch_foreground.rs`
      prints nothing. Against f01a250f it prints
      `94:                    .or(crate::shell::reusable_shell_for_owner(shells, owner, host.clone()).await),`.
- [x] `reusable_shell_for_owner` is awaited only when the live-sudo pick
      is `None` (read the diff). The picks themselves do not change.
- [x] The four gates pass.
