# Phase 08b: Escalation and takeover

**Milestone:** M54 Factory foundations
**Status:** done
**Depends on:** phase-08a
**Written by:** the architect, directly (PE, 2026-12-28)

## Goal

When a phase comes back, the architect decides what to do with it: refine the phase doc and send it back, take the phase over, or ask a person. A takeover is a step in which the architect edits code. This is decision 16 of the milestone, and with it a run on the host needs no step that is not there yet.

## Behaviour

### When the architect is asked

| What happened | Next step |
|---|---|
| The executor ended as `hard_fail` or `budget_exceeded` | escalation |
| The reviewer bounced the phase | escalation |
| The gates failed, for the first time in a phase that had no escalation | dispatch: the executor gets the gates' output, as in 08a |
| The gates failed otherwise, a takeover's gates included | escalation |

- **Assists.** Each step above that follows a failure counts one assist, when its intent is written. The dispatch or takeover an escalation leads to does not count again. At `max_assists` the run parks on `Budget` before the step, as before. A step that runs again after a park or a crash does not count again.

### The escalation step

- It is a step of the architect's agent, in the run's worktree, with its session carried on. It edits docs only.
- Its brief has the phase doc, where the phase began, the files changed since, the executor's own briefing when its run failed, the newest gate results, and how many assists are left. Text from the repository or the executor is masked and quoted.
- It ends with `submit_escalation`: `decision` is `refine` or `take_over`, each with a `reason`, or `blocked` with a `blocker`.
- The driver writes the decision and the reason at the end of the phase doc, and commits it with the step's other doc changes as `docs: escalate phase <id>: <decision>`.
- `refine` gives `Refined`, then a dispatch, whose guidance points at that entry. `take_over` gives `TakeoverChosen`, then a takeover. `blocked`, or an end without a result, undoes the step's changes with a patch and parks.

### The takeover step

- The same agent, worktree and session. `edit_file` works anywhere in the checkout but `.git`, `.daemoneye` and the protected paths.
- Its brief is the escalation's, with the gate commands the driver is going to run.
- It ends with `submit_takeover`: `outcome` is `done` with a `summary`, or `blocked` with a `blocker`.
- `done`: the driver writes the summary at the end of the phase doc and commits everything as `feat: phase <id>`. The outcome is `TakenOver`, and the gates and the review follow as for any other work.
- **Any other end keeps the work**, as a dispatch does: `wip: phase <id>`, and the run parks. The next try goes on from there. Only what cannot be committed is undone, with a patch.

### Boundaries

- The diff check holds each step to its own rule: an escalation that leaves the docs, and any step that changes a protected path or a manifest, becomes a proposal for a person. That holds for a takeover that did not finish too.
- The architect cannot approve its work: only a review leads to the next phase.
- `recover` (08a) runs before these two steps as before every other.

**Known limits.**
- An unfinished takeover's conversation is not carried on, only its work.
- The `blocker` of a parked takeover is in the park, not in the phase doc.
- Agents are seeded once. A home that has the `factory-architect` of an earlier phase keeps its prompt, which forbids product code. No release has had it.

## Scope

- `src/factory/escalation.rs` (new): the two results, their tools and checks, the log entries and the briefs. `roles.rs`: `Role` becomes `Task`, one per kind of step a model does.
- `src/factory/`: `ledger.rs`, `state.rs`, `diffcheck.rs`, `step_outcome.rs`, `role_loop.rs`, `role_prompt.rs`, `role_tools.rs`, `session.rs`, `step_dir.rs`, `run_facts.rs`, `executor.rs` (the guidance).
- `src/daemon/factory/role_runner.rs`, `role_runner/escalate.rs` (new), `role_runner/dispatch.rs`.
- `src/ai/tools/dynamic.rs`: the two new result tools' names. `assets/agents/factory-architect/config.toml`: its prompt forbade product code and named only the drafting tool; it now fits all three steps.

## Spec

1. **The pure parts:** results, checks, log entries, briefs, prompt sections.
2. **The state machine:** the table above, and the assists.
3. **The runner:** the two steps, their setup and their end.
4. **Tests:**
   - `a_failed_executor_goes_to_the_architect`, `a_bounce_goes_to_the_architect`, `gates_go_back_to_the_executor_once`, `an_escalation_counts_one_assist`
   - `a_refined_phase_goes_back_to_the_executor`
   - `a_takeover_is_one_commit_with_its_entry`
   - `a_takeover_that_does_not_finish_keeps_its_work`
   - `a_takeover_that_changes_a_manifest_waits_for_a_person`
   - `an_escalation_edits_docs_only`
   - `an_escalation_is_told_what_happened`
   - `a_run_goes_through_a_takeover_to_the_end`: the whole loop over a scripted model and executor
   - `every_step_puts_back_what_was_left`: `recover` before a gates, review, escalation and takeover step (08a's review, note 1)

## Acceptance criteria

- [x] The four gates pass.
- [x] Every test of the Spec exists and passes, and each fails when its rule is taken out.
- [x] No step of a run is answered by `UnavailableRunner` any more.
- [x] No test reads or writes the real home, and none starts a real model call.
- [x] bug-08b-1 and bug-08b-2: `grep -hoE 'fn (a_new_failure_after_a_takeover_is_told|a_takeover_cannot_edit_a_protected_path|a_secret_stays_out_of_the_brief_and_the_entry)\b' src/daemon/factory/role_runner/escalate_tests.rs | sort -u | wc -l` prints 3 (0 at the bounce), and all three pass.
- [x] bug-08b-2: the Update Log pastes the red run of each of its three mutations.
- [x] The four gates pass again after the fixes.

## Out of scope

- The sandbox (05b). Checks of keys and models before a run (09). What a person sees of an escalation (10a to 10d). Splitting a phase in two.

## Update Log

### Update — 2026-12-29 (ready for review, written by the architect)

**Summary:** A phase that comes back goes to the architect, which refines it, takes it over or parks. `a_run_goes_through_a_takeover_to_the_end` drives a milestone in which the executor fails, a refined try fails its gates, and the architect finishes the phase.

**Commit:** 609ac6dd.

**Found by the whole-loop test:** the driver hands a step the state from before its intent, or from after it when the step runs again. So the brief said "assist 0 of 3". `assists_with` counts both ways; `a_step_that_runs_again_counts_its_assist_once` holds it.

**Beyond the Spec's test list:** `a_takeover_whose_work_cannot_be_kept_is_undone`, `each_architect_step_is_told_its_own_rule`, `a_step_that_runs_again_counts_its_assist_once`, and four tests of the pure parts in `escalation_tests.rs`. `an_escalation_still_waits_for_its_runner` is removed with the rule it held.

**Changed expectations:** in `state_tests.rs` a bounce and a second failed gate run now lead to an escalation (three tests), as the table says.

**Mutations:** 15 rules taken out one at a time, and each made a named test fail:

| Rule | Test that failed |
|---|---|
| a refined dispatch is not counted again; an escalation is a reason for the next one; the takeover is part of the session | `an_escalation_counts_one_assist` |
| failed gates go to the executor only once | `gates_go_back_to_the_executor_once` |
| a bounce goes to the architect | `a_bounce_goes_to_the_architect` |
| an escalation has the assist budget | `a_failed_executor_goes_to_the_architect` |
| the diff check; an escalation checked by its own rule | `an_escalation_edits_docs_only` |
| an unfinished takeover's work is kept, and the park says so | `a_takeover_that_does_not_finish_keeps_its_work` |
| the executor's words are masked | `an_escalation_is_told_what_happened` |
| a takeover edits the whole checkout | `a_takeover_is_one_commit_with_its_entry` |
| the executor is told it was sent back | `a_refined_phase_goes_back_to_the_executor` |
| the assist number of the brief | `a_run_goes_through_a_takeover_to_the_end` |
| `recover` before every kind of step | `every_step_puts_back_what_was_left` |

**Gates:** format, build and lint exit 0. Test (end-to-end verification):

```
test result: ok. 5491 passed; 0 failed; 11 ignored; 0 measured; 0 filtered out; finished in 503.61s
```

No file under the real `~/.daemoneye` was written.

### Review verdict — 2026-12-29

- **Verdict:** bounced
- **Bugs:** bug-08b-1 (major), bug-08b-2 (minor)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates, each run once (lib `5491 passed; 0 failed; 11 ignored`). Every test of the Spec exists and passes. The daemon's registry runs every step through `RoleRunner`. No test wrote to the real `~/.daemoneye`, and its `config.toml` is unchanged.
- **Mutations, in a scratch worktree:** 14. 10 made a named test fail. Four did not: the three of bug-08b-2, and the one in note 1.
- **Read and found right:** the table of the state machine, the assists over a crash and a park, the boundary check at each end, the undo with its patch, the review's diff after a takeover, and the task seeder's view of an entry. Two more runs over the whole loop: a rejected takeover is undone to its start, its session step says so, and the redraft, dispatch, gates and review follow; a takeover that did not finish keeps its work when the person rejects the park.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. No test holds `EXECUTOR_CAP`, the cut of the executor's words at 20,000 bytes. The code is right.
  2. After a rejected park of an unfinished takeover, the redraft can submit `milestone_complete`. The run then parks on `Boundary` with work on the branch that no gate or review saw, and the park does not say so. A failed dispatch had the same way out before this phase.
  3. A command can change the checkout's `.daemoneye/factory.toml` in a takeover, and the diff check lets it through. The gates' commands come from the person's repository, so the run is not affected, but the change is on the branch. The same holds for the executor.
  4. The escalation's section says to run the gate that failed, but only the takeover's brief has the gate commands.
  5. The agent's prompt says `blocked` for a new dependency; the takeover's section allows a manifest change that waits for a person. The driver accepts both.
  6. A run that rexyMCP cancelled by itself has the status `cancelled` and no `stopped_by_driver`, so the brief does not say why it ended.
- **Calibration:** a rule that asks "since the newest X" wants a test in which X happens twice.

### Update — 2026-12-29 (bug-08b-1 and bug-08b-2 fixed, written by the architect)

**Commit:** c97c6f8c.

**bug-08b-1:** The state now keeps the order in which the steps ended (`finished_steps`). A takeover hides the executor's words only when it was finished after that dispatch (`taken_over_since`). `last_gates` gives nothing when an executor's run or a takeover ended after the gates. The executor's guidance had the same fault: after a failed run it quoted the gates of the attempt before. The same change puts that right, and the test looks at both.

**bug-08b-2:** The two tests are there. Of the notes, 1 (the cut has a test), 4 (both briefs list the gate commands) and 5 (the prompts agree on a new dependency) are done.

**Changed fixtures:** two tests that build a state by hand (`role_runner_tests.rs`, `dispatch_tests.rs`) also say that the gates ended, and `an_escalation_is_told_what_happened` says so of the takeover.

**Red runs,** each with one rule taken out of c97c6f8c. For bug-08b-1, with the old check (any takeover of the phase), then with the old gates kept:

```
test daemon::factory::role_runner::tests::escalation::a_new_failure_after_a_takeover_is_told ... FAILED
test result: FAILED. 11 passed; 1 failed; 0 ignored; 0 measured; 5495 filtered out; finished in 33.88s

test factory::run_facts::tests::gates_from_before_the_newest_work_say_nothing_of_it ... FAILED
test daemon::factory::role_runner::tests::escalation::a_new_failure_after_a_takeover_is_told ... FAILED
test result: FAILED. 4 passed; 2 failed; 0 ignored; 0 measured; 5501 filtered out; finished in 4.60s
```

For bug-08b-2: the protected paths of the edit scope, the masking of the phase doc, the masking of the entry:

```
test daemon::factory::role_runner::tests::escalation::a_takeover_cannot_edit_a_protected_path ... FAILED
test result: FAILED. 11 passed; 1 failed; 0 ignored; 0 measured; 5495 filtered out; finished in 33.78s

test daemon::factory::role_runner::tests::escalation::a_secret_stays_out_of_the_brief_and_the_entry ... FAILED
test result: FAILED. 11 passed; 1 failed; 0 ignored; 0 measured; 5495 filtered out; finished in 33.85s

test daemon::factory::role_runner::tests::escalation::a_secret_stays_out_of_the_brief_and_the_entry ... FAILED
test result: FAILED. 11 passed; 1 failed; 0 ignored; 0 measured; 5495 filtered out; finished in 33.73s
```

**Gates:** format, build and lint exit 0. Test:

```
test result: ok. 5496 passed; 0 failed; 11 ignored; 0 measured; 0 filtered out; finished in 503.32s
```

No file under the real `~/.daemoneye` was written.

### Review verdict — 2026-12-29 (second round)

- **Verdict:** escalated
- **Bounces:** 1 (bug-08b-1 major, bug-08b-2 minor). The architect wrote the phase directly and fixed the bugs in `c97c6f8c`. This second review filed none.
- **Executor:** Claude Code (direct)
- **Verified at review:** the four gates, each run once (lib `5496 passed; 0 failed; 11 ignored`), every criterion above and both bugs' definitions of done. No test wrote to the real `~/.daemoneye`, and its `config.toml` is unchanged.
- **bug-08b-1, with the first review's own whole-loop reproduction:** the brief of `p01-escalate-3` now has the second failure. With the old check put back, the reproduction and `a_new_failure_after_a_takeover_is_told` both fail.
- **`last_gates` against a simple model of what it should say:** 3,000 random ledgers driven through `fold` and `next_action`, with approved and rejected proposals, redrafts, infra parks with their self-resumes, blocker parks, errors and the cost cap. The two agreed before and after the intent of 57,926 steps, 7,243 of them reviews, and each review had gates that passed. With the old gates kept, the model disagrees.
- **Mutations of the new code, in a scratch worktree:** 6, each caught by a named test: the old check of a takeover, the old gates kept, the three of bug-08b-2, and the cut of the executor's words.
- **Prompts and briefs:** no contradiction left in the four kinds of step.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. An executor's run or a takeover that ends in a park may keep part of its work. The gates from before it still stand, so a brief can show them as the newest run although the work has moved on. They are the newest gates there are, and their summary names its commit, but the comment "of the work as it is now" on `PhaseInHand::gates` says a little too much.
  2. Notes 2, 3 and 6 of the first round stay open.
- **Calibration:** none
