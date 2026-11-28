# Phase 01 — SQLite WAL and the reconcile retry

**Milestone:** M42 — Performance & concurrency
**Status:** todo
**Drafted:** 2026-11-28
**Depends on:** M41 (2.13.0)
**Estimated diff:** ~150 lines (about 40 production, the rest tests)
**Tags:** language=rust, kind=bugfix, size=s

## Goal

Close ledger row **P2**. The memory index (`src/memory/index/`) is a
derived SQLite FTS5 database written from many threads, and the CLI's
`daemoneye reindex` writes it from a second process. Today three things
lose writes or work:

1. **No pragmas are set.** `open_at` (`src/memory/index/mod.rs`) opens
   the database with SQLite's defaults: the `DELETE` rollback journal,
   `synchronous=FULL` and **no busy timeout**. When `open_index` finds
   the cached slot held, it opens a transient connection (`Held::Own`),
   so two connections to one file are normal. A write on one while the
   other holds a write transaction, or even an open read transaction,
   fails **at once** with `database is locked`. The index writers are
   best-effort, so the row is logged and dropped.
2. **`open_and_reconcile_if_empty` contends with itself.** It holds the
   cached connection it checked out while it calls `reconcile_corpus`,
   which calls `open_index` and so gets a transient connection and re-runs
   the schema check. It then calls `open_index` again for the "re-open",
   still holding the first one, which is a second transient connection.
3. **A failed reconcile disables retries for good.** If
   `reconcile_corpus` returns `Err`, the function only logs it. It then
   finds the corpus still empty and records `(path, table)` in
   `reconciled_empty()`, so that corpus is never rebuilt again in this
   process, even though the rebuild never ran.

**Probed by the architect on 2026-11-28** with Python's `sqlite3`
(SQLite 3.46.1; the crate bundles its own SQLite, and the locking rules
are the same). The probe used two connections to one file with no busy
timeout. In case one, A holds a write transaction for 300 ms. In case two,
A holds an open read transaction:

```
delete | write-vs-write: ERR database is locked | write-during-read-txn: ERR database is locked | rows: 1
wal | write-vs-write: landed after 0.33s | write-during-read-txn: landed | rows: 3
```

The `wal` row had `journal_mode=WAL`, `synchronous=NORMAL` and
`busy_timeout=5000` set on both connections.

## Required behaviour

- **Every index connection** goes through `open_at`, both the cached slot
  and every transient one. Before its schema check, each sets:
  - a busy timeout of **5 seconds**, as a named constant;
  - `journal_mode=WAL`;
  - `synchronous=NORMAL`.

  If the database does not report `wal` back, `open_at` returns an error
  naming the mode it got. Set the busy timeout **first**, so the switch
  to WAL waits for another connection rather than failing.
- **Two concurrent writers both land.** One connection holds a write
  transaction for a few hundred ms while another thread writes through the
  public API (`index_turn`, which gets a transient connection because the
  slot is held). The second write waits and commits, and both rows are in
  the table afterwards. This is M42's exit criterion "two concurrent
  memory-index writers both land".
- **`open_and_reconcile_if_empty` holds no connection while it
  reconciles.** It drops the connection it used for the count before
  calling `reconcile_corpus`, and reopens once afterwards. With the slot
  already open for the current path, a search that reconciles an empty
  corpus opens **no** new database: `index_open_attempts()` does not
  move. Today it moves by 2.
- **A failed reconcile is retried.** `(path, table)` goes into
  `reconciled_empty()` only when `reconcile_corpus` returned `Ok` **and**
  the corpus is still empty. If the reconcile returned `Err`, the next
  search on that corpus reconciles again.
- **Preserved:** an empty corpus whose reconcile **succeeds** is still
  rebuilt once per path, not once per search. The existing
  `an_empty_corpus_is_reconciled_once_per_path` test passes unchanged.
  A populated corpus is not reconciled. The unknown-table path still
  returns the connection and skips the reconcile.

## Statement of work

**Closed file list:**
- `src/memory/index/mod.rs`: the production change (`open_at`,
  `open_and_reconcile_if_empty`, the constant);
- `src/memory/index/perf_tests.rs`: the new tests;
- `CLAUDE.md`: in the `src/memory/index.rs` row of the key-files table,
  one clause saying the connections run in WAL with `synchronous=NORMAL`
  and a 5 s busy timeout;
- this doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

If you find you need another file, write down why in the Update Log
before you edit it.

**Scoping hints (read these first, and widen only if you must):**
- `open_at`, `open_index`, `IndexConn` / `Held`, and
  `open_and_reconcile_if_empty` are all in `src/memory/index/mod.rs`.
  `reconcile_corpus` is in `src/memory/index/reconcile.rs`; it bumps
  `corpus_reconcile_count()` on entry, before it opens anything.
- The test seams already exist and are `#[cfg(test)]`:
  - `index_open_attempts()` counts every `open_at`;
  - `corpus_reconcile_count()` counts every `reconcile_corpus` call;
  - `close_index_conn(path)` re-keys the slot.

  `perf_tests.rs` shows how a test uses them.
- **The rusqlite 0.42 API, quoted from its source** (the executor has no
  web access):
  - `Connection::busy_timeout(&self, timeout: std::time::Duration) -> Result<()>`.
  - `pragma_update(None, name, value)` runs through `execute_batch` and
    cannot read the row that `journal_mode` returns. Use
    `pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0))`
    and compare the returned mode with `"wal"`, ignoring case.
  - `pragma_update(None, "synchronous", "NORMAL")` is fine.
- **WAL gotcha.** A *deferred* transaction that reads before it writes
  can get `SQLITE_BUSY` immediately under WAL, without waiting, when
  another connection committed in between. Every write transaction in
  `index/mod.rs` and `index/reconcile.rs` must start with a write, or
  begin `IMMEDIATE`
  (`conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)`).
  List each `.transaction()` site in the Update Log with what its first
  statement is. Change a site to `IMMEDIATE` only if it reads first.
- **Test hazards:**
  - `crate::test_home_guard()` is not re-entrant: take it once per test.
  - Each test owns its own tempdir `HOME`.
  - The connection slot is process-global, so a test that measures
    `index_open_attempts()` warms the slot for its own `HOME` first
    (`open_index()` then drop) and measures after that.
  - A thread you spawn shares the process `HOME`; join it before the
    test returns.
  - Never sleep longer than the busy timeout: the concurrent-writer test
    holds its transaction for well under 5 s (about 300 ms).
- **A failed reconcile without sleeping.** Make `reconcile_corpus` fail
  deterministically: for example, drop the corpus's table on the cached
  connection so the rebuild's first statement errors. The slot is not
  reopened, so the schema check does not recreate the table. Do not
  rely on the busy timeout, which would make the test take 5 s. Choose
  any deterministic fault, and say which you chose.

**Edit order:**
1. **Write the four new tests first**, in `perf_tests.rs`, and add no
   production change. Make **your first edit by turn 10.** Suggested
   names (you may rename them; list the final names in the Update Log):
   - `index_connections_run_in_wal_with_a_busy_timeout`: on the cached
     connection **and** on a transient one (hold the slot, open again),
     `PRAGMA journal_mode` reads `wal`, `PRAGMA busy_timeout` reads
     `5000`, and `PRAGMA synchronous` reads `1`.
   - `two_concurrent_index_writers_both_land`.
   - `reconciling_an_empty_corpus_opens_no_new_connection`.
   - `a_failed_reconcile_is_retried_on_the_next_search`: two searches
     while the fault holds give two reconciles, not one.
2. **Red run, once, before any production edit:**
   `cargo test --lib memory::index::perf_tests 2>&1 | grep -E '^test |^test result:|panicked'`.
   All four new tests must fail, and the three existing perf tests must
   pass. Paste the output **as it came out**.
3. **The production change** in `mod.rs`, then `reconcile.rs` only if a
   transaction site reads first.
4. **Green run:** the same command, once, with all seven passing. Paste
   it.
5. **Mutation run, once.** Delete only the busy-timeout line from
   `open_at` and run
   `cargo test --lib memory::index::perf_tests::two_concurrent_index_writers_both_land 2>&1 | grep -E '^test result:|panicked'`.
   It must fail. Paste the output, restore the line, and show with
   `git diff src/memory/index/mod.rs` that it is back.
6. `CLAUDE.md` clause, then the gates.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 100, so use them efficiently. Don't re-read a file you already
have.

## Acceptance criteria

- [ ] **Pragmas set:**
      `grep -cE 'busy_timeout\(|"journal_mode"|"synchronous"' src/memory/index/mod.rs`
      prints at least `3`, where today it prints `0`. The doc comments'
      word "synchronous" does not match, because of the quotes.
- [ ] **Red run pasted** (edit-order step 2): it was made before the first
      production edit, in the session's turn order, and shows the four new
      tests failing and the three old ones passing.
- [ ] **Green run pasted** (step 4) with all seven perf tests passing.
- [ ] **Mutation run pasted** (step 5): the concurrent-writer test fails
      without the busy timeout, and the line is restored.
- [ ] **Paste only runs you made.** Every pasted output must match a real
      tool result in the session log, and its caption must say what the
      run was. For each `test result:` line from a full lib run,
      passed + failed + ignored + `filtered out` equals the lib binary's
      test count. A run described but not in the log is treated as
      fabricated (`WORKFLOW.md` § "Red and mutation runs: three checks at
      review").
- [ ] **Counts:** the lib suite reports exactly **3356 + N passed**, where
      N is the number of tests you added (state N). No test is removed:
      `git diff` shows no deleted `#[test]` or `fn ` line in a test file.
- [ ] **Preserved:** `an_empty_corpus_is_reconciled_once_per_path`,
      `index_connection_is_opened_once_per_path` and
      `index_connection_follows_a_home_change` pass unchanged (they are in
      the green run).
- [ ] **Closed file list:**
      `git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M42-performance/phase-01-sqlite-wal.md)`
      names only the files listed above (plus `reconcile.rs` if a
      transaction site needed `IMMEDIATE`, with that recorded in the
      Update Log).
- [ ] **No new `unwrap()` / `expect()` / `panic!` in production code**, no
      `#[allow]`, and no `TODO`, `dbg!` or `println!` added to production
      code.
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

1. **Break down.** Write a numbered task list into one Update Log entry,
   including the `.transaction()` site list from the scoping hints. Done
   when that entry is written.
2. **Implement.** Edit-order steps 1–5. Done when the red, green and
   mutation runs are pasted and the mutation is restored.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls and paste each `test result:` line into a new Update Log entry.
   Done when the entry is written and the tree is committed.

## Authorizations

- The pragmas, the busy-timeout constant and the reconcile changes in
  `src/memory/index/mod.rs`.
- `TransactionBehavior::Immediate` at any write-transaction site in
  `index/mod.rs` or `index/reconcile.rs` whose first statement is a
  read.
- The temporary, reverted mutation.

## Out of scope

- **The `-wal` and `-shm` files** next to `memory.db`. They are SQLite's
  own files. Do not add them to `src/config/runtime_tree.rs`,
  `path_audit.rs` or `docs/architecture.md`.
- **Moving index work off the Tokio workers.** That is phase 02 (the
  event log) and phase 09 (the rest).
- **`daemoneye reindex`'s own code.** It gets WAL and the busy timeout
  through `open_at` like everything else.
- **Changing `SCHEMA_VERSION`.** WAL is a database setting, not a schema
  change.

## Update Log

<!-- entries appended below this line -->
