# Phase 03: run-record

**Milestone:** M54 — Factory foundations
**Status:** in-progress
**Depends on:** 02c
**Estimated diff:** ~600 lines, more than half tests
**Tags:** language=rust, kind=feature, size=l

## Goal

Add a factory run's durable record and the pure state machine that reads it. A run is one append-only ledger at `var/factory/<run>/ledger.jsonl`; its state is a fold of the ledger. Given that state, a pure `next_action` names what the driver does next. The driver itself (phase 04) does the I/O; this phase has no task, shell, model or sandbox. That split makes restarts safe: phase 04 folds the ledger at startup and asks `next_action`.

## Behaviour

### The ledger (`src/factory/ledger.rs`)

- **`RunId`.** `RunId::new(now, suffix)` makes `r<YYYYMMDD>-<HHMMSS>-<suffix>` from a UTC time and a four-hex-digit suffix (the caller takes it from a v4 UUID). `RunId::parse` accepts only `[a-z0-9-]`, 1 to 64 characters, and refuses anything else (`/`, `..`, upper case, empty) with a message naming the text. It is the run's directory name, so it must never escape.
- **Paths.** `run_dir(root, &RunId)` is `<root>/<run>`, and `ledger_path` is `<root>/<run>/ledger.jsonl`. `factory_root()` is `config_dir()/var/factory`, through `crate::paths::config_dir`. Every other function takes the root or the path, so tests never touch the real HOME.
- **`LedgerRecord`** is a serde enum tagged `event`, with snake_case names. Every record carries `ts` (a `chrono::DateTime<Utc>` the caller supplies). The variants:
  - `run_started`: `run`, `repo`, `milestone` (the milestone directory), `branch`, `base_sha`.
  - `step_intent`: `step` (the step id), `phase` (the ordinal, 1-based), `kind` (`draft`, `dispatch`, `gates`, `review` or `escalate`).
  - `step_outcome`: `step`, `cost_usd` (`f64`, 0 when nothing was billed), `result`. `result` is an enum:
    - `drafted { phase_id, doc }`;
    - `milestone_complete`;
    - `dispatched { status }`, where status is `complete`, `hard_fail`, `budget_exceeded` or `cancelled`;
    - `gates { passed, summary }`;
    - `reviewed { verdict, commit }`, where verdict is `approved` or `bounced` and `commit` is optional;
    - `refined`, for the escalation step: re-dispatch with a refined doc;
    - `park { gate, detail }`: any step can end in a park (a blocker the role raised, a diff check);
    - `error { detail }`: the step could not run.
  - `parked`: `park` (an id), `gate`, `detail`, `resume` (the action an approval resumes, as an `Action`).
  - `answered`: `park`, `answer` (`approve`, `reject` or `stop`), `note` (optional).
  - `run_finished`: `reason` (`finished` or `stopped`).
- **Gate kinds** (`ParkGate`): `boundary`, `ship`, `dependency`, `contract_doc`, `blocker`, `budget`, `quota`, `infra`.
- **`append(path, &record)`** creates the parent directories, opens the file for append, writes the record's JSON and a newline in **one** `write_all`, then calls `sync_data`.
- **`read_ledger(path)`** returns the records in order. A missing file is an error naming the path.
  - A torn **last** line, one that does not parse, is skipped: that is how a crash mid-append looks.
  - An unparseable line anywhere else is an error naming its 1-based line number.

### The state machine (`src/factory/state.rs`)

- **`fold(&[LedgerRecord]) -> Result<RunState, String>`.** The error names the record's index and why. These are refused:
  - a first record that is not `run_started`, or a second `run_started`;
  - an intent while another step is open;
  - an outcome whose `step` is not the open intent's, unless it repeats a step that already has an outcome (see below);
  - a `parked` while already parked;
  - an `answered` naming no open park;
  - any record after `run_finished`.
- **A duplicate outcome is ignored**: one for a step that already has an outcome. The first wins, so running a step twice is safe.
- **`RunState`** holds:
  - the run's facts;
  - the current phase ordinal and its `phase_id` once drafted;
  - the open step, if any;
  - the last finished step and its result;
  - the assists spent on the current phase;
  - the open park;
  - the total cost;
  - the number of cost-cap approvals;
  - whether the run finished.
- **`next_action(&RunState, &Limits) -> Action`**, where `Limits { max_assists: u32, cost_cap_usd: Option<f64> }`. It is deterministic: the same state always gives the same action, including the same step id. `Action` is one of:
  - `Step { step, phase, kind, note }`, where `note` is a person's redirect or `None`;
  - `Reconcile { step }`;
  - `Park { gate, detail, resume }`;
  - `Wait { park }`;
  - `Finish { reason }`;
  - `Done`.
- **Step ids** are `p<NN>-<kind>-<n>`: the phase ordinal as two digits, and `n` counting that kind's intents in this phase from 1 (`p01-draft-1`, `p03-dispatch-2`).
- **Rules, checked in this order:**
  1. A finished run gives `Done`.
  2. An open park gives `Wait`.
  3. An open step (an intent with no outcome) gives `Reconcile`.
  4. If the total cost is at or over `cost_cap_usd × (1 + cost-cap approvals)`, the result is `Park { budget, … }`, its detail naming the cost and the cap, and its `resume` the action rule 5 would give.
  5. Otherwise the last result decides:
     - no step yet: draft phase 1;
     - `drafted`: dispatch;
     - `milestone_complete`: `Park { boundary, resume: Finish(finished) }`;
     - `dispatched complete`: gates;
     - `dispatched hard_fail` or `budget_exceeded`: escalate;
     - `dispatched cancelled`: `Park { blocker }`;
     - gates passed: review;
     - gates failed: an assist, then dispatch;
     - reviewed approved: draft the next phase (ordinal + 1, assists reset);
     - reviewed bounced: an assist, then dispatch;
     - `refined`: an assist, then dispatch;
     - `park { gate, detail }`: `Park` with that gate, resuming the step that parked;
     - `error`: `Park { infra }`, resuming the same step.
  - **"An assist"** means: if the phase's assists already equal `max_assists`, the result is `Park { budget }`, resuming the dispatch. Otherwise the dispatch is returned, and the fold counts the assist when its intent lands.
- **Answers:**
  - **Approve** resumes the park's recorded `resume` action. On a budget park for assists, the phase's assists reset to 0. On a cost-cap park, the approval count goes up by one, so the run may spend one more cap.
  - **Reject** gives a draft step for the current phase carrying the note, so the architect redrafts.
  - **Stop** gives `Finish { stopped }`.
  - A `run_finished` record makes `Done`.

## Scope

**Scoping hints.** The closed file list is:
- `src/factory/mod.rs` (new): module declarations and re-exports;
- `src/factory/ledger.rs` and `src/factory/ledger_tests.rs` (new);
- `src/factory/state.rs` and `src/factory/state_tests.rs` (new);
- `src/lib.rs`: `pub mod factory;`;
- `tests/layering.rs`: add `"factory"` to the `domain` (layer 4) list in `LAYERS`. A module missing from the table fails that gate;
- this phase doc.

Each production file stays under 800 lines. Keep `#[cfg(test)] #[path = "…_tests.rs"] mod tests;` at the bottom of each, the way `src/config/factory_repo.rs` does.

Make your first edit by turn 10: create `src/factory/mod.rs`, `ledger.rs` with `RunId`, the `lib.rs` line, the `LAYERS` entry, and `a_run_id_round_trips_and_refuses_bad_text`. You have 1200 turns. Work in this order: `RunId` and paths, the records, `append` and `read_ledger`, then `fold`, then `next_action`.

**Facts, so you need not look them up.**
- `serde`, `serde_json`, `chrono` (with its `serde` feature), `uuid` (v4) and `tempfile` (dev) are already dependencies.
- `crate::paths::config_dir()` is the layer-0 `~/.daemoneye` helper.
- The `factory` module must not use `crate::config`, `crate::daemon` or `crate::cli`. `Limits` is passed in by the caller, so nothing here reads the config.
- Build test ledgers in memory as `Vec<LedgerRecord>` with a fixed `ts`. Use a temp dir only for the `append` and `read_ledger` tests.
- **The lint_fix hook** runs `cargo clippy --fix` on the library after each write and deletes imports that only tests use. Put test-only imports inside the test files.

## Spec

1. **Break down** the work: `RunId` and paths, the records, append and read, the fold, `next_action`, the answers, the tests.
2. **Implement** it. Tests have fixed names:
   - `ledger_tests.rs`:
     - `a_run_id_round_trips_and_refuses_bad_text`: `new` then `parse` round-trips, and `""`, `"../x"`, `"a/b"` and `"R1"` are refused;
     - `records_round_trip_through_the_ledger`: one record of each variant is appended, read back equal, and each line parses as JSON with `event` and `ts`;
     - `a_torn_last_line_is_skipped`: a ledger ending in half a record reads as the whole records before it, while a bad middle line is an error naming line 2.
   - `state_tests.rs`:
     - `the_happy_path_drafts_the_next_phase`: draft, dispatch, gates and review, each with its outcome, give `Step { step: "p02-draft-1", kind: draft }`, with assists 0;
     - `a_finished_milestone_parks_at_the_boundary`: `milestone_complete` gives `Park { boundary }` resuming `Finish(finished)`;
     - `an_intent_without_an_outcome_is_reconciled`;
     - `a_bounce_spends_an_assist_and_redispatches`: a bounced review gives `p01-dispatch-2`, and once that intent lands, assists are 1;
     - `failed_gates_go_back_to_the_executor`;
     - `assists_past_the_budget_park_the_run`: with `max_assists = 1`, a second bounce gives `Park { budget }`. Approving it resets assists, and the next action is the dispatch;
     - `the_cost_cap_parks_the_run`: outcomes totalling 5.0 against a cap of 5.0 park with budget. After approval the run continues, and it parks again at 10.0;
     - `a_park_waits_for_a_person`: `Wait` while open. Approve resumes the recorded action, reject gives a draft carrying the note, and stop gives `Finish(stopped)`;
     - `a_duplicate_outcome_is_ignored`;
     - `out_of_order_records_are_refused`: these each give an error:
       - an outcome with no intent;
       - a second intent while one is open;
       - an answer with no park;
       - a record after `run_finished`;
       - a ledger not starting with `run_started`.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, give two production mutations with their failing output, pinning only the `test result:` lines:
   - the duplicate-outcome rule removed (a duplicate refused instead), which fails `a_duplicate_outcome_is_ignored`;
   - the assist check removed, which fails `assists_past_the_budget_park_the_run`.

   Restore each and show the test passing. Then give the four gate tails.

## Acceptance criteria

- [ ] `test -f src/factory/state.rs && test -f src/factory/ledger.rs` succeeds.
- [ ] `grep -rhoE 'fn (a_run_id_round_trips_and_refuses_bad_text|records_round_trip_through_the_ledger|a_torn_last_line_is_skipped|the_happy_path_drafts_the_next_phase|a_finished_milestone_parks_at_the_boundary|an_intent_without_an_outcome_is_reconciled|a_bounce_spends_an_assist_and_redispatches|failed_gates_go_back_to_the_executor|assists_past_the_budget_park_the_run|the_cost_cap_parks_the_run|a_park_waits_for_a_person|a_duplicate_outcome_is_ignored|out_of_order_records_are_refused)\b' src/factory | sort -u | wc -l` prints 13.
- [ ] `grep -rnE 'crate::(config|daemon|cli)' src/factory` prints nothing.
- [ ] All four gates pass.

## Out of scope

- The run task, restart recovery, `Owner::Factory`, placement and the fake runners (phase 04).
- Goal mode's scope park and the ship park (phase 06).
- Writing anything to the phase doc's Update Log (phase 07).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-26 23:36 (started)

Work on phase 03 has begun: the ledger (`RunId`, records, append/read) and the
pure state machine (`fold`, `next_action`, the answers) plus the fixed test
names are being implemented in `src/factory/`.

### Update — 2026-12-26 23:36 (end-to-end verification)

**Acceptance criteria, against the real tree:**

- `test -f src/factory/state.rs && test -f src/factory/ledger.rs` → `files ok`.
- Fixed-name grep count → `13` (all 13 test fns present, one each).
- `grep -rnE 'crate::(config|daemon|cli)' src/factory` → no output (exit 1).
- Ledger literals round-trip on disk: `records_round_trip_through_the_ledger`
  appends one record of each variant through the production `append` to a
  temp file, reads them back with the production `read_ledger`, and asserts
  equality plus `event`/`ts` on every JSON line — passed.

**Production mutation 1 — duplicate-outcome rule removed**
(delete the "first wins" early-return in `apply`):

```
thread 'factory::state::tests::a_duplicate_outcome_is_ignored' panicked at
src/factory/state_tests.rs:422:32:
fold: "record 5: outcome for step p01-dispatch-1 with no open intent"
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5201 filtered out
```

Restored → `test result: ok. 1 passed; 0 failed; ... 5201 filtered out`.

**Production mutation 2 — assist counting removed**
(the fold no longer counts an assist when a post-bounce/refine dispatch intent
lands):

```
thread 'factory::state::tests::assists_past_the_budget_park_the_run' panicked
at src/factory/state_tests.rs:234:18:
expected Park(budget), got Step { step: "p01-dispatch-3", phase: 1, kind:
Dispatch, note: None }
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5201 filtered out
```

Restored → `test result: ok. 1 passed; 0 failed; ... 5201 filtered out`.

**Gate tails:**

- `cargo fmt --all`: clean (no output).
- `cargo build`: `Finished \`dev\` profile [unoptimized + debuginfo] target(s)`.
- `cargo clippy --all-targets --all-features -- -D warnings`:
  `Finished \`dev\` profile [unoptimized + debuginfo] target(s)` — zero warnings.
- `cargo test`: `ok. 5192 passed; 0 failed; 10 ignored` (lib, including all
  30 factory tests) plus every integration suite green, including
  `tests/layering.rs`: `ok. 13 passed; 0 failed` with `factory` in layer 4.
