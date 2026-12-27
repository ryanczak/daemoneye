# Bug 1 on phase-06d: the self-resume path fails silently, and the backoff wraps to 0 s

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-27, `354574a3`)
**Filed:** 2026-12-27

## What's wrong

1. **`fire_resume_timer` and the `Parked` arm throw away the errors that stop a self-resume.**
   - In `fire_resume_timer` (`src/daemon/factory/mod.rs:375-410`), a failed `read_ledger` (`:385-388`), a failed `fold` (`:389-392`) and a failed `append` of `Resumed` (`:396-406`, `.is_err()`) each `return` without a word. A parked quota or infra run then never resumes, and nothing in `daemon.log` says why.
   - The run task's `Parked` arm (`src/daemon/factory/mod.rs:281`) does `read_ledger(&path).ok().and_then(|r| fold(&r).ok())`. A read or fold failure there means no detail in the park notice and, new in this phase, no timer armed at all. That is silent as well.
   - The executor flagged the first point itself and argued that a restart's `arm_parked` retries the resume. That holds only if someone restarts the daemon, and with no log line nobody knows a restart is needed.
   - The same file already logs the analogous failure: `cannot append run_finished to {}: {e}` at `:311`, and the scan's `log::warn!`s at `:142` and `:160`.

2. **`auto_resume_delay` wraps to zero.** `src/factory/state.rs:525-530`:

   ```
   let delay = AUTO_RESUME_BASE_SECS
       .checked_shl(state.auto_resumes)
       .unwrap_or(AUTO_RESUME_MAX_SECS);
   ```

   `u64::checked_shl` returns `None` only when the shift is 64 or more. Bits shifted out of the top are lost silently. Measured with the same expression:

   ```
   6 -> 3600   58 -> 3600   61 -> 3600
   62 -> 0     63 -> 0      64 -> 3600   4294967295 -> 3600
   ```

   At 62 and 63 resumes, the delay is `Some(0 s)`: two back-to-back retries with no backoff, after about 2.5 days at the one-hour cap. `the_backoff_doubles_to_an_hour` checks only 6 and `u32::MAX`, so it misses this. The phase's Update Log says the doubling "saturates", but it does not.

## What should happen

- STANDARDS.md §2.1: "Never silently swallow a `Result` you don't want to ignore — that's how bugs hide." When a self-resume fails for an infrastructure reason, the daemon log carries a `log::warn!` with the ledger path and the error, as `run_finished`'s append failure does. The same applies when the `Parked` arm cannot read or fold the ledger.
- Phase doc, Behaviour: `60 s × 2^auto_resumes`, capped at 3600 s. "The doubling must not overflow when `auto_resumes` is large." Every `auto_resumes` from 6 up gives 3600 s. No count gives less than 60 s.

## Root cause

1. Each fallible step in the timer is matched with `Err(_) => return` or `.is_err()`, so the error value is dropped. The `Parked` arm turns both `Result`s into `Option`s with `.ok()`.
2. `checked_shl` checks the shift amount, not the value. It is not an overflow check on the product.

## Definition of done

- [ ] `awk '/^fn fire_resume_timer/,/^}/' src/daemon/factory/mod.rs | grep -c 'log::warn!'` prints at least 3: the read, fold and append failures each log the ledger path and the error. On the current tree it prints 0.
- [ ] `grep -cF '.ok().and_then(|r| fold(&r).ok())' src/daemon/factory/mod.rs` prints 0: a read or fold failure in the `Parked` arm is logged, not dropped. On the current tree it prints 1.
- [ ] A test named `the_backoff_never_wraps_to_zero` exists in `src/factory/state_tests.rs` and passes. For every `auto_resumes` from 6 through 128, and for `u32::MAX`, on a quota park, `auto_resume_delay` gives `Some(3600 s)`. `grep -c 'fn the_backoff_never_wraps_to_zero' src/factory/state_tests.rs` prints 1. On the current tree it prints 0.
- [ ] With today's `checked_shl(..).unwrap_or(..)` expression put back, `cargo test --lib the_backoff_never_wraps_to_zero` fails. With the fix restored, it passes. A new Update Log entry pins both `test result:` lines.
- [ ] All four gates pass, and `tests/hygiene_allowlist.txt` is unchanged.
