# Bug 1 on phase-08e: `TestSpendGuard` pins the ledger it is given but restores the test static on drop

**Severity:** major
**Status:** fixed
**Filed:** 2026-11-30

## What's wrong

`TestSpendGuard::set` now takes the ledger to pin
(`src/daemon/spend.rs:319-327`) and replaces that ledger's value. Its
`Drop` (`src/daemon/spend.rs:331-334`) still writes the saved value into
the test static:

```rust
impl Drop for TestSpendGuard {
    fn drop(&mut self) {
        *LEDGER.0.lock().unwrap_or_log() = self.0.take();
    }
}
```

So a guard on any ledger other than `LEDGER` has two faults:
- the ledger it pinned is never restored; it stays pinned at the
  test's value;
- `LEDGER` is overwritten with the other ledger's previous value.

The guard's own doc comment
(`src/daemon/spend.rs:310-313`) says the opposite: it "pins whichever
ledger it is given … and restores the previous value on drop". The one
user, `run_scheduled_job_inner_propagates_watchdog_budget_refusal`
(`src/daemon/scheduled_tests.rs:837`), pins `state.spend`. When it
drops, it writes `None` into `LEDGER`.

The review reproduced this on `e4e33bb8`, in a scratch worktree, with
this probe test added to `spend.rs`:
1. under `test_home_guard` and a throwaway HOME, make a fresh ledger `l`;
2. call `l.record(0.5)`;
3. in an inner scope, `TestSpendGuard::set(&l, 3.0)`, then let it drop;
4. assert that `l.spent_today()` is 0.5.

It printed `restored: got 3` and
`test result: FAILED. 0 passed; 1 failed`.

No test fails today. The only user drops its state right after the
guard, and every `LEDGER` reader holds `test_home_guard`. But this is the
same class of fault as bug-08d-1: a guard that cleans up a global instead
of the instance it was made from. Phase 08e2 and later state phases will
pin `state.spend` again.

## What should happen

Dropping a `TestSpendGuard` restores the ledger it was made from, to the
value that ledger held before `set`, and touches no other ledger. That
includes `LEDGER`.

## Root cause

When `set` gained the `ledger` parameter, the guard kept its old shape,
`TestSpendGuard(Option<Ledger>)`. It does not remember which ledger it
pinned, so `Drop` can only name the static.

## Definition of done

- [ ] A test named `test_spend_guard_restores_the_ledger_it_pinned` in
      `src/daemon/spend.rs` checks both of these:
      - the probe above: after the guard drops, `l.spent_today()` is
        back to the recorded 0.5;
      - `LEDGER.spent_today()` read before the guard is equal to
        `LEDGER.spent_today()` read after it drops. Pin the HOME and the
        day; compare with an epsilon.
- [ ] `cargo test --lib test_spend_guard_restores_the_ledger_it_pinned 2>&1 | grep -E '^test result:'`
      prints `ok. 1 passed`. On `e4e33bb8` it prints `ok. 0 passed`,
      because the test does not exist. With the test added and `Drop`
      unchanged, it prints `FAILED. 0 passed; 1 failed`. Paste that red
      line.
- [ ] `grep -n 'LEDGER' src/daemon/spend.rs` shows no match inside
      `impl Drop for TestSpendGuard`.
- [ ] The four gates pass, with lib at **3297**, integration 45 and
      isolation 13. No other assertion changes.

## Fix — 2026-11-30 (architect takeover)

- `TestSpendGuard` is now `TestSpendGuard<'a>(&'a SpendLedger, Option<Ledger>)`.
  It keeps the ledger it pinned, and its `Drop` restores that ledger.
  `awk '/impl Drop for TestSpendGuard/,/^}/' src/daemon/spend.rs | grep -c LEDGER`
  prints `0`.
- The new test `test_spend_guard_restores_the_ledger_it_pinned`:
  - **Red,** on the old guard: `panicked … the pinned ledger is restored: got 3`,
    `test result: FAILED. 0 passed; 1 failed`.
  - **Green:** `test result: ok. 1 passed; 0 failed`.
- **Also fixed, as the review noted:** `src/config/types.rs`'s
  `BudgetConfig` doc link now names
  `SpendLedger::spent_today`, not the test-only free function. It is a
  one-line doc fix outside the phase list.
