# Bug 1 on phase-02b: the production reaper re-checks a stale registry snapshot, so it can tear down a sandbox whose shell just opened

**Severity:** major
**Status:** fixed (d2be93d5, architect takeover)
**Filed:** 2026-12-16

## What's wrong

`src/daemon/executor/shell_sandbox.rs`, `reap_shell_sandboxes`, lines 90–108. It takes the registry snapshot once, **before** `reap_shell_sandboxes_in` runs, and the `in_use` closure reads that snapshot:

```rust
    let records: Vec<(ShellId, Option<String>, Option<u64>)> =
        crate::shell::with_shells(reg, |store| { … });
    reap_shell_sandboxes_in(sandboxes, run, &|name: &str| {
        shell_sandbox_in_use(&records, name, &|id| { … })
    })
```

`reap_shell_sandboxes_in` re-checks `in_use` under `sandboxes.lifecycle` (line 72–73), but in production that re-check reads the registry as it stood before the lock was taken, so it cannot see a shell that registered while the reaper waited for the lock.

This is the window edit 3 was meant to close. `open_sandbox_shell_with` holds `lifecycle` from before `ensure_sandbox` (line 185) until the shell is registered and ready. `ensure_sandbox` puts the name into `created` once the create succeeds (`ghost_sandbox.rs` lines 327/337), before `spawn_for_in_sandbox` registers the record (line 206). A 60 s tick that lands in that span:

1. snapshots the registry (no record names the new sandbox yet);
2. collects the new name as a candidate from `created`;
3. waits on `lifecycle` while the open finishes;
4. re-checks against the old snapshot, finds no shell, and runs `policy log` and `rm -f` on the sandbox of a shell that just opened.

Observed, reviewer probe (a temporary test in `shell_sandbox.rs`'s tests, then reverted). The test held `lifecycle`, adopted `de-shell-dddddddddddd`, and `tokio::join!`ed `reap_shell_sandboxes` (real `ShellRegistry`, fake runner) with a future that yields, registers a shell naming the sandbox through `spawn_for_in_sandbox` + `spawn_in_process_host`, and drops the guard:

```
assertion `left == right` failed: calls: [["policy", "log", "de-shell-dddddddddddd", "--json"], ["rm", "-f", "de-shell-dddddddddddd"]]
  left: [ReapedShellSandbox { name: "de-shell-dddddddddddd", teardown: Removed }]
 right: []
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4531 filtered out
```

The suite is green because every named test drives `reap_shell_sandboxes_in` with a hand-made `in_use`, and no test runs the production closure.

## What should happen

The phase doc, edit order step 2: the production `reap_shell_sandboxes` "passes a closure that snapshots the registry records with `with_shells`, releases the registry lock, and then calls `shell_sandbox_in_use`". The snapshot belongs inside the closure, so each re-check under `lifecycle` reads the registry as it is at that moment. The Goal says so too: the sandbox goes once **no live shell** names it, and a shell that has just opened is live. The doc comment on `reap_shell_sandboxes` already describes the closure as doing the snapshot. The code does not do that.

## Root cause

The `with_shells` snapshot was hoisted out of the `in_use` closure, so the closure captures one stale snapshot for the whole pass. The lock ordering is still sound (the registry lock and a `SandboxState` std mutex are never held together, and `lifecycle` is a tokio mutex that `ensure_sandbox`, `forget_and_teardown` and `spawn_for_in_sandbox` never take), so the fix leaves the locks as they are.

## How to fix

Verified by the reviewer: moving the `with_shells` snapshot inside the closure passed to `reap_shell_sandboxes_in` makes the probe above pass (`test result: ok. 1 passed`). The closure then takes the registry lock briefly under `lifecycle`, which is a tokio mutex and not a `SandboxState` std mutex, so the never-together rule still holds.

## Definition of done

- [ ] `grep -rqE "fn the_reaper_keeps_a_sandbox_whose_shell_registered_while_it_waited\b" src/ || echo missing` prints nothing. Today it prints `missing`.
- [ ] That test drives the **production** `reap_shell_sandboxes`, in the scenario the probe above describes, and `assert_eq!`s the returned list to `vec![]` and the recorded argv to an empty list.
- [ ] `cargo test --lib the_reaper_keeps_a_sandbox_whose_shell_registered_while_it_waited 2>&1 | grep 'test result: ok. 1 passed'` prints one line.
- [ ] Mutation: hoist the snapshot back out of the closure. The test FAILS.
