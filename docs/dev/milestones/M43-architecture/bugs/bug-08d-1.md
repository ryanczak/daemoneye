# Bug 1 on phase-08d: `two_run_registries_do_not_share_runs` never checks that dropping A's guards empties A, so a guard that drops from the global passes every test

**Severity:** major
**Status:** fixed
**Filed:** 2026-11-30

## What's wrong

Required behaviour 2 of the phase doc lists four things the new test
checks. The last one is "dropping A's guards empties A". The test
(`src/daemon/run/registry.rs:40-56`) drops the guards and then ends.
Nothing is asserted after the drops:

```rust
        assert!(a.cancel_session(session, CancelReason::UserStop));

        drop(_cancel_guard);
        drop(_active_guard);
    }
```

So nothing tests that a guard removes its entries from the registry that
created it. The review checked this by mutation, on `c59498d9`, in a
scratch worktree:
- `RunCancelGuard::drop` (`src/daemon/run/cancel.rs:104`) was changed to
  remove from `registry::global().0.cancels`;
- `ActiveRunGuard::drop` (`src/daemon/run/active.rs:196`) was changed to
  remove from `registry::global().0.active`.

With both mutations:
- `cargo test --lib two_run_registries` prints
  `test result: ok. 1 passed; 0 failed`;
- the full `cargo test --lib` prints
  `test result: ok. 3295 passed; 0 failed`.

Every other run test calls the free functions, which use the global, so
none of them can tell the two registries apart.

## What should happen

A guard must remove its entries from the registry it was made from.
Phase 08d2 depends on this. Once it threads `state.runs`, a guard that
cleaned the global would leave the session→run entry and the cancel
handle in `state.runs` forever. A later `cancel_session` would then hit a
finished run, which is the stale-entry bug `register_active`'s doc
comment warns about.

The test must therefore check, after both of A's guards drop, that A no
longer holds the run:
- `a.run_for_session(session)` is `None`;
- `a.cancel_run(&run_id, …)` is `false`.

Breaking either guard's drop so that it removes from `global()` instead
must turn the test red.

## Root cause

The test stops at the drops. Its body covers the first three bullets of
Required behaviour 2 but not the fourth, and the evidence entry never
showed it failing for a broken drop.

## Definition of done

- [ ] `grep -cE 'a\.(run_for_session|cancel_run)\(' src/daemon/run/registry.rs`
      prints `2` or more. It prints `0` on `c59498d9`.
- [ ] With only `RunCancelGuard::drop` changed to remove from
      `registry::global()`,
      `cargo test --lib two_run_registries 2>&1 | grep -E '^test result:'`
      prints `FAILED. 0 passed; 1 failed`. On `c59498d9` the same mutation
      prints `ok. 1 passed`.
- [ ] The same holds with only `ActiveRunGuard::drop` changed that way.
- [ ] Both mutations are undone with the edit tool, not from a backup
      file. Afterwards `git diff -- src/daemon/run/active.rs src/daemon/run/cancel.rs`
      prints nothing.
- [ ] `two_run_registries_do_not_share_runs` passes, and the four gates
      pass with lib still at **3295**.

## Fix — 2026-11-30 (architect takeover)

`two_run_registries_do_not_share_runs` now asserts three things after
both of A's guards drop:
- `a.run_for_session(session)` is `None`;
- `a.cancel_run(&run_id, UserStop)` is `false`;
- `a.take_cancel_door(&run_id)` is `None`. `cancel_session` set the
  `Chat` mark, and `ActiveRunGuard` must clear it from its own
  registry.

The check grep prints `2`. Two mutations, one per guard, each changing
`self.registry` to `super::registry::global()` in the guard's `drop`:

- `RunCancelGuard::drop`: `panicked at src/daemon/run/registry.rs:57:9`
  (the `cancel_run` assertion), `test result: FAILED. 0 passed; 1 failed`.
- `ActiveRunGuard::drop`: `panicked at src/daemon/run/registry.rs:56:9`
  (the `run_for_session` assertion), `test result: FAILED. 0 passed; 1 failed`.

Both mutations were restored, and
`git diff -- src/daemon/run/active.rs src/daemon/run/cancel.rs` printed
nothing. Restored run: `test result: ok. 1 passed; 0 failed`.
