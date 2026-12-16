# Bug 2 on phase-03a: the network wording is copied, not shared, so draft_grants still carries its own copy

**Severity:** minor
**Status:** fixed (8707860b, architect takeover)
**Filed:** 2026-12-16

## What's wrong

`src/config/fit_grants.rs`. The phase added `network_lines` (line 54), and `sandbox_shell_lines` calls it (`src/config/sandbox_shell_lines.rs` line 30). But `profile_grants` keeps its own inline `match &profile.network { … }` (lines 36–44) with the same three strings, and does not call `network_lines`. The mount wording was factored correctly: `profile_grants` calls `mount_lines` (line 45).

The wording is identical today, so `draft_grants`' output is unchanged and its tests pass. But there are now two copies of the network wording, and an edit to one will leave the fit panel and the sandbox-shell panel disagreeing.

## What should happen

Phase doc, fact 4: "Factor the network and mount wording into a shared function so both use it. `draft_grants`'s output must not change."

## Root cause

`network_lines` was written as a copy of `profile_grants`' match, and the original match was left in place instead of being replaced with a call.

## Definition of done

- [ ] `grep -c "network_lines(&profile.network" src/config/fit_grants.rs` prints `1`. Today it prints `0`.
- [ ] `grep -c '"network: through the sbx proxy"' src/config/fit_grants.rs` is one less than today's `3`, so it prints `2`.
- [ ] `cargo test --lib draft_grants 2>&1 | grep "test result"` shows `3 passed; 0 failed` (preservation: the fit wording is unchanged).
- [ ] `cargo test --lib sandbox_shell_lines 2>&1 | grep "test result"` shows 0 failed.
