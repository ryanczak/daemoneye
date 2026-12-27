# Bug 1 on phase-07a: the reviewer brief's diff cut panics inside a multi-byte character

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-27, `d804dcf2`)
**Filed:** 2026-12-27

## What's wrong

1. **The cut panics at the case the spec names.** `cut_diff` (`src/factory/roles.rs:429`) slices the diff at the raw cap before it looks for a char boundary:

   ```rust
   let mut head = String::from(&diff[..REVIEW_DIFF_CAP]);      // roles.rs:433
   while !diff.is_char_boundary(head.len()) {
       head.pop();
   }
   ```

   `&diff[..200_000]` panics when byte 200_000 falls inside a character, so the `while` loop never gets to run. The reviewer ran a copy of `cut_diff` on `"x".repeat(100_001) + "é".repeat(100_000) + "y".repeat(99_999)`:

   ```
   end byte index 200000 is not a char boundary; it is inside 'é' (bytes 199999..200001 of string)
   ```

   The Behaviour section says the cut "falls on a char boundary, so a multi-byte character at the cap never panics". The marker's count, `diff.len() - REVIEW_DIFF_CAP` (`roles.rs:439`), also ignores the bytes a boundary search would drop from the head.

2. **The spec test does not test that case.** `the_reviewer_brief_never_carries_a_transcript` builds `"x".repeat(100_000) + "é".repeat(100_000) + "y".repeat(100_000)` (`src/factory/roles_tests.rs:267`). Its `é`s start at byte 100_000 and take two bytes each, so byte 200_000 = 100_000 + 2 × 50_000 is a char boundary. The spec asked for "a 300_000-byte diff whose byte 200_000 falls inside a multi-byte character". The test passes only because its diff misses the case, and the Update Log claims the requirement is met. The test also ends with dead code that checks nothing (`roles_tests.rs:297-304`, the `strict` brief).

3. **`review_log_entry` does not start with a newline.** The Behaviour section says "The entry starts and ends with a newline". The entry starts with `### Review —` (`roles.rs:384-388`), and no test checks the start.

4. **A finding's `file` keeps its control characters.** `finding_line` (`roles.rs:370-372`) puts `f.file` into the entry unfiltered. The Behaviour section says "Every text the model wrote has its control characters removed, except `\n`". The model writes `file`, and a `\n` in it would also break the one-line-per-finding rule.

## What should happen

The phase doc's Behaviour section, under "The review's Update Log entry" and "The briefs":
- the cut never panics, wherever the cap falls;
- the head ends on a char boundary at or below `REVIEW_DIFF_CAP`;
- the marker gives the number of bytes not shown;
- the log entry starts and ends with `\n`;
- every model-written text in it, `file` included, has its control characters removed, and each finding stays on one line.

## Root cause

- `cut_diff` makes the boundary search depend on a slice that has already panicked: indexing a `str` by a byte range checks the boundary first.
- The spec test's diff puts the cap on an even offset inside a run of two-byte characters, so it never reaches the panicking path.
- `review_log_entry` opens its buffer with the heading.
- `finding_line` filters only `summary`.

## Definition of done

- [ ] `grep -c 'is_char_boundary(REVIEW_DIFF_CAP)' src/factory/roles_tests.rs` prints at least 1. `the_reviewer_brief_never_carries_a_transcript` asserts that its own diff's byte `REVIEW_DIFF_CAP` is **not** a char boundary, then cuts it with no panic. It checks that the result holds `[diff cut: ` and is under 210_000 bytes, and that the number in the marker equals the diff's length minus the bytes of the diff the brief shows. Today this prints 0.
- [ ] `grep -cF '&diff[..REVIEW_DIFF_CAP]' src/factory/roles.rs` prints 0: no slice at the raw cap. Today this prints 1.
- [ ] `grep -c 'let mut strict' src/factory/roles_tests.rs` prints 0: the dead tail of that test is gone. Today this prints 1.
- [ ] `grep -cF "entry.starts_with('\n')" src/factory/roles_tests.rs` prints 1, and `the_review_log_entry_reads_as_markdown` passes. Today this prints 0.
- [ ] `grep -cE 'file: "[^"]*\\u\{' src/factory/roles_tests.rs` prints at least 1. In `the_review_log_entry_reads_as_markdown`, a finding's `file` holds a control character (and a `\n`). The test asserts that the entry has no control character other than `\n`, and that this finding stays on one line. Today this prints 0.
- [ ] With today's `&diff[..REVIEW_DIFF_CAP]` slice put back, `cargo test --lib the_reviewer_brief_never_carries_a_transcript` fails with the char-boundary panic. With the fix restored, it passes. A new Update Log entry pins both `test result:` lines.
- [ ] All four gates pass, and both allowlists are unchanged.
