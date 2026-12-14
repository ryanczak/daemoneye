# Bug 2 on phase-07a: the `sbx.rs` allowlist line was left at 953; the gate counts 947

**Severity:** minor
**Status:** fixed (architect takeover, 2026-12-14, b4fac77e)
**Filed:** 2026-12-14

## What's wrong

`tests/hygiene_allowlist.txt:28` still reads `file src/shell/sbx.rs 953`. After the
`command_timeout` move, the hygiene gate counts 947 production lines in `src/shell/sbx.rs`.
The reviewer measured this by lowering the line to 900 for one run; the gate printed:

```
file src/shell/sbx.rs 947    # grew past its allowlisted 900
```

The Update Log says the line was "left at 953 since the gate only fails growth".

## What should happen

The phase doc's *Scope* and *Gotchas* say: "the `sbx.rs` count **down** to what the gate
reports" and "set its allowlist line to the count the gate reports". The CLAUDE.md rule
is that allowlist counts never grow. A stale, higher count leaves six lines of room for
`sbx.rs` to grow again without the gate noticing.

## Root cause

The gate fails a file that grows past its allowlisted count. It does not fail one that
shrinks below it, so a stale higher count passes silently. The count was not updated.

## Definition of done

- [x] `grep -c '^file src/shell/sbx.rs 947$' tests/hygiene_allowlist.txt` prints `1`. It
      prints `0` against the current tree.
- [x] `cargo test --test hygiene` passes.
