# Bug 1 on phase-03f: the moved `wait_for_tmux_attachment` gained a doc comment whose rationale the code contradicts

**Severity:** minor
**Status:** fixed (architect takeover, 2026-11-29)
**Filed:** 2026-11-29

The code change is sound. Every function moved from `src/tmux/pane.rs`
and `src/tmux/session.rs` into `src/cli/tmux_client.rs` is byte-identical
apart from `pub` → `pub(crate)` and one dropped duplicate
`use std::process::Command;`. The session tests follow unchanged.
`wait_for_tmux_attachment` has the same body, argv, 500 ms poll and
`unwrap_or(1)` fallback, and it runs at the same point in
`run_chat_ratatui` (`chat_loop.rs:346`). `tmux_load_buffer` is the old
`copy_to_tmux_buffer` body under a new name, with the same
`anyhow::Result<()>` return, so the viewer's `Ok`/`Err` arms are unchanged.
`git diff -M --stat c37db918..HEAD` shows `src/{tmux => shell}/ansi.rs | 0`.
All four gates pass on the committed tree. The lib suite has exactly 3264
tests, and every other binary's count matches phase 03e. AC1 to AC3 print
what they should. The diff names only closed-list files. The pasted
`cargo test` output (`finished in 138.35s`) matches a real tool result in
the session log.

What is left to fix is one doc comment. **Architect takeover recommended.
Do not re-dispatch.**

## What's wrong

`src/cli/tmux_client.rs:194–198`, which the executor added during the move:

```rust
/// Wait until the chat client's tmux session has an attached client. Outside
/// tmux (`tmux_session` is `None`) this returns immediately. The chat loop
/// calls it before taking over the terminal, so the pane width it queries and
/// the passthrough it arms land on the pane the user is actually watching
/// rather than on a detached session's default.
```

The code contradicts all three claims:

- **"before taking over the terminal":** the renderer already exists by
  then. `RatatuiRendererStdout::new()` runs at `src/cli/commands/chat.rs:134`
  and reaches the loop through `RatatuiCtx`.
- **"the pane width it queries":** `query_pane_width` runs in
  `chat.rs:107` and `chat.rs:125`, before the loop starts. Nothing after the
  wait queries a width.
- **"the passthrough it arms":** `Emitter::for_stdout()`, which calls
  `arm_pane_option()`, runs at `chat_loop.rs:344`. That is *before* the
  wait at `chat_loop.rs:346`.

The function had no doc comment before the move. The phase is "moves only",
and STANDARDS § 2.3 says to write no comment unless it explains a
non-obvious *why*. A why that is false is worse than no comment.

## What should happen

The moved function carries no rationale the code contradicts. Either:

- delete the comment, as the original `chat_loop.rs` had none; or
- keep only what the body shows: it waits until `#{session_attached}` > 0,
  polling every 500 ms; it returns at once outside tmux; and a failed or
  unparseable query counts as attached.

## Root cause

The executor wrote a plausible rationale for the call's position without
checking the order of the calls around it in `run_chat_ratatui` and
`run_chat_inner`.

## Definition of done

- [x] `grep -c 'pane width it queries\|passthrough it arms\|before taking over the terminal' src/cli/tmux_client.rs`
      prints `0`. Against the current tree it prints `2`. Confirmed
      2026-11-29.
- [x] `cargo fmt --all -- --check`, `cargo build` and
      `cargo clippy --all-targets --all-features -- -D warnings` pass. The
      change is to a comment only, so `cargo test` is not required.

## Reviewer notes (not blocking, for phase 03g)

- The new CLAUDE.md row for `src/shell/ansi.rs` copies `process.rs`'s
  wording: "for output that did not come from a pane". This is acceptable
  for 03f. Phase 03g may want to drop the pane framing.
- The completion entry says there are "nine production spawn sites" in
  `tmux_client.rs`. That count is not load-bearing, and I did not verify it.
