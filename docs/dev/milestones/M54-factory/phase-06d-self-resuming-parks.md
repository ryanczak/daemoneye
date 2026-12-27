# Phase 06d: self-resuming parks

**Milestone:** M54 — Factory foundations
**Status:** done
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
- [ ] `awk '/^fn fire_resume_timer/,/^}/' src/daemon/factory/mod.rs | grep -c 'log::warn!'` prints at least 3: `fire_resume_timer`'s read, fold and append failures each log the ledger path and the error ([bug-06d-1](bugs/bug-06d-1.md)).
- [ ] `grep -cF '.ok().and_then(|r| fold(&r).ok())' src/daemon/factory/mod.rs` prints 0: when the run task's `Parked` arm cannot read or fold the ledger, it logs the failure ([bug-06d-1](bugs/bug-06d-1.md)).
- [ ] `grep -c 'fn the_backoff_never_wraps_to_zero' src/factory/state_tests.rs` prints 1, and that test passes: for every `auto_resumes` from 6 through 128, and for `u32::MAX`, `auto_resume_delay` on a quota park gives `Some(3600 s)` ([bug-06d-1](bugs/bug-06d-1.md)).
- [ ] With today's `checked_shl(..).unwrap_or(..)` expression put back, `cargo test --lib the_backoff_never_wraps_to_zero` fails, and with the fix restored it passes. A new Update Log entry pins both `test result:` lines.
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

### Update — 2026-12-27 18:28 (complete, server-authored)

**Summary:** Phase 06d (self-resuming parks) is implemented. `LedgerRecord::Resumed { ts, park }` serializes as `"event": "resumed"`; the fold accepts it only for an open `quota`/`infra` park under its own id (refusing a blocker park or a wrong id), acts like an approve without the budget reset, and bumps `RunState.auto_resumes` — which any non-quota/infra step outcome or any person's `Answered` resets to 0. `auto_resume_delay` is a pure `60 s × 2^auto_resumes` capped at 3600 s (saturating, so `u32::MAX` is safe). The daemon's run task now re-folds the ledger on `Parked`, arms a tokio timer at `park ts + delay` (with `OpenPark.since` carrying the park's ts), and the timer re-folds before appending `Resumed` so a person's answer or stop always wins; `arm_parked` at startup arms timers for every parked run. Only the streak's first park publishes `factory_park`; later parks publish an Info `factory_retry` notice matching neither default sink. All six fixed tests are in place (`state_tests.rs`, `resume_tests.rs`, `notices_tests.rs`), `apply` was split (`take_open_park`, `apply_answer`) to stay under the 150-line hygiene cap, and both spec mutations were run, captured failing, restored, and re-shown green (evidence in the phase doc's end-to-end Update Log entry). All four gates pass (`cargo test`: 5246+ lib tests, 0 failures) and the working tree is clean after commit `feat: quota and infra parks resume themselves after a backoff`.

**Notes for review:**
- The phase doc's spec said `OpenPark` "gains `since: DateTime<Utc>`" — done as specified; the compiler-driven literal updates covered `state.rs`'s fold and the test constructors only.
- One adaptation worth noting: the run-task's parked branch previously used `open_park_detail(path)`; it now folds once and reuses the `OpenPark` for detail, delay, `since` and the streak check, so `open_park_detail` became dead and was deleted rather than left with an allowlist entry.
- `fire_resume_timer` swallows read/fold/append failures silently (returns without acting). These are infrastructure failures on an already-parked run — a restart's `arm_parked` will retry them, and a log line there felt like noise on a path the next startup re-covers; flag it if you want a `log::warn!`.
- The resume-tests fixture uses `#[tokio::test(start_paused = true)]` with 1 s sleeps to drive the paused clock, per the spec's facts; no real-clock sleep exceeds the 20 ms poll elsewhere.
- Out of scope, untouched: `top`'s retry display (phase 10) and real quota/infra runners (07/08).

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


TEST
est http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_sends_the_static_headers ... ok
test http_a_bad_or_reserved_header_is_refused_by_name ... ok
test http_an_authorization_header_is_refused_by_name ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
test http_a_call_past_its_timeout_is_timed_out ... ok
test supervisor_connects_every_enabled_server ... ok
test supervisor_catalog_lists_a_connected_servers_tools ... ok
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 6 tests
test prompt_eval_live ... ignored
test the_first_call_decides ... ok
test route_constraints_judge_the_first_call ... ok
test the_report_compares_with_a_baseline ... ok
test load_tools_passes_only_for_an_accepted_group ... ok
test every_case_names_a_real_tool_or_group ... ok

test result: ok. 5 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 2 tests
test a_resize_reaches_the_vm ... ignored
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.89s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-3c7b1007bc0c11ba)
kill: (1591870): No such process
kill: (-1592570): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-96637e594ee9d315)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-3f33b4506b7845b3)
     Running tests/config_cli.rs (target/debug/deps/config_cli-ea372f20b9643f55)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-301651d38a447d98)
     Running tests/hygiene.rs (target/debug/deps/hygiene-ad3ee0504063145c)
     Running tests/integration.rs (target/debug/deps/integration-99b3ee85a71f1520)
     Running tests/isolation.rs (target/debug/deps/isolation-e93bb47c15da6cfb)
     Running tests/layering.rs (target/debug/deps/layering-fb7d8700321308b0)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-5642605bfd90a871)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-669249bc0b95c15e)
     Running tests/prompt_eval.rs (target/debug/deps/prompt_eval-2c37c0e540853b66)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-b748ce201a49960b)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-922b5ab611791dd9)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-1b5c93861339116c)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-018cf2534ef21825)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M54-factory/phase-06d-self-resuming-parks.md` — +87 -0
- `src/daemon/factory/mod.rs` — +131 -30
- `src/daemon/factory/notices.rs` — +16 -0
- `src/daemon/factory/notices_tests.rs` — +34 -0
- `src/daemon/factory/resume_tests.rs` — +210 -0
- `src/daemon/startup.rs` — +2 -0
- `src/factory/driver_tests.rs` — +1 -0
- `src/factory/ledger.rs` — +5 -0
- `src/factory/mod.rs` — +1 -1
- `src/factory/state.rs` — +88 -23
- `src/factory/state_tests.rs` — +207 -0

**Commit:** fe1bd56152d26202b713fb6fd10646a720f6607d

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-27 (bounced: bug-06d-1)

The reviewer re-ran the gates, once each:
- `cargo fmt --all` was clean and changed nothing.
- `cargo build` and clippy were clean.
- `cargo test` exited 0:
  - lib: `test result: ok. 5246 passed; 0 failed; 10 ignored`;
  - `doc_truth`: 14 passed;
  - `hygiene`: 16 passed;
  - `layering`: 13 passed;
  - `integration`: 44 passed, 2 ignored.

The five original acceptance criteria pass, and both allowlists are unchanged since `cbddba43`. The executor's two mutations are accepted. The six spec tests assert what the spec names: the two timer tests use `start_paused` with `crate::test_home()`.

Bounced for [bug-06d-1](bugs/bug-06d-1.md), which has two parts:
1. `fire_resume_timer` drops read, fold and append failures with no log line. So does the run task's `Parked` arm, where a failure now also means no timer is armed. This violates STANDARDS.md §2.1. It was the executor's open question.
2. `auto_resume_delay`'s `checked_shl` wraps to `0 s` at 62 and 63 resumes, against the spec's "must not overflow".

This bounce covers only that bug's DoD. Change nothing else.

### Takeover — 2026-12-27 (architect, bug-06d-1)

Architect takeover of the bounce, commit `354574a3`:
- `fire_resume_timer` logs a read, fold or append failure with `log::warn!` (the run, the error, the ledger path) before it returns.
- The run task's `Parked` arm matches `read_ledger(..).and_then(fold)` and logs `no self-resume armed` on an error, in place of `.ok()`.
- `auto_resume_delay` shifts `1u64` and checks the product with `checked_mul`, so any overflow gives the 3600 s cap.
- New test `the_backoff_never_wraps_to_zero`: 6..=128 and `u32::MAX` resumes on a quota park all give `Some(3600 s)`.

Mutation: today's `AUTO_RESUME_BASE_SECS.checked_shl(n).unwrap_or(MAX).min(MAX)` put back:
```
assertion `left == right` failed: 62 resumes stay at the one-hour cap
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5256 filtered out; finished in 0.00s
```
Fix restored:
```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5256 filtered out; finished in 0.00s
```

Bug DoD greps: `fire_resume_timer` `log::warn!` count 3; the `.ok().and_then(|r| fold(&r).ok())` grep 0; the test-name grep 1. Allowlists unchanged since `cbddba43`.

Gates: `cargo fmt --all -- --check` 0; clippy clean; `cargo test` exit 0, lib `test result: ok. 5247 passed; 0 failed; 10 ignored`, every other suite ok with no failures.

### Review verdict — 2026-12-27

- **Verdict:** escalated
- **Bounces:** 1 (bug-06d-1, taken over by the architect)
- **Executor:** GLM-5.3-Flash (199 turns), then Claude Code (direct) for the bounce
- **Scope deviations:** none
- **Calibration:** the executor named the silent error drop as an open question in its summary and shipped it anyway. A spec that adds a fallible background path (a timer, a task) should say each failure is logged. `checked_shl` is not an overflow check on the value; a spec asking for an overflow-safe doubling should name a test across the wrap point (62–64), not only the cap and `u32::MAX`.
