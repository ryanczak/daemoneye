# Phase 06d: self-resuming parks

**Milestone:** M54 — Factory foundations
**Status:** in-progress
**Depends on:** 06b
**Estimated diff:** ~450 lines, more than half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

A `quota` park (a provider's rate or usage limit) and an `infra` park (sbx or the executor endpoint down after retries) resume by themselves after a backoff. Rule 14 of the milestone README covers them; no person needs to answer them.

A self-resume is not an answer. Rule 16 says only a person answers a park, so it is its own ledger record, `resumed`. A person can still answer or stop such a park before the backoff ends.

The backoff survives a restart. A long streak of retries tells the chat once, not on every retry.

## Behaviour

### The ledger and the fold (`src/factory/ledger.rs`, `src/factory/state.rs`)

**`LedgerRecord::Resumed { ts, park: String }`** serializes with `"event": "resumed"`. The fold refuses it unless all of these hold:
- the open park's id equals `park`;
- the open park's gate is `Quota` or `Infra`.

Otherwise it acts like an approve without a budget reset:
- `resumed = Some(open.resume)` and `open_park = None`;
- `auto_resumes += 1`.

**`RunState.auto_resumes: u32`** counts the self-resumes in the current streak. Any `StepOutcome` whose result is not `Park { gate: Quota | Infra, .. }` resets it to 0. A person's `Answered` also resets it to 0.

**`auto_resume_delay(state: &RunState) -> Option<Duration>`** is pure:
- `None` unless the open park's gate is `Quota` or `Infra`;
- otherwise `60 s × 2^auto_resumes`, capped at 3600 s. The doubling must not overflow when `auto_resumes` is large.

### The daemon (`src/daemon/factory/`)

**Arming.** When a run task ends `Parked` and `auto_resume_delay` is `Some(d)`, the task arms a timer for `park ts + d`. The park ts is the `Parked` record's `ts`, which `OpenPark` gains as `since: DateTime<Utc>`. The compiler names every `OpenPark` literal to update. The timer is a tokio task.

**Firing.** When the timer fires:
1. Re-read and fold the ledger.
2. Do nothing if any of these holds:
   - the daemon is shutting down;
   - the run is live;
   - the open park is gone, or has another id (a person answered or stopped it).
3. Otherwise append `Resumed { ts: now, park }` and call `resume_eligible`.

**Startup.** `arm_parked(state)` arms a timer for every parked run whose delay is `Some`, at `park ts + delay`. A time already past fires at once. Startup calls it right after `resume_eligible`.

**Notices.** In a streak, only the first park publishes `factory_park`, the one routed to the chat. The first park is the one at `auto_resumes == 0`.

Each later park publishes `retry_notice(run, park, gate, detail, in_secs)`:
- `Source::Factory`, severity Info, name `factory_retry`;
- title `[Factory] <run> retrying (<gate>) in <in_secs> s: <detail's first line, cut to 120>`;
- labels `run`, `park` and `gate`.

The default routes do not send it anywhere, so it reaches only the journal and `top`.

## Scope

**Scoping hints.** The closed file list:
- `src/factory/ledger.rs`, `src/factory/state.rs` and their sibling test files;
- `src/daemon/factory/mod.rs` (the arming in the task, `arm_parked`, the timer);
- `src/daemon/factory/notices.rs` (`retry_notice`) and its tests;
- `src/daemon/factory/control_tests.rs` or a new `src/daemon/factory/resume_tests.rs` for the daemon tests;
- `src/daemon/startup.rs` (one line: the `arm_parked` call);
- this phase doc.

**File caps.** `src/daemon/startup.rs` is at 727 lines. Do not let any file pass 800 production lines.

Make your first edit by turn 10, then work in this order:
1. the `Resumed` record and the fold;
2. `auto_resume_delay`;
3. `retry_notice`;
4. the timer, the arming and `arm_parked`;
5. the startup line.

Run `cargo build` after each step. The compiler names every exhaustive `match` on `LedgerRecord`. You have 1200 turns; use them efficiently.

**Facts, so you need not look them up.**
- **06a/06b:**
  - `src/daemon/factory/mod.rs` has `spawn` (the run task and its `DriveEnd` match), `resume_eligible`, `FactoryRuns::{scan, is_live, stop_all}`, the `shutting_down` flag, `publish`, and `open_park_detail`.
  - The task already reads the open park's detail from the ledger when it ends `Parked`.
- **The fold:** `crate::factory::state::{fold, RunState, OpenPark}`. Its `apply` match is where each `LedgerRecord` changes the state; `Answered`'s arm is the analogue for `Resumed`.
- **Tests:**
  - The 06b fixtures in `src/daemon/factory/control_tests.rs` show the parking runner, the hand-written ledgers, the inline bus subscriber, `crate::test_home()` and the live-map poll.
  - For the backoff, use `#[tokio::test(start_paused = true)]`: tokio's clock then jumps ahead whenever every task is idle, so a 60 s timer fires at once in test time. Write the parked ledger's `ts` as `chrono::Utc::now()`; the timer's sleep is computed from that, and the paused clock advances it.
  - Never sleep on the real clock longer than the 20 ms poll.
- **The real daemon:** never stop, start or restart the real daemon (`daemoneye daemon`, `pkill`, `kill`). Every test runs against `crate::test_home()`.
- **The lint_fix hook** deletes test-only imports from production files after each write. Keep test imports in the test files.

## Spec

1. **Break down** the work: the record and the fold, the delay, the notice, the timer and arming, the startup call, the tests.
2. **Implement** it. The tests have fixed names:
   - `a_resumed_record_reopens_a_quota_or_infra_park_only`:
     - a quota park followed by `resumed` folds to `open_park: None`, `resumed: Some(<its resume>)` and `auto_resumes: 1`;
     - the fold refuses `resumed` on a `blocker` park, and on a wrong park id.
   - `auto_resumes_resets_on_progress_and_on_an_answer`:
     - two quota parks, each resumed, give `auto_resumes: 2`;
     - a `drafted` outcome resets it to 0;
     - a person's `answered` resets it to 0.
   - `the_backoff_doubles_to_an_hour`: `auto_resume_delay` gives 60, 120 and 240 s for 0, 1 and 2 resumes, and 3600 s for 6 and for `u32::MAX`. It gives `None` for a blocker park and for no park.
   - `a_quota_park_resumes_itself_after_the_backoff` (paused clock): a hand-written quota-parked ledger, `arm_parked`, and a parking runner that parks `quota` again:
     - the ledger gains `resumed`, then an intent, an outcome and a new `parked`;
     - the first park of the streak published no `factory_retry`, and the second published one.
   - `a_person_answer_beats_the_timer` (paused clock): with the timer armed, a person stops the park before it fires. After the backoff, the ledger holds no `resumed` and ends `run_finished`.
   - `a_retry_notice_is_not_routed_by_default`: `retry_notice`'s fields follow the Behaviour section, and under `default_routes` it matches neither the history sink nor the chat-notice sink.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, give two production mutations with their failing output, pinning only the `test result:` lines:
   - the timer not checking that the park is still open, which fails `a_person_answer_beats_the_timer`;
   - the delay without its cap, which fails `the_backoff_doubles_to_an_hour`.

   Restore each and show the test passing. Then give the four gate tails.

## Acceptance criteria

- [ ] `grep -rhoE 'fn (a_resumed_record_reopens_a_quota_or_infra_park_only|auto_resumes_resets_on_progress_and_on_an_answer|the_backoff_doubles_to_an_hour|a_quota_park_resumes_itself_after_the_backoff|a_person_answer_beats_the_timer|a_retry_notice_is_not_routed_by_default)\b' src | sort -u | wc -l` prints 6.
- [ ] `grep -c 'Resumed' src/factory/ledger.rs` prints at least 1.
- [ ] `grep -c 'arm_parked' src/daemon/startup.rs` prints 1.
- [ ] `git diff --stat` shows no change to `tests/hygiene_allowlist.txt`.
- [ ] All four gates pass.

## Out of scope

- `top`'s display of a retrying run (phase 10).
- Real runners that raise quota or infra parks (phases 07 and 08).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-27 16:55 (progress)

Work has begun on the self-resuming parks: the `Resumed` ledger record and its fold arm, `auto_resume_delay`, the `factory_retry` notice, the arming timer in the daemon's run task and `arm_parked` at startup, plus the six fixed tests. Order per the spec's scoping hints; `cargo build` after each step.

### Update — 2026-12-27 17:10 (end-to-end verification)

Two production mutations, each restored and re-shown green. All four gates
run clean afterwards (tails below).

**Mutation 1 — the timer not checking that the park is still open.** Removed
the `match folded.open_park { Some(open) if open.park == park && … }`
guard from `fire_resume_timer` in `src/daemon/factory/mod.rs`:

```
test daemon::factory::resume_tests::a_person_answer_beats_the_timer FAILED
thread 'a_person_answer_beats_the_timer' panicked at src/daemon/factory/resume_tests.rs:196:5:
assertion `left == right` failed: the person's stop finished the run: ["run_started", "parked", "answered", "run_finished", "resumed"]
  left: Some("resumed")
 right: Some("run_finished")
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5255 filtered out
```

Restored the guard:

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5255 filtered out
```

**Mutation 2 — the delay without its cap.** Dropped the
`.min(AUTO_RESUME_MAX_SECS)` from `auto_resume_delay` in
`src/factory/state.rs`:

```
test factory::state::tests::the_backoff_doubles_to_an_hour FAILED
thread 'the_backoff_doubles_to_an_hour' panicked at src/factory/state_tests.rs:954:9:
assertion `left == right` failed: 6 resumes cap at an hour
  left: Some(3840s)
 right: Some(3600s)
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5255 filtered out
```

Restored the cap:

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5255 filtered out
```

**Gate tails** (after both mutations were restored):

```
cargo fmt --all           → no output (clean)
cargo build               → Finished `dev` profile [unoptimized + debuginfo] target(s) in 7.22s
cargo clippy --all-targets --all-features -- -D warnings
                          → Finished `dev` profile [unoptimized + debuginfo] target(s) in 24.32s
cargo test:
test result: ok. 5246 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 266.16s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.08s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 4.05s
test result: ok. 44 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.18s
test result: ok. 20 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 2.28s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.66s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.03s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 5 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.86s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

**Acceptance-criterion greps:**

```
$ grep -c 'Resumed' src/factory/ledger.rs
2
$ grep -c 'arm_parked' src/daemon/startup.rs
1
$ grep -rhoE 'fn (a_resumed_record_reopens_a_quota_or_infra_park_only|auto_resumes_resets_on_progress_and_on_an_answer|the_backoff_doubles_to_an_hour|a_quota_park_resumes_itself_after_the_backoff|a_person_answer_beats_the_timer|a_retry_notice_is_not_routed_by_default)\b' src | sort -u | wc -l
6
$ git diff --stat -- tests/hygiene_allowlist.txt
(no output — unchanged)
```
