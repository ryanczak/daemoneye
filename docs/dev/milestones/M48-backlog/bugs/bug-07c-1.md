# Bug 1 on phase-07c: the live-sudo shells are ordered by index, not by most recent sudo

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-12)
**Filed:** 2026-12-12

## What's wrong

`live_sudo_shell_for_owner` (`src/shell/session.rs:592-615`) keeps the
candidates whose sudo record is inside the window, then reverses them:

```rust
    let mut candidates = reuse_candidates(reg, owner, host);
    candidates.retain(|id| { … record.sudo_ok_unix … < window_secs … });
    candidates.reverse();
```

`reuse_candidates` returns the shells lowest index first
(`matches.sort_by_key(|id| id.index())`, `session.rs:143`). Reversing that
gives the **highest index first**. It does not give the most recent sudo
first. The doc comment at `session.rs:591` says "ordered most recent sudo
first", which is not what the code does.

Reproduced by the reviewer in a scratch worktree at f01a250f. One owner
holds two idle shells. s0's sudo record is 10 s old and s1's is 600 s old,
both inside a 900 s window:

```
thread 'shell::session::tests::review_live_sudo_shell_orders_most_recent_first' panicked at src/shell/session_tests.rs:1552:5:
assertion `left == right` failed: the most recent sudo (s0, 10 s ago) must win over s1 (600 s ago)
  left: "s1"
 right: "s0"
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4309 filtered out; finished in 0.01s
```

The phase's own `live_sudo_shell_prefers_the_shell_holding_sudo` cannot
catch this. Only one of its shells holds a record, and that shell is the
higher-numbered one, so index order and recency agree.

## What should happen

Phase 07c, Required behaviour 4: the function "keeps those whose
`sudo_ok_unix` is within the window (`now - t < window`), and orders them
most recent first." The shell whose sudo completed last is offered first.
Phase 07d's probe at the window's edge depends on this, because the
oldest record is the one closest to expiring.

## Root cause

The ordering step reverses the index order and never reads
`sudo_ok_unix`. The sort key has to be the record's timestamp,
descending.

## Definition of done

- [x] A new test, `live_sudo_shell_prefers_the_most_recent_sudo`, in
      `src/shell/session_tests.rs`. One owner holds two idle shells. The
      **lower**-numbered one has the **more recent** record. Both records
      are inside the window. The test asserts that the lower-numbered
      shell is returned. Against f01a250f this loop prints
      `missing: live_sudo_shell_prefers_the_most_recent_sudo`. After the
      fix it prints nothing:
      `for t in live_sudo_shell_prefers_the_most_recent_sudo; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
- [x] That test is red against the reversal and green after the fix. Paste
      both `test result:` lines from your own tool output.
- [x] `grep -n 'candidates.reverse' src/shell/session.rs` prints nothing.
      Against f01a250f it prints `608:    candidates.reverse();`.
- [x] The four gates pass.
