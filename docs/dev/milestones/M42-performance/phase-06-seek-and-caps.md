# Phase 06 — seek-and-caps: an offset read seeks; edit_file's reads are capped

**Milestone:** M42 — Performance & concurrency
**Status:** todo
**Drafted:** 2026-11-29
**Depends on:** phase 05 (done)
**Estimated diff:** about +200 lines (≈60 production)
**Tags:** language=rust, kind=performance, size=s

## Goal

This is ledger row P6. The phase split at drafting:

- **This phase (06).**
  - `read_line_at_offset` seeks to its offset instead of scanning from
    byte 0.
  - `edit_file`'s `edit`, `copy` and `delete` operations refuse a file
    that is not a regular file, or is larger than `read.rs`'s cap.
- **Phase 06b.** `read_shell_log` (`src/daemon/server/shells.rs`) reads
  only the tail of a large cast, instead of reading the whole file and
  then capping it.
- **Rejected (architect, 2026-11-29): `PtyShell::run`'s rescan.**
  `PtyShell::run` (`src/shell/pty.rs`) has no production caller; only
  `pty.rs`'s own tests call it. The production command path is
  `shell::client_read::read_to_marker`, and it already scans only each
  new chunk plus the end marker's overlap. The ledger records the
  rejection when the milestone closes.

**`read_line_at_offset`** (`src/memory/index/mod.rs`) resolves every
BM25 hit for recall, situational memory and search. It reads a JSONL file
line by line from byte 0 until its running count reaches `offset`. A
`recall_context` call can resolve up to 100 hits, which is up to 100
full scans of a session archive on one call.

**The three `edit_file` operations** call `std::fs::read_to_string` on
the target with no checks:
- `run_local_edit` (`ops.rs`);
- the copy source (`ops_copy.rs`);
- the delete preview (`ops_delete.rs`).

So a FIFO blocks forever, `/dev/zero` grows until the process runs out
of memory, and a multi-gigabyte log is read whole into memory.
`read.rs`'s `read_window` already refuses a non-regular file and stops
at `READ_BYTE_CAP` (8 MiB).

## Facts (pre-verified 2026-11-29; do not re-derive)

- **`read_line_at_offset(path, offset: u64) -> String`.**
  - It returns `""` when the file cannot be opened, when no line starts
    at `offset`, when `offset` is past the end, and when an earlier line
    is not valid UTF-8 (`lines()` errors, and the loop breaks).
  - It strips the line terminator. `BufRead::lines` strips `\n`, and a
    `\r` before it.
  - Offsets are line-start byte offsets in files whose lines end in
    `\n`.
  - Callers: `src/search.rs` (two), `src/daemon/situational.rs`,
    `src/daemon/context/recall.rs`, and tests in
    `src/memory/index/writer_tests.rs` and
    `src/daemon/utils/event_log_tests.rs`.
- **`READ_BYTE_CAP`** is `const READ_BYTE_CAP: usize = 8 * 1024 * 1024;`
  in `src/daemon/executor/file_ops/read.rs`. It is private today.
- **The three read sites:**
  - `run_local_edit`: `let original = match std::fs::read_to_string(&std_path)`.
    On error it returns `"Error reading {path}: {e}"`.
  - `ops_copy.rs`: `let source_content = match std::fs::read_to_string(&src_std)`.
    On error it returns `"Error reading source {src_path}: {e}"`.
  - `ops_delete.rs`: `let existing = match std::fs::read_to_string(&std_path)`.
    On error it returns `"Error reading {path}: {e}"`.
- **The test pattern** for a local edit is `a_local_edit_keeps_the_files_mode`
  in `src/daemon/executor/file_ops/ops_tests.rs`. It uses
  `remote_write_test_home()`, `auto_approve_channel()` and
  `run_edit_with_spawn(RunEditArgs { … host: &HostId::Local, sudo: false })`.
- **The FIFO test pattern** is `read_fifo_refused` in `read_tests.rs`. It
  uses `mkfifo` and asserts the call returns in under 5 s.

## Required behaviour

1. **`read_line_at_offset` reads only its own line.**
   1. Open the file.
   2. When `offset > 0`, seek to `offset - 1` and read one byte. If that
      byte is not `\n`, or if there is no byte at that position, return
      `""`. No line starts at that offset.
   3. Read up to the next `\n` (or EOF) with `read_until`.
   4. Strip a trailing `\n`, then a trailing `\r`.
   5. Return the line, or `""` if it is not valid UTF-8.

   Every case in the Facts list returns what it returns today, with one
   exception: a line after an invalid-UTF-8 line is now returned.
2. **A shared capped text read in `file_ops`.** Add
   `pub(super) fn read_text_capped(path: &Path) -> Result<String, String>`
   in `read.rs`, beside `READ_BYTE_CAP`.
   1. Call `std::fs::metadata(path)`, which stats the file without
      opening it. If it is not a regular file, return
      `Err("not a regular file")`.
   2. Open the file, and read through `.take(READ_BYTE_CAP as u64 + 1)`
      into a `Vec`.
   3. If more than `READ_BYTE_CAP` bytes came back, return an `Err`.
      Its text contains `READ_BYTE_CAP`'s value (`8388608`) and the
      words "run_terminal_command". The file could have grown after the
      stat, so the stat's length is not enough.
   4. Turn the bytes into a `String` with `String::from_utf8`. On error,
      return the error's text.
   5. An I/O error returns its text.
3. **The three operations use it.** Each read site calls
   `read_text_capped`. On `Err(e)` it returns the same prefix as today,
   followed by `e` (`"Error reading {path}: {e}"` /
   `"Error reading source {src_path}: {e}"`). Nothing else in the
   operations changes.

## Statement of work

**Closed file list.** If the compiler or a test names another file,
write down why in the Update Log before you edit it.
- `src/memory/index/mod.rs`: `read_line_at_offset`.
  - If `tests/hygiene.rs` reports the file over its production-line cap,
    move the function into a new child module,
    `src/memory/index/offset.rs`, and re-export it from `mod.rs`.
  - Its tests go in `src/memory/index/tests.rs`.
- `src/daemon/executor/file_ops/read.rs` and `read_tests.rs`.
- `src/daemon/executor/file_ops/ops.rs`, `ops_copy.rs`, `ops_delete.rs`
  and `ops_tests.rs`.
- This doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

**New tests:**
- **`src/memory/index/tests.rs`:**
  - `read_line_at_offset_reads_past_an_invalid_utf8_line`.
    - The file's bytes are `b"\xff\xfe\nsecond\n"`.
    - `read_line_at_offset(path, 3)` must return `"second"`.
    - This is the red test. The old code returns `""`, because `lines()`
      errors on the first line.
  - `read_line_at_offset_keeps_its_edge_cases`, a preservation test that
    passes on the old code too.
    - On the file `b"one\ntwo\r\n"`:
      - offset 0 returns `"one"`;
      - offset 4 returns `"two"`, with the `\r` stripped;
      - offset 2 (mid-line) returns `""`;
      - offset 99 (past the end) returns `""`.
    - On the file `b"a\nlast"`, offset 2 returns `"last"`, the
      unterminated last line.
    - A missing file returns `""`.
    - Put no line after a `\r\n` line. The old code miscounts there,
      because `lines()` strips both bytes and the count adds back only
      one.
- **`src/daemon/executor/file_ops/ops_tests.rs`:**
  `a_local_edit_refuses_a_file_over_the_read_cap`.
  - Write a file of `8 * 1024 * 1024 + 1` bytes. It holds `old-line`
    once, and the rest is `'x'`.
  - Run the local edit as `a_local_edit_keeps_the_files_mode` does,
    inside `tokio::time::timeout(Duration::from_secs(30), …)`.
  - Assert three things: the outcome text contains `8388608`, the file
    is unchanged, and no `EditFilePrompt` was sent. Check the prompts
    handle that `auto_approve_channel` returns.
  - This is the red test. On the old code the edit reads the file and
    goes ahead.
- **`src/daemon/executor/file_ops/read_tests.rs`:**
  - `read_text_capped_refuses_a_fifo_at_once`: modelled on
    `read_fifo_refused`. `Err` contains "not a regular file", in under
    5 s.
  - `read_text_capped_takes_exactly_the_cap`: a file of exactly
    `READ_BYTE_CAP` bytes gives `Ok`, and one more byte gives `Err`.

**How to work:**
1. **First edit by turn 5:** add the two `read_line_at_offset` tests.
   Run `cargo test --lib memory::index::tests::read_line_at_offset` once.
   Record in the Update Log that the invalid-UTF-8 test fails with
   `left: ""` and `right: "second"`, and that the edge-case test
   passes. Then change the function (rule 1) and re-run.
2. Add `a_local_edit_refuses_a_file_over_the_read_cap`. Run
   `cargo test --lib a_local_edit_refuses_a_file_over_the_read_cap`
   once, and record its failure message, which must come from the
   assertion on `8388608`. Then add `read_text_capped` (rule 2) and its
   two tests, switch the three sites over (rule 3), and re-run.
3. Run `cargo test --lib file_ops` and `cargo test --lib memory::index`.
4. Make a file edit at least every 10 turns.

**Running commands** (lessons from phases 02–05):
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy`.
- **Never** background a command (`nohup … &`) and then poll it.
- **Check why a red test fails, not only that it fails.** A red result
  must show the message this doc names. Anything else is a test bug: fix
  the test first. Never re-run an unchanged test hoping for a different
  result.
- **Paste a red result only from a run you made**, at the step that
  makes it. A red result pasted without its tool call is a fabrication.
  Phase 05 bounced for exactly that.
- **Run every acceptance command on the final tree**, after your last
  edit.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 150.

## Acceptance criteria

- [ ] The Update Log records both red results, each with the message
      this doc names, from a run made at that step.
- [ ] All five new tests pass on the final tree.
- [ ] `grep -n 'current_offset' src/memory/index/` prints nothing. That
      is the old scan's counter.
- [ ] `grep -n 'read_to_string' src/daemon/executor/file_ops/ops.rs src/daemon/executor/file_ops/ops_copy.rs src/daemon/executor/file_ops/ops_delete.rs`
      prints nothing.
- [ ] **Behaviour preserved.** `cargo test --lib file_ops` and
      `cargo test --lib memory::index` pass. The lib count is the
      baseline plus 5. The baseline is 3269, after phase 05. Paste it.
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
2. **Implement.** Work in the "How to work" order, recording both red
   results as you make them. Done when the two `cargo test --lib`
   filters in step 3 pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**, on the final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- Rewriting `read_line_at_offset`. Adding `read_text_capped`, and the
  new refusal for a non-regular or over-cap file in the three
  operations.

## Out of scope

- **Phase 06b:** `read_shell_log`'s tail read.
- **`PtyShell::run`** (rejected above).
- **The remote `edit_file` paths**, which read through a shell on the
  host. `create` reads nothing.
- Moving the operations off the Tokio workers.

## Update Log

<!-- entries appended below this line -->
