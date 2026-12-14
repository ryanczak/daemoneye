# Bug 4 on phase-07a: `ensure_sandbox` silently accepts `SandboxKind::Fit` for a cloud profile

**Severity:** nit
**Status:** fixed (architect takeover, 2026-12-14, b4fac77e)
**Filed:** 2026-12-14

## What's wrong

To keep a `match` exhaustive, the phase added one arm to `ensure_sandbox`'s cloud-profile
kind match, at `src/daemon/executor/ghost_sandbox.rs:108`:
```rust
            SandboxKind::Fit => SandboxKind::Fit,
```
The edit was logged, and the compiler required an arm. But this arm accepts a cloud
profile for a `Fit` kind and carries on to a local `de-fit-*` create. The `Chat` arm right
above it refuses the same case.

This is not reachable today. Every `ensure_sandbox` caller hard-codes its kind (`Ghost` in
`scheduled.rs` and `ghost_sandbox.rs`, `Chat` in `chat_sandbox.rs`), and none passes `Fit`.
A non-cloud profile passes any kind through the `Ok(None) => kind` arm anyway.

## What should happen

Trial sandboxes are created only by `sbx_trial::run_trial`, which tears its sandbox down
itself. `ensure_sandbox` also records a name in the `created` set, and no trial path ever
clears it. A `Fit` kind reaching `ensure_sandbox` is a programming error. Failing closed,
the way the `Chat` arm does with a `sandbox unavailable: …` refusal, is safer than
silently making one.

## Root cause

The arm was written to satisfy exhaustiveness, not to decide the case.

## Definition of done

- [x] Optional (nit): `ensure_sandbox` given `SandboxKind::Fit` returns an `Err` starting
      `sandbox unavailable:` with no sbx call, for a cloud and for a local profile alike.
      The executor may decline this with a stated reason.
