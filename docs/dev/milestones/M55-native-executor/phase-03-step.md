# Phase 03: The step

**Milestone:** M55 Native executor
**Status:** done
**Depends on:** 02
**Estimated diff:** ~900 lines, more than half tests
**Tags:** language=rust, kind=feature, size=l

Written by the architect, with no dispatch: it is wiring.

## Goal

DaemonEye runs the executor's step itself when a setting says so. The setting is off, so rexyMCP stays the executor until phase 11.

## Behaviour

**1. The step.** With `[factory.executor] native = true` a dispatch is a role step of the agent `[factory.roles] executor`.
- It starts from the brief of phase 02, with at most `[factory.executor] max_turns` (1200) model turns. The cost cap and the daily cap hold in it.
- The driver commits what it leaves as one commit. When the executor ends with `done`, its summary and notes go into the phase doc's Update Log.
- A changed manifest or protected path waits for a person, as for every other step.

**2. How it ends.**

| End | Outcome |
|---|---|
| `submit_work` with `done` | the gates |
| `blocked`, an invalid result two times, two replies without a call | `hard_fail`: the architect, who is told why |
| all turns used | `budget_exceeded`: the architect, who is told why |
| the network, a provider's limit, a cost cap | a park, as for the other roles |

The work is kept in every case, as `wip` when it is not done.

**3. The next try** goes on from the branch. Its brief says whether the architect sent the phase back or the gates failed. A task of the list that has the same title in the doc is as far as it was, and those that the executor added are still there.

**4. Where commands run.** Model calls and edits are on this host, in the run's worktree. Commands run in the run's executor sandbox, whose checkout follows the worktree both ways. It is a local one, or a cloud one when no local place is free. The run keeps it between phases, and it gives way to a step that waits. No network rule for the model is needed in it.

**5. The rule for the host.** With `[sandbox]` off, no run starts unless `[factory.executor] allow_host = true`. This holds for rexyMCP too.
- The refusal names both ways out. No model is called for it.
- A dispatch or a takeover parks as `blocker` when the sandbox is turned off during a run.
- With `allow_host` the start's answer, the panel of `factory_start` and doctor's row say that commands run on this host.

**6. The checks before a start.** With `native`, the probe, `doctor` and the workspace check look at the executor's agent and its model, and rexyMCP is not needed.

**7. The flaky test** `an_old_copy_does_not_come_back_over_a_newer_one`: see the Update Log.

## Out of scope

`run_checks`, the format fix, checks at `submit_work`, the stall rules, going on after a restart.

## Acceptance criteria

- [x] One commit with the entry in the doc: `the_executors_work_is_one_commit_with_its_word_in_the_doc`
- [x] Each failed end reaches the architect with its reason and keeps the work: `work_that_did_not_get_done_stays_and_goes_to_the_architect`
- [x] The network and the cost cap park and keep the work: `what_is_not_about_the_work_parks_and_keeps_it`
- [x] The next try has the doc, the list and the reason: `the_next_try_goes_on_from_the_last`, `another_try_goes_on_from_the_list_of_the_last`
- [x] A manifest waits for a person: `a_manifest_the_executor_changes_waits_for_a_person`
- [x] One sandbox from phase to phase, made again when it is gone: `its_commands_run_in_a_sandbox_that_the_run_keeps`
- [x] The cloud: `its_commands_can_run_in_the_cloud`, `an_executor_whose_model_is_called_from_here_goes_where_there_is_room`
- [x] The rule for the host: `nobody_writes_code_on_the_host_unless_a_person_said_so`, `a_start_needs_a_place_for_the_executors_commands`, `the_panel_says_that_commands_run_on_the_host`
- [x] The checks before a start: `daemoneyes_own_executor_is_proven_as_the_agent_it_is`, `a_factory_role_without_its_model_has_no_default`

## Update Log

### Update — 2026-12-31 (architect)

- The step, its place in the pool, the host rule and the checks before a start are written, with the tests named above.
- **A real model:** `a_real_model_does_a_phase_in_a_sandbox` (on demand; it needs `DAEMONEYE_EXECUTOR_URL`, `DAEMONEYE_EXECUTOR_MODEL` and a running sbx daemon). GLM-5.3-Flash wrote a small crate with its tests in 75 s and nine replies, several calls in one reply where they did not depend on each other. `Dispatched { Complete }`, and no sandbox was left.
- **The flaky test is not explained.** It failed once in CI (line 423: `built` was missing from the output of `cat lib/*`) and once here in 360 runs (`made` was empty). It did not fail again in 1,130 more runs, 480 of them six at a time on two cores. The script that runs a command lost nothing in 65,000 runs of its own. `timeout`, which is the uutils one here and in CI, returns 0 only after its child ended with 0. The failure here can be a write that failed, since the test ignored that command's exit code. The one in CI cannot. The test now checks each exit code and prints the checkout, the disk space and the shared files when it fails, so the next failure says which side lost the file.
- **For users with the sandbox off:** the changelog, the README and `docs/security.md` say that a start now needs `allow_host`.

### Update — 2026-12-31 (architect, after the review)

- Bounced with three findings, all fixed: `bugs/bug-03-1.md` to `bug-03-3.md`.
- A phase doc that the step moved or deleted is written again from the step's start, so its work is kept (`a_phase_doc_that_the_step_moved_comes_back`). Secrets in the phase doc and the standards stay out of the brief (`a_secret_stays_out_of_what_the_executor_is_given`).
- **Not changed:** when the sandbox is turned off during a run, the gates and the reviewer's commands go on on this host, as this doc has it. That is the PE's to decide. A process that a command puts in a session of its own can live on in a kept sandbox until the next step.

### Review verdict — 2026-12-31

- **Verdict:** approved_after_1
- **Bounces:** 1, fixed by the architect
- **Bugs filed:** bug-03-1, bug-03-2, bug-03-3
- **Executor:** none, written by the architect
- **Scope deviations:** none
- **Fixed after the approval:** a phase doc that a step moved comes back also when the step did not finish; a sandbox that is lost in the reply that ends the step is seen; five gaps in the tests.
- **Open:** a phase whose own command always kills its sandbox is tried again as `infra`, and only the cost cap ends it. Phase 07 has the bounds of waiting.
- **Calibration:** for each thing that a step leaves for the next, ask what becomes of it when the step's work is undone.
