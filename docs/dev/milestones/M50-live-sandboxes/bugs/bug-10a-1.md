# Bug 1 on phase-10a: the env_file expansion loop sits in sbx_lifecycle.rs, wraps its error twice, and its refusal test asserts only `is_err()`

**Severity:** major
**Status:** fixed (58e27464, architect takeover)
**Filed:** 2026-12-17

## What's wrong

`src/daemon/executor/sbx_lifecycle.rs:390-405` adds a new public function, `expand_env_files`, which loops over `profile.env_file` and calls `config::sandbox_env::expand_env_file` on each entry:

```rust
pub fn expand_env_files(
    profile: &crate::config::SandboxProfile,
    home: &std::path::Path,
) -> Result<Vec<std::path::PathBuf>, String> {
    profile
        .env_file
        .iter()
        .map(|entry| {
            crate::config::sandbox_env::expand_env_file(entry, home)
                .map_err(|reason| format!("env_file entry \"{entry}\": {reason}"))
        })
        .collect()
}
```

Three problems:

1. **Placement.** `sbx_lifecycle.rs` was at its 800-line cap. Goal 3 put the expansion in `src/config/sandbox_env.rs` and asked for the hook in `create_with` to be one or two lines. The 17-line helper took the file to 819 production lines and added an allowlist line `file src/daemon/executor/sbx_lifecycle.rs 819` (`tests/hygiene_allowlist.txt`) that two hook lines would not have needed past 801–802.
2. **A doubled prefix.** `expand_env_file` already returns `env_file entry "<f>": a path is absolute or starts with ~/` (`src/config/sandbox_env.rs:65-66`), and line 402 prefixes it again. Measured at review with a probe in place of the assertion at `sbx_lifecycle_tests.rs:1602`: the create's error for `env_file = ["rel.env"]` is
   `env_file entry "rel.env": env_file entry "rel.env": a path is absolute or starts with ~/`.
3. **A weak test.** `create_with_refuses_a_relative_env_file` (`sbx_lifecycle_tests.rs:1581`) asserts `assert!(got.is_err(), …)` (line 1602). The phase's calibration section asks for the whole value. A whole-string assertion would have caught problem 2.

## What should happen

- The loop over a profile's `env_file` entries lives in `src/config/sandbox_env.rs`, beside `expand_env_file`. `sbx_lifecycle.rs` gains only the hook in `create_with` (Goal 3: "Keep the hook to one or two lines"; rustfmt may wrap a long call).
- A refused entry fails the create with `expand_env_file`'s own message, carried once: `env_file entry "rel.env": a path is absolute or starts with ~/`.
- `create_with_refuses_a_relative_env_file` compares that whole error string with `assert_eq!`, and still checks that no `create` argv was recorded.
- The `sbx_lifecycle.rs` allowlist line is re-measured to the count the gate reports. Set it to `1`, run `cargo test --test hygiene` and read the number; never use `wc -l`. Update its `# M50 10a` comment so it no longer names `expand_env_files`.

## Root cause

The per-entry expansion returns a message that already names the entry. The new caller added its own prefix without reading that message. Because the refusal test asserted only `is_err()`, nothing showed the doubled text.

## Definition of done

- [ ] `grep -c 'fn expand_env_files' src/daemon/executor/sbx_lifecycle.rs` prints `0` (prints `1` today).
- [ ] `grep -cE '^file src/daemon/executor/sbx_lifecycle.rs 80[1-4]$' tests/hygiene_allowlist.txt` prints `1` (prints `0` today; the line reads `819`).
- [ ] `sed -n '/fn create_with_refuses_a_relative_env_file/,/^}/p' src/daemon/executor/sbx_lifecycle_tests.rs | grep -c 'is_err()'` prints `0` (prints `1` today).
- [ ] `grep -cF 'env_file entry \"rel.env\": a path is absolute or starts with ~/' src/daemon/executor/sbx_lifecycle_tests.rs` prints `1` (prints `0` today).
- [ ] `create_with_refuses_a_relative_env_file` and `create_with_sets_the_profiles_environment` pass, and `cargo test --test hygiene` passes.
