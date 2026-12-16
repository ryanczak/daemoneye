# Bug 2 on phase-04a: a failed create renders `blocked hosts: none`

**Severity:** minor
**Status:** fixed (cae6299c, architect takeover)
**Filed:** 2026-12-16

## What's wrong

`src/daemon/executor/sandbox_run.rs`, `SandboxRunReport::render`, line 64:

```rust
        if self.sandbox.is_some() {
            if self.blocked.is_empty() {
                out.push_str("blocked hosts: none\n");
```

When the create fails, `run_in_sandbox` returns a report with `sandbox: Some(name)` and `refused: Some(e)`, and it never reads the egress log. `render` still prints `blocked hosts: none` for that report, so it states an egress result that was never read. Today a failed create renders four lines:

```
Sandbox run (profile runp): echo hi
sandbox: de-run-0123456789ab
result: not run — sandbox unavailable: create failed
blocked hosts: none
```

## What should happen

The phase doc, Edit order step 4: the `blocked hosts` line is printed "only when the sandbox was created". A failed create did not create the sandbox. Its report renders the three lines above without the last one.

## Root cause

`render` reads "the sandbox was created" from `sandbox.is_some()`. But the engine sets `sandbox` before the create, so that the refusal can name it.

## Definition of done

- [ ] A test named `a_failed_create_renders_no_blocked_hosts_line` exists. It `assert_eq!`s the `render()` of a report with `profile: "runp"`, `command: "echo hi"`, `sandbox: Some("de-run-0123456789ab")`, `refused: Some("sandbox unavailable: create failed")`, and everything else default, against exactly `"Sandbox run (profile runp): echo hi\nsandbox: de-run-0123456789ab\nresult: not run — sandbox unavailable: create failed\n"`. Today `grep -rqE "fn a_failed_create_renders_no_blocked_hosts_line\b" src/ || echo missing` prints `missing`.
- [ ] `the_run_report_renders_every_line` still passes unchanged.
- [ ] `cargo test` passes, and so do the four gates.
