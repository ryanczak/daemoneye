# Phase 07e3a: a parked change is kept or undone

**Milestone:** M54 — Factory foundations
**Status:** done
**Depends on:** 07e2
**Estimated diff:** ~550 lines, about two thirds tests
**Tags:** language=rust, kind=feature, size=m

## Goal

When a step changes something a person must approve (a contract doc, a dependency manifest), the run parks. Today approving runs the step again, which throws the approved change away. After this phase approving keeps the change and goes on, and rejecting tells the next step to undo it. The phase also stops the state machine from losing a person's note, and adds the pure functions that turn a run's record into the facts a brief needs. No step runs differently yet: phase 07e3b uses all of this.

## Behaviour

### A proposed change (`src/factory/ledger.rs`, `src/factory/state.rs`)

- `OutcomeResult` gets a variant `Proposed { gate: ParkGate, detail: String, start: String, outcome: Box<OutcomeResult> }`: the step finished and its work is committed, but the change needs a person. `start` is the commit the step started from. `outcome` is what the step's outcome is once a person approves. The other variants do not change, so existing ledgers still read.
- **The park.** After a `Proposed` outcome the next action is `Action::Park` with its `gate` and `detail`, no `budget`, and as `resume` the action that would follow if the last result were `outcome`. For `Drafted` that is the dispatch, for `Dispatched { Complete }` the gates, for `MilestoneComplete` the boundary park.
- **Approve.** When the answered park has the gate of the `Proposed` last result and no `budget`, the fold replaces the `Proposed` with its `outcome`, in `last_result` and in `outcomes`, and sets `phase_id` when that is `Drafted`. Until then `phase_id` keeps its old value. Everything after an approval therefore reads as if the step had ended with `outcome`.
- **Reject.** `RunState` gets `undo_to: Option<String>`. A reject while the last result is still a `Proposed` sets it to that `start`. This holds for any open park, so a reject at a cost-cap park that sits in front of the change's own park counts too. The next action is the redraft with the person's note, as today.
- **The undo stays until a step finishes.** `undo_to` is cleared by the next step outcome that is neither `Park` nor `Error`. A redraft that parks on a quota still has its undo to do when it runs again.
- Approving a cost-cap park never approves the change behind it: the change's own park follows.

### A person's note is not lost (`src/factory/state.rs`, `src/factory/driver.rs`)

There are three ways to lose one today.

- **A step that parks or fails.** `RunState` gets `step_note: Option<String>`, the note the newest step was started with. A `StepIntent` sets it: from the `resumed` action when that is a `Step`, else from `pending_note` when a reject is pending, else `None`. It stays until the next intent. The resume of a `Park` or `Error` outcome carries it, so the step that runs again gets the same note.
- **A crash.** When `drive` runs an open step again because `reconcile` gave nothing, it passes `step_note` instead of `None`.
- **A reject when the run is over its cost cap.** The cap park's resume is taken from `next_step_action`, which does not know about the reject, so approving the cap repeats the old park. The cap park must wrap the action the run would otherwise take, whichever it is: the resumed one, the redraft after a reject, or the next step.

### Facts for a brief (new `src/factory/run_facts.rs`)

Pure functions over `&RunState`. A step id is `p<phase>-<kind>-<n>`; "latest" means the highest `n` as a number, so `p01-draft-10` is later than `p01-draft-9`.

- `pub fn phase_lines(state: &RunState) -> Vec<PhaseLine>` (`PhaseLine` is in `roles.rs`): one line for each phase that has a `Drafted` outcome, in phase order as numbers. `phase_id` and `doc` come from the latest one. `outcome` is `approved` or `bounced` after the phase's latest review, and `in progress` with no review.
- `pub fn current_draft(state: &RunState) -> Option<(String, String)>`: the phase id and doc of the latest `Drafted` outcome of `state.phase`.
- `pub fn last_gates(state: &RunState) -> Option<(bool, String)>`: `passed` and `summary` of the latest gates of `state.phase`.
- A `Proposed` outcome that no person approved counts as nothing in all three.

### The detail text (`src/factory/step_outcome.rs`)

- `pub fn proposed(outcome: OutcomeResult, gate: ParkGate, detail: &str, start: &str) -> OutcomeResult` builds the variant, with `detail` stripped, masked and cut exactly as a park's is.

## Scope

**Scoping hints.** The closed file list:
- `src/factory/ledger.rs`;
- `src/factory/state.rs`, `src/factory/state_tests.rs`;
- `src/factory/driver.rs`, `src/factory/driver_tests.rs`;
- `src/factory/step_outcome.rs`, `src/factory/step_outcome_tests.rs`;
- `src/factory/run_facts.rs`, `src/factory/run_facts_tests.rs` (both new), `src/factory/mod.rs` (the `pub mod` line);
- this phase doc.

If you need another file, write why in the Update Log before you edit it.

**File caps.** 800 production lines per file and 150 per function. `state.rs` has 544 lines, `state_tests.rs` 1,057 of 2,000. `apply` in `state.rs` is 139 lines long: put new logic in small helper functions, as `apply_answer` is.

Make your first edit by turn 10, in `ledger.rs`. Then work in this order, with `cargo build` after each step:
1. the variant, its park, approve and reject, with their tests;
2. the note rules with their tests;
3. `run_facts.rs` with its tests;
4. `proposed` in `step_outcome.rs` with its test.

You have 1200 turns; use them efficiently.

**Facts, so you need not look them up.**
- Only `state.rs` matches `OutcomeResult` without a fallback. Every other use builds or compares a value.
- `next_action` in `state.rs` takes the cost-cap branch before it looks at `resumed` and `reject_pending`. The `StepIntent` arm of `apply` clears `resumed`, `pending_note` and `reject_pending`: read what `step_note` needs before they are cleared.
- The cap branch unwraps a `Budget` park with `budget: None`, so that a step which reached the cap itself parks once. Keep that: `a_cap_reached_inside_a_step_parks_once` holds it.
- `next_step_action` reads only its `state` argument, so calling it on a clone whose `last_result` is replaced gives the action after an approval.
- `is_assist_trigger` needs no change: at a dispatch's intent an approved change was already replaced by its `outcome`.
- `state_tests.rs` builds ledgers with `run_started`, `intent`, `drafted`, `gates`, `reviewed` and `cost`, and checks actions with `assert_step`. `driver_tests.rs` has `FakeRunner`; give it a record of the notes it was run with.
- In `run_facts_tests.rs` build the state by folding a ledger, not by filling `RunState` by hand.
- `src/factory` must not name `crate::daemon`. Production code has no `unwrap`, `expect` or `panic!`.
- **The lint_fix hook** deletes test-only imports from production files after each write. Keep test imports in the test files.
- Never start, stop or restart the daemon. Nothing here needs it.

When a test fails for a reason you cannot name after three tries, write what you saw in the Update Log and go on to the next item.

## Spec

1. **Break down** the work into the four steps above.
2. **Implement** it. The tests have fixed names:
   - `approving_a_proposed_change_keeps_it` in `state_tests.rs`: a draft ends `Proposed` around `Drafted` with gate `ContractDoc`. The next action parks on that gate with the detail; `phase_id` is still unset. After the park and an approve, the next action is `p01-dispatch-1`, `phase_id` is the draft's, and `outcomes` holds the `Drafted`. The same for a dispatch `Proposed` around `Dispatched { Complete }` with gate `Dependency`: the next action is `p01-gates-1`.
   - `rejecting_a_proposed_change_asks_for_its_undo` in `state_tests.rs`: after a reject with a note the next action is `p01-draft-2` carrying it, and `undo_to` is the `start`. It is still set after the draft's intent and after a `Quota` park outcome, and is `None` after a `Drafted` outcome. A reject of a `Blocker` park sets none.
   - `a_cap_over_a_proposed_change_decides_nothing` in `state_tests.rs`: a `Proposed` whose cost passes the cap parks on `Budget`. Approved, the next action parks on `ContractDoc`; that approved, it dispatches. In a second ledger the `Budget` park is rejected: `undo_to` is the `start`. In a third, the change is approved first, then a later cost-cap park is rejected: `undo_to` is `None`.
   - `a_reject_over_the_cost_cap_is_not_lost` in `state_tests.rs`: a `Blocker` park is rejected with a note while the run is over its cap. The next action is the `Budget` park; approved, the next action is the redraft carrying the note.
   - `a_step_that_parks_keeps_its_note` in `state_tests.rs`: a redraft started with a note parks on `Quota`, and resumed it is a draft with the same note. After it succeeds, the dispatch has none, also when the dispatch parks.
   - `a_step_run_again_after_a_crash_gets_its_note` in `driver_tests.rs`: a ledger ending in a rejected park and a redraft's intent, with no outcome. `drive` runs the step with the person's note.
   - `the_phase_lines_follow_the_latest_draft` in `run_facts_tests.rs`: two phases, the first drafted ten times (`p01-draft-1` to `p01-draft-10`) and approved, the second drafted and bounced. The first line has the tenth draft's id and doc. A third phase that only has an intent gives no line.
   - `an_unapproved_change_is_no_draft` in `run_facts_tests.rs`: a `Proposed` draft gives no line and no current draft; approved, it gives both.
   - `the_last_gates_are_the_newest` in `run_facts_tests.rs`: of a failed and then a passed gates step the second is returned, and those of an earlier phase are not.
   - `a_proposed_detail_is_masked_and_cut` in `step_outcome_tests.rs`: a detail with a secret and over 2,000 bytes comes out as a park's would, and the other fields as given.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: write your own `### Update — <date> (end-to-end verification)` entry in the Update Log. The completion entry the server adds does not replace it. Paste the output of three production mutations, pinning only the panic line and the `test result:` line of each:
   - approving leaves `last_result` as the `Proposed`, which fails `approving_a_proposed_change_keeps_it`;
   - `undo_to` cleared by every step outcome, which fails `rejecting_a_proposed_change_asks_for_its_undo`;
   - step ids compared as text in `run_facts.rs`, which fails `the_phase_lines_follow_the_latest_draft`.

   Restore each and paste the test passing. Capture the output with a redirect and paste from the file. Then give the four gate tails.

## Acceptance criteria

- [x] `grep -rhoE 'fn (approving_a_proposed_change_keeps_it|rejecting_a_proposed_change_asks_for_its_undo|a_cap_over_a_proposed_change_decides_nothing|a_reject_over_the_cost_cap_is_not_lost|a_step_that_parks_keeps_its_note|a_step_run_again_after_a_crash_gets_its_note|the_phase_lines_follow_the_latest_draft|an_unapproved_change_is_no_draft|the_last_gates_are_the_newest|a_proposed_detail_is_masked_and_cut)\b' src/factory | sort -u | wc -l` prints 10.
- [x] `grep -c 'undo_to: Option<String>' src/factory/state.rs` prints 1, and `grep -c 'step_note: Option<String>' src/factory/state.rs` prints 1.
- [x] `grep -cE '^pub fn (phase_lines|current_draft|last_gates)\b' src/factory/run_facts.rs` prints 3, and `grep -c '^pub fn proposed' src/factory/step_outcome.rs` prints 1.
- [x] `git diff 2a7ad0f1 -- tests/layering_allowlist.txt tests/hygiene_allowlist.txt Cargo.toml src/daemon src/factory/step_git.rs` prints nothing.
- [x] `grep -c '^### Update .*(end-to-end verification)' docs/dev/milestones/M54-factory/phase-07e3a-kept-changes.md` prints 1.
- [x] All four gates pass.

## Out of scope

- Running a role step, committing a proposed change and undoing one (07e3b).
- What a park shows a person about the change (10d).
- Any change to which steps park on which gate (`diffcheck.rs`).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-28 17:58

Work begun: the `Proposed` variant, park/approve/reject folding, the note rules, `run_facts.rs` and `proposed`.

### Update — 2026-12-28 (architect takeover)

The executor run was stopped by the person after 553 turns. It was chasing a
test whose ledger gave `p01-draft-2` a second outcome, which the fold ignores
by design. The architect kept the `Proposed` variant, rewrote `state.rs` and
its tests, and wrote the rest. The state tests now take each park from
`next_action`, as the driver does, so a test cannot invent one.

Beyond the spec: a second reject without a note keeps the first's note, and
`an_approved_last_change_goes_on_to_the_boundary` is an extra test.

### Update — 2026-12-28 (end-to-end verification)

**Mutations**, each run with `cargo test --lib factory::`.

Approving leaves `last_result` as the `Proposed`:

```
thread 'factory::run_facts::tests::an_unapproved_change_is_no_draft' (1864253) panicked at src/factory/run_facts_tests.rs:153:5:
thread 'factory::state::tests::a_cap_over_a_proposed_change_decides_nothing' (1864257) panicked at src/factory/state_tests.rs:1341:5:
thread 'factory::state::tests::approving_a_proposed_change_keeps_it' (1864270) panicked at src/factory/state_tests.rs:1186:5:
test result: FAILED. 207 passed; 3 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 8.06s
```

`undo_to` cleared by every step outcome:

```
thread 'factory::state::tests::rejecting_a_proposed_change_asks_for_its_undo' (1884121) panicked at src/factory/state_tests.rs:1260:5:
test result: FAILED. 209 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 7.98s
```

Step ids compared as text:

```
thread 'factory::run_facts::tests::the_phase_lines_follow_the_latest_draft' (1903860) panicked at src/factory/run_facts_tests.rs:97:5:
test result: FAILED. 209 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 7.98s
```

Restored:

```
test result: ok. 210 passed; 0 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 8.01s
```

Ten more were run and nine are caught (the note after a crash, a park and the
cap; a second reject; the undo; `phase_id`; `outcomes`; an approved cap; the
phase of the gates; the raw detail). The one no test catches is the comparison
of the park's gate with the change's own: the driver writes no ledger in which
they differ.

**Gates:** `cargo fmt --all -- --check`, `cargo build` and
`cargo clippy --all-targets --all-features -- -D warnings` exit 0.
`cargo test` exits 0:

```
test result: ok. 5389 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 305.94s
```

### Review verdict — 2026-12-28

- **Verdict:** escalated
- **Bounces:** none. The person stopped the executor's run after 553 turns and the architect took the phase over.
- **Executor:** GLM-5.3-Flash; finished by Claude Code (direct)
- **Verified at review:** the four gates, each run once (lib `5389 passed; 0 failed; 10 ignored`), and every criterion above. No test wrote to the real `~/.daemoneye`.
- **Probe, in a scratch worktree:** 4,000 random runs (86,657 steps, 16,098 approved and 10,223 rejected changes, 18,633 approved cost caps), with a new cap at each action, compared with a separate model of the rules. No change, undo or note was lost, no step ran past an unanswered change, no rejected park came back, and each record read back equal from its JSON. With the undo of a reject at the cap's park taken out, the probe and `a_cap_over_a_proposed_change_decides_nothing` both fail.
- **Scope deviations:** none beyond the two the Update Log names.
- **Notes, none blocking. 07e3b should take the first three:**
  1. **`start` after an undo.** When a step undoes a rejected change first, its own `Proposed.start` must be the commit after that undo. With the commit from before it, a second reject would bring the first rejected change back.
  2. **The state a runner gets** is the fold from before the intent on a normal run, and from after it on a run after a crash. So on a new phase's first draft `state.phase` (and with it `current_draft` and `last_gates`) is still the previous phase's on a normal run. Take the phase from the `StepRef`, and the note from the `note` argument, not from `step_note`.
  3. `undo_to` stays set over a park, an error and a crash, so a step can meet an undo that is already done. The undo must be safe to repeat.
  4. A reject without a note at the park of a redraft that already ran drops the first reject's note (the undo stays). The spec does not ask for more.
  5. A note given with an approval is written to the ledger and never reaches a step. It was so before this phase.
- **Calibration:** none
