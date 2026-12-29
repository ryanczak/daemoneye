# Phase 08b: Escalation and takeover

**Milestone:** M54 Factory foundations
**Status:** in-progress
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

## Scope

- `src/factory/escalation.rs` (new): the two results, their tools and checks, the log entries and the briefs. `roles.rs`: `Role` becomes `Task`, one per kind of step a model does.
- `src/factory/`: `ledger.rs`, `state.rs`, `diffcheck.rs`, `step_outcome.rs`, `role_loop.rs`, `role_prompt.rs`, `role_tools.rs`, `session.rs`, `step_dir.rs`, `run_facts.rs`, `executor.rs` (the guidance).
- `src/daemon/factory/role_runner.rs`, `role_runner/escalate.rs` (new), `role_runner/dispatch.rs`.
- `src/ai/tools/dynamic.rs`: the two new result tools' names. `assets/prompts/factory.md` when a rule needs it.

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

- [ ] The four gates pass.
- [ ] Every test of the Spec exists and passes, and each fails when its rule is taken out.
- [ ] No step of a run is answered by `UnavailableRunner` any more.
- [ ] No test reads or writes the real home, and none starts a real model call.

## Out of scope

- The sandbox (05b). Checks of keys and models before a run (09). What a person sees of an escalation (10a to 10d). Splitting a phase in two.

## Update Log
