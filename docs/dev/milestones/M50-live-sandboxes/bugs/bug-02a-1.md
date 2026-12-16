# Bug 1 on phase-02a: the minted sandbox name is `de-shell-shell-<hex>`, not `de-shell-<12 hex>`

**Severity:** major
**Status:** fixed (dda07479, architect takeover)
**Filed:** 2026-12-16

## What's wrong

`src/daemon/executor/shell_sandbox.rs`, `open_sandbox_shell_with`, lines 89–91:

```rust
    let hex: String = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
    let id = format!("shell-{hex}");
    let sandbox = crate::shell::sbx::sandbox_name(crate::shell::sbx::SandboxKind::Shell, &id);
```

`sandbox_name(SandboxKind::Shell, …)` already prepends `de-shell-` (`src/shell/sbx_names.rs`, `SHELL_PREFIX`), so every minted name is `de-shell-shell-<12 hex>`, 27 characters, with the word `shell` twice.

The three tests that read the name only check `starts_with("de-shell-")` (`open_creates_the_sandbox_and_registers_a_sandbox_shell`) or find the argv element that starts with `de-shell-` (`a_failed_spawn_tears_the_sandbox_down`), so the suite is green either way.

## What should happen

The phase doc, Edit order step 6, "Then": "mint a fresh unique id, and with it the name `de-shell-<12 lowercase hex>`." The name is exactly `de-shell-` followed by 12 lowercase hex characters and nothing else, so `^de-shell-[0-9a-f]{12}$`. Phase 02b's sweep and adoption, and phase 03's panel, read that name.

## Root cause

The id handed to `sandbox_name` carries its own `shell-` prefix, and `sandbox_name` adds the kind's prefix on top. No test pins the whole name, only its prefix.

## Definition of done

- [ ] A test named `a_minted_sandbox_name_is_de_shell_and_twelve_hex` exists in `src/daemon/executor/shell_sandbox.rs`. It opens a shell through `open_sandbox_shell_with` with the fake runner and the in-process spawn, and asserts that the result's `sandbox` is `de-shell-` followed by exactly 12 characters, each in `0-9a-f`. It also asserts that the recorded `create` argv names that same sandbox. Today `grep -rqE "fn a_minted_sandbox_name_is_de_shell_and_twelve_hex\b" src/ || echo missing` prints `missing`.
- [ ] `cargo test --lib a_minted_sandbox_name_is_de_shell_and_twelve_hex 2>&1 | grep 'test result: ok. 1 passed'` prints one line.
- [ ] Mutation, run once after committing the fix: put any text before the hex in the id passed to `sandbox_name` (for example the `shell-` prefix it has today). The new test FAILS. Restore with `git checkout -- src/daemon/executor/shell_sandbox.rs`.
- [ ] `cargo test` passes, and so do the four gates.
