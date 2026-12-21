# Bug 5 on phase-02b: handle_stream_frame has a second arm that repeats the first

**Severity:** nit
**Status:** fixed (architect takeover, 2026-12-20)
**Filed:** 2026-12-20

## What's wrong

`src/cli/commands/stream_ask.rs:341` matches `Response::KeepAlive | Response::ToolFinished { .. }`, separates the two again with an inner `matches!`, and calls `apply_frame` for `ToolFinished` with the same arguments as the `_` arm below it. Every frame is still handled as before, so nothing on screen is wrong.

## What should happen

One path to `apply_frame`, as before the phase: `KeepAlive` draws the spinner, and every other frame goes through the `_` arm.

## Root cause

`ToolFinished` was given an arm of its own that ended up doing what the general arm does.

## Definition of done

- [ ] `grep -c 'KeepAlive | Response::ToolFinished' src/cli/commands/stream_ask.rs` prints `0` (today `1`).
- [ ] The four gates pass.
