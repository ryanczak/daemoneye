# Phase 11 — hot-loops: two map indexes, the Gemini condition order, a cached hostname

**Milestone:** M42 — Performance & concurrency
**Status:** todo
**Drafted:** 2026-11-29
**Depends on:** phase 10 (done)
**Estimated diff:** about +90 lines (≈20 production)
**Tags:** language=rust, kind=performance, size=xs

## Goal

This phase covers three of ledger row P12's five items. Phase 11b covers
the masking pre-filter and `SseBuffer`.

1. **Missing indexes.** `turns_map` and `events_map` (created in
   `ensure_schema`, `src/memory/index/mod.rs:~285` and `~304`) have no
   index on `session_id` or `segment`. Yet every session re-index and
   every segment re-index deletes by them:
   - `DELETE … WHERE rowid IN (SELECT id FROM turns_map WHERE session_id = ?1)`
     and `DELETE FROM turns_map WHERE session_id = ?1` (`mod.rs:737–741`);
   - the same two statements for `events_map WHERE segment = ?1`
     (`mod.rs:755–759`).

   Each of these scans the whole table.
2. **The Gemini short-circuit order.** In `src/ai/backends/gemini.rs:206`,
   `if part_counts_as_token(v) && !*first_token_seen` walks the JSON
   parts of **every** streamed frame, even after the first token has been
   seen. Swapping the operands skips that walk on every frame after the
   first token.
3. **An uncached hostname.** `daemon_hostname()`
   (`src/daemon/utils/host.rs:2`) reads `/proc/sys/kernel/hostname` on
   every call. It has 12 callers, including `top`'s draw on every frame
   (`top_tui_draw.rs:39`, `:222`) and every chat prompt.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **`ensure_schema` runs once per database path per process.** The
  connection is cached (see CLAUDE.md, "src/memory/index.rs"). So a
  `CREATE INDEX IF NOT EXISTS …` added there also reaches an existing
  database on its next open, with no `SCHEMA_VERSION` bump. Do **not**
  bump `SCHEMA_VERSION`: a mismatch drops and rebuilds the whole index.
- **The test helpers** in `src/memory/index/tests.rs` open an index
  under `crate::test_home()`. `open_index()` checks out the cached
  connection. Several tests run `conn.query_row(…)` / `conn.prepare(…)`
  directly; see lines ~1138 and ~1288.
- **`EXPLAIN QUERY PLAN`.** On SQLite, `EXPLAIN QUERY PLAN SELECT id
  FROM turns_map WHERE session_id = 'x'` returns rows whose `detail`
  column (index 3) reads `SCAN turns_map` with no index. With one, it
  reads `SEARCH turns_map USING COVERING INDEX turns_map_session
  (session_id=?)`, verified 2026-11-29. Note **`COVERING`**: the
  substring `USING INDEX` does **not** appear, so match on the index
  name.
- **`daemon_hostname`** is
  `read_to_string("/proc/sys/kernel/hostname").trim()`, falling back to
  `$HOSTNAME` and then `"unknown"`. `host.rs` has no tests.

## Required behaviour

1. **Indexes.** In `ensure_schema`, after the two map tables are
   created, add:
   - `CREATE INDEX IF NOT EXISTS turns_map_session ON turns_map(session_id);`
   - `CREATE INDEX IF NOT EXISTS events_map_segment ON events_map(segment);`

   Each gets a `.with_context(…)` like its neighbours.
2. **Gemini.** Make it `if !*first_token_seen && part_counts_as_token(v)`.
   Nothing else in that function changes.
3. **Hostname.**
   - Split out `fn read_hostname() -> String`, today's body.
   - Add `fn cached_hostname(cell: &OnceLock<String>, read: impl FnOnce() -> String) -> String`,
     which returns `cell.get_or_init(read).clone()`.
   - `daemon_hostname()` calls
     `cached_hostname(&DAEMON_HOSTNAME, read_hostname)`, with
     `static DAEMON_HOSTNAME: OnceLock<String>`.
   - A process now reads the hostname once. This is a stated behaviour
     change: renaming the host while the daemon runs is picked up at its
     next restart. Write that in `daemon_hostname`'s doc comment.

## Statement of work

**Closed file list.** If the compiler or a test names another file,
write down why in the Update Log before you edit it.
- `src/memory/index/mod.rs` and `src/memory/index/tests.rs`.
- `src/ai/backends/gemini.rs`.
- `src/daemon/utils/host.rs`, including a new `#[cfg(test)] mod tests`.
- This doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

**New tests:**
- **`tests.rs`: `map_deletes_use_their_indexes`** is red test 1.
  1. Open an index under `crate::test_home()`.
  2. Run `EXPLAIN QUERY PLAN SELECT id FROM turns_map WHERE session_id = 'x'`,
     and then the same for `events_map WHERE segment = 'x'`.
  3. Collect each statement's `detail` strings.
  4. Assert that the `turns_map` details contain `turns_map_session`, and
     the `events_map` details contain `events_map_segment`.

  With no index, the detail is `SCAN …`.
- **`host.rs`: `cached_hostname_reads_once`** is red test 2.
  1. Use a local `OnceLock<String>` and a counter in a `Cell<usize>`.
  2. Call `cached_hostname(&cell, || { count += 1; "h".into() })` twice.
     Each call needs a fresh closure that bumps the same counter.
  3. Assert that both return `"h"` and the counter reads `1`.

  For the red result, first write `cached_hostname` as `read()`,
  ignoring `cell`. The counter then reads `2`.
- **Gemini has no new test.** The swap only changes evaluation order.
  `part_counts_as_token` is pure, so the result is the same. The
  existing Gemini tests must pass unchanged.

**How to work:**
1. **First edit by turn 5:** add `map_deletes_use_their_indexes`. Run
   `cargo test --lib map_deletes_use_their_indexes` once, and record the
   failure, which shows a `SCAN` detail. Then add the two indexes (rule
   1) and re-run.
2. Add `read_hostname`, plus `cached_hostname` as `read()`, and the host
   test. Run `cargo test --lib cached_hostname_reads_once` once, and
   record `left: 2` / `right: 1`. Then write the real body (rule 3) and
   point `daemon_hostname` at it.
3. Swap the Gemini operands (rule 2). Run `cargo test --lib gemini`,
   `cargo test --lib memory::index` and `cargo test --lib host`.
4. Make a file edit at least every 10 turns.

**Running commands** (lessons from phases 02–10):
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy`.
- **Never** background a command (`nohup … &`) and then poll it.
- **Check why a red test fails, not only that it fails.** Never re-run
  an unchanged test hoping for a different result.
- **Paste a red result only from a run you made**, at the step that
  makes it.
- The post-write lint hook can delete an import that only tests use. Put
  a test-only `use` inside the `#[cfg(test)]` item.
- **Run every acceptance command on the final tree**, after your last
  edit.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 100.

## Acceptance criteria

- [ ] The Update Log records both red results, from runs made at those
      steps.
- [ ] Both new tests pass, and so does every existing test in
      `memory::index`, `ai::backends::gemini` and the daemon, unchanged.
- [ ] `grep -c 'CREATE INDEX IF NOT EXISTS' src/memory/index/mod.rs`
      prints `2` or more.
- [ ] `grep -n 'part_counts_as_token(v) && !\*first_token_seen' src/ai/backends/gemini.rs`
      prints nothing.
- [ ] `grep -n 'SCHEMA_VERSION: i64 = 2' src/memory/index/mod.rs` still
      prints its line. The version is not bumped.
- [ ] **Behaviour preserved.** The lib count is the baseline plus 2. The
      baseline is phase 10's final lib count, as recorded in its doc.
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
2. **Implement.** Work in the "How to work" order, recording both red
   results. Done when the step 3 commands pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**, on the final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- The two indexes, the operand swap, `read_hostname` /
  `cached_hostname`, and the hostname caching behaviour change.

## Out of scope

- The masking pre-filter and `SseBuffer` (phase 11b).
- Any other index, and any `SCHEMA_VERSION` change.

## Update Log

<!-- entries appended below this line -->
