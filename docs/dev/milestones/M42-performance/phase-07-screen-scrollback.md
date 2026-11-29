# Phase 07 — screen-scrollback: scrollback_rows(n) visits at most n rows

**Milestone:** M42 — Performance & concurrency
**Status:** in-progress
**Drafted:** 2026-11-29
**Depends on:** phase 06b (done)
**Estimated diff:** about +60 lines (≈15 production)
**Tags:** language=rust, kind=performance, size=xs

## Goal

This is ledger row P7. `ShellScreen::scrollback_rows(n)`
(`src/shell/screen.rs`) returns the last `n` rows that scrolled off the
screen. Today it walks **every** kept scrollback row and then keeps the
last `n` of them.
- A row is up to `[shells] scrollback_lines` long.
- Each step re-seats vt100's scrollback offset and materializes one row.
- `PtyBackend`'s screen read (`src/shell/backend.rs`) calls it while it
  holds the screen mutex, so a `read_shell_screen` with
  `scrollback: 10` on a shell with a deep buffer walks the whole buffer
  under the lock that the PTY reader needs to feed output.

After this phase it visits only the rows it returns.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **The walk.**
  1. `set_scrollback(usize::MAX)` clamps the offset to what is kept and
     reads it back as `kept = screen.scrollback()`.
  2. For each `offset` in `(1..=kept).rev()`, it calls
     `set_scrollback(offset)` and takes `screen.rows(0, cols).next()`.
     At offset `o`, that row is the `o`th scrollback row up from the
     viewport, so walking `o` downwards yields the rows oldest first.
  3. It restores `set_scrollback(0)`, then keeps the last `n` lines.
- **The last `n` rows** are exactly the offsets `min(n, kept)` down to
  `1`.
- **Existing tests:**
  - `scrollback_rows_return_what_scrolled_off` (`screen.rs` tests)
    checks all rows, the last two, `n = 0` and that the viewport is
    untouched.
  - The test at `screen.rs:~525` and
    `backend_screen_text_prepends_scrollback_rows` (`backend_tests.rs`)
    also call it.

## Required behaviour

1. **Bound the walk.** Iterate `offset` over `(1..=kept.min(n)).rev()`,
   and drop the final `lines[start..]` slice, which is no longer needed.
   Everything else stays the same: oldest first, `trim_end`, the `\n`
   join, `n = 0` returning `""`, and the viewport restored to offset 0.
2. **A visit counter for the test.** Add a `#[cfg(test)]` thread-local
   `SCROLLBACK_ROWS_VISITED: Cell<usize>`, beside the function. The loop
   bumps it once per visited row, through a `#[cfg(test)]` statement.
   - It is thread-local, so parallel tests never share it.
   - Production code carries no counter.

## Statement of work

**Closed file list.** If the compiler or a test names another file,
write down why in the Update Log before you edit it.
- `src/shell/screen.rs`: the function, the counter, and the new test in
  its test module.
- This doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

**New test** in `screen.rs`'s test module:
`scrollback_rows_visits_only_the_rows_it_returns`.
1. Build `ShellScreen::new(3, 20, 1000)` and feed it 500 numbered lines.
2. Reset the counter, then call `scrollback_rows(5)`.
3. Assert that the result is the last five scrolled-off lines, and that
   the counter reads `5`.
4. Reset the counter again, then call `scrollback_rows(10_000)`.
5. Assert that the counter equals the kept count. That count is the
   line count of the result.

On the old walk, the first counter assertion reads the full kept count,
about 497, not 5. That is the red result.

**How to work:**
1. **First edit by turn 5:** add the counter, with the bump in today's
   loop, and the new test. Run
   `cargo test --lib scrollback_rows_visits_only` once. Record in the
   Update Log the `left:` / `right:` the first counter assertion prints.
2. Bound the walk (rule 1). Run `cargo test --lib shell::screen` and
   `cargo test --lib backend_screen_text` until they pass.
3. Make a file edit at least every 10 turns.

**Running commands** (lessons from phases 02–06b):
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy`.
- **Never** background a command (`nohup … &`) and then poll it.
- **Check why a red test fails, not only that it fails.** A red result
  must show the counter assertion this doc names. Anything else is a
  test bug: fix the test first. Never re-run an unchanged test hoping
  for a different result.
- **Paste a red result only from a run you made**, at the step that
  makes it.
- The post-write lint hook can delete an import that only tests use. Put
  any test-only `use` inside the `#[cfg(test)]` item that needs it.
- **Run every acceptance command on the final tree**, after your last
  edit.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 80.

## Acceptance criteria

- [ ] The Update Log records the red result: the counter assertion's
      `left:` / `right:`, from a run made at that step.
- [ ] `scrollback_rows_visits_only_the_rows_it_returns` passes, and so do
      the three existing tests that call `scrollback_rows`.
- [ ] `grep -n '(1..=kept)' src/shell/screen.rs` prints nothing.
- [ ] **Behaviour preserved.** The lib count is the baseline plus 1. The
      baseline is phase 06b's final lib count, as recorded in its doc.
      Paste it.
- [ ] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]`** in
      production code.
- [ ] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints. A line containing
      `panicked` that ends in `... ok` is a test name, not a failure. If
      the only failure is `ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
      or `daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run that one test by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.** Every pasted output must match a real
      tool result in the session log.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
   Done when that entry is written.
2. **Implement.** Work in the "How to work" order, recording the red
   result as you make it. Done when the two `cargo test --lib` filters
   in step 2 pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**, on the final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- Bounding the loop, and the `#[cfg(test)]` counter.

## Out of scope

- Changing vt100, or what the screen read returns.
- `annotated()`, `summary()` and the other screen reads.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-29 18:35 (end-to-end verification)

**Red result (recorded at the step that made it).** With the counter in
place but the walk still unbounded, `cargo test --lib
scrollback_rows_visits_only` printed:

```
assertion `left == right` failed: must visit one row per returned row, visited 498
  left: 498
 right: 5
```

(An earlier assertion in the same first run also failed because I had the
expected window one line off — 500 lines on a 3-row screen keep 497
scrollback rows plus 3 viewport rows, so the last five are line494–line498;
I fixed the test's expectation before the counter assertion, which is the
red this phase names.)

**After bounding the walk:**

- `cargo test --lib scrollback_rows_visits_only` → `ok` (same run as below).
- `cargo test --lib shell::screen`: `test result: ok. 20 passed; 0 failed;`
  including `scrollback_rows_return_what_scrolled_off` and
  `scrollback_rows_visits_only_the_rows_it_returns`.
- `cargo test --lib backend_screen_text`:
  `test result: ok. 3 passed; 0 failed;` including
  `backend_screen_text_prepends_scrollback_rows`.

**Acceptance criteria:**

- Update Log records the red `left:` / `right:` above — done.
- New test passes; the three existing tests that call `scrollback_rows`
  (`scrollback_rows_return_what_scrolled_off`, the resize test at
  `screen.rs`, `backend_screen_text_prepends_scrollback_rows`) pass — done.
- `grep -n '(1..=kept)' src/shell/screen.rs` → no match (exit 1), output:
  `no match (exit 1)` — done.
- **Behaviour preserved.** Phase 06b's final lib count, as recorded in its
  doc: `test result: ok. 3277 passed; 0 failed; 10 ignored`. Baseline 3277
  + 1 new test = 3278. This tree's `cargo test` lib result:
  `test result: ok. 3278 passed; 0 failed; 10 ignored; 0 measured;
  0 filtered out; finished in 136.52s` — done.
- **Closed file list.** `git diff --stat` names only `src/shell/screen.rs`,
  this doc, the milestone README and `docs/dev/NEXT.md` (the two status
  mirrors) — done.
- **No new `unwrap()` / `expect()` / `panic!` / `#[allow]`** in production
  code; grep over `src/shell/screen.rs` finds none — done.

**Four gates, run once each on the final tree, in separate tool calls:**

1. `cargo fmt --all -- --check` → exit 0 (after `cargo fmt --all`), no
   output.
2. `cargo build` → `Finished \`dev\` profile [unoptimized + debuginfo]
   target(s) in 9.52s`, zero warnings.
3. `cargo clippy --all-targets --all-features -- -D warnings` →
   `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in
   14.44s`, no diagnostics.
4. `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`
   printed exactly:

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3278 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 136.52s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.38s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.24s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.37s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.84s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.73s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

No `failures:` block, no `panicked` line anywhere.

### Update — 2026-11-29 18:22 (started)

Work on phase 07 has begun. Status flipped to `in-progress` here and in the
milestone README and `docs/dev/NEXT.md`.

Task breakdown:

1. Add the `#[cfg(test)]` thread-local `SCROLLBACK_ROWS_VISITED: Cell<usize>`
   counter beside `scrollback_rows`, bump it in today's loop via a
   `#[cfg(test)]` statement, and add the new test
   `scrollback_rows_visits_only_the_rows_it_returns`. Run
   `cargo test --lib scrollback_rows_visits_only` and record the red
   `left:` / `right:` the first counter assertion prints.
2. Bound the walk to `(1..=kept.min(n)).rev()` and drop the final
   `lines[start..]` slice. Run `cargo test --lib shell::screen` and
   `cargo test --lib backend_screen_text` until they pass.
3. Meet the acceptance criteria: grep out the old range, lib count =
   baseline 3277 + 1 = 3278, closed file list via `git diff --stat`, no new
   `unwrap()`/`expect()`/`panic!`/`#[allow]` in production code.
4. Run the four gates once each on the final tree, in four separate tool
   calls with `timeout_secs: 600`, and capture the evidence in a new Update
   Log entry. Commit.
