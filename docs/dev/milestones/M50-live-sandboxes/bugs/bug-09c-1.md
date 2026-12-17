# Bug 1 on phase-09c: a declined `publish_port` says "on sandbox", the spec says "from sandbox"

**Severity:** major
**Status:** fixed (97c98a67, architect takeover)
**Filed:** 2026-12-17

## What's wrong

`src/daemon/executor/dispatch_sandboxes.rs:236-241`:

```rust
    let verb = if publish { "publish" } else { "unpublish" };
    let direction = if publish { "on" } else { "from" };
    match reply {
        SandboxShellReply::Declined => Ok(ToolCallOutcome::Result(format!(
            "The user declined to {verb} port {spec} {direction} sandbox {name}. \
             Nothing was changed."
```

A declined publish returns `The user declined to publish port 8080 on sandbox m50-probe-ports. Nothing was changed.`. The test `a_declined_publish_makes_no_sbx_call` (`dispatch_sandboxes.rs:767`) pins that wording, so the deviation is locked in rather than caught. The Update Log does not name it as a deviation.

## What should happen

Phase doc Goal 4, Declined: `The user declined to publish port <arg> from sandbox <name>. Nothing was changed.` (or `…to unpublish port…`) — "from sandbox" for both tools, matching the prompt's `action` text (`publish port <arg> from sandbox <name> (shell <id>)`). The approved result keeps its own wording (`published <arg> on sandbox …` / `unpublished <arg> from sandbox …`), which is correct today.

## Root cause

One `direction` value serves two strings with different rules: the approved result's ("on" for publish) and the declined result's ("from" for both).

## Definition of done

- [ ] `grep -c '"The user declined to publish port 8080 from sandbox m50-probe-ports. ' src/daemon/executor/dispatch_sandboxes.rs` prints `1` (prints `0` today).
- [ ] `grep -c 'declined to publish port 8080 on sandbox' src/daemon/executor/dispatch_sandboxes.rs` prints `0` (prints `1` today).
- [ ] `a_declined_publish_makes_no_sbx_call` passes, still comparing the whole result string.
