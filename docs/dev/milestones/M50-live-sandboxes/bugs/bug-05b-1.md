# Bug 1 on phase-05b: a bare no-op statement in the chat dispatch

**Severity:** minor
**Status:** fixed (e3456ab8, architect takeover)
**Filed:** 2026-12-16

## What's wrong

`src/cli/commands/chat_loop.rs`, `dispatch_local_or_slash`, line 256:

```rust
    if let Some(dispatch) = skill_dispatch(query) {
        return dispatch;
    }
    query.starts_with('/');
    if query.starts_with('/') {
        let outcome = slash::handle_slash(
```

The phase added the statement `query.starts_with('/');` above the existing slash check. It computes a `bool` and discards it: it does nothing. `str::starts_with` is not `#[must_use]`, so neither rustc nor clippy flags it, and every gate is green.

## What should happen

The closed file list gives `chat_loop.rs` one change: the `/sandbox` dispatch branch next to `/shell`'s. Nothing else in the file changes. STANDARDS §1 also rules out leftover debris in the code.

## Root cause

A stray edit outside the one branch the spec named. No test can see it, because it has no effect.

## Definition of done

- [ ] `grep -cF "    query.starts_with('/');" src/cli/commands/chat_loop.rs` prints `0`. Today it prints `1`.
- [ ] `git diff 166440da -- src/cli/commands/chat_loop.rs` shows only the `/sandbox` branch.
- [ ] `cargo test` passes, and so do the four gates.
