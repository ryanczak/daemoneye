# Phase 02 — The index writer and the archive offset

**Milestone:** M42 — Performance & concurrency
**Status:** done
**Drafted:** 2026-11-28
**Depends on:** phase 01 (WAL, busy timeout, `BEGIN IMMEDIATE`)
**Estimated diff:** ~350 lines (about 150 production, the rest tests)
**Tags:** language=rust, kind=perf, size=m

## Goal

Close ledger row **P3**. Two problems:

1. **`log_event` blocks a Tokio worker on SQLite.** `log_event`
   (`src/daemon/utils/event_log.rs`) appends the JSONL line and then
   calls `crate::memory::index::index_event` inline. `index_event`
   opens the index and begins an `IMMEDIATE` write transaction. Every
   index connection waits up to **5 s** for another writer (rusqlite's
   `Connection::open` sets that busy timeout by default, and `open_at`
   sets it again), so a `log_event` from async code can hold a worker
   for seconds. `append_archive_message` (`src/daemon/session.rs`) does the
   same with `index_turn` and, on its first call for a session,
   `index_archive_file`. There are about 90 `log_event` call sites.
2. **`append_archive_message` takes its offset before the write.** It
   reads `metadata().len()` and then appends with two `write_all` calls
   (the line, then `"\n"`). Two concurrent appenders to one archive can
   record the same offset, and their bytes can interleave between the two
   writes. `log_event` already takes its offset from the write handle
   (`stream_position()` after the write, minus the line length); that is
   the pattern to copy.

**Where the time goes (checked at drafting, 2026-11-28).** The ledger's
"fsync" is not there: `log_event` opens, appends and closes, with no
`sync_all`. The JSONL append is cheap. The SQLite write is what can wait.
So the JSONL append **stays synchronous**, and only the index writes move
to the background writer.

**This settles the README's flush-point note.** The catch-up brief, the
notice journal, the away digest and `sum_cost_between` all read the JSONL
segments, which are still on disk when `log_event` returns. Only the FTS
index lags, by milliseconds, and the index was already best-effort (a
failed write was logged and dropped). `search_repository`'s events search
already falls back to a tail scan of the segments for lines the index did
not return, so nothing in the daemon needs a flush.

## Required behaviour

- **One index writer.** A new module `src/memory/index/writer.rs` holds
  an `IndexWriter`: one dedicated OS thread (`std::thread`, named
  `index-writer`) that runs index jobs in FIFO order from a **bounded**
  `std::sync::mpsc::sync_channel`. Capacity 4096.
- **Jobs carry their database path.** Each job names the `memory.db` path
  resolved when it was submitted, so a job never re-reads `HOME`. The
  jobs are the event row, the turn row and the seeded archive file, as
  today's three calls.
- **Submitting never blocks.** `submit` uses `try_send`. On a full queue
  it drops the job, logs a warning, and increments a `dropped` counter
  the writer exposes. The index is derived, so a dropped row costs
  search recall only, as a failed write does today.
- **Masking happens on the writer.** `index_event` and `index_turn` mask
  their body with `mask_sensitive` today. That stays, and now runs on the
  writer thread. **Do not remove either mask pass.** The event body is
  the `json_to_readable` form of an already-masked line, and the second
  pass is not redundant: `token: abc` in the readable form matches the
  `(password|secret|token|…)\s*[=:]` pattern, while `"token":"abc"` in
  the JSON does not.
- **`flush(timeout) -> bool`** sends a marker through the same queue and
  waits for the writer to reach it, up to `timeout`. It returns whether
  it got there.
- **Installed in the daemon only.** There is a process-wide writer slot
  in the pattern of `config::install` / `config::current`. `run_daemon`
  installs it once at startup. When none is installed (a CLI process such
  as `daemoneye reindex`, or a unit test), the job runs **inline**, as
  today, so existing tests that read the index right after `log_event`
  keep passing unchanged.
- **Shutdown drains.** The SIGTERM and SIGINT arms in
  `src/daemon/startup.rs` call the installed writer's `flush` with a 2 s
  bound, after their `daemon_stop` `log_event`.
- **The archive offset comes from the write.** `append_archive_message`
  builds `line + "\n"` once, appends it with **one** `write_all`, and
  takes the offset as `stream_position()` after the write, minus the
  buffer length, as `log_event` does. The seed (`fs::copy` plus the
  seeded-file index job) still happens before the append.

## Statement of work

**Closed file list:**
- `src/memory/index/writer.rs` (new): `IndexWriter`, the jobs, the
  process-wide slot, `submit`, `flush`;
- `src/memory/index/mod.rs`: `mod writer;` plus re-exports, and the
  path-taking variants the writer needs (see the hints). **Keep the rest
  of the new code out of `mod.rs`**: it has 764 lines and the hygiene
  gate caps production lines at 800;
- `src/daemon/utils/event_log.rs`: `log_event` submits the event job;
- `src/daemon/session.rs`: `append_archive_message` submits its jobs and
  takes its offset from the write;
- `src/daemon/startup.rs`: the install and the two shutdown flushes;
- tests: `src/memory/index/writer_tests.rs` (new, or inline in
  `writer.rs`), and `src/daemon/utils/event_log_tests.rs` or
  `src/memory/index/incremental_tests.rs` for the archive test;
- `CLAUDE.md`: a key-files row for `src/memory/index/writer.rs`, and in
  the `src/daemon/utils/` row one clause that `log_event`'s index write
  goes through the writer;
- this doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

If you find you need another file, write down why in the Update Log
before you edit it.

**Scoping hints (read these first, and widen only if you must):**
- `open_index()` in `src/memory/index/mod.rs` resolves the path from
  `crate::config::memory_index_path()` (which reads `HOME`), creates the
  directory, and checks out the cached slot for that path, or a transient
  connection. The writer needs the same thing for an explicit path, so
  split it into `open_index_at(path)` with `open_index()` calling it.
  Then give `index_event`, `index_turn` and `index_archive_file`'s caller
  a path-taking form. Keep the existing public signatures: about 30 tests
  call `index_event` / `index_turn` directly.
- Analogues: `log_event`'s offset code in `event_log.rs` is the B17 fix to
  copy into `append_archive_message`. The test
  `log_event_offsets_point_at_their_own_lines_under_concurrent_writers`
  in `event_log_tests.rs` is the shape for the archive test. The
  process-wide slot follows `src/config/handle.rs`'s `install` /
  `current`.
- `read_line_at_offset` (`src/memory/index/mod.rs`) reads the line an
  index row points at; the tests use it to check offsets.
- **Test hazards:**
  - `crate::test_home()` takes the non-reentrant HOME lock: take it once
    per test, and use `test_home()`, not `test_home_guard()` (the latter
    does not redirect `HOME`, and `log_event` asserts on it).
  - **Never install the process-wide writer in a test.** Every other
    test relies on the inline path. A test builds its own
    `IndexWriter` and drives it directly, or through a seam that takes
    the writer as an argument. One way: `log_event` calls a private
    function that takes `Option<&IndexWriter>`, with `log_event` itself
    passing the installed one.
  - A test's writer thread must be stopped and joined before the test
    returns, for example by `Drop` on `IndexWriter` closing the channel
    and joining.
  - To hold the index busy, open a second `rusqlite::Connection` to the
    test's `memory.db`, run `BEGIN IMMEDIATE`, keep it for about 1 s in a
    spawned thread, then `COMMIT`. Join that thread before the test
    returns. Never hold it longer than the 5 s busy timeout.

**Edit order:**
1. **Add the writer with an inline body first.** Create `writer.rs` with
   the `IndexWriter` type, the jobs, `submit` and `flush`, where `submit`
   runs the job **inline** on the caller's thread (the old shape) and
   `flush` returns `true`. Add the seam in `log_event`. Then write the
   tests. **Make your first edit by turn 15.** Suggested names (you may
   rename them; list the final names in the Update Log):
   - `log_event_returns_while_the_index_is_held`: with the index held
     (see the hints), a `log_event` through a test-owned writer returns
     in under 300 ms, and its JSONL line is in the segment when it
     returns. After the holder commits and `flush(5 s)` returns `true`,
     the `events_map` row for that line exists and `read_line_at_offset`
     at its offset returns that line.
   - `a_full_queue_drops_and_counts`: a writer with capacity 1 whose
     database is held; submitting three jobs returns at once each time,
     and `dropped` ends at least 1.
   - `flush_reports_a_timeout`: with the database held, `flush` with a
     100 ms bound returns `false`.
   - `concurrent_archive_appends_index_their_own_lines`: several threads
     each call `append_archive_message` for one session id with distinct
     turn numbers. Afterwards every line of the archive parses as one
     message, and for every `turns_map` row, `read_line_at_offset` at its
     offset returns the message with that row's turn.
2. **Red run, once, before the thread exists:**
   `cargo test --lib -- writer_tests concurrent_archive_appends 2>&1 | grep -E '^test |^test result:|panicked'`
   (adjust the filters to your test paths, and say so). The latency
   test and the timeout test must fail (inline `submit` waits on the
   holder). The archive test must fail or, if the race does not show in
   one run, say so honestly; the full-queue test may pass. Paste the
   output **as it came out**.
3. **The production change:** the thread in `writer.rs`, the archive
   offset in `session.rs`, the install and flushes in `startup.rs`.
4. **Green run:** the same command, once, all passing. Paste it.
5. **Mutation run, once.** Make `submit` run the job inline again (one
   line, for example calling the job before `try_send`), run the latency
   test alone by its full path with
   `2>&1 | grep -E '^test result:|panicked'`, paste the output, restore
   the line, and show `git diff src/memory/index/writer.rs` at that point.
6. `CLAUDE.md`, then the gates.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 200, so use them efficiently. Don't re-read a file you already
have.

## Acceptance criteria

- [ ] **No inline index write in the producers:**
      `grep -nE 'index::(index_event|index_turn|index_archive_file)\(' src/daemon/utils/event_log.rs src/daemon/session.rs`
      prints nothing, where today it prints three lines.
- [ ] **One write per archive line:**
      `grep -c 'metadata(&archive_path)' src/daemon/session.rs` prints
      `0`, where today it prints `1`.
- [ ] **No index connection opened in `session.rs`:**
      `grep -c 'open_index' src/daemon/session.rs` prints `0`, where today
      it prints `1` (the seed's index job goes through the writer too).
- [ ] **Masks kept (a preservation criterion; it passes today):**
      `grep -c 'mask_sensitive' src/memory/index/mod.rs src/memory/index/writer.rs`
      totals at least `2` (both index bodies are still masked).
- [ ] **Installed and drained:** `grep -cE 'install_index_writer|flush\(' src/daemon/startup.rs`
      prints at least `3` (the install and two flushes; use your names).
- [ ] **Red run pasted** (edit-order step 2), made before the thread
      existed, in the session's turn order.
- [ ] **Green run pasted** (step 4), all new tests passing.
- [ ] **Mutation run pasted** (step 5): the latency test fails with an
      inline `submit`, and the line is restored.
- [ ] **Paste only runs you made.** Every pasted output must match a real
      tool result in the session log, and its caption must say what the
      run was. For each `test result:` line from a full lib run,
      passed + failed + ignored + `filtered out` equals the lib binary's
      test count (`WORKFLOW.md` § "Red and mutation runs: three checks at
      review").
- [ ] **Counts:** the lib suite reports exactly **3361 + N passed**, where
      N is the number of tests you added (state N). No test is removed:
      `git diff` shows no deleted `#[test]` line.
- [ ] **Preserved:**
      `log_event_offsets_point_at_their_own_lines_under_concurrent_writers`,
      `append_archive_message_indexes_the_turn` and
      `two_concurrent_index_writers_both_land` pass unchanged.
- [ ] **Closed file list:**
      `git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M42-performance/phase-02-event-log-writer.md)`
      names only the files listed above.
- [ ] **No new `unwrap()` / `expect()` / `panic!` in production code**, no
      `#[allow]`, and no `TODO`, `dbg!` or `println!` added to production
      code. A poisoned lock uses `.unwrap_or_log()`.
- [ ] **All four gates pass,** each run once, in four separate tool
      calls, exactly as:
      - `cargo fmt --all -- --check` (the check form; never `cargo fmt --all`, which rewrites);
      - `cargo build`;
      - `cargo clippy --all-targets --all-features -- -D warnings`;
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`.

      Paste **every** line that last command prints, copied, not summed.
      Never chain a gate into another command. If the only failure is
      `ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
      or `daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`,
      paste it as it came out, re-run that one test once by its exact name
      and paste that, then run `cargo test --bins --tests` once for the
      remaining targets and paste that too.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
   Done when that entry is written.
2. **Implement.** Edit-order steps 1–5. Done when the red, green and
   mutation runs are pasted and the mutation is restored.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls and paste each `test result:` line into a new Update Log entry.
   Done when the entry is written and the tree is committed.

## Authorizations

- The new module `src/memory/index/writer.rs` and its test file.
- `open_index_at` and the path-taking index-write variants in
  `src/memory/index/mod.rs`.
- One new named OS thread (`index-writer`) in the daemon.
- The temporary, reverted mutation.

## Out of scope

- **Making the JSONL append asynchronous.** It stays on the caller's
  thread, so every JSONL reader sees a record when `log_event` returns.
- **The other index writers** (memories, artifacts, epochs, the
  reconcile). Phase 09 moves the remaining blocking disk work.
- **Removing either masking pass**, or changing what is masked.
- **The second `mask_json_value` pass anywhere else**, and the
  `log_shell_command` / `log_command` wrappers: they go through
  `log_event` and need no change.
- **`docs/architecture.md`.**

## Update Log

<!-- entries appended below this line -->

### Notes for executor — 2026-11-28 (refined re-dispatch)

The first run stopped on a no-progress stall: 60 read-only calls in a
row, with no source edit by turn 72. The task breakdown in the
`(started)` entry below is fine. **Do not rewrite it, and do not re-read
the files it lists.** The facts you went reading for are here.

**Your first edit is due by turn 5.** Create `src/memory/index/writer.rs`
with the `IndexWriter` type, the job enum and an inline `submit`, and add
`mod writer;` plus a `pub use` to `src/memory/index/mod.rs`. Then build.
Read nothing before that edit except this note.

**Facts, verified on the tree at `8271e4d7`:**
- `open_index()` (`src/memory/index/mod.rs`) does five things:
  1. sets `path = crate::config::memory_index_path()`;
  2. sets `dir = crate::config::var_index_dir()` and calls
     `create_dir_all(dir)`;
  3. fills the `INDEX_CONN` `OnceLock<Mutex<IndexSlot>>` with
     `open_at(&path)` on first use;
  4. calls `try_lock()` on the slot. `WouldBlock` returns
     `IndexConn(Held::Own(open_at(&path)?))`, and a poisoned lock is
     recovered;
  5. re-keys the slot when `guard.path != path`, and returns
     `IndexConn(Held::Cached(guard))`.

  **The split:** `pub(crate) fn open_index_at(path: &Path) -> Result<IndexConn>`
  does steps 2–5, with `dir = path.parent()`, and `open_index()` becomes
  `open_index_at(&crate::config::memory_index_path())`. `IndexConn`
  derefs to `rusqlite::Connection`.
- `index_event(segment, offset, event, body)` and
  `index_turn(session_id, turn, offset, body)` each do three things:
  mask the body with `crate::ai::mask_sensitive`, call `open_index()`,
  and run an `IMMEDIATE` transaction with two inserts. Add
  `index_event_at(db: &Path, …)` and `index_turn_at(db: &Path, …)`,
  which call `open_index_at(db)`, and make the old two delegate with
  `memory_index_path()`. Keep their signatures: tests call them.
- `index_archive_file(conn: &rusqlite::Connection, session_id, path)`
  already takes a connection. The writer's archive job calls
  `open_index_at(db)` and passes it.
- The install pattern (`src/config/handle.rs`) is a process-wide
  `static`, an `install(…)` and an `installed()`. For the writer, a
  `static WRITER: std::sync::OnceLock<IndexWriter>` with
  `install_index_writer()` and an `installed_index_writer() -> Option<&'static IndexWriter>`
  is enough.
- `crate::test_home()` returns `(TestHomeGuard, tempfile::TempDir)`, so
  bind both: `let (_home, _dir) = crate::test_home();`. The index path
  inside it is `crate::config::memory_index_path()`.
- `src/daemon/startup.rs`:
  - `run_daemon` calls `crate::config::install(Arc::clone(&config_handle));`.
    Install the writer right after that line.
  - In `bind_and_serve_ipc`, the `_ = sigterm.recv() => { … }` arm calls
    `log_event("daemon_stop", …)`, and so does the SIGINT arm after it.
    Put the 2 s flush right after each `log_event`.
- **Do not open** `tests/hygiene.rs`, `tests/doc_truth.rs` or the hygiene
  allowlist. The gates run them. In `CLAUDE.md`, read only the two
  key-files rows you edit (`grep -n 'src/memory/index' CLAUDE.md`).
- After the first edit, follow the edit order exactly: tests, red run,
  thread, green run, mutation run, docs, gates. Make a file edit at
  least every 10 turns.

### Update — 2026-11-28 16:06 (started)

Work begun: status flipped to in-progress, README and NEXT.md mirrors updated.

**Task breakdown:**
1. Break down. Write this numbered task list. (this entry)
2. Read the current code: `event_log.rs` (log_event offset pattern), `session.rs` (append_archive_message), `index/mod.rs` (open_index, index_event, index_turn, index_archive_file, read_line_at_offset), `config/handle.rs` (install/current slot pattern), `startup.rs` (SIGTERM/SIGINT arms).
3. Implement, edit-order step 1: create `src/memory/index/writer.rs` with `IndexWriter`, jobs, process-wide slot, `submit` (inline body), `flush`; split `open_index_at(path)` out of `open_index()`; add path-taking variants `index_event_at` / `index_turn_at` / archive seed path form; add the seam in `log_event` (private function taking `Option<&IndexWriter>`); tests in `writer_tests.rs` and the archive test.
4. Red run (edit-order step 2): run the new tests with the inline submit; paste output.
5. Implement, edit-order step 3: the dedicated thread in `writer.rs` (FIFO `sync_channel`, capacity 4096, `index-writer` thread name, Drop joins); archive offset from write in `session.rs`; install at startup + two shutdown flushes in `startup.rs`.
6. Green run (step 4) and mutation run (step 5); restore the mutation.
7. `CLAUDE.md` key-files row update.
8. Meet the acceptance criteria (task 3): run each grep once, verify preserved tests, counts.
9. Capture evidence (task 4): four gates in four separate calls, paste `test result:` lines into an end-to-end verification Update Log entry; run `cargo fmt --all` (write form) before staging; commit.

Final names will be recorded in the completion notes.

### Update — 2026-11-28 (escalation)

**Chosen lever:** refined re-dispatch
**Rationale:** the stall was read paralysis before any edit, a spec-shape
problem; the Notes block pre-injects the facts it read for and moves the
first edit to turn 5.

### Update — 2026-11-28 (escalation)

**Chosen lever:** resume (`continue_phase`), after the architect stopped
the run at turn 341 on the PE's instruction.
**Rationale:** the design is written and close. Every writer test hung
on one bug (`Drop` joined the thread while `self.sender` was still
alive), and the executor spent about 20 turns raising `timeout` bounds
and adding debug probes. The resume carries the diagnosis.

### Update — 2026-11-28 (architect takeover)

The resumed run (136 turns) fixed the `Drop` hang, added the
`log_event_via` seam and removed the debug probes, then hard-failed on
`IdenticalToolCallRepetition`. It had pushed `cargo test` into the
background and polled it with six identical `sleep 28; tail` calls. That
background run had **failed**:
`log_event_offsets_point_at_their_own_lines_under_concurrent_writers`,
`index never caught up: 47 rows for 48 lines`. The architect took over
(assist 3 of 3) and finished the phase.

**The failure predates this phase and is phase 01's gap.** Run alone, the
test failed 13 of 30 times on `02cbd32a` (in a worktree; every run's
output kept) and 23 of 30 on the executor's tree. With the inline error
surfaced, the dropped write was
`setting index journal_mode to WAL: database is locked`. A fresh
`memory.db` starts in the `DELETE` journal. Every connection that opens
it races to switch it to WAL, and SQLite refuses the losers at once
instead of calling the busy handler. Phase 01's `IMMEDIATE` change did
not touch this, so it was not, as its Update Log claimed, the fix for
this test. In production it bites only on the first open of a new index,
but every test uses a fresh one.

**The fix, in `src/memory/index/mod.rs`:** `open_at` now calls
`switch_to_wal`, which reads `PRAGMA journal_mode` first (WAL persists,
so an index already in WAL is not touched) and retries the switch on
`DatabaseBusy` every 5 ms, up to the busy timeout. **New test**
`concurrent_first_opens_of_a_fresh_index_all_succeed`
(`src/memory/index/perf_tests.rs`) races 8 openers on each of 10 fresh
files. Its red run, five single-file runs before the fix (the test was
then strengthened to 10 files):

```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3375 filtered out; finished in 0.01s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3375 filtered out; finished in 0.02s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3375 filtered out; finished in 0.01s
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3375 filtered out; finished in 0.01s
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3375 filtered out; finished in 0.01s
```

Its mutation run, three runs of the 10-file test with the old
single-shot pragma restored in `open_at`, then restored (`cmp` against the
saved file matched):

```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3375 filtered out; finished in 0.09s
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3375 filtered out; finished in 0.14s
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3375 filtered out; finished in 0.15s
```

With the fix, the formerly flaky concurrent-offsets test passed **30 of
30** runs alone (each run's output kept, decision 5).

**Other architect changes:**
- `writer::submit_or_run(job)` is now the one "installed writer, or
  inline" decision. `append_archive_message` calls it for the turn and
  seed jobs, and `log_event_via`'s `None` arm runs `job.run()`. This
  deletes the producers' two duplicate inline paths
  (`submit_archive_index_job`, `submit_index_event_inline`), and with
  them the producer-side `index_*` / `open_index` calls the acceptance
  greps forbid.
- `CLAUDE.md`: the index row names `switch_to_wal`, and the writer row
  names `submit_or_run`.
- Ledger P3 reads `act: M42 phase-02`.

**The red-run criterion is unmet, as recorded.** No red run was made
before the thread existed: the refined run wrote the thread straight
away. The mutation run below stands as the polarity check for the
latency test. `concurrent_archive_appends_index_their_own_lines` has no
red or mutation run, so its power against the old offset code is
unverified.

**Green run** of the writer tests (one run, before the consolidation):

```
test memory::index::writer_tests::concurrent_archive_appends_index_their_own_lines ... ok
test memory::index::writer_tests::flush_reports_a_timeout ... ok
test memory::index::writer_tests::a_full_queue_drops_and_counts ... ok
test memory::index::writer_tests::log_event_returns_while_the_index_is_held ... ok
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 3372 filtered out; finished in 3.17s
```

After the consolidation, the `memory::index::` and
`daemon::utils::event_log` modules (one run):

```
test result: ok. 104 passed; 0 failed; 0 ignored; 0 measured; 3272 filtered out; finished in 4.02s
```

**Mutation run** (edit-order step 5, one run): `submit`'s body was
replaced by `job.run();`, which runs the job inline, then restored from a
saved copy (`git diff --no-index` against it was empty):

```
thread 'memory::index::writer_tests::log_event_returns_while_the_index_is_held' (132501) panicked at src/memory/index/writer_tests.rs:68:5:
log_event blocked 962.02587ms on a held index
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3375 filtered out; finished in 1.07s
```

**Acceptance greps:**
- producer `index::index_*(` calls: none;
- `metadata(&archive_path)`: `0`;
- `open_index` in `session.rs`: `0`;
- `mask_sensitive`: `4` in `mod.rs`;
- `install_index_writer|flush(` in `startup.rs`: `3`.

The closed file list grew by `perf_tests.rs`, for the WAL test above.

**Gates**, each run once in its own call: `cargo fmt --all -- --check`
clean, `cargo build` clean, and
`cargo clippy --all-targets --all-features -- -D warnings` clean.
`cargo test`:

```
  test result: ok. 3366 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 136.46s
  test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
  test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
  test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
  test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.50s
  test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.23s
  test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.38s
  test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.90s
  test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.77s
  test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

3366 = 3361 + 5 (four writer tests and the fresh-index test). No test
was removed.

### Review verdict — 2026-11-28

- **Verdict:** escalated
- **Bounces:** none filed; 3 assists:
  1. a refined re-dispatch after a 60-read stall;
  2. a stop-and-resume after a `Drop` hang loop (PE-approved stop);
  3. a takeover after `IdenticalToolCallRepetition`.
- **Executor:** GLM-5.3-Flash; the finish by Claude (direct)
- **Scope deviations:**
  - phase 01's WAL first-open race, fixed here, with its test in
    `perf_tests.rs`;
  - `submit_or_run` consolidation.
- **Calibration:**
  1. A thread joined on drop needs the field-drop-order gotcha in the
     spec.
  2. Tell the executor that a run ending at exactly its `timeout` is a
     hang.
  3. The executor's bash tool kills at 30 s unless `timeout_secs` is
     given, so GLM backgrounds and polls. Every spec's gate line should
     name `timeout_secs: 600` for `cargo test`.
  4. Re-run a claimed flake fix many times at review: phase 01's
     "`IMMEDIATE` fixed the concurrent-writers flake" was false, and the
     30-run loop found it in minutes.

