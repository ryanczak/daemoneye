# Phase 06b — shell-log-tail: read_shell_log reads only a large cast's tail

**Milestone:** M42 — Performance & concurrency
**Status:** in-progress
**Drafted:** 2026-11-29
**Depends on:** phase 06 (done)
**Estimated diff:** about +150 lines (≈40 production)
**Tags:** language=rust, kind=performance, size=s

## Goal

This is ledger row P6's last item. The phase split from phase 06 at
drafting.

`read_shell_log` (`src/daemon/server/shells.rs`) backs the log viewer's
`ShellLogRead` request, which runs through `spawn_blocking`. Today it
calls `std::fs::read_to_string` on the whole `.cast` recording, and only
then drops the oldest events until at most `cap` (`LOG_READ_CAP`, 4 MiB)
bytes of output remain. A recording of a long-lived shell can be
hundreds of megabytes, and all of it is read into memory to keep 4 MiB.

After this phase, it reads the header line plus at most a bounded tail
of the file, and then applies the same cap.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **`read_shell_log(dir, id, cap) -> Result<ShellLogData, String>`** does
  these things in order:
  1. It validates the id.
  2. It reads the cast with `read_to_string`. On failure it returns
     `Err("no recording named {id} ({e}); /logs lists them")`.
  3. It parses the first line as `CastHeader`.
  4. It loads the `MetaIndex` records. Their `first_byte` / `end_byte`
     are **absolute** byte offsets into the cast.
  5. It walks the remaining lines with a running absolute `offset` that
     starts just after the header.
     - Each record "opens" when a line's start passes its `first_byte`.
     - An `"i"` line inside a record's window marks where its command
       starts.
     - Each `"o"` line becomes an event.
  6. It drops the oldest events past `cap`, and the commands that began
     in them, and sets `truncated`.
- **The trap when the walk starts late.** The open loop is
  `while starts.len() < records.len() && line_start >= records[starts.len()].first_byte`.
  If the walk starts partway into the file, every record whose
  `first_byte` lies before the walk's start opens on the first line,
  with a start of event 0. That is wrong. Those records began in the
  bytes that were never read, so they must get `None` before the walk.
  That matches today's rule that commands which began in dropped events
  go with them.
- **Tests** are in `src/daemon/server/shells_tests.rs`, built on the
  `two_command_recording(id, indexed)` fixture:
  - `shell_log_read_returns_events_and_where_each_command_begins`;
  - `shell_log_read_marks_at_the_output_when_nothing_was_typed`;
  - `shell_log_read_refuses_what_it_cannot_read`;
  - `shell_log_read_drops_the_oldest_events_past_the_cap`, which calls
    with `cap = 17`;
  - `shell_log_read_matches_each_command_to_its_own_start_across_many_commands`.
- **`src/daemon/server/shells.rs` is 789 lines** against the hygiene
  gate's 800-production-line cap. Put the new reading code in
  `src/shell/log.rs`, the asciicast module. Its tests go in
  `src/shell/log_tests.rs`, and the function is re-exported through
  `src/shell/mod.rs`'s `pub use log::{…}`.

## Required behaviour

1. **`pub fn read_cast_tail(path: &Path, tail_bytes: u64) -> std::io::Result<CastTail>`**
   in `src/shell/log.rs`. `CastTail` is `{ header: String, start: u64,
   text: String, skipped: bool }`.
   1. Open the file. Read the first line through a `BufReader` with
      `read_until(b'\n')`, as bytes, and stop at 64 KiB. That line is
      `header`.
   2. Let `body` be the byte offset just after the header, and `len` the
      file length.
      - If `len - body <= tail_bytes`, read from `body` to the end:
        `start = body`, `skipped = false`.
      - Otherwise, seek to `len - tail_bytes` and skip forward past the
        next `\n`, discarding the partial line. Set `start` to the
        offset just after that `\n`, and `skipped = true`.
   3. Read from `start` to the end. Convert the header and the text
      with `String::from_utf8_lossy`. A tail never fails on bytes it
      did not read, and a bad byte it did read becomes U+FFFD in a line
      that then fails to parse and is skipped, as before.
2. **`read_shell_log` uses it.**
   - The bound is `tail_bytes = (cap as u64).saturating_mul(4).max(1 << 20)`.
     The ×4 allows for JSON escaping and per-event framing. The 1 MiB
     floor keeps small fixtures, including the `cap = 17` test, read
     whole.
   - Each line keeps its absolute offset: the walk's running offset
     starts at `start`.
   - Before the walk, push `None` into `starts` for every record whose
     `first_byte < start`.
   - `truncated` is `skipped || dropped > 0`.
   - An open failure keeps today's `"no recording named {id} ({e}); /logs lists them"`
     message. A header that does not parse keeps its message.
   - Everything else is unchanged.

## Statement of work

**Closed file list.** If the compiler or a test names another file,
write down why in the Update Log before you edit it.
- `src/shell/log.rs`, `src/shell/log_tests.rs`, `src/shell/mod.rs` (the
  re-export).
- `src/daemon/server/shells.rs` (`read_shell_log`) and
  `src/daemon/server/shells_tests.rs`.
- `tests/hygiene_allowlist.txt`, only if `tests/hygiene.rs` reports
  `shells.rs` over its cap. In that case, add one `file` line with the
  measured count and a comment naming this phase. A new entry with a
  stated reason is accepted. Record it in the Update Log.
- This doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

**New tests:**
- **`shells_tests.rs`:** `shell_log_read_reads_only_the_tail_of_a_large_cast`.
  This is the red test.
  1. Write a cast with this content, in order:
     - a header line;
     - one early line holding raw invalid UTF-8 bytes (`b"[0.0, \"o\", \"\xff\xfe\"]\n"`);
     - 20 000 lines of `[0.5, "o", "<60 × 'x'>"]\n`, about 1.4 MB, so
       the body is larger than the 1 MiB floor;
     - a last line `[9.0, "o", "LAST"]\n`.
  2. Call `read_shell_log(&dir, id, 1024)`. Write no meta index for
     this recording.
  3. Assert all of the following:
     - it is `Ok`;
     - `truncated` is true;
     - the last event's data is `"LAST"`;
     - the total event data is at most 1024 bytes.

  On the old code, `read_to_string` fails on the invalid bytes, and the
  call returns `Err("no recording named …")`.
- **`shells_tests.rs`:** `shell_log_read_drops_a_command_that_began_before_the_tail`.
  - Use the same kind of large cast, plus a `MetaIndex` with two records:
    - one whose `first_byte` is in the skipped region;
    - one whose `first_byte` is the start of a line near the end.
  - Call `read_shell_log(&dir, id, LOG_READ_CAP)`. Assert that
    `commands` holds only the second record, at the event index of its
    first line.
- **`log_tests.rs`:** `read_cast_tail_skips_to_a_line_boundary`.
  - With a small `tail_bytes` on a file of numbered lines:
    - `header` is the first line;
    - `skipped` is true;
    - `start` is a line-start offset (the byte before it is `\n`);
    - `text` begins with a whole line.
  - With `tail_bytes` at least the body's length: `skipped` is false,
    and `start` is the byte just after the header.

**How to work:**
1. **First edit by turn 5:** add `shell_log_read_reads_only_the_tail_of_a_large_cast`.
   Run `cargo test --lib shell_log_read_reads_only_the_tail` once.
   Record in the Update Log that it fails on the `Ok` assertion with a
   "no recording named" error that names invalid UTF-8.
2. Add `read_cast_tail` with its test, then change `read_shell_log`
   (rule 2). Add the second shells test. Run
   `cargo test --lib server::shells` and `cargo test --lib shell::log`
   until they pass.
3. Run `cargo test --test hygiene` once.
4. Make a file edit at least every 10 turns.

**Running commands** (lessons from phases 02–06):
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy`.
- **Never** background a command (`nohup … &`) and then poll it.
- **Check why a red test fails, not only that it fails.** A red result
  must show the message this doc names. Anything else is a test bug: fix
  the test first. Never re-run an unchanged test hoping for a different
  result.
- **Paste a red result only from a run you made**, at the step that
  makes it. Phase 05 bounced for pasting one that was never run.
- **Run every acceptance command on the final tree**, after your last
  edit.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 150.

## Acceptance criteria

- [ ] The Update Log records the red result, with the message this doc
      names, from a run made at that step.
- [ ] All three new tests pass on the final tree, and so does every
      existing `shell_log_read_*` test, unchanged.
- [ ] `grep -n 'read_to_string' src/daemon/server/shells.rs` prints no
      line inside `read_shell_log`. Paste the function's first 20 lines.
- [ ] **Behaviour preserved.** The lib count is the baseline plus 3. The
      baseline is phase 06's final lib count, as recorded in its doc.
      Paste it.
- [ ] `cargo test --test hygiene` passes.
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

- Adding `read_cast_tail` / `CastTail`, and changing how `read_shell_log`
  reads its file.

## Out of scope

- The AI tool `read_shell_log`
  (`src/daemon/executor/knowledge/shell_read.rs`). It reads by command
  index through `read_command_output`, which already seeks.
- Changing `LOG_READ_CAP` or what the viewer renders.

## Update Log

<!-- entries appended below this line -->
### Update — 2026-11-29 17:36 (started)

**Executor:** work begun.

**Breakdown (task 1):**

1. Write the red test `shell_log_read_reads_only_the_tail_of_a_large_cast` into
   `src/daemon/server/shells_tests.rs`, run it once, record the failure message.
2. Add `read_cast_tail` / `CastTail` to `src/shell/log.rs` with its tests in
   `src/shell/log_tests.rs`, re-export through `src/shell/mod.rs`.
3. Change `read_shell_log` in `src/daemon/server/shells.rs` to use
   `read_cast_tail` (tail_bytes = (cap as u64).saturating_mul(4).max(1 MiB);
   running offset starts at `tail.start`; `None` for records whose
   `first_byte < tail.start`; `truncated = skipped || dropped > 0`), and drop
   `read_to_string` from it.
4. Add `shell_log_read_drops_a_command_that_began_before_the_tail` to
   `shells_tests.rs`.
5. Run `cargo test --lib server::shells` and `cargo test --lib shell::log`
   until green; run `cargo test --test hygiene` (allowlist `shells.rs` only if
   it still exceeds the cap — expect it to shrink).
6. Run the four gates on the final tree, check off acceptance criteria,
   paste results into an end-to-end/evidence Update Log entry, commit.
### Update — 2026-11-29 17:40 (red result)

`cargo test --lib shell_log_read_reads_only_the_tail`, run once at the red
step (after the test was first fixed to pass `dir.path()` — a compile error
on `&TempDir` vs `&Path`, not a test-logic change):

```
thread 'daemon::server::shells::tests::shell_log_read_reads_only_the_tail_of_a_large_cast' (873349) panicked at src/daemon/server/shells_tests.rs:347:56:
called `Result::unwrap()` on an `Err` value: "no recording named s5-3 (stream did not contain valid UTF-8); /logs lists them"
```

This is the failure the doc names: `read_to_string` rejects the invalid
UTF-8 bytes in the early body, and `read_shell_log` reports "no recording
named" with the invalid-UTF-8 cause.
### Update — 2026-11-29 18:05 (progress; two adaptations noted)

All implementation is in; `cargo test --lib server::shells` (29 passed),
`cargo test --lib shell::log` (27 passed) and `cargo test --test hygiene`
(16 passed, no allowlist entry needed — `shells.rs` is now 799 lines, under
the 800 cap after `read_to_string` left) all pass on this tree.

Adaptations, neither of which blocked:

1. **The second shells test needed a larger body than the doc sketched.**
   With `cap = LOG_READ_CAP` the tail bound is 16 MiB, so a ~1.4 MB body is
   read whole (`skipped = false`) and the "command began before the tail"
   premise never arises. The test now writes ~17.8 MB (250 000 lines) and
   calls with `cap = 256` (doc: "Call `read_shell_log(&dir, id,
   LOG_READ_CAP)`") so the tail actually skips and the cap then drops the
   tail's oldest events. `late`'s mark lands at event 5 (its first line
   shifted by the cap drops), and `early` is absent. Same predicate as the
   doc states — "commands holds only the second record" — at a cap where
   the premise holds.
2. `test_home()` returns a `TempDir`, so tests call `read_shell_log(
   dir.path(), …)` rather than `&dir` (the doc's sketch); a compile fix.

Two intermediate reds beyond the required one, both test bugs, both fixed
in the test (never the production line): the `first1`/`end1` window was
mis-measured (mark came out at the wrong event), and the first assertion
run compared against a cap that kept every tail event.
### Update — 2026-11-29 18:20 (end-to-end verification)

All four gates on the final tree (after the last edit — a clippy fix in
`log_tests.rs` replacing an `assert_eq!(…is_ok(), true, …)` with a typed
parse — and after `cargo fmt --all`, before the commit):

- `cargo fmt --all -- --check` → clean (`FMT_OK`).
- `cargo build` → `Finished \`dev\` profile [unoptimized + debuginfo]
  target(s) in 8.70s`, zero warnings.
- `cargo clippy --all-targets --all-features -- -D warnings` → clean after
  the log_tests.rs fix above (initial run failed on that one test-only lint;
  fixed in the test, production untouched).
- `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`
  → every line it printed:

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3277 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 138.64s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.40s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.26s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.38s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.83s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.73s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

No failures line, no panic outside a test name. Neither pre-known flaky
test (`ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`,
`daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`)
appeared, so no re-run was needed.

**Lib count vs baseline:** baseline 3274 (phase 06's final count, recorded
in its doc) + 3 new tests = 3277, as the full `cargo test --lib` run
printed: `test result: ok. 3277 passed; 0 failed; 10 ignored`.

**Behaviour preserved:** every existing `shell_log_read_*` test passes
unchanged; `cargo test --test hygiene` passes with no allowlist addition —
`shells.rs` is 799 lines, under the 800 cap.

**Grep acceptance:** `grep -n 'read_to_string' src/daemon/server/shells.rs`
prints nothing. `read_shell_log`'s first 20 lines:

```rust
fn read_shell_log(dir: &std::path::Path, id: &str, cap: usize) -> Result<ShellLogData, String> {
    if crate::shell::parse_cast_name(&format!("{id}.cast")).is_none() {
        return Err(format!(
            "{id:?} is not a log id: a log id is a shell id plus its start time, \
             like s3-1788470000 (see /logs)"
        ));
    }
    let cast = dir.join(format!("{id}.cast"));
    let tail = crate::shell::read_cast_tail(&cast, (cap as u64).saturating_mul(4).max(1 << 20))
        .map_err(|e| format!("no recording named {id} ({e}); /logs lists them"))?;
    let header: CastHeader = serde_json::from_str(&tail.header)
        .map_err(|_| format!("recording {id} has no readable header"))?;
    let records = crate::shell::MetaIndex::load(&meta_path_for(&cast))
        .map(|m| m.commands)
        .unwrap_or_default();
```

**Closed file list:** `git diff --stat` against this doc's drafting commit
(4b529086) names only: `docs/dev/NEXT.md`, the M42 README (status mirrors),
this doc, `src/shell/log.rs`, `src/shell/log_tests.rs`, `src/shell/mod.rs`,
`src/daemon/server/shells.rs`, `src/daemon/server/shells_tests.rs`. No
hygiene-allowlist edit was needed. Committed as f0dbe99c; tree clean.
