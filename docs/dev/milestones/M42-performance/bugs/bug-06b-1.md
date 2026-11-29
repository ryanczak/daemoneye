# Bug 1 on phase-06b: the "began before the tail" test passes with the pre-fill removed

**Severity:** major
**Status:** fixed (architect takeover, 2026-11-29)
**Filed:** 2026-11-29

The production code is correct, and all four gates pass. At review they
gave fmt clean, build clean, clippy clean, and lib `3277 passed` (3274 + 3),
with the other binaries at 2, 6, 19, 16, 45, 13, 8, 8, 0. The red result is
real. The session log's turn-44 result
(`.rexymcp/sessions/session-phase-06b-6b0c622a.jsonl`, PID 873349) shows
it. The reviewer also reproduced it on a splice of the 304c78e4
`shells.rs`, with the new tests kept:

```
thread 'daemon::server::shells::tests::shell_log_read_reads_only_the_tail_of_a_large_cast' (929252) panicked at src/daemon/server/shells_tests.rs:347:56:
called `Result::unwrap()` on an `Err` value: "no recording named s5-3 (stream did not contain valid UTF-8); /logs lists them"
test result: FAILED. 6 passed; 1 failed; 0 ignored; 0 measured; 3280 filtered out; finished in 0.36s
```

This bounce is about the second shells test only.

## What's wrong

`shell_log_read_drops_a_command_that_began_before_the_tail`
(`src/daemon/server/shells_tests.rs:358`) is the only guard for the phase's
named trap. The trap is a record whose `first_byte` lies in the skipped
bytes. Without the guard, that record opens on the tail's first line with
a start of event 0. **The test cannot catch it.**

The reviewer removed the pre-fill from `read_shell_log`, which is this
block in `src/daemon/server/shells.rs`:

```rust
    starts.resize_with(
        records
            .iter()
            .take_while(|r| r.first_byte < tail.start)
            .count(),
        || None,
    );
```

Every `shell_log_read_*` test still passed:

```
test daemon::server::shells::tests::shell_log_read_drops_a_command_that_began_before_the_tail ... ok
...
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 3280 filtered out; finished in 0.08s
```

A secondary point, from the same fixture: `early`'s `end_byte` is `end1`, so
its window contains `late`'s. The fixture has two overlapping records. A
recording never holds overlapping records.

## What should happen

The phase doc, § New tests, says this test must assert that "`commands`
holds only the second record". The doc's Facts name the trap it pins. A
test pins a rule only if it fails when that rule is removed (STANDARDS.md
§3; review skill §5).

## Root cause

The test calls with `cap = 256`, so the tail bound is the 1 MiB floor. The
tail holds about 14 000 `"o"` events of 60 bytes, and the cap then drops
all but the last few. Without the pre-fill, the mis-opened `early` record
gets event 0. Event 0 is among the dropped events, so
`commands.retain(|c| c.event >= dropped)` (`shells.rs`, the cap block)
removes it. That is the right outcome for the wrong reason. The cap hides
the trap.

The spec caused this. Its sketch, a ~1.4 MB body with `cap = LOG_READ_CAP`,
never skips, because the tail bound is 16 MiB. The executor saw that and
recorded it, then chose a cap whose drops hide the rule. Any fixture whose
tail output exceeds `cap` has the same blind spot. The trap shows only when
the tail is skipped **and** the cap drops nothing.

## How to fix

The reviewer ran this fixture as a probe. It failed with the pre-fill
removed and passed on HEAD. Afterwards the reviewer deleted it.

- The body is long in bytes and short in output:
  - 100 `"o"` lines of `"early"`;
  - 12 000 `[1.0, "m", "<100 × z>"]` lines, about 1.3 MB, which parse but
    make no events;
  - `"A"` and `"B"` `"o"` lines;
  - a `"LAST"` `"o"` line.
- `early` is `[header end, end of its 100 lines)`, and `late` is
  `[A line start, after B)`.
- It calls `read_shell_log(dir.path(), id, 256)`.

Result with the pre-fill removed:

```
  left: [(0, "early"), (0, "late")]
 right: [(0, "late")]
test result: FAILED. 0 passed; 1 failed; ...
```

On HEAD it gives `test result: ok. 1 passed`, with `truncated` true and
3 events, so the cap dropped nothing.

You may rework the existing test as you see fit. It must:
- skip the tail;
- drop nothing by the cap;
- keep the two records' windows disjoint.

The lib count stays 3277.

## Definition of done

- [x] With the pre-fill block above deleted from `read_shell_log`,
      `cargo test --lib shell_log_read_drops_a_command_that_began_before_the_tail`
      FAILS, showing `early` in `commands`. Restore the block afterwards.
      This passes on the current tree, which is the bug. Paste the failing
      run.
- [x] On the restored tree the test passes. It asserts `log.truncated`,
      and that no event was dropped by the cap.
- [x] `early`'s `end_byte` is at or before `late`'s `first_byte`.
- [x] Lib count is exactly 3277. Every other binary is unchanged: 2, 6,
      19, 16, 45, 13, 8, 8, 0.
- [x] `git diff --stat` against the bounce commit names only
      `src/daemon/server/shells_tests.rs`, this bug, the phase doc and the
      status mirrors.
- [x] All four gates pass.
