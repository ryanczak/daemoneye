# Phase 06b: run-control

**Milestone:** M54 — Factory foundations
**Status:** done
**Depends on:** 06a
**Estimated diff:** ~550 lines, more than half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

Give the daemon the controls a person uses on a factory run, all reachable over IPC:

- start a run;
- see where every run stands;
- answer a run's park;
- stop a run.

Phase 06c adds the CLI and `/factory` on top of these.

A stop a person asks for **finishes** the run, so a restart never resumes it. A daemon shutdown stop leaves the run resumable.

## Behaviour

### Run control (`src/daemon/factory/control.rs`, new)

All three functions take `state: &Arc<DaemonState>`. A refusal is an `Err(String)` that names what failed, and it writes nothing.

**`status(state, run: Option<&str>) -> Result<Vec<FactoryRunSummary>, String>`**

- One summary per run whose ledger reads and folds (06a's `scan`), **newest first**.
- With `Some(run)`, only that run. An unknown run is refused.
- `state_word` is:
  - `running` when the run is live;
  - `finished` when the fold says finished;
  - `parked` when there is an open park;
  - `queued` otherwise.
- The other fields come from the fold.

**`answer(state, run, park: Option<&str>, answer: AnswerKind, note: Option<String>) -> Result<String, String>`**

Refused when:
- the run is unknown;
- the run is live;
- the run has no open park;
- `park` is `Some` and does not equal the open park's id;
- the trimmed note is over 2000 characters. A note that trims to empty is `None`.

Otherwise:
1. Append `Answered { ts: now, park: <open park id>, answer, note }`.
2. Call 06a's `resume_eligible(state)`. An approve or reject redrives the run. A stop drives it to `run_finished`; 06a's fold and `next_action` already do this.
3. Return one sentence naming the park, the answer, and whether the run is now `running` or waiting for a slot (`queued`).

**`stop(state, run) -> Result<String, String>`**

Refused when the run is unknown or already finished. Otherwise:
- **A live run:** mark it *finish on stop*, set its stop flag, and return a sentence saying it stops after its current step.
- **A parked run:** answer the park with `AnswerKind::Stop`, through the same path as `answer`.
- **A queued run** (not live, not parked): under the registry's live lock, recheck that it is not live and append `RunFinished { reason: Stopped }`. Publish 06a's `finished_notice` after the lock is released.

### The run task (`src/daemon/factory/mod.rs`)

- `LiveRun` gains a per-run *finish on stop* flag, an `Arc<AtomicBool>` shared with the task.
- `FactoryRuns` gains `stop_run(&self, run: &str) -> bool`. It sets the flag and the stop flag, and returns `false` when the run is not live.
- `FactoryRuns` gives `control.rs` `pub(crate)` access to the ledger root and the live lock.
- When `drive` returns `Stopped`:
  - **flag set** (a person's stop): the task appends `RunFinished { reason: Stopped }` and publishes `finished_notice`;
  - **flag not set** (06a's `stop_all` on shutdown): it writes and publishes nothing, as today, so the next startup resumes the run.

### IPC (`src/ipc.rs`, `src/ipc_types.rs`)

**New `Request` variants:**
- `FactoryStart { repo: String, milestone: String }`
- `FactoryStatus { run: Option<String> }`
- `FactoryAnswer { run: String, park: Option<String>, answer: String, note: Option<String> }`. `answer` is `approve`, `reject` or `stop`; any other word is refused with `Response::Error` naming the three.
- `FactoryStop { run: String }`

**New `Response` variants:**
- `FactoryStarted { run: String, queued: bool }`
- `FactoryRuns { runs: Vec<FactoryRunSummary> }`
- `FactoryDone { message: String }`

Every refusal is the existing `Response::Error(String)`. Every optional field has `#[serde(default)]`. The protocol version does not change, since these are new variants only.

**`FactoryRunSummary`** goes in `src/ipc_types.rs` and derives `Debug, Clone, PartialEq, Serialize, Deserialize`. Its fields:
- `run`, `repo`, `milestone`, `branch`, `state_word`: `String`;
- `phase: u32`, `phase_id: Option<String>`;
- `total_cost_usd: f64`, `assists: u32`;
- `park: Option<String>`, `park_gate: Option<String>` (the gate's snake_case name), `park_detail: Option<String>`.

### The handler (`src/daemon/server/factory.rs`, new)

`handle_factory(tx, state: &Arc<DaemonState>, request)` answers the four requests with one response each, through 06a's `start` and the three control functions. `handle_client` routes the four variants to it.

The client resolves `repo` to an absolute path (06c). A relative `repo` is refused with `Response::Error`.

## Scope

**Scoping hints.** The closed file list:
- `src/daemon/factory/control.rs` and `control_tests.rs` (new);
- `src/daemon/factory/mod.rs`: the flag, `stop_run`, the task's `Stopped` arm, `pub mod control;`;
- `src/daemon/factory/mod_tests.rs`: only if a 06a test needs the new flag;
- `src/daemon/server/factory.rs` (new), and `src/daemon/server/mod.rs` for the routing;
- `src/ipc.rs` and `src/ipc_types.rs`;
- this phase doc.

**File caps.** Only production lines count toward the 800-line cap:
- `src/ipc.rs` is at 653;
- `src/ipc_types.rs` is at 757;
- `src/daemon/server/mod.rs` is at 443.

If `src/ipc_types.rs` would pass 800, put `FactoryRunSummary` in a new child module, `src/ipc_factory.rs`, glob re-exported from `src/ipc.rs` the way `ipc_types` is. Never add an allowlist line.

**Edit order.** Make your first edit by turn 10, then:
1. the IPC types and variants, then `cargo build` (the compiler names every exhaustive `match` on `Request` or `Response`);
2. the flag and `stop_run` in `mod.rs`;
3. `control.rs`;
4. the handler.

Build after each file. You have 1200 turns; use them efficiently.

**Facts, so you need not look them up.**

- **06a's registry** (`src/daemon/factory/mod.rs`):
  - `start(&Arc<DaemonState>, &Path, &str) -> Result<StartOutcome, String>`, where `StartOutcome` is `Running(RunId)` or `Queued(RunId)`;
  - `resume_eligible(&Arc<DaemonState>)`;
  - `FactoryRuns::{root, is_live, live_count, stop_all}`;
  - the private `scan() -> Vec<(RunId, RunState)>`, oldest first;
  - `notices::finished_notice(run, FinishReason)` and `publish(&DaemonState, Notice)`.
- **The factory types:**
  - `crate::factory::{append, ledger_path, read_ledger, LedgerRecord, AnswerKind, FinishReason, ParkGate, RunId}` and `crate::factory::state::{fold, RunState}`;
  - `RunState` has `facts: Option<RunFacts>` (`repo`, `milestone`, `branch`, `base_sha`), `phase`, `phase_id`, `assists`, `total_cost`, `finished` and `open_park: Option<OpenPark>` (`park`, `gate`, `detail`, …);
  - `ParkGate` serializes snake_case, so `serde_json::to_value(gate)` gives its name.
- **The handler:**
  - responses go out through `crate::daemon::utils::send_response_split(tx, Response::…)`;
  - `handle_client` already holds `state: &Arc<DaemonState>`;
  - `src/daemon/server/top.rs` is the analogue handler module.
- **Tests** (06a's `mod_tests.rs` shows every one of these):
  - call `let (_guard, _home) = crate::test_home();` once per test, because the bus journals each notice;
  - use `#[tokio::test]` (current-thread) and `DaemonState::new_for_test(config)`, then `Arc::get_mut(&mut state)` → `factory.replace(root, runner)`;
  - observe notices through an inline bus subscriber, and wait with a 5 s / 20 ms poll on the live map;
  - write ledgers by hand through `append`, and use a temp git repo with a `.daemoneye/factory.toml`;
  - reuse 06a's helpers by making them `pub(super)` in `mod_tests.rs`, or copy the two you need;
  - never sleep longer than the poll.
- **The lint_fix hook** deletes test-only imports from production files after each write. Keep test imports in the test files.

## Spec

1. **Break down** the work: IPC, the flag and `stop_run`, `status` / `answer` / `stop`, the handler, the tests.
2. **Implement** it. The tests have fixed names:
   - `status_lists_runs_newest_first_with_their_state`:
     - setup: three hand-written ledgers (one finished, one parked, one queued) plus a live run from a hanging runner;
     - the words come back `running`, `queued`, `parked`, `finished`, in newest-first id order;
     - the parked run carries its park id, gate and detail;
     - `status(Some(unknown))` is refused.
   - `an_answer_resumes_a_parked_run`: a parked hand-written ledger and a parking runner. `answer(…, None, Approve, Some("  go  "))` appends `answered` with the note `go` and the open park's id. The run then drives and parks again under `park-2`, so the ledger's last record is `parked`.
   - `an_answer_refuses_what_it_cannot_answer`: each of these is refused, and the ledger stays byte for byte unchanged:
     - a wrong park id;
     - a run with no open park;
     - an unknown run;
     - a 2001-character note.
   - `a_stop_finishes_a_live_run_after_its_step`: a runner that sleeps 200 ms, then parks. Stop while the step is in flight. The run leaves the live map. The ledger ends with `run_finished` (reason `stopped`), with no `parked` record after the step's outcome. A `factory_finished` notice is published.
   - `a_shutdown_stop_leaves_the_run_resumable`: the same runner, stopped with `stop_all`. The ledger gains no `run_finished`, and `resume_eligible` drives the run again.
   - `a_stop_finishes_a_parked_or_queued_run`: a parked run (an `answered` stop, then `run_finished`) and a queued run (`run_finished` written directly) both end `finished` in `status`. A second stop is refused.
   - `factory_requests_round_trip`: each new `Request` and `Response` variant survives `serde_json` to text and back. A `FactoryStatus` JSON with no `run` field parses as `run: None`.
3. **DoD:** `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass.
4. **Evidence:** in the Update Log, two production mutations with their failing output, pinning `test result:` lines only:
   - the task's `Stopped` arm ignoring the *finish on stop* flag, so it never writes `run_finished`, which fails `a_stop_finishes_a_live_run_after_its_step`;
   - `answer` skipping the park-id check, which fails `an_answer_refuses_what_it_cannot_answer`.

   Restore each and show it passing, then give the four gate tails.

## Acceptance criteria

- [ ] `test -f src/daemon/factory/control.rs && test -f src/daemon/server/factory.rs` succeeds.
- [ ] `grep -rhoE 'fn (status_lists_runs_newest_first_with_their_state|an_answer_resumes_a_parked_run|an_answer_refuses_what_it_cannot_answer|a_stop_finishes_a_live_run_after_its_step|a_shutdown_stop_leaves_the_run_resumable|a_stop_finishes_a_parked_or_queued_run|factory_requests_round_trip)\b' src | sort -u | wc -l` prints 7.
- [ ] `grep -c 'FactoryStart\|FactoryStatus\|FactoryAnswer\|FactoryStop' src/ipc.rs` prints at least 4.
- [ ] `git diff --stat` shows no change to `tests/hygiene_allowlist.txt`.
- [ ] All four gates pass.

## Out of scope

- `daemoneye factory start|status|answer|stop` and `/factory` (phase 06c).
- The self-resuming quota and infra parks (phase 06d).
- Real runners (phases 07 and 08).
- `top` (phase 10).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-27 13:55 (started)

Work begun: IPC variants first, then the flag and `stop_run` in the registry, `control.rs`, the handler, the tests.

### Takeover — 2026-12-27

The executor run ended `hard_fail` (`NoProgressStall`) after 460 turns, with the phase nearly done. Its tree built. 15 of its 16 `daemon::factory` tests passed, and it left a `dbg_scratch_resume` test behind. The architect took it over (commit b30b01d4).

**A bug the failing test found.** A task ending under `stop_all` called `resume_eligible` and restarted its own run. A queued run could restart the same way, during shutdown. `FactoryRuns` now has a `shutting_down` flag. `stop_all` sets it, and `spawn` does nothing while it is set.

**Test changes:**
- `a_shutdown_stop_leaves_the_run_resumable` now pins the ledger at `[run_started, step_intent, step_outcome]` after the stop. It checks that nothing resumes in the stopping process, and that a **fresh state over the same root** (a restart) drives the run to its next park.
- The status test has the live run the spec asked for: a hanging runner holds the only slot, so the queued run stays queued.
- The live-stop test waits for the step to be in flight before it stops, and pins the whole ledger.
- The queued-stop case runs before anything resumes, so it exercises the direct `run_finished` write, which it pins as `[run_started, run_finished]`. Before, the parked run's stop resumed the queued run first and the queued run was stopped through its park.
- The scratch test is removed. The fixture keeps its temp dirs alive; they were dropped when the fixture returned. 06a's tests use the shared `test_support` helpers instead of their own copies.

Mutations, each restored afterwards:

```
the task's Stopped arm ignores finish-on-stop:
  a_stop_finishes_a_live_run_after_its_step     test result: FAILED. 0 passed; 1 failed
  restored                                       test result: ok. 1 passed; 0 failed
answer skips the park-id check:
  an_answer_refuses_what_it_cannot_answer       test result: FAILED. 0 passed; 1 failed
  restored                                       test result: ok. 1 passed; 0 failed
spawn ignores shutting_down:
  a_shutdown_stop_leaves_the_run_resumable      test result: FAILED. 0 passed; 1 failed
  restored                                       test result: ok. 1 passed; 0 failed
```

Gates:
- `cargo fmt --all -- --check`: clean.
- `cargo build` and `cargo clippy --all-targets --all-features -- -D warnings`: clean.
- `cargo test`: 17 suites ok, lib `test result: ok. 5233 passed; 0 failed; 10 ignored`.

Acceptance (all pass):
- Both files exist.
- The test-name grep prints 7.
- The `Factory*` variant grep prints 10. The harness's grep shim needs `-E` for the alternation.
- `tests/` is unchanged.
- Leak check: `find ~/.daemoneye -newer m54-06b.marker -not -path '*/var/*'` printed nothing. No `var/factory` exists, and no `factory/*` branch.

### Review verdict — 2026-12-27

- **Verdict:** escalated
- **Bounces:** none. One executor run, a near-done stall, then a takeover.
- **Executor:** GLM-5.3-Flash (the phase); Claude Code (direct) for the shutdown guard and the test fixes.
- **Scope deviations:** none.
- **Calibration:** a test of "this stop leaves X resumable" must pin the ledger right after the stop, and must simulate the restart with a fresh state. Calling `resume_eligible` on the same process lets a self-restarting run pass.
