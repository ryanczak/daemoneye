# Bug 1 on phase-07c: compact_history panics on a short history over the cap

**Severity:** major
**Status:** fixed (161d7d1d, takeover)
**Filed:** 2026-12-27

## What's wrong

`compact_history` (`src/factory/role_loop.rs`) computes `last = history.len().saturating_sub(2)` and then iterates `history[1..last]`. When the history holds one or two messages, `last` is 0, and the range `1..0` panics. A history of one message (the brief alone, on the first turn) or two (the brief plus a reminder after a call-free reply) reaches that slice whenever its bytes are over the cap. That happens with a brief over 600 KB, which a reviewer brief carrying a large diff can reach.

Reproduced with a throwaway test that builds a 700 000-byte brief and calls `compact_history(&mut [brief], 600_000)`:

```
thread 'factory::role_loop::tests::an_oversized_brief_alone_is_left_as_it_is' panicked at src/factory/role_loop.rs:460:25:
slice index starts at 1 but ends at 0
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5281 filtered out; finished in 0.00s
```

## What should happen

The phase spec (§ Compaction): "When nothing more can be elided, the history is left as it is." A history with no elidable message between the brief and the last two must come back unchanged, with no panic. A panic in the loop would take down the factory run's task.

## Root cause

The elidable window `1..len-2` is empty or inverted for `len < 3`. The slice range does not guard that case.

## Definition of done

- [x] `grep -c 'fn an_oversized_brief_alone_is_left_as_it_is' src/factory/role_loop_tests.rs` prints 1. It prints 0 today.
- [x] `an_oversized_brief_alone_is_left_as_it_is` passes. It covers a one-message history and a two-message history (brief plus reminder), each over the cap, each left unchanged.
- [x] The phase's ten named tests and all four gates still pass.
