# Phase 03: run-record

**Milestone:** M54 — Factory foundations
**Status:** done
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
  - `parked`: `park` (an id), `gate`, `detail`, `resume` (the action an approval resumes, as an `Action`). A `budget` park also names which budget it is (the phase's assists or the cost cap) in one added field, on `parked` and on `Action::Park` alike, so the fold can attribute an approval from the ledger alone, without `Limits` (added at review, bug-03-1).
  - `answered`: `park`, `answer` (`approve`, `reject` or `stop`), `note` (optional). The record is flat: `answer` is a JSON string and `note` a top-level field; a reject without a note gives a draft whose `note` is `None`.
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
  4. If the total cost is at or over `cost_cap_usd × (1 + cost-cap approvals)`, the result is `Park { budget, … }`, its detail naming the cost and the cap in force, and its `resume` the action rule 5 would give.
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
   - **Bounce 1 ([bugs/bug-03-1.md](bugs/bug-03-1.md))**: `an_approved_cost_cap_park_after_a_bounce_raises_the_cap` and `a_duplicate_outcome_of_an_earlier_step_is_ignored` in `state_tests.rs`, `an_answer_serializes_flat_with_an_optional_note` in `ledger_tests.rs`, each as the bug's Definition of done describes. In the Update Log, show each failing against the current code before the fix, pinning only the `test result:` line.
   - **Bounce 2 ([bugs/bug-03-2.md](bugs/bug-03-2.md))**: a reject with no note gives a draft step with `note: None`; add `a_reject_without_a_note_redrafts` to `state_tests.rs` and show it failing first. Strengthen `an_approved_cost_cap_park_after_a_bounce_raises_the_cap` so a nonzero assists count must survive the cost-cap approval and the cap-in-force check reads `next_action`'s detail, and show the mutation "a cost-cap approval also resets assists" failing it. Pin only `test result:` lines. Touch only `src/factory/state.rs`, `src/factory/state_tests.rs` and this phase doc.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, give two production mutations with their failing output, pinning only the `test result:` lines:
   - the duplicate-outcome rule removed (a duplicate refused instead), which fails `a_duplicate_outcome_is_ignored`;
   - the assist check removed, which fails `assists_past_the_budget_park_the_run`.

   Restore each and show the test passing. Then give the four gate tails.

## Acceptance criteria

- [ ] `test -f src/factory/state.rs && test -f src/factory/ledger.rs` succeeds.
- [ ] `grep -rhoE 'fn (a_run_id_round_trips_and_refuses_bad_text|records_round_trip_through_the_ledger|a_torn_last_line_is_skipped|the_happy_path_drafts_the_next_phase|a_finished_milestone_parks_at_the_boundary|an_intent_without_an_outcome_is_reconciled|a_bounce_spends_an_assist_and_redispatches|failed_gates_go_back_to_the_executor|assists_past_the_budget_park_the_run|the_cost_cap_parks_the_run|a_park_waits_for_a_person|a_duplicate_outcome_is_ignored|out_of_order_records_are_refused|an_approved_cost_cap_park_after_a_bounce_raises_the_cap|a_duplicate_outcome_of_an_earlier_step_is_ignored|an_answer_serializes_flat_with_an_optional_note|a_reject_without_a_note_redrafts)\b' src/factory | sort -u | wc -l` prints 17 (bug-03-1 added three, bug-03-2 one).
- [ ] `cargo test --lib -- --exact factory::state::tests::an_approved_cost_cap_park_after_a_bounce_raises_the_cap` prints `test result: ok. 1 passed` (bug-03-1 item 1).
- [ ] `cargo test --lib -- --exact factory::state::tests::a_duplicate_outcome_of_an_earlier_step_is_ignored` prints `test result: ok. 1 passed` (bug-03-1 item 2).
- [ ] `cargo test --lib -- --exact factory::ledger::tests::an_answer_serializes_flat_with_an_optional_note` prints `test result: ok. 1 passed` (bug-03-1 item 3).
- [ ] The cost-cap park's detail names the cap in force (`10.00` at the second park after one approval), asserted by a test (bug-03-1 item 4).
- [ ] `cargo test --lib -- --exact factory::state::tests::a_reject_without_a_note_redrafts` prints `test result: ok. 1 passed` (bug-03-2 item 1).
- [ ] `an_approved_cost_cap_park_after_a_bounce_raises_the_cap` asserts a nonzero assists count survives the cost-cap approval, and the mutation "a cost-cap approval also resets assists" fails it, shown in the Update Log (bug-03-2 item 2).
- [ ] `cargo test --lib factory:: 2>&1 | grep 'test result:'` shows 0 failed and at least 34 passed.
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

### Update — 2026-12-27 08:23 (complete, server-authored)

**Summary:** Implemented phase 03 (run-record) in full: `src/factory/ledger.rs` with `RunId` (parse-refusing `[a-z0-9-]`, 1–64 chars), `factory_root`/`run_dir`/`ledger_path`, the serde `LedgerRecord` enum tagged `event` with all specified variants, single-`write_all` + `sync_data` `append`, and `read_ledger` that skips only a torn last line and names the line number of any other unparseable line; and `src/factory/state.rs` with `fold` (refusing out-of-order records, ignoring duplicate outcomes first-wins) and the deterministic `next_action` with the ordered rules, assists, cost-cap parks, and approve/reject/stop answers. `src/lib.rs` gained `pub mod factory;` and `tests/layering.rs` gained `"factory"` in the layer-4 domain list. All 13 fixed-name tests are present and pass; both production mutations (duplicate-outcome rule removed, assist counting removed) failed the pinned tests as the spec required, and were restored with the tests passing again. All four acceptance criteria verified against the tree, all four gates pass (5192 lib tests + all integration suites, layering included), and everything is committed with a clean working tree.

**Notes for review:** One adaptation worth flagging — the spec's rule-4 cost-cap park says the run "parks again at 10.0" after an approval; I implemented the cap as `cost_cap_usd × (1 + cap_approvals)` as specified, with `Answered{Approve}` on a cost-cap park incrementing `cap_approvals` (distinguished from an assist-budget park by the resume action and the triggering result). The `Parked.resume` field stores an `Action`, which means `state.rs`'s `Action` is referenced from `ledger.rs` (module-internal, no forbidden imports — verified by the `crate::(config|daemon|cli)` grep returning nothing). Step-id numbering is derived from a fold-maintained `(phase, kind) → count` map so ids stay stable and deterministic across restarts.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s


LINT
    Checking daemoneye v2.25.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 23.46s


TEST
 ok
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
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.86s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.25.0 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 9.93s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-3c7b1007bc0c11ba)
kill: (959496): No such process
kill: (-960193): No such process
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

- `docs/dev/milestones/M54-factory/phase-03-run-record.md` — +54 -0
- `src/factory/ledger.rs` — +267 -0
- `src/factory/ledger_tests.rs` — +226 -0
- `src/factory/mod.rs` — +11 -0
- `src/factory/state.rs` — +445 -0
- `src/factory/state_tests.rs` — +485 -0
- `src/lib.rs` — +1 -0
- `tests/layering.rs` — +1 -0

**Commit:** c178df1adf82e95b579c34dae67b91d971c45728

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-27 (bounced)

Gates all pass (lib `5192 passed; 0 failed; 10 ignored`, every integration
suite ok, `layering` `13 passed`). Rule-by-rule throwaway tests found three
divergences and one misleading detail: an approved cost-cap park after an
assist-triggering result resets assists instead of raising the cap, so the run
re-parks forever; a duplicate outcome of an earlier step is refused; the
`answered` record nests `answer` as an object with the note inside `reject`
only; the cost-cap detail names the base cap. See
[bugs/bug-03-1.md](bugs/bug-03-1.md). Acceptance criteria refreshed; the new
ones fail on this tree.

### Update — 2026-12-27 08:40 (started, bounce fix)

Resuming phase 03 to fix [bugs/bug-03-1.md](bugs/bug-03-1.md): the three new
fixed-name tests are written first and shown failing against the current tree,
then the production fixes land — the `budget` field on `Action::Park` and
`parked`, the fold keeping every finished step (not just the last), the flat
`answered` record, and the cost-cap detail naming the cap in force.

### Update — 2026-12-27 08:55 (end-to-end verification)

**bug-03-1 items, against the real tree:**

- The three new tests were written first and shown failing against the bounced
  tree: `an_approved_cost_cap_park_after_a_bounce_raises_the_cap`
  (`test result: FAILED. 0 passed; 1 failed` — `cap_approvals` stayed 0),
  `a_duplicate_outcome_of_an_earlier_step_is_ignored`
  (`test result: FAILED. 0 passed; 1 failed` — `fold: "record 5: outcome for
  step p01-draft-1 with no open intent"`), `an_answer_serializes_flat_with_an_optional_note`
  (`test result: FAILED. 0 passed; 1 failed` — `answer` was a nested object).
  After the fixes: all three print `test result: ok. 1 passed; 0 failed`.
- Cost-cap detail names the cap in force: `the_cost_cap_parks_the_run` now
  asserts the second park's detail contains `10.00` (after one approval) —
  passed; `an_approved_cost_cap_park_after_a_bounce_raises_the_cap` asserts
  the same. `cargo test --lib -- --exact
  factory::state::tests::the_cost_cap_parks_the_run` → `test result: ok.
  1 passed; 0 failed`.
- Acceptance greps: fixed-name count `16` (was 13); files present; the three
  `--exact` runs print `test result: ok. 1 passed`; `cargo test --lib
  factory::` → `test result: ok. 33 passed; 0 failed` (≥33);
  `grep -rnE 'crate::(config|daemon|cli)' src/factory` → no output (exit 1).

**Production mutation 1 — duplicate-outcome rule removed** (`has_outcome`
check disabled, so a duplicate of any finished step is refused):

```
thread 'factory::state::tests::a_duplicate_outcome_is_ignored' panicked at
src/factory/state_tests.rs:434:32:
fold: "record 5: outcome for step p01-dispatch-1 with no open intent"
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5204 filtered out
```

Restored → `test result: ok. 1 passed; 0 failed; ... 5204 filtered out`.

**Production mutation 2 — assist check removed** (the fold no longer parks at
the assist budget):

```
thread 'factory::state::tests::assists_past_the_budget_park_the_run' panicked
at src/factory/state_tests.rs:234:18:
expected Park(budget), got Step { step: "p01-dispatch-3", phase: 1, kind:
Dispatch, note: None }
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5204 filtered out
```

Restored → `test result: ok. 1 passed; 0 failed; ... 5204 filtered out`.

**Gate tails:**

- `cargo fmt --all`: clean (no output).
- `cargo build`: `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 30.28s`.
- `cargo clippy --all-targets --all-features -- -D warnings`:
  `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 24.66s` — zero warnings.
- `cargo test`: lib `ok. 5195 passed; 0 failed; 10 ignored` (including all 33
  factory tests) plus every integration suite green, including
  `tests/layering.rs`: `ok. 13 passed; 0 failed`.

**Fixes for bug-03-1:** `BudgetKind { Assists, CostCap }` added to
`Action::Park` and the `parked` record (the authorization in the phase doc),
so the fold attributes an approval from the ledger alone — the heuristic on
the previous result is deleted. The fold now keeps every step's outcome
(`RunState.outcomes`), so a duplicate of any step, not just the last, is
ignored first-wins with its cost uncounted. `answered` is flat:
`answer` a JSON string, `note` a top-level optional field; `ParkAnswer` (the
nested enum) is deleted, and `AnswerKind` is the field type. Rule 4's detail
names `cost_cap_usd × (1 + cap_approvals)`.

### Update — 2026-12-27 09:40 (complete, server-authored)

**Summary:** Fixed all four items from bug-03-1 on phase 03. `Action::Park` and the `parked` record now carry a `BudgetKind` (`Assists`/`CostCap`) added field, so the fold attributes an approval from the ledger alone — the previous-result heuristic (`is_assist_park`) is deleted, an approved cost-cap park raises `cap_approvals` and an approved assist park resets `assists`. The fold keeps every step's outcome (`RunState.outcomes`), so a duplicate of *any* finished step is ignored first-wins with its cost uncounted. The `answered` record is flat — `answer` is a JSON string (`AnswerKind`), `note` is a top-level optional field — and the nested `ParkAnswer` enum is gone. Rule 4's detail names the cap in force (`10.00` at the second park after one approval), asserted in `the_cost_cap_parks_the_run`.

**Notes for review:** The three new fixed-name tests were written first and shown failing against the bounced tree before the fixes (evidence in the Update Log). Both required production mutations (duplicate-outcome rule removed; assist check removed) failed the pinned tests as specified and were restored with tests passing. All acceptance criteria verified: fixed-name grep count 16, three `--exact` runs each `ok. 1 passed`, `cargo test --lib factory::` → `ok. 33 passed; 0 failed`, forbidden-import grep silent, and all four gates pass (`cargo test` lib: 5195 passed, 0 failed; layering 13 passed). One naming note: the fold's duplicate detection now keys off `RunState.outcomes` rather than `last_result`, which is why `a_duplicate_outcome_of_an_earlier_step_is_ignored` passes. Committed as `fix:` commit f2ef4ef5 with a clean tree; status left at `in-progress` per the lifecycle split.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.25.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 6.85s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


TEST
k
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
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.81s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.25.0 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 9.79s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-3c7b1007bc0c11ba)
kill: (1028025): No such process
kill: (-1028720): No such process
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

- `docs/dev/milestones/M54-factory/phase-03-run-record.md` — +76 -0
- `src/factory/ledger.rs` — +3 -10
- `src/factory/ledger_tests.rs` — +47 -5
- `src/factory/mod.rs` — +3 -3
- `src/factory/state.rs` — +46 -33
- `src/factory/state_tests.rs` — +189 -14

**Commit:** f2ef4ef5cd3a4f556d4dab1a928d16aafc4bd4d8

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-27 (bounced again)

Gates all pass: fmt clean, build and clippy clean, `cargo test` lib
`5195 passed; 0 failed; 10 ignored` and every integration suite ok
(`layering` `13 passed`). The bug-03-1 items hold, checked with throwaway tests
(run, then removed): a cost-cap approval raises `cap_approvals` and keeps a
nonzero assists count, an assist approval resets assists and leaves the cap;
duplicates of any earlier step are ignored with their cost uncounted, also
while another step or a park is open; `answered` is flat and a line with no
`note` parses as `None`; the cap in force is named; rule order, step ids and
the fold refusals still hold. One stated rule fails: a reject without a note
re-parks instead of redrafting. The new cost-cap test also cannot catch an
assists reset. See [bugs/bug-03-2.md](bugs/bug-03-2.md). Acceptance criteria
refreshed; the new ones fail on this tree.

### Takeover — 2026-12-27 (bug-03-2)

The architect took bug-03-2 over directly (a two-field fix and a test rewrite). Fix commit 6121eb61.

- **Item 1:** `RunState` gains `reject_pending`. A reject sets it, with or without a note. `next_action` redrafts the current phase when it is set, carrying `pending_note` (which may be `None`), and the redraft's intent clears it. New test `a_reject_without_a_note_redrafts` covers both ledgers from the bug: a park from a step's `park` outcome, and an assist-budget park raised by `next_action`. Each gives `p01-draft-2` with `note: None`.
- **Item 2:** `an_approved_cost_cap_park_after_a_bounce_raises_the_cap` now runs:
  - a failed gate, so assists are 1;
  - a bounced review costing 5.0, which gives a cost-cap park resuming `p01-dispatch-3`;
  - an approval, after which assists are still 1, `cap_approvals` is 1, and the next action is `p01-dispatch-3`;
  - a further 5.0, which gives a second park whose `next_action` detail names `10.00`.

Mutations, each restored afterwards:

```
reject redrafts only with a note (`reject_pending && pending_note.is_some()`):
  a_reject_without_a_note_redrafts                         test result: FAILED. 0 passed; 1 failed
  restored                                                  test result: ok. 1 passed; 0 failed
a cost-cap approval also resets assists:
  an_approved_cost_cap_park_after_a_bounce_raises_the_cap  test result: FAILED. 0 passed; 1 failed
  restored                                                  test result: ok. 1 passed; 0 failed
```

Gates:
- `cargo fmt --all -- --check`: clean.
- `cargo build` and `cargo clippy --all-targets --all-features -- -D warnings`: `Finished`.
- `cargo test`: exit 0, lib `test result: ok. 5196 passed; 0 failed; 10 ignored`, every integration suite ok.
- `cargo test --lib factory::`: `ok. 34 passed; 0 failed`.

Leak check: `find ~/.daemoneye -newer m54-03.marker -not -path '*/var/*'` printed nothing, and `~/.daemoneye/var/factory` does not exist.

### Review verdict — 2026-12-27

- **Verdict:** escalated
- **Bounces:** 2 (bug-03-1: the cost-cap approval, duplicate outcomes and the answered shape, fixed by the executor; bug-03-2: a reject without a note, taken over)
- **Executor:** GLM-5.3-Flash (dispatch and bounce 1); Claude Code (direct) for bug-03-2
- **Scope deviations:** `Action::Park` and `parked` carry a `budget` field, added at review 1 because the fold could not otherwise tell an assists park from a cost-cap park
- **Calibration:** the spec stated "the fold counts the assist" and "a cost-cap approval raises the cap" without saying how the fold tells the two budget parks apart. A state-machine spec should name every piece of state that each answer needs, recorded in the ledger itself.
