# Bug 1 on phase-08a: the isolation test passes when `new_for_test_with` drops the store it is given; CLAUDE.md no longer says where uptime comes from

**Severity:** major
**Status:** fixed (architect takeover, 2026-11-30)
**Filed:** 2026-11-30

## What's wrong

**1. The isolation test cannot fail on the thing it names.**
`webhook_state_reads_the_daemon_state_it_was_given`
(`src/webhook/server.rs:699`) builds `sessions_a` (line 700) and passes a
clone to `new_for_test_with` (line 705), then never reads `sessions_a`
again. It inserts the session **through `state_a.daemon.sessions`**
(line 725) and reads it back through the same handle (line 732). So the
test shows only that two `DaemonState`s don't share a store. It does not
show that a `DaemonState` holds the store it was given.

Mutation, run at review on `e38abb75` in a scratch worktree: in
`DaemonState::new_for_test_with` (`src/daemon/state.rs:81`), replace
`sessions,` with `sessions: { let _ = sessions; SessionStore::new() },`.
The constructor now drops the caller's store and builds a fresh one. The
results:

```
test webhook::server::tests::webhook_state_reads_the_daemon_state_it_was_given ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3300 filtered out; finished in 0.00s
```

`cargo test --test integration --test isolation` also stays green under
the same mutation (45 / 13 passed), and so does `cargo test --lib webhook`
(81 passed). The integration tests read history through the test's own
`sessions`, which the `test_bus` sinks write. So nothing in the suite
checks that `new_for_test_with` threads `sessions` through, even though
Required behaviour 2 depends on it ("each test keeps the exact parts it
supplies today: its own sessions …"). STANDARDS.md §3.3 says: "break the
production line and the test must fail."

**2. CLAUDE.md lost the uptime fact instead of moving it.** Required
behaviour 5 says to delete the `DAEMON_START` bullet "and say instead that
uptime comes from `DaemonState.started_at`". The section was removed, but
no line says that: `grep -c 'started_at' CLAUDE.md` prints `0`.

## What should happen

1. `webhook_state_reads_the_daemon_state_it_was_given` checks that a
   session inserted through the `SessionStore` handed to
   `new_for_test_with` for one state can be seen through
   `state.daemon.sessions` on that state, and cannot be seen through the
   other state. With the mutation above applied, the test fails.
2. CLAUDE.md says, in one place, that `daemoneye status` uptime comes from
   `DaemonState.started_at`. Add nothing else (Required behaviour 5).

## Root cause

1. The test writes and reads through the same handle, `state_a.daemon.sessions`,
   so the store the test supplied (`sessions_a`) never enters the
   assertion.
2. Required behaviour 5's "if the section is then empty, remove it" was
   read as "remove the section". The "say instead" half was dropped.

## Definition of done

- [ ] Apply the mutation (`sessions,` → `sessions: { let _ = sessions; SessionStore::new() },`
      in `new_for_test_with`). `cargo test --lib webhook_state_reads_the_daemon_state_it_was_given 2>&1 | grep -E '^test result:'`
      prints `FAILED. 0 passed; 1 failed`. Paste that line, then restore
      the line. On the current tree the mutated run prints `ok. 1 passed`.
- [ ] Unmutated, the same command prints `ok. 1 passed`.
- [ ] `grep -c 'started_at' CLAUDE.md` prints `1` or more. It prints `0`
      on the current tree.
- [ ] `tests/doc_truth.rs` and the four gates stay green.

## Fix (architect takeover, 2026-11-30)

1. The test inserts through the caller's handle (`sessions_a`) and reads
   through `state_a.daemon.sessions`. With the mutation applied:
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3300 filtered out`;
   restored: `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3300 filtered out`.
2. CLAUDE.md's `src/daemon/mod.rs` row says `daemoneye status` uptime comes
   from `DaemonState.started_at`. `grep -c started_at CLAUDE.md` → `1`.
