# Phase 08 — recall

**Milestone:** M41 — Correctness & reliability
**Status:** todo
**Drafted:** 2026-11-27
**Depends on:** 07
**Estimated diff:** ~80 lines
**Tags:** language=rust, kind=bugfix, size=s

## Goal

Close audit row **C16**. Both defects are in `src/daemon/context/recall.rs`,
and the architect probed both with a scratch test on 2026-11-27, since
reverted:
- the stemming fallback on `"A" + 2000 × x` returned **2001 chars**,
  with no `…`;
- `build_excerpt("\u{130}"×50 + "needle", "needle", 10)` **panicked**;
- `build_excerpt("\u{130}"×30 + "needle" + "z"×30, "needle", 5)`
  returned `"…zzzzzzzzzzz"`, without `needle`.

The defects:

1. **The stemming-only fallback returns the whole message.** When a BM25
   hit has no literal query term in its content or tool results,
   `choose_excerpt` calls `build_excerpt(&msg.content, &msg.content, EXCERPT_HALF)`.
   That passes the whole content as the "query".
   - `query_chars` is then the whole length, so the window is the
     entire message, however long.
   - When the content has an upper-case letter, `find` misses, so the
     match index is 0, and the result is the same.
   - Every other excerpt is bounded to about 2 × `EXCERPT_HALF`
     (200) chars.
2. **`build_excerpt` panics when lower-casing changes the char count.**
   It finds the match in `content.to_lowercase()` and counts chars
   there, but slices the **original** `chars`.
   - Some chars lower-case to more than one char. `'İ'` (U+0130)
     becomes `"i̇"`, which is 2 chars. So the lower-cased index can run
     past the original's.
   - The window then lands in the wrong place.
   - When the match is near the end, `start > end`, and
     `chars[start..end]` panics.
   - The existing `build_excerpt_is_multibyte_safe` covers multibyte
     bytes (`é`), but not a change in char count.

## Required behaviour

1. **The stemming-only fallback excerpts the head.** With no literal
   match, the excerpt is the first `2 × EXCERPT_HALF` chars of the
   content.
   - When the content is longer than that, `…` is appended.
   - A content that is short enough is returned whole, as today.
   - No query-as-content call remains.
2. **The window is in the original's chars, and nothing panics.** The
   excerpt is `±half` chars of the **original** content, around the
   first case-insensitive match.
   - The matched original text is inside it.
   - For any content and query it returns without a panic. A query
     that does not match takes the head, as today's `unwrap_or(0)`
     does.
   - How you map a lower-cased position back to an original char index
     is yours. One way is to lower-case char by char and keep each
     char's original index.
3. **Unchanged:**
   - the four existing `build_excerpt_*` tests;
   - the tool-result label;
   - masking and truncation.

## Statement of work

**Closed file list:** `src/daemon/context/recall.rs` and this doc.

**Gotchas:**
- **`build_excerpt` and `choose_excerpt` are private.** Test them from
  `recall.rs`'s own test module. It already has `make_msg(role, content,
  turn)` and `make_msg_with_result`.
- **`'İ'` is U+0130.** Write it as `'\u{130}'` in the test, so the file
  stays readable.

**Edit order:**
1. **Your first tool call is an edit** adding all three tests below to
   `recall.rs`'s test module. They compile against today's code.
2. **Run them once, together:**
   `cargo test --lib -- stemming_only_match_returns_a_bounded_head_excerpt build_excerpt_survives_case_folding_that_grows build_excerpt_window_is_in_original_chars`
   - It must report **3 failed**:
     - the first on its length assertion;
     - the second on the slice panic;
     - the third on its equality assertion.
   - Paste that run's failure list and its `test result:` line
     verbatim. It is the red evidence for all three tests.
   - If a test fails for another reason, fix the test and rerun.
3. **The fix** in `build_excerpt` and `choose_excerpt`.
4. **The same command again:** **3 passed**.

**Budget:** you have **1200 turns**; use them efficiently.

## Tests

All tests are in the `recall.rs` test module.

| Test | Asserts | Today |
|---|---|---|
| `stemming_only_match_returns_a_bounded_head_excerpt` | `choose_excerpt` on a `user` message whose content is `"A"` followed by 2000 × `x`, with terms `["zzz"]` (no literal match): the excerpt starts with `"Axx"`, ends with `…`, and has at most `2 * EXCERPT_HALF + 1` chars | red: 2001 chars |
| `build_excerpt_survives_case_folding_that_grows` | `build_excerpt(&("\u{130}".repeat(50) + "needle"), "needle", 10)` (the match at the very end) returns without panicking, and the result contains `needle` | red: panic (`start > end`) |
| `build_excerpt_window_is_in_original_chars` | `build_excerpt(&("\u{130}".repeat(30) + "needle" + &"z".repeat(30)), "needle", 5)` equals exactly `"…" + "\u{130}".repeat(5) + "needle" + "zzzzz" + "…"` | red: a wrong window, without `needle` |

## Acceptance criteria

- [ ] **All three tests pass, and the one red run is pasted.** The step-2
      run is pasted **as output** copied from its tool result. It
      reports `3 failed` and comes before the first production edit.
      The reviewer finds it in the session log by its
      `test result: FAILED. 0 passed; 3 failed` line. **Paste only
      runs you made**: a run described but not in the log is treated
      as fabricated.
- [ ] **One mutation run, pasted as output.** Restore the
      query-as-content call in `choose_excerpt`'s fallback, using an
      edit. Run
      `cargo test --lib stemming_only_match_returns_a_bounded_head_excerpt`
      once; it must fail. Undo the mutation with an edit, then run
      `git diff --stat`.
- [ ] **No query-as-content call.** This prints **0** (it prints 1
      today):
      `grep -c 'build_excerpt(&msg.content, &msg.content' src/daemon/context/recall.rs`
- [ ] **The existing excerpt tests pass unchanged.** This prints
      nothing:
      `LC_ALL=C comm -23 <(git show $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-08-recall.md):src/daemon/context/recall.rs | grep -A2 '#\[\(tokio::\)\?test' | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u) <(grep -A2 '#\[\(tokio::\)\?test' src/daemon/context/recall.rs | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u)`
- [ ] **Counts:** the lib suite reports exactly **3260 passed**
      (3257 + 3).
- [ ] **Closed file list:**
      `git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-08-recall.md)`
      names only `recall.rs`, this doc, and the milestone README and
      `docs/dev/NEXT.md` status mirrors.
- [ ] **All four gates pass,** each run once and separately.

## Spec

1. **Break down.** Write the three tests and run them red together
   (edit-order steps 1 and 2). Then write a numbered task list into an
   Update Log entry. Done when that entry is written.
2. **Implement.** Done when the step-4 command reports `3 passed`.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates, once each. Paste into
   a new Update Log entry:
   - each `test result:` line;
   - the red run and the mutation run, **as output copied from tool
     results**;
   - the comm output.

   Done when the entry is written and the tree is committed.

## Authorizations

- Edits to `recall.rs`.

## Out of scope

- BM25 ranking, `matches_content`, and `truncate_to_limit`.
- The other `to_lowercase` callers outside `recall.rs`.

## Update Log

<!-- entries below this line -->
