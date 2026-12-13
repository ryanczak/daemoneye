# Bug 3 on phase-07d: criterion 3's preservation diff names `shell_exec.rs`

**Severity:** minor
**Status:** fixed (architect takeover, 2026-12-12)
**Filed:** 2026-12-12

## What's wrong

Acceptance criterion 3 says this prints nothing:

```
$ git diff --stat 57ee7821 -- Cargo.toml Cargo.lock tests/ src/cli/ src/main.rs src/ipc.rs src/config/ src/daemon/executor/dispatch_foreground.rs src/daemon/executor/shell_exec.rs
 src/daemon/executor/shell_exec.rs | 2 +-
 1 file changed, 1 insertion(+), 1 deletion(-)
```

The phase asked for a new `clear_sudo_ok(reg, id)` beside `set_sudo_ok`.
Instead, `set_sudo_ok`'s third argument became `Option<u64>`
(`src/shell/registry.rs:244`). That forced an edit to
`src/daemon/executor/shell_exec.rs:591`
(`set_sudo_ok(reg, &id, Some(now_unix()))`). To keep `registry.rs` at the
hygiene cap, the module doc comment (`registry.rs:1-3`) was also
shortened. The executor logged the deviation, but the criterion fails.
Behaviour is unchanged.

## What should happen

Criterion 3's diff prints nothing. `shell_exec.rs` matches 57ee7821, and
`set_sudo_ok` keeps its `u64` signature. The sudo record can be cleared
any way that does not change those, does not push a file over the
hygiene cap, and does not grow `tests/hygiene_allowlist.txt`. For
example, the clear could live in `session.rs`, which already imports
`with_shells`.

## Root cause

`registry.rs` had no lines to spare under the 800-line production cap,
so a separate `clear_sudo_ok` there tipped it over. The executor resolved
this by changing a shared signature instead of moving the new function.

## Definition of done

- [x] `git diff --stat 57ee7821 -- Cargo.toml Cargo.lock tests/ src/cli/ src/main.rs src/ipc.rs src/config/ src/daemon/executor/dispatch_foreground.rs src/daemon/executor/shell_exec.rs`
      prints nothing. Against the current tree it prints the
      `shell_exec.rs | 2 +-` line.
- [x] `cargo test --test hygiene --test layering --test doc_truth` passes.
