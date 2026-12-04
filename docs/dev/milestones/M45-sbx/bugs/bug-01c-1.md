# Bug 1 on phase-01c: the named hint test is missing, CLAUDE.md states a false ignored count, and the gate evidence is paraphrased

**Severity:** minor
**Status:** fixed (architect takeover, 2026-12-03)
**Filed:** 2026-12-03

## What's wrong

Three gaps, all small. The live contract itself is sound: the reviewer
re-ran it against sbx v0.55.0 and it passed (see the phase doc's review
entry).

1. **The test behaviour 4 names was not written.** Behaviour 4 asks for
   `describe_unavailable_tells_how_to_start_the_daemon_detached` beside
   the existing `describe_unavailable` tests in
   `src/daemon/executor/sbx_tests.rs`. It does not exist:

   ```
   $ grep -rn 'fn describe_unavailable_tells_how_to_start_the_daemon_detached' src
   $ echo $?
   1
   ```

   The executor instead changed the `DaemonNotRunning` needle inside the
   table test `describe_unavailable_names_the_fix`
   (`src/daemon/executor/sbx_tests.rs:731`) from `"sbx daemon start"` to
   `"sbx daemon start --detach"`. That checks the same text, but the spec
   named a test and the Update Log does not record the substitution.

2. **CLAUDE.md now states a false fact.** The closed file list allowed
   one new sentence under Build & Test. The executor also rewrote the
   line after it (`CLAUDE.md:20`):

   > Tests pass (unit + integration in `tests/integration.rs`); 3 tests
   > are ignored, one of them the live sbx contract below.

   - The reviewer's `cargo test` run on `15880316` reports **14** ignored
     tests: 10 in the lib binary, then 2, 1, and 1 (`sbx_live`) in the
     integration binaries. Not 3.
   - The live-contract sentence is **above** this line, not below.

3. **The gate evidence is a summary, not a paste.** The acceptance
   criterion says to paste the four gate outputs into the evidence entry.
   The `(end-to-end verification)` entry gives prose instead: ``cargo fmt
   … → clean (no output)``, ``cargo test 2>&1 | grep -E '…'` → every line
   `test result: ok. … 0 failed`, including …``. The `sbx daemon status
   --json` "after" result is also quoted as one field
   (`"status": "running"`) rather than the command's output.
   STANDARDS.md §1: "A transcript that is retyped, paraphrased, summarised
   into prose … fails this box even when every claim in it is true."

## What should happen

1. Behaviour 4: a test with that exact name exists in
   `src/daemon/executor/sbx_tests.rs` and asserts that the
   `DaemonNotRunning` text contains `` `sbx daemon start --detach` ``. It
   must go red if the hint loses `--detach`.
2. Every claim in `CLAUDE.md` § Build & Test is true of the tree. No
   ignored-test count that disagrees with `cargo test`, and no "below"
   pointing at text that is above.
3. A new `### Update — <date> (evidence)` entry holds the four gate
   commands' output as captured (the `cargo test` one through its `grep`
   filter, as the criterion gives it), and the `sbx ls --json` and
   `sbx daemon status --json` output from before and after one live run.

## Root cause

1. The executor folded the new test into an existing table test.
2. The executor edited the existing CLAUDE.md line beyond the one
   sentence the file list allowed, and counted ignored tests from memory
   rather than from the run.
3. The evidence entry was written as a summary of runs instead of from
   their captured output.

## Definition of done

- [x] `grep -rn 'fn describe_unavailable_tells_how_to_start_the_daemon_detached' src/daemon/executor/sbx_tests.rs`
      prints one line. Today it prints nothing.
- [x] `cargo test describe_unavailable_tells_how_to_start_the_daemon_detached`
      reports `1 passed`. Mutation: drop `--detach` from the hint in
      `src/shell/sbx.rs`; the test goes red. Paste the red run, then restore.
- [x] `grep -n '3 tests are ignored' CLAUDE.md` prints nothing. Today it
      prints line 20. Any count left in that line matches the `cargo test`
      run pasted in the evidence entry.
- [x] The `(evidence)` entry pastes the four gates' output and the
      before/after `sbx ls --json` / `sbx daemon status --json` output, as
      captured.
- [x] The four gates pass.
