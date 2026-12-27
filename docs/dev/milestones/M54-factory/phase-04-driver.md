# Phase 04: driver

**Milestone:** M54 — Factory foundations
**Status:** done
**Depends on:** 03
**Estimated diff:** ~500 lines, more than half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

Add the factory's driver: the loop that turns phase 03's ledger and `next_action` into steps. It folds the ledger, asks `next_action`, writes an intent, runs the step through a runner, and writes the outcome. It repeats until the run parks, finishes or is told to stop.

A crash between intent and outcome leaves an open step. The next drive reconciles it without repeating finished work.

This phase also adds:
- the `Owner::Factory` shell owner, so a factory shell survives adoption;
- the pure sandbox placement rule.

Real runners (the roles, the executor, the gates) come in phases 05, 07 and 08. This phase drives fakes. The daemon task, `max_concurrent_runs` and startup recovery come with `factory start` in phase 06.

## Behaviour

### The runner (`src/factory/driver.rs`)

- **`StepRunner`** is an `#[async_trait]` trait with two methods:
  - `run(&self, state: &RunState, step: &StepRef, note: Option<&str>) -> StepReport` runs one step and reports `StepReport { cost_usd: f64, result: OutcomeResult }`.
  - `reconcile(&self, state: &RunState, step: &StepRef) -> Option<StepReport>` is asked about an open step left by a crash. `Some` means the step's work is already done (rexyMCP reports the run finished, or the step's artifact exists) and here is its outcome. `None` means the step runs again. Make `None` the default.
- A runner never writes the ledger. The driver is its only writer.

### The drive loop

`drive(ledger: &Path, limits: &Limits, runner: &R, ctl: &DriveControl) -> Result<DriveEnd, String>`:

1. **Repair.** If the ledger's last line has no trailing newline (a torn append), truncate the file to just after its last newline. This keeps the next append from joining the torn line. A ledger that cannot be read or folded is an error, and nothing is written.
2. **Loop:** fold the ledger, then take `next_action`:
   - **`Step { step, phase, kind, note }`:** append the `step_intent`, call `runner.run`, and append the `step_outcome` with the report's cost and result.
   - **`Reconcile { step }`:** call `runner.reconcile` on the open step. On `Some(report)`, append that outcome. On `None`, call `runner.run` for the same step and append its outcome. Never write a second intent.
   - **`Park { gate, detail, resume, budget }`:** append `parked` with a deterministic id `park-<n>`, where `n` counts the ledger's `parked` records plus one. Return `DriveEnd::Parked { park, gate }`.
   - **`Wait { park }`:** return `DriveEnd::Parked` for the open park, writing nothing.
   - **`Finish { reason }`:** append `run_finished` and return `DriveEnd::Finished(reason)`.
   - **`Done`:** return `DriveEnd::Finished` with the reason recorded in the ledger's `run_finished`.
3. **Stopping.** `DriveControl` holds a stop flag (an `Arc<AtomicBool>` or a `tokio::sync::watch`) and the clock that stamps `ts` (a `fn() -> DateTime<Utc>` or a boxed closure, so tests pin it).
   - The flag is checked before each action. When it is set, return `DriveEnd::Stopped` and write nothing.
   - A step in flight is not interrupted by the flag. A daemon shutdown that drops the `drive` future mid-step leaves the intent open, and the next drive reconciles it.
4. **Appends.** Each append goes through phase 03's `append`. An append error ends the drive with an error naming the path.

### Starting a run

`start_run(root, facts, now) -> Result<RunId, String>` makes the run's id from `now` and a v4 UUID's first four hex digits, then creates `<root>/<run>/`. It refuses if that directory already exists. It then writes the ledger with one `run_started` record. `facts` carries repo, milestone, branch and base_sha.

### `Owner::Factory` (`src/shell/registry.rs`)

- `Owner::Factory(String)` holds the run id. Its key is `factory:<run>`, and `Owner::from_key` accepts `factory:<id>` (an empty id is refused, as for the others). A factory owner may drive only its own shells.
- The compiler names every exhaustive `match` on `Owner`. Treat a factory owner the way a scheduler owner is treated, unless that site is about chat sessions only.
- Update the doc comment that lists the kinds `from_key` accepts.

### Placement (`src/factory/placement.rs`)

`place(limits: &SandboxLimits, held: &Held, local_fits: bool) -> Placement` is pure. `SandboxLimits { local, cloud }` are the counts from `[factory.sandboxes]`; `Held { local, cloud }` is what the factory already holds. It returns:
- `Local` if `held.local < limits.local` and `local_fits` (the memory budget allows it);
- else `Cloud` if `held.cloud < limits.cloud`;
- else `Wait`.

The executor's own placement ignores the cloud. `place_executor` returns `Local` or `Wait` and never `Cloud`.

## Scope

**Scoping hints.** The closed file list is:
- `src/factory/driver.rs` and `src/factory/driver_tests.rs` (new);
- `src/factory/placement.rs` (new; tests inline or in a sibling);
- `src/factory/mod.rs`: modules and re-exports;
- `src/shell/registry.rs` and `src/shell/registry_tests.rs`: `Owner::Factory`;
- any file the compiler names for a non-exhaustive `match` on `Owner`;
- this phase doc.

`src/factory` still must not use `crate::config`, `crate::daemon` or `crate::cli`. It may use `crate::shell`, which is in the same layer, but this phase does not need to.

Make your first edit by turn 10: create `placement.rs` with `place`, `place_executor` and `placement_follows_the_limits`. Then add `Owner::Factory`, then `driver.rs`. You have 1200 turns.

**Facts, so you need not look them up.**
- **Phase 03's API**, from `crate::factory`:
  - `LedgerRecord` (variants `RunStarted`, `StepIntent`, `StepOutcome`, `Parked`, `Answered`, `RunFinished`, each with `ts`);
  - `OutcomeResult`, `Action` (`Step`, `Reconcile`, `Park { gate, detail, resume, budget }`, `Wait`, `Finish`, `Done`), `ParkGate`, `BudgetKind`, `FinishReason`, `StepKind`, `StepRef { step, phase, kind }`, `RunState` (`open_step`, `finished`, …) and `Limits`;
  - `RunId::new(now, suffix)`, `append`, `read_ledger` and `ledger_path`;
  - `fold` and `next_action` are in `crate::factory::state`.
- `async-trait` and `tokio` (with `macros` and `rt-multi-thread`, and `test-util` for dev) are dependencies. Tests use `#[tokio::test]`.
- **A fake runner** lives in `driver_tests.rs`. It returns scripted results by step kind and counts its calls per step id in a `Mutex<BTreeMap<String, u32>>` that the test owns. Never use a static.
- **A crash in a test** is a `run` that never returns for one chosen step (`std::future::pending`), with `drive` wrapped in `tokio::time::timeout`. The timeout drops the future, which leaves the intent open. Never use a real sleep longer than 100 ms.
- **The lint_fix hook** deletes test-only imports from production files after each write. Keep test imports in the test files.

## Spec

1. **Break down** the work: placement, `Owner::Factory`, the runner trait, the drive loop, the repair, the stop, `start_run`, the tests.
2. **Implement** it. Tests have fixed names:
   - `placement_follows_the_limits`:
     - `{local 2, cloud 0}` with 0 held and `local_fits` gives `Local`;
     - with 2 local held, it gives `Wait`;
     - `{local 0, cloud 3}` gives `Cloud`;
     - `local_fits` false with cloud room gives `Cloud`, and with no cloud room gives `Wait`;
     - `place_executor` never gives `Cloud`.
   - `a_factory_owner_round_trips_and_drives_only_its_own`: `factory:r1` round-trips through `key` and `from_key`, `factory:` is refused, and `Owner::Factory("r1")` may drive `factory:r1` but not `factory:r2` or `user`.
   - `a_run_drives_to_the_boundary_park`: a fake scripting `drafted`, `dispatched complete`, `gates passed`, `reviewed approved`, then `milestone_complete` drives one phase to `DriveEnd::Parked { gate: Boundary }`. The ledger then holds, in order: the five intents and outcomes and one `parked` with id `park-1`.
   - `a_crash_mid_step_is_reconciled_without_rerunning_finished_steps`: the dispatch step never returns and the timeout drops the drive. A second drive, whose fake's `reconcile` returns `Some(dispatched complete)` for that step, finishes the phase. The draft ran exactly once, the dispatch's `run` ran exactly once, and there is exactly one intent for the dispatch.
   - `an_open_step_with_no_artifact_runs_again`: the same crash, but `reconcile` returns `None`. The dispatch's `run` is called a second time, there is still one intent for it, and one outcome.
   - `a_torn_tail_is_repaired_before_appending`: a ledger whose last line is half a record drives on. Every line in the file afterwards parses as JSON.
   - `a_stop_request_ends_the_drive_without_writing`: with the flag set before the drive, it returns `Stopped` and the ledger is unchanged byte for byte.
   - `a_parked_run_waits_and_resumes_after_an_answer`:
     - driving a run with an open park returns `Parked` and writes nothing;
     - after an `answered approve` record is appended, the drive resumes the park's `resume` step.
   - `start_run_refuses_an_existing_directory`: `start_run` writes a ledger whose only record is `run_started`, and a second call at the same instant with the same suffix is refused. Inject the suffix, or call the inner function that takes it.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, give two production mutations with their failing output, pinning only the `test result:` lines:
   - `Reconcile` writing a fresh intent, which fails `a_crash_mid_step_is_reconciled_without_rerunning_finished_steps`;
   - the torn-tail repair removed, which fails `a_torn_tail_is_repaired_before_appending`.

   Restore each and show the test passing. Then give the four gate tails.

## Acceptance criteria

- [ ] `test -f src/factory/driver.rs && test -f src/factory/placement.rs` succeeds.
- [ ] `grep -rhoE 'fn (placement_follows_the_limits|a_factory_owner_round_trips_and_drives_only_its_own|a_run_drives_to_the_boundary_park|a_crash_mid_step_is_reconciled_without_rerunning_finished_steps|an_open_step_with_no_artifact_runs_again|a_torn_tail_is_repaired_before_appending|a_stop_request_ends_the_drive_without_writing|a_parked_run_waits_and_resumes_after_an_answer|start_run_refuses_an_existing_directory)\b' src | sort -u | wc -l` prints 9.
- [ ] `grep -c '"factory"' src/shell/registry.rs` prints at least 1.
- [ ] `grep -rnE 'crate::(config|daemon|cli)' src/factory` prints nothing.
- [ ] All four gates pass.

## Out of scope

- The daemon task, `max_concurrent_runs`, startup recovery, `factory start` / `stop` / `answer` (phase 06).
- Real runners: workspace and gates (05), roles (07), executor (08).
- Sandboxes themselves. `place` only decides.

## Update Log

<!-- entries appended below this line -->

### Takeover — 2026-12-27

The dispatch ended `hard_fail` (`NoProgressStall`, 100 read-only turns, 221 turns in all). The tree held the driver, placement, `Owner::Factory` and eight of the nine tests. The architect took it over. Commit 996e571e.

- **The stall:** the fake runner returned the same scripted result for every step of a kind. `a_run_drives_to_the_boundary_park` drafted phase after phase and never ended, and the crash tests expected `Finished` from a run with no script for its gates. Scripted results are now used once, in order, per kind. The boundary and crash tests script a whole phase ending in `milestone_complete`. The crash tests check that the crashed runner ran the draft and the dispatch once each, and that there is exactly one intent for `p01-dispatch-1`.
- **`StepReport`** loses its `step` field. The outcome is written under the intent's step, so a runner cannot name another one (spec: `StepReport { cost_usd, result }`). The unused `run_dir_for` is removed.
- **`a_factory_owner_round_trips_and_drives_only_its_own`** is added in `registry_tests.rs`.
- **`src/shell/registry.rs`** grew past its allowlisted 863 lines (868). The `Owner` doc comments were tightened back to 863 rather than raising the count.

Mutations, each restored afterwards:

```
Reconcile writes a fresh intent before reconciling:
  a_crash_mid_step_is_reconciled_without_rerunning_finished_steps  test result: FAILED. 0 passed; 1 failed
  restored                                                          test result: ok. 1 passed; 0 failed
the torn-tail repair removed:
  a_torn_tail_is_repaired_before_appending                          test result: FAILED. 0 passed; 1 failed
  restored                                                          test result: ok. 1 passed; 0 failed
```

Gates:
- `cargo fmt --all -- --check`: clean.
- `cargo build`: `Finished`.
- `cargo clippy --all-targets --all-features -- -D warnings`: clean.
- `cargo test`: exit 0, lib `test result: ok. 5205 passed; 0 failed; 10 ignored`, every suite ok (`hygiene` `16 passed`).

Acceptance:
- both files exist;
- the name grep prints 9;
- `"factory"` is in `registry.rs`;
- the forbidden-import grep prints nothing.

Leak check: `find ~/.daemoneye -newer m54-04.marker -not -path '*/var/*'` printed nothing, and `~/.daemoneye/var/factory` does not exist.

### Review verdict — 2026-12-27

- **Verdict:** escalated
- **Bounces:** none (one hard_fail, taken over)
- **Executor:** GLM-5.3-Flash (driver, placement, owner); Claude Code (direct) for the fake runner, the owner test and the cap
- **Scope deviations:** none
- **Calibration:**
  - A spec that has a fake runner script results should say "each scripted result is used once". Otherwise a loop under test never terminates, and GLM reads the hang as slowness.
  - A phase that grows an allowlisted file should state that file's headroom.
