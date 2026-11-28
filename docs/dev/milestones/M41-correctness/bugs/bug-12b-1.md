# Bug 1 on phase-12b: the reaper calls the in-use probe while it holds the stamp map's mutex

**Severity:** major
**Status:** fixed (b5ed2f1b, architect takeover)
**Filed:** 2026-11-27

Most of the phase is correct, and all four named tests pass:
- `CHAT_SANDBOX_LIFECYCLE` is the named `tokio::sync::Mutex<()>`, built
  with `const_new`.
- `ensure_chat_sandbox` takes it before `ensure_sandbox` and holds it
  until after the stamp is written.
- The reaper takes it for each name. Under it, it re-reads the stamp
  (present and at least the grace old) and calls the probe again. A
  skipped name keeps its stamp. A stamp is removed only after
  `Teardown::Removed`. Egress is still read before `rm`.
- `reap_idle_chat_sandboxes`' signature and its `startup_tasks.rs`
  caller are unchanged.
- Mutations A and B fail as stated and were undone.

There is one finding. It breaks a rule the phase doc states outright,
and the Update Log and a doc comment both claim the rule holds.

## What's wrong

The check in `reap_idle_in` (`src/daemon/executor/chat_sandbox.rs`)
calls the probe inside the block that still holds the stamp map's
guard:

```rust
// :118-123
let still_idle = {
    let stamps = map.lock().unwrap_or_log();
    stamps.get(&name).is_some_and(|stamp| {
        now_unix.saturating_sub(*stamp) >= CHAT_SANDBOX_IDLE_GRACE_SECS
    }) && !in_use(&name)
};
```

`stamps` is a local of the block, so it is dropped only after the
block's tail expression has run, and that expression includes
`!in_use(&name)`. In production the probe is the closure in
`reap_idle_chat_sandboxes`, which calls `crate::shell::with_shells`.
So the registry's `std::sync::Mutex` is taken while the stamp map's
`std::sync::Mutex` is held.

The phase doc says, under "Facts you need": "**Never call the probe, or
`with_shells`, while the stamp map's `std::sync::Mutex` is held**". The
code breaks that rule. Two places say it is kept:
- The doc comment on `reap_idle_chat_sandboxes` (`:141-144`): "Registry
  and map locks are never held together: the probe takes the registry
  lock only inside its own closure".
- The Update Log's implementation notes: "the probe (which takes the
  registry lock via `with_shells`) never runs under it."

No code path takes the registry lock and then the stamp map's today,
so this cannot deadlock yet. But it sets a stamp-map → registry lock
order that nothing enforces. Any later code that stamps or reads
`last_used` while it holds the registry would deadlock the reaper's
thread.

**Reproduced.** The reviewer ran a scratch test, since reverted. Its
probe calls `try_lock()` on the same `Arc<Mutex<…>>` passed as `map`,
and records whether that fails. Against the current tree:

```
thread 'daemon::executor::chat_sandbox::tests::scratch_probe_runs_without_the_stamp_map_held' (2011622) panicked at src/daemon/executor/chat_sandbox.rs:561:9:
the probe ran while the stamp map's mutex was held
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3314 filtered out; finished in 0.00s
```

## What should happen

The probe is called, and `with_shells` is entered, only when no guard
on the stamp map is alive. The check still runs under
`CHAT_SANDBOX_LIFECYCLE`, immediately before the teardown, and still
requires both conditions: the stamp is present and at least the grace
old, and the probe answers `false`. "Required behaviour" 1–5 still
hold. The doc comment on `reap_idle_chat_sandboxes` is then true as
written.

## Root cause

The stamp test and the probe call are joined with `&&` in one block
expression, and that block also owns the `MutexGuard`. A guard bound
with `let` inside a block lives until the end of the block, which comes
after the tail expression has been evaluated.

## Definition of done

- [x] A new test `reap_probe_runs_without_the_stamp_map_held` in
      `chat_sandbox.rs`'s test module. It gives `reap_idle_in` one idle
      stamp in an `Arc<Mutex<HashMap<…>>>`, and a probe that calls
      `try_lock()` on that same map and records whether it failed. The
      test asserts the probe was called, and that `try_lock()` never
      failed. It **fails against the current tree**: the reviewer's
      equivalent probe failed at once.
- [x] `cargo test --lib reap_probe_runs_without_the_stamp_map_held`
      passes, and so does every phase-12b test. The lib suite reports
      exactly **3305 passed** (3304 + 1).
