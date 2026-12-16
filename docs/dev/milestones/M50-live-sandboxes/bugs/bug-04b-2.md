# Bug 2 on phase-04b: `run_sandbox` is out of alphabetical order in `APPROVAL_GATED_TOOLS`

**Severity:** nit
**Status:** fixed (e3fa857e, architect takeover)
**Filed:** 2026-12-16

## What's wrong

`src/ai/tools/defs.rs`, lines 40–41:

```rust
    "run_terminal_command",
    "run_sandbox",
```

`run_sandbox` sorts before `run_terminal_command`.

## What should happen

The phase doc, fact 1: "its entry in `APPROVAL_GATED_TOOLS` (alphabetical)". The list already has one older exception (`restart_daemon` sits after `set_config_secret`). This bug asks only that the new entry be placed in order; it does not ask for the older entry to move.

## Root cause

The entry was appended after its nearest neighbour instead of being sorted in.

## Definition of done

- [ ] `awk '/pub static APPROVAL_GATED_TOOLS/,/^\];/' src/ai/tools/defs.rs | grep -o '"run_[a-z_]*"' | head -1` prints `"run_sandbox"`. Today it prints `"run_terminal_command"`.
- [ ] `cargo test` passes.
