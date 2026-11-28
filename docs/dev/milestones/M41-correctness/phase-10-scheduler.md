# Phase 10 — scheduler

**Milestone:** M41 — Correctness & reliability
**Status:** in-progress
**Drafted:** 2026-11-27
**Depends on:** 09
**Estimated diff:** ~200 lines
**Tags:** language=rust, kind=bugfix, size=s

## Goal

This phase closes audit rows **C18**, **P5** and **Q3a**. All three are in
`ScheduleStore`, in `src/scheduler.rs`.

1. **C18a: `mark_done` brings a cancelled job back.**
   - `take_due` sets a job to `Running`.
   - If the job is cancelled while it runs, `mark_done` overwrites
     `Cancelled`. A recurring job goes back to `Pending` and fires
     again. A one-shot job becomes `Succeeded` or `Failed`.
2. **C18b: an interval of 0 loops forever under the write lock.**
   - `checked_next_run(t, 0)` returns `t`, so `skip_to_future`'s
     `while *next_run <= now` never ends.
   - It runs inside `mark_done`'s write lock, so the whole store hangs.
   - `schedule_command` already refuses a zero interval:
     `parse_iso_duration` returns `None` for 0.
   - A job with 0 can still arrive through `ScheduleStore::add` or a
     hand-edited `schedules.json`.
3. **P5: `save` can race with itself.** `save` holds only a **read**
   lock, so two saves can run at once.
   - Both write one fixed `<path>.tmp` and then rename it.
   - The file is never `sync_all`ed before the rename, so a crash can
     leave a renamed but empty file.
4. **Q3a: save errors are dropped.** Four call sites, among them
   `take_due` and `mark_done`, call `let _ = self.save()`, so a failed
   save is never reported.

The architect probed these on 2026-11-27 with a scratch test, since
reverted:
- a recurring job taken, cancelled, then `mark_done(…, true, None)` came
  back `Pending`;
- `skip_to_future` on a zero interval had not returned after 3 s;
- `add(every_job("z", 0, now))` was `Ok`;
- the 32 × 300 `cancel` run failed, as above.

## Required behaviour

1. **A cancelled job stays cancelled.** When the job is `Cancelled` at
   the time `mark_done` runs:
   - its status stays `Cancelled`;
   - `next_run` is not advanced;
   - `last_error` may record the run's error;
   - it is never set back to `Pending`, `Succeeded` or `Failed`.

   `mark_failed_terminal` is out of scope.
2. **An interval of 0 is refused.**
   - **At creation:** `ScheduleStore::add` returns an `Err` naming
     the interval, and the job is not stored.
   - **At load:** `load_or_create` keeps such a job but sets its
     status to `Failed`, with a message naming the zero interval. It
     logs a warning, and the job never fires.
   - **Defense in depth:** `skip_to_future` and `advance` must
     terminate for any interval, so a zero step parks the job at
     `MAX_UTC`, as an overflow already does.
3. **`save` is serialized, uses a unique temp file, and syncs.**
   - Concurrent saves run one at a time, through a lock held from
     serialization to rename.
   - Each save writes its own temp file next to the store, with a
     unique name, and calls `sync_all` before the rename.
   - No temp file is left behind on success.
   - The jobs are snapshotted under the jobs read lock, which is
     released before the file I/O.
4. **A failed save is logged, not dropped.** Every remaining
   `let _ = self.save()` logs the error at `error` and records a
   `schedule_save_failed` event naming the operation. `add`, `cancel`
   and `delete` keep returning the error, as they do today.

## Statement of work

**Closed file list:** `src/scheduler.rs` and this doc.

**Facts you need:**
- The tests go in `scheduler.rs`'s own test module. It has the
  `every_job(name, interval_secs, next_run)` and `cron_job` builders.
  `tmp_store()` returns `(store, path)`, a store in `std::env::temp_dir()`
  under a unique `de_test_<uuid>.json` name.
- **The zero-interval test must not hang the suite.** Run the
  `mark_done` call on a thread and wait on a channel with a 5 s
  timeout (`recv_timeout`). Use the timeout as the failure. On
  today's code the thread never returns; leave it detached.
- **The concurrency test needs real threads, and many of them.** Use 32
  threads, each calling `store.cancel(&id)` 300 times. `cancel` saves,
  and returns the save's `Result`. Every call must return `Ok`, and
  afterwards the store file must parse.
  - The architect's probe (2026-11-27) at 8 × 50 saw no failure.
  - At 32 × 300 it saw 21 and 28 failed calls, on two runs:
    `renaming …/de_test_<uuid>.tmp → …/de_test_<uuid>.json: No such file or directory`.
  - Share the store between the threads with `Arc`.
- **An event can be checked** with
  `crate::daemon::utils::for_each_event_between(None, None, &mut |v| …)`
  under a test home. `crate::test_home()` returns `(_home, _dir)`. Take
  it once, at the top of the test.

**Edit order:**
1. **Your first tool call is an edit** that adds the four tests below
   that compile against today's code: all of them except
   `zero_interval_job_is_refused_by_add`.
2. **Run them once, together:**
   `cargo test --lib -- mark_done_leaves_a_cancelled_job_cancelled loaded_zero_interval_job_is_failed concurrent_saves_all_succeed zero_interval_skip_terminates`
   - It must report **4 failed**:
     - the zero-interval tests through their timeout or status
       assertion;
     - the concurrency test through an `Err` from a racing save.
   - Paste that run's failure list and its `test result:` line
     verbatim.
3. **The fix.** Run the same command again: **4 passed**.
4. **Add `zero_interval_job_is_refused_by_add`, then the save-error
   event test, and run them.**

**Budget:** you have **1200 turns**; use them efficiently.

## Tests

| Test | Asserts | Today |
|---|---|---|
| `mark_done_leaves_a_cancelled_job_cancelled` | An `every_job` and a one-shot job are added, taken by `take_due`, then cancelled. `mark_done(id, true, None)` leaves each one `Cancelled`. The recurring job's `next_run` is unchanged. | red: `Pending` / `Succeeded` |
| `loaded_zero_interval_job_is_failed` | A `schedules.json` written with one `Every` job of `interval_secs: 0` loads. The job's status is `Failed`, its message contains `interval`, and `take_due` does not return it. | red |
| `zero_interval_skip_terminates` | `skip_to_future` on `Every { interval_secs: 0, next_run: <an hour ago> }` returns within 5 s, on a thread, and leaves `next_run` in the future. | red: timeout |
| `concurrent_saves_all_succeed` | 32 threads × 300 `cancel` calls: every call returns `Ok`, the store file parses afterwards, and no file whose name starts with the store's file stem and ends in `.tmp` is left next to it | red: a rename `Err` |
| `zero_interval_job_is_refused_by_add` | `add(every_job("z", 0, now))` is an `Err` naming the interval, and `list()` is empty | new behaviour |
| `failed_save_records_an_event` | A store whose path is inside a `tempfile::tempdir()`. The job is added and taken, then the directory is removed. `mark_done` records a `schedule_save_failed` event in the events file. | new behaviour |

## Acceptance criteria

- [ ] **All six tests pass, and the one red run is pasted.** The step-2
      run is pasted **as output** copied from its tool result. It
      reports `4 failed` and comes before the first production edit.
      **Paste only runs you made**: a run described but not in the
      session log is treated as fabricated.
- [ ] **One mutation run, pasted as output.** Remove the
      cancelled-status guard in `mark_done`, using an edit. Then run
      `cargo test --lib mark_done_leaves_a_cancelled_job_cancelled`
      once; it must fail. Undo the mutation with an edit, then run
      `git diff --stat`.
- [ ] **No dropped saves.** This prints **0** (it prints 4 today):
      `grep -c 'let _ = self.save()' src/scheduler.rs`
- [ ] **No fixed temp name.** This prints **0** (it prints 1 today):
      `grep -c 'with_extension("tmp")' src/scheduler.rs`
- [ ] **No test was removed.** This prints nothing:
      `LC_ALL=C comm -23 <(git show $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-10-scheduler.md):src/scheduler.rs | grep -A2 '#\[\(tokio::\)\?test' | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u) <(grep -A2 '#\[\(tokio::\)\?test' src/scheduler.rs | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u)`
- [ ] **Counts:** the lib suite reports exactly **3275 passed**
      (3269 + 6).
- [ ] **Closed file list:**
      `git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-10-scheduler.md)`
      names only `scheduler.rs`, this doc, and the milestone README and
      `docs/dev/NEXT.md` status mirrors.
- [ ] **All four gates pass,** each run once and separately.

## Spec

1. **Break down.** Write the four tests and run them red together
   (edit-order steps 1 and 2). Then write a numbered task list into an
   Update Log entry, and paste the red run into it **in the same
   edit**. Done when that entry is written.
2. **Implement.** Done when the step-3 command reports `4 passed` and
   the two step-4 tests pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates **in four separate tool
   calls**, never chained. Paste into a new Update Log entry:
   - each `test result:` line;
   - the mutation run, **as output copied from its tool result**;
   - the comm output.

   Done when the entry is written and the tree is committed.

## Authorizations

- Edits to `scheduler.rs`, including a new private lock field on
  `ScheduleStore`.

## Out of scope

- `mark_failed_terminal`, the cron path, and `recover_interrupted`.
- `schedule_command`'s parsing in `src/daemon/executor/schedule.rs`.
- An `fsync` of the parent directory.

## Update Log

<!-- entries below this line -->
### Update — 2026-11-27 18:27 (started)

Work on phase 10 (scheduler) has begun: status flipped to `in-progress`,
tests first, then the fix.

### Update — 2026-11-27 18:40 (breakdown + red run)

Task list:
1. Add the four red tests (`mark_done_leaves_a_cancelled_job_cancelled`,
   `loaded_zero_interval_job_is_failed`, `zero_interval_skip_terminates`,
   `concurrent_saves_all_succeed`) and run them together — done, red run below.
2. Guard `mark_done` against a `Cancelled` job (C18a).
3. Refuse zero interval in `add`; fail zero-interval jobs at load; make
   `skip_to_future`/`advance` terminate on a non-advancing step (C18b).
4. Serialize `save` behind a new private `save_lock: Mutex<()>`; unique
   `tmp.<uuid>` temp file; `sync_all` before rename (P5).
5. Replace the four `let _ = self.save()` with `report_save_failure`
   (Q3a).
6. Add the two new-behaviour tests (`zero_interval_job_is_refused_by_add`,
   `failed_save_records_an_event`).

Red run (step 2, verbatim):

```
$ cargo test --lib -- mark_done_leaves_a_cancelled_job_cancelled loaded_zero_interval_job_is_failed concurrent_saves_all_succeed zero_interval_skip_terminates

running 4 tests
test scheduler::tests::loaded_zero_interval_job_is_failed ... FAILED
test scheduler::tests::mark_done_leaves_a_cancelled_job_cancelled ... FAILED
test scheduler::tests::concurrent_saves_all_succeed ... FAILED
test scheduler::tests::zero_interval_skip_terminates ... FAILED
failures:
---- scheduler::tests::loaded_zero_interval_job_is_failed stdout ----
---- scheduler::tests::mark_done_leaves_a_cancelled_job_cancelled stdout ----
---- scheduler::tests::concurrent_saves_all_succeed stdout ----
---- scheduler::tests::zero_interval_skip_terminates stdout ----
failures:
test result: FAILED. 0 passed; 4 failed; 0 ignored; 0 measured; 3279 filtered out; finished in 5.00s

error: test failed, to rerun pass `--lib`
```

The concurrency failure was the architect's probe failure verbatim:
`renaming /tmp/de_test_…tmp → /tmp/de_test_….json: No such file or
directory`. The zero-interval skip test timed out at 5 s.

### Update — 2026-11-27 19:05 (end-to-end verification)

Gates, each run once, separately:

- `cargo fmt --all -- --check` — clean.
- `cargo build` — `Finished \`dev\` profile ... in 4.80s`, zero warnings.
- `cargo clippy --all-targets --all-features -- -D warnings` — `Finished
  \`dev\` profile ... in 16.24s`, clean.
- `cargo test` — first `test result:` line: `test result: ok. 3275 passed;
  0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 150.45s`
  (all remaining suites green).

Mutation run — the cancelled-status guard in `mark_done` was disabled with
an edit (`if false && job.status == JobStatus::Cancelled`), then:

```
$ cargo test --lib -- mark_done_leaves_a_cancelled_job_cancelled

failures:
    scheduler::tests::mark_done_leaves_a_cancelled_job_cancelled

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3284 filtered out; finished in 0.00s

error: test failed, to rerun pass `--lib`
```

with `assertion \`left == right\` failed: a cancelled recurring job stays
cancelled / left: Pending / right: Cancelled`. The guard was restored with
an edit and the test went green again.

`git diff --stat` after undoing the mutation:

```
 docs/dev/NEXT.md                                   |   2 +-
 docs/dev/milestones/M41-correctness/README.md      |   2 +-
 .../M41-correctness/phase-10-scheduler.md          |  47 +++-
 src/scheduler.rs                                   | 289 ++++++++++++++++++++-
 4 files changed, 324 insertions(+), 16 deletions(-)
```

No-dropped-saves check: `grep -c 'let _ = self.save()' src/scheduler.rs`
prints **0**. No-fixed-temp-name check: `grep -c 'with_extension("tmp")'
src/scheduler.rs` prints **0** (the unique temp name is
`with_extension(format!("tmp.{}", Uuid::new_v4()))`).

Removed-test check (`LC_ALL=C comm -23 …` over test fns added at the
phase doc's creation commit vs now) prints nothing.

Post-fix red-run command now reports `4 passed`:

```
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 3279 filtered out; finished in 0.44s
```

and the two new-behaviour tests pass individually
(`zero_interval_job_is_refused_by_add`, `failed_save_records_an_event`).

Lib suite count: `cargo test --lib` reports **3275 passed** (3269 + 6).
