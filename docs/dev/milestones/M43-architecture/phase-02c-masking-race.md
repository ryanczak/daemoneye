# Phase 02c — masking-race: `patterns()` never overwrites an installed set; the tests that swap the global set take turns

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
**Drafted:** 2026-11-29
**Depends on:** phase 02b (done)
**Estimated diff:** about +25 / −5 lines
**Tags:** language=rust, kind=fix, size=xs

## Goal

This phase is an M42 carry-forward.
`ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
failed 10 of 40 runs under `cargo test --lib ai::filter`. It has two
causes:

1. **Production: `patterns()` checks, then writes, without holding one
   lock.** It reads `PATTERNS` and finds `None`. It drops the read lock,
   takes the write lock, and stores the built-ins. If an
   `init_masking(extras)` lands between those two steps, the built-ins
   overwrite the extras, and the user's `[masking] extra_patterns`
   silently stop applying.
2. **Tests: four tests replace the process-wide pattern set while running
   in parallel.** The reinit test installs a `DEPROBE` pattern and then
   asserts that it masks. If another test calls `init_masking(&[])` in the
   middle of that, the assertion fails.

After this phase, `patterns()` installs the built-ins only if the slot is
still `None` while it holds the write lock. Every test that calls
`init_masking` holds one test-only lock while it runs.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **`patterns()` and `init_masking`** are in `src/ai/filter.rs`, around
  `static PATTERNS: RwLock<Option<Masker>>`.
  - `init_masking` replaces the whole set every time it is called.
  - `patterns()` returns a `RwLockReadGuard`.
  - Production calls `init_masking` from `daemon/startup.rs`, and from
    `config/handle.rs` on reload.
- **The test call sites of `init_masking`.** All four take the new lock:
  - `src/ai/filter.rs`, `json_secret_rule_keeps_its_key`;
  - `src/ai/filter.rs`, `reinit_tests::masking_reinit_applies_a_new_extra_pattern`.
    It calls `init_masking` twice, and holds the lock for the whole test;
  - `src/cost.rs`, `emit_cost_logs_ai_cost_and_feeds_the_ledger`. It already
    takes `crate::test_home_guard()`;
  - `src/daemon/server/shells_tests.rs`,
    `last_line_is_the_last_visible_non_empty_line`.
- **Lock order.** The cost test takes `test_home_guard()` first, then the
  masking lock. No test may take them in the other order.
  `test_home_guard` is not re-entrant: take it once.
- **Pattern to copy:** `src/lib.rs` has `pub static TEST_HOME_LOCK:
  std::sync::Mutex<()>`. The new lock has the same shape, under
  `#[cfg(test)]`. Lock it with `.unwrap_or_log()`
  (`crate::util::UnpoisonExt`), so one failing test does not poison the
  lock for every test after it.

## Required behaviour

1. **`patterns()` uses double-checked locking.**
   1. Take the read lock. If the slot is `Some`, return that guard.
   2. Otherwise drop it and take the write lock. Store
      `compile_patterns(&[])` **only if the slot is still `None`**.
   3. Drop the write lock, then take the read lock and return it.

   It returns the same type as today. `init_masking` is unchanged.
   Update `patterns()`'s doc comment to say why the second check exists.
2. **`#[cfg(test)] pub(crate) static MASKING_TEST_LOCK: std::sync::Mutex<()>`**
   goes in `src/ai/filter.rs`. Each of the four tests above holds a guard
   on it, taken at the top of the test and held until it returns. Change
   nothing else in those tests.

## Statement of work

**Closed file list:**
- `src/ai/filter.rs`, `src/cost.rs`, `src/daemon/server/shells_tests.rs`
- This doc, the milestone README's row 02c, and `docs/dev/NEXT.md`.

**How to work:**
1. **Before any edit, record the red baseline.** Run this one command
   once, with `timeout_secs: 600`, and paste its output:

   ```
   cargo test --lib ai::filter --no-run 2>&1 | tail -1; f=0; for i in $(seq 40); do cargo test --lib ai::filter 2>&1 | grep -q '^test result: ok' || f=$((f+1)); done; echo "failures: $f/40"
   ```

   Expect a non-zero count. The architect measured `failures: 18/40` on
   2026-11-29. If yours prints `failures: 0/40`, say so in the Update Log
   and carry on. That is not a blocker.
2. **First edit by turn 6:** add the lock and take it in the two
   `filter.rs` tests.
3. Take the lock in the `cost.rs` and `shells_tests.rs` tests.
4. Rewrite `patterns()` (rule 1). Run `cargo build`.
5. Run the step 1 command again, once, and paste its output.

**Running commands:**
- Pass `timeout_secs: 600` for every `cargo` call.
- Never background a command and then poll it. **Do not run the 40-run
  loop more than twice**: once for step 1 and once for step 5.
- The post-write lint hook can delete an import that only tests use. Keep
  any test-only `use` inside a `#[cfg(test)]` item.
- **Run every acceptance command on the final tree.**

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 60.

## Acceptance criteria

- [ ] The step 5 run prints `failures: 0/40`.
- [ ] `grep -c 'MASKING_TEST_LOCK' src/ai/filter.rs src/cost.rs src/daemon/server/shells_tests.rs`
      shows `src/ai/filter.rs` at 3 or more (the static and two tests), and
      each of the other two files at 1 or more.
- [ ] In `patterns()`, the write-locked branch stores the built-ins inside
      an `if` that tests the write guard's slot for `None`. Paste the
      function.
- [ ] **Lib count is 3279**, unchanged from phase 02b. Paste it. No test is
      added or removed.
- [ ] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]` / `unsafe`**
      in production code.
- [ ] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints. A `panicked` line
      that ends in `... ok` is a test name, not a failure. If the only
      failure is `a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run it by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.

      `masking_reinit_applies_a_new_extra_pattern` is **no longer an
      allowed flake.** If it fails, the phase is not done.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry,
   with the step 1 baseline pasted into it.
2. **Implement.** Work in the "How to work" order. Done when step 5
   prints `failures: 0/40`.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- The test-only lock, and its acquisition in the four tests.

## Out of scope

- Moving `PATTERNS` into a non-global owner (phase 08).
- Any other test that calls `mask_sensitive` without calling
  `init_masking`.
- The `init_masking(&[])` calls in `tests/integration.rs` and
  `tests/isolation.rs`. Each of those files builds its own test binary,
  which runs in its own process, so those calls never touch the lib
  tests' set.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-30 (end-to-end verification)

**Step 5 re-run (the same 40-run loop as step 1, once, on the final tree):**

```
$ cargo test --lib ai::filter --no-run 2>&1 | tail -1; f=0; for i in $(seq 40); do cargo test --lib ai::filter 2>&1 | grep -q '^test result: ok' || f=$((f+1)); done; echo "failures: $f/40"

  Executable unittests src/lib.rs (target/debug/deps/daemoneye-070561cf21b2a77a)
failures: 0/40
```

Positive control: the same loop printed `failures: 12/40` before the fix
(pasted in the started entry above), in the same session on the same host —
the measurement is live, and the flake is gone.

**`patterns()` as it now stands (write-locked branch stores the built-ins
inside an `if` on the write guard's slot):**

```rust
fn patterns() -> std::sync::RwLockReadGuard<'static, Option<Masker>> {
    if PATTERNS.read().unwrap_or_log().is_some() {
        return PATTERNS.read().unwrap_or_log();
    }
    {
        let mut guard = PATTERNS.write().unwrap_or_log();
        if guard.is_none() {
            *guard = Some(compile_patterns(&[]));
        }
    }
    PATTERNS.read().unwrap_or_log()
}
```

**Lock-site grep:**

```
$ grep -c 'MASKING_TEST_LOCK' src/ai/filter.rs src/cost.rs src/daemon/server/shells_tests.rs
src/ai/filter.rs:5
src/cost.rs:1
src/daemon/server/shells_tests.rs:1
```

`filter.rs` ≥ 3 (static + doc-comment mention + two test sites + import);
the other two files each have their one test site.

**Closed file list check (`git diff --stat` against the drafting commit
`1de310ce`):**

```
 docs/dev/NEXT.md                                   |  2 +-
 docs/dev/milestones/M43-architecture/README.md     |  2 +-
 .../M43-architecture/phase-02c-masking-race.md     | 34 +++++++++++++++++++++-
 src/ai/filter.rs                                   | 34 +++++++++++++------
 src/cost.rs                                        |  2 ++
 src/daemon/server/shells_tests.rs                  |  2 ++
 6 files changed, 64 insertions(+), 12 deletions(-)
```

Only the closed list (the three source files plus the three doc files the
spec names) and no test added or removed.

**Gate 1 — `cargo fmt --all -- --check`:** exit 0, no output.

**Gate 2 — `cargo build`:**

```
   Compiling daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 5.00s
```

Zero warnings.

**Gate 3 — `cargo clippy --all-targets --all-features -- -D warnings`:**

```
    Checking daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 14.56s
```

**Gate 4 — `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:**

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3279 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 139.57s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.39s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.31s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.41s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.73s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.83s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

Lib count 3279, unchanged from phase 02b. No `panicked` failure lines;
`a_root_edit_on_a_host_answers_the_password_prompt` did not fail.

**No new `unwrap()`/`expect()`/`panic!`/`#[allow]`/`unsafe` in production
code:** `git diff 1de310ce -- <three source files>` plus a grep for those
tokens on added lines returns nothing. The only new lock acquisitions use
`.unwrap_or_log()`.

### Update — 2026-11-30 (started)

Work has begun on this phase.

**Task list:**

1. Record the red baseline: 40 sequential runs of `cargo test --lib ai::filter`,
   count non-ok results. Paste the output.
2. Add `#[cfg(test)] pub(crate) static MASKING_TEST_LOCK: Mutex<()>` to
   `src/ai/filter.rs`; take a guard on it in `json_secret_rule_keeps_its_key`
   and `reinit_tests::masking_reinit_applies_a_new_extra_pattern`.
3. Take the same lock in `src/cost.rs::emit_cost_logs_ai_cost_and_feeds_the_ledger`
   (after `test_home_guard`, per the lock order) and in
   `src/daemon/server/shells_tests.rs::last_line_is_the_last_visible_non_empty_line`.
4. Rewrite `patterns()` to double-checked locking: read check → write lock →
   install built-ins only if the slot is still `None` → drop write lock →
   read guard. Update the doc comment.
5. Re-run the 40-run loop; expect `failures: 0/40`.
6. Run the four acceptance gates on the final tree, capture evidence,
   commit.

**Red baseline (step 1, run once, 2026-11-30):**

```
$ cargo test --lib ai::filter --no-run 2>&1 | tail -1; f=0; for i in $(seq 40); do cargo test --lib ai::filter 2>&1 | grep -q '^test result: ok' || f=$((f+1)); done; echo "failures: $f/40"

  Executable unittests src/lib.rs (target/debug/deps/daemoneye-070561cf21b2a77a)
failures: 12/40
```

Non-zero, as expected (architect measured 18/40 on 2026-11-29). Proceeding.
