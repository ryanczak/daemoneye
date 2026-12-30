# Phase 10b2: A run from a goal

**Milestone:** M54 Factory foundations
**Status:** review
**Depends on:** phase-10b1
**Estimated diff:** ~900 lines, half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

A person says what they want, the architect plans a milestone from it, and the person approves its scope before any work starts (README behaviour 1).

## Behaviour

1. **`daemoneye factory start <project> --goal "<text>"`** starts a run with no milestone named. `/factory start <project> --goal <text>` does the same in the chat. `factory new` and `factory add` take `--goal` too, and start the run once the project is set up. A start needs a milestone or a goal, and refuses both.
2. **The run has a milestone of its own,** `<docs root>/milestones/M<n>-<the goal's first words>`. The number is the one after the highest in the checkout and in the project's earlier runs, whose milestones can be on a branch still.
3. **The goal is kept in the run's ledger,** masked, with no control character but the line break. An empty one is refused, and so is one of more than 4000 characters. A ledger from before this phase still loads.
4. **The first step is `scope`.** The architect gets the goal and the place, writes only the milestone's README, and ends with `submit_milestone`: `written` or `blocked`. A README that is not in the step's commit, or is empty, is no plan, and the step's work is undone.
5. **The run then waits at the boundary gate.** The question names the README and the `git show` command that prints it, and says what else the step changed and which rule for its files it broke. The status shows the first lines of a question and not only the first.
6. **Approve** goes on to the draft of phase 1. **Reject** undoes the plan and plans again, with the person's note and the architect's earlier messages. **Stop** ends the run. After the approval a reject is about the phase, as before.
7. **A limit reached around the plan** changes nothing in this order.

## Scope

`src/factory/scope.rs` (new), the state machine, ledger and role code in `src/factory/`, `src/daemon/factory/{mod,role_runner}.rs`, `src/daemon/server/factory.rs`, `src/ipc.rs`, the commands in `src/cli/commands/`, `src/ai/tools/dynamic.rs`, `assets/agents/factory-architect/config.toml`.

## Spec

1. **Step** — the `scope` step: its brief, its result, its place in the state machine.
2. **Start** — a run's aim is a milestone or a goal.
3. **Commands** — `--goal` on the command line and in the chat.
4. **Evidence** — gates, mutations, end to end.

## Acceptance criteria

- [x] The four gates pass.
- [x] Each behaviour above has a test that fails without it.
- [x] End to end with the built binary, a temporary home and a provider double: a new project with a goal, the question, a reject with a note, an approval, and the draft of phase 1 that has the approved README.

## Out of scope

- Asking for a goal, or starting from one, through the chat agent's tools (10c).
- The architecture doc of a new project.
- More than one milestone from one goal: the architect plans the first and names the rest.

## Update Log

### Update — 2026-12-30 (implemented by the architect; ready for review)

Commits: `fbedabe4`, `c4fd2603`.

- **The driver picks the milestone's directory,** not the model, so the run's record has it from the start and every later step reads the same place.
- **The end-to-end run found a bug that the unit tests did not:** `submit_milestone` was not in `RESULT_TOOL_NAMES`, so a call from a real provider was dropped and the step ran out of turns. The test beside that list named the tasks by hand. `every_tasks_result_tool_is_dispatched` now takes them from a match that does not compile when a task is missing.

**Gates** at `c4fd2603`: format, build and clippy clean; `cargo test --no-fail-fast` exit 0; library `test result: ok. 5647 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 570.74s`. The one change after that is a comment's line break.

**Mutations** (each alone, then undone; lines cut at 240 characters):

```
a goal starts with a phase draft:
thread 'factory::state::tests::a_cap_reached_around_the_plan_keeps_the_way' (1088014) panicked at src/factory/state_tests.rs:100:13:
assertion `left == right` failed: step id
  left: "p01-draft-1"
test result: FAILED. 32 passed; 2 failed; 0 ignored; 0 measured; 5625 filtered out; finished in 0.00s

a rejected scope drafts a phase:
thread 'factory::state::tests::a_rejected_scope_is_undone_and_planned_again' (1088372) panicked at src/factory/state_tests.rs:1719:5:
assertion `left == right` failed
  left: "p01-draft-1"
test result: FAILED. 33 passed; 1 failed; 0 ignored; 0 measured; 5625 filtered out; finished in 0.00s

an approved scope is planned again:
thread 'factory::state::tests::a_cap_reached_around_the_plan_keeps_the_way' (1088715) panicked at src/factory/state_tests.rs:100:13:
assertion `left == right` failed: step id
  left: "p01-scope-2"
test result: FAILED. 33 passed; 1 failed; 0 ignored; 0 measured; 5625 filtered out; finished in 0.00s

the scope is no step of the architect:
thread 'factory::state::tests::a_goal_is_planned_and_approved_before_the_first_draft' (1089076) panicked at src/factory/state_tests.rs:1699:5:
assertion `left == right` failed
  left: []
test result: FAILED. 33 passed; 1 failed; 0 ignored; 0 measured; 5625 filtered out; finished in 0.00s

nobody approves the scope:
thread 'daemon::factory::role_runner::tests::a_goal_becomes_a_milestone_that_a_person_approves' (1089429) panicked at src/daemon/factory/role_runner_tests.rs:1363:9:
expected a proposal, got Scoped
test result: FAILED. 94 passed; 1 failed; 2 ignored; 0 measured; 5562 filtered out; finished in 135.93s

an empty README is a plan:
thread 'daemon::factory::role_runner::tests::a_plan_that_is_not_written_is_no_plan' (1126803) panicked at src/daemon/factory/role_runner_tests.rs:348:18:
expected a blocker, got Proposed { gate: Boundary, detail: "approve the scope in docs/dev/milestones/M2-a-login-page/README.md\nread it: git -C /tmp/.tmp3K90Q2/person/app show factory/r20260102-030405-ab12:docs/dev/milestones/M2-a-login-pag
test result: FAILED. 94 passed; 1 failed; 2 ignored; 0 measured; 5562 filtered out; finished in 136.11s

other changes are not named:
thread 'daemon::factory::role_runner::tests::a_goal_becomes_a_milestone_that_a_person_approves' (1164258) panicked at src/daemon/factory/role_runner_tests.rs:1393:5:
approve the scope in docs/dev/milestones/M2-a-login-page/README.md
read it: git -C /tmp/.tmpaNX82u/person/app show factory/r20260102-030405-ab12:docs/dev/milestones/M2-a-login-page/README.md
test result: FAILED. 94 passed; 1 failed; 2 ignored; 0 measured; 5562 filtered out; finished in 136.68s

leaving the docs is not named:
thread 'daemon::factory::role_runner::tests::a_goal_becomes_a_milestone_that_a_person_approves' (1201859) panicked at src/daemon/factory/role_runner_tests.rs:1394:5:
approve the scope in docs/dev/milestones/M2-a-login-page/README.md
read it: git -C /tmp/.tmpxCsbAw/person/app show factory/r20260102-030405-ab12:docs/dev/milestones/M2-a-login-page/README.md
test result: FAILED. 94 passed; 1 failed; 2 ignored; 0 measured; 5562 filtered out; finished in 136.71s

the numbers of other runs are free:
thread 'daemon::factory::tests::a_run_from_a_goal_has_a_milestone_of_its_own' (1239460) panicked at src/daemon/factory/mod_tests.rs:696:5:
assertion `left == right` failed
  left: "docs/dev/milestones/M4-more"
test result: FAILED. 16 passed; 1 failed; 0 ignored; 0 measured; 5642 filtered out; finished in 1.61s

a goal beside a milestone is passed over:
thread 'daemon::server::factory::tests::a_start_takes_a_milestone_or_a_goal' (1240168) panicked at src/daemon/server/factory_tests.rs:239:9:
both at once
test result: FAILED. 6 passed; 1 failed; 0 ignored; 0 measured; 5652 filtered out; finished in 1.25s

the goal is not masked:
thread 'factory::scope::tests::a_goal_is_kept_masked_and_bounded' (1240596) panicked at src/factory/scope_tests.rs:15:5:
use the key sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789
test result: FAILED. 3 passed; 1 failed; 0 ignored; 0 measured; 5655 filtered out; finished in 0.00s

the tool is not dispatched:
thread 'factory::roles::tests::every_tasks_result_tool_is_dispatched' (1240920) panicked at src/factory/roles_tests.rs:404:5:
assertion `left == right` failed
  left: ["submit_escalation", "submit_milestone", "submit_phase_doc", "submit_review", "submit_takeover"]
test result: FAILED. 13 passed; 1 failed; 0 ignored; 0 measured; 5645 filtered out; finished in 0.00s
```

**(end-to-end verification)** The built binary, a daemon in a temporary home and a provider double on loopback that plays the architect; cut to the lines that matter, with the home as `$HOME`:

```
$ daemoneye factory new shop --yes --goal 'a page that says "hello"'
The project shop is ready
started r20261230-010452-9533
$ daemoneye factory status shop
shop  r20261230-010452-9533  parked  docs/dev/milestones/M1-a-page-that-says-hello  phase 1  $0.00  assists 0
  park park-1 (boundary): approve the scope in docs/dev/milestones/M1-a-page-that-says-hello/README.md
    read it: git -C $HOME/shop show factory/r20261230-010452-9533:docs/dev/milestones/M1-a-page-that-says-hello/README.md
  answer: daemoneye factory answer shop approve|reject|stop [--note <text>]
$ git -C $HOME/shop show factory/r20261230-010452-9533:docs/dev/milestones/M1-a-page-that-says-hello/README.md
# M1: a page

plan: first try
$ daemoneye factory start shop --goal more
factory start refused: $HOME/shop already has an unfinished run: r20261230-010452-9533
$ daemoneye factory answer shop reject --note smaller
(the same git show)
plan: smaller
$ daemoneye factory answer shop approve
$ daemoneye factory status shop
  park park-3 (blocker): README in the brief: True, earlier messages: 10
(the branch's log)
docs: plan the milestone
chore: set up the DaemonEye factory
$ daemoneye factory answer shop stop
$ daemoneye factory start shop --goal 'more pages'
  shop  M2-more-pages  phase 1  boundary 0s  $0.00
$ daemoneye factory start shop
Error: name a milestone, or say what you want with --goal "<text>"
```

The last question but one comes from the double: its phase 1 draft says that the approved README is in the brief.

**Known limits:** a goal is checked at the start, so `new --goal` with one that is too long makes the project and then says so; a goal with no Latin letter or digit gives a milestone called `goal`; a second run works from the newest commit of the checked-out branch, so it does not have the first one's milestone until that is merged; an agent file seeded before this phase keeps its old prompt, and gets the planning text from the step's brief only.
