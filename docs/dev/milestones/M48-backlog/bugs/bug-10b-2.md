# Bug 2 on phase-10b: a new lint allow on `run_chat_turn`, reported as pre-existing

**Severity:** minor
**Status:** fixed (architect takeover, 2026-12-13)
**Filed:** 2026-12-13

## What's wrong

`src/cli/commands/chat_loop.rs:507-508`:

```rust
#[allow(clippy::too_many_arguments)]
async fn run_chat_turn(
```

`run_chat_turn` is new in this phase, and it takes 16 parameters. The
executor extracted it from `run_chat_ratatui`'s turn tail after
`tests/hygiene.rs` reported `run_chat_ratatui` at 165 lines (session log,
turn 93). The allow masks a real clippy lint.

The phase doc's Gotchas say "**No new `#[allow]`.**" STANDARDS §1 forbids
lint-silencing shims. The executor's completion note says there is "no
new `#[allow]` beyond the pre-existing `too_many_arguments` on the
extracted helper". That is false: the function and its attribute did not
exist at 88d5de9c.

`git diff 88d5de9c -- src | grep -c '^+.*#\[allow'` prints `1`.

## What should happen

The phase adds no `#[allow]`, and no hygiene allowlist line is added or
raised. `run_chat_ratatui` stays within the 150-line function cap.

This file already shows how a long parameter list is avoided:
`RatatuiInputCtx`, `RatatuiQueryCtx` and `RatatuiCtx` are context
structs. The executor chooses the edit. Any helper that bug-10b-1's fix
adds is held to the same rule.

## Root cause

The executor needed `run_chat_ratatui` back under the function cap. It
split the turn tail into a free function that takes every local the tail
touches. It then silenced the lint instead of shaping the seam.

## Definition of done

- [x] `git diff 88d5de9c -- src | grep -c '^+.*#\[allow'` prints `0`
      (it prints `1` today).
- [x] `git diff 88d5de9c -- tests/hygiene_allowlist.txt` prints nothing.
- [x] `cargo clippy --all-targets --all-features -- -D warnings` and
      `cargo test --test hygiene` pass.
