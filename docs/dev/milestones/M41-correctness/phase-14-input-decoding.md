# Phase 14 — input-decoding

**Milestone:** M41 — Correctness & reliability
**Status:** todo
**Drafted:** 2026-11-27
**Depends on:** 13
**Estimated diff:** ~150 lines
**Tags:** language=rust, kind=bugfix, size=s

## Goal

Close audit rows **C11**, **C23c** and **C17**. The first three items
below are in `src/cli/input/tty.rs`; the fourth is in
`src/shell/program_status.rs`.

1. **C11: `AsyncStdin::read_line` decodes each byte as Latin-1**
   (`b as char`).
   - The method has **no callers**: `grep -rn 'read_line()' src` finds
     only its definition and unrelated readers.
   - Every keystroke goes through `read_key`, which already decodes
     multi-byte UTF-8.
   - The fix is to delete the dead method, so the defect cannot be
     reached later.
2. **C23c: `read_sgr_mouse` does unchecked `u16` arithmetic.**
   - `cb = cb * 10 + d` and the `cx` / `cy` accumulators overflow on a
     long digit run. That panics in debug builds and wraps in release.
   - `button: cb as u8` then silently truncates a button code above 255.
3. **C23c: `read_bracketed_paste` loses bytes inside a paste.**
   - **An inner `ESC[`.** When an `ESC[` inside the paste is not the end
     marker, the `[` is never pushed back. The four look-ahead bytes can
     also swallow the start of the real `ESC[201~`, so the paste then
     runs until the 50 ms timeout and keeps the marker's tail as text.
   - **A bare ESC.** When ESC is followed by anything but `[`, the byte
     after the ESC is read and dropped.
4. **C17: OSC 7501 `decode_field` uses base64 `STANDARD`,** which
   rejects unpadded input. Programs commonly emit unpadded base64.
   - The existing test `program_status_accepts_unpadded_base64` cannot
     catch this. Its value, `YWJj`, is 4 characters long, so it needs no
     padding.

## Required behaviour

1. **`AsyncStdin::read_line` is removed.** Nothing else in `AsyncStdin`
   changes.
2. **`read_sgr_mouse` uses checked arithmetic.**
   - Each field accumulates with `checked_mul` / `checked_add` on `u16`.
     An overflow makes the sequence malformed.
   - The button converts with `u8::try_from`. A code above 255 is
     malformed.
   - A malformed sequence returns `None`, which `read_key` already turns
     into its ignore value, `Key::Char('\0')`. This is the same path a
     truncated sequence takes today.
   - Valid sequences parse exactly as before.
3. **`read_bracketed_paste` keeps every byte between the start and end
   markers, verbatim,** and stops at the first `ESC[201~` wherever it
   falls.
   - This includes one directly after another ESC or after a partial
     sequence.
   - The timeout and line-end normalisation are unchanged.
   - One shape that meets this: push every byte, and after each push
     check whether the buffer ends with the six end-marker bytes. If it
     does, truncate them and return.
4. **`decode_field` accepts base64 with or without padding.**
   - Use a `GeneralPurpose` engine on the standard alphabet, configured
     with `DecodePaddingMode::Indifferent`. These are base64 0.23 APIs:
     `base64::engine::GeneralPurpose::new(&base64::alphabet::STANDARD, base64::engine::GeneralPurposeConfig::new().with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent))`.
   - `GeneralPurpose::new` is a `const fn`, so the engine can be a
     `const`.
   - Invalid characters are still rejected, and so are the
     control-character and length rules.

## Statement of work

**Closed file list:**
- `src/cli/input/tty.rs`, whose tests are inline;
- `src/shell/program_status.rs`, whose tests are inline;
- this doc.

**Facts you need:**
- **tty tests** use `make_pipe_stdin()`, `write_bytes(&write_file, …)`
  and `read_key_bounded(&stdin)`. Copy `read_key_parses_multi_digit_mouse_coords`
  for the mouse tests, and `read_key_bracketed_paste_single_line` for the
  paste tests.
- **The ignore value.** `read_key_malformed_mouse_sequence_is_ignored`
  shows that a malformed mouse sequence yields `Some(Key::Char('\0'))`.
- **program_status tests** use `status(line)`; see
  `program_status_accepts_unpadded_base64`. `YWI` is `ab` unpadded; its
  padded form is `YWI=`.

**Edit order:**
1. **Your first tool call is an edit** that adds the six tests below.
   They all compile against today's code.
2. **Run them once, together:**
   `cargo test --lib -- read_key_sgr_mouse_with read_key_bracketed_paste_keeps program_status_accepts_truly_unpadded`
   - It must report **6 failed**. Paste that run's failure list and its
     `test result:` line verbatim, **into the breakdown entry, in the
     same edit**.
3. **The fixes.** Run the same command again: **6 passed**.

**Budget:** you have **1200 turns**; use them efficiently.

## Tests

| Test | File | Input → expected | Today |
|---|---|---|---|
| `read_key_sgr_mouse_with_an_overflowing_field_is_ignored` | `tty.rs` | `\x1b[<99999;1;1M` → `Some(Key::Char('\0'))` | red: overflow panic |
| `read_key_sgr_mouse_with_an_overflowing_coordinate_is_ignored` | `tty.rs` | `\x1b[<0;70000;1M` → `Some(Key::Char('\0'))` | red: overflow panic |
| `read_key_sgr_mouse_with_a_button_past_u8_is_ignored` | `tty.rs` | `\x1b[<300;1;1M` → `Some(Key::Char('\0'))` | red: button 44 |
| `read_key_bracketed_paste_keeps_an_inner_escape_sequence` | `tty.rs` | `ESC[200~` `a ESC[1m b` `ESC[201~` → `Paste("a\x1b[1mb")` | red |
| `read_key_bracketed_paste_keeps_the_byte_after_a_bare_escape` | `tty.rs` | `ESC[200~` `a ESC q b` `ESC[201~` → `Paste("a\x1bqb")` | red: the `q` is dropped |
| `program_status_accepts_truly_unpadded_base64` | `program_status.rs` | `state=done:title=YWI` → title `Some("ab")` | red: rejected |

Write the paste payloads as byte vectors or `b"..."` literals, using
`\x1b` for ESC.

## Acceptance criteria

- [ ] **All six tests pass, and the one red run is pasted.** The step-2
      run is pasted **as output** copied from its tool result. It
      reports `6 failed` and comes before the first production edit.
      **Paste only runs you made**: a run described but not in the
      session log is treated as fabricated.
- [ ] **`read_line` is gone.** This prints **0**:
      `grep -c 'pub async fn read_line' src/cli/input/tty.rs`
- [ ] **No unchecked accumulation is left.** This prints **0**:
      `grep -cE '(cb|cx|cy) \* 10' src/cli/input/tty.rs`
- [ ] **Mutation run, pasted as output.** Using an edit, put back
      `button: cb as u8` in place of the checked conversion, in **both**
      the `M` and the `m` arms. Run
      `cargo test --lib read_key_sgr_mouse_with_a_button_past_u8_is_ignored`
      once; it must fail. Undo the mutation, then run `git diff --stat`.
- [ ] **No test was removed.** This prints nothing:
      `B=$(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-14-input-decoding.md); for f in src/cli/input/tty.rs src/shell/program_status.rs; do LC_ALL=C comm -23 <(git show $B:$f | grep -A2 '#\[\(tokio::\)\?test' | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u) <(grep -A2 '#\[\(tokio::\)\?test' $f | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u); done`
- [ ] **Counts:** the lib suite reports exactly **3313 passed**
      (3307 + 6).
- [ ] **Closed file list:**
      `git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-14-input-decoding.md)`
      names only the files listed above, plus the milestone README and
      `docs/dev/NEXT.md` status mirrors.
- [ ] **All four gates pass,** each run once, in four separate tool
      calls. Paste **each** `test result:` line, copied, not summed.

## Spec

1. **Break down.** Write the six tests and run them red (edit-order
   steps 1 and 2). Then write a numbered task list and the pasted red run
   into one Update Log entry, in one edit. Done when that entry is
   written.
2. **Implement.** Done when the step-3 command reports 6 passed.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls. Paste into a new Update Log entry:
   - each `test result:` line;
   - the mutation run, **as output copied from its tool result**;
   - the comm output.

   Done when the entry is written and the tree is committed.

## Authorizations

- The edits in the closed file list, including the removal of
  `AsyncStdin::read_line`.

## Out of scope

- Filtering escape sequences out of a paste. The paste keeps what the
  terminal sent; what the editor does with ESC is unchanged.
- `read_key`'s UTF-8 path.
- Mouse modes other than SGR.

## Update Log

<!-- entries below this line -->
