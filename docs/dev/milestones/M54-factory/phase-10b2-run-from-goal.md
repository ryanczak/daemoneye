# Phase 10b2: A run from a goal

**Milestone:** M54 Factory foundations
**Status:** done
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
- [x] bug-10b2-1 and 2: `grep -rhoE 'fn (a_start_without_a_milestone_or_a_goal_is_refused|another_projects_runs_leave_the_number_free|the_command_to_read_the_scope_works_in_a_directory_with_a_space|a_control_character_does_not_hide_a_secret_in_a_goal)\b' src tests | sort -u | wc -l` prints 4 (0 at the bounce), and all four pass.
- [x] The Update Log pastes the red runs that the bug files ask for.
- [x] The four gates pass again after the fixes.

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

### Review verdict — 2026-12-29

- **Verdict:** bounced
- **Bugs:** bug-10b2-1 (major), bug-10b2-2 (minor)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `f4d019be`, each run once (lib `5647 passed; 0 failed; 12 ignored`, every other binary ok, in one `--no-fail-fast` run). No test wrote to the real `~/.daemoneye` outside `var/`, there is no `var/factory` in it, and its `config.toml` is unchanged.
- **Mutations, in a scratch worktree, each alone:** 10 that the log does not list. Four made a named test fail: the checkout's numbers free, a blocked plan's reject going to a draft, a README that is a link, the person's note not masked. Six did not: three are bug-10b2-2, three are note 1.
- **End to end, the built binary with a temporary home and a provider double:**
  - A goal with quotes, `$( )`, a line break and a key starts a run, with the key masked in the ledger. One of symbols only gives `M3-goal`.
  - The question names the changes beside the README and the rule they broke. Its command works in a directory with a space.
  - After a reject the branch has one plan, the second one.
  - The daemon was killed and the ledger cut back to the scope step's intent, once with the step's result kept and once without it. The run came back to the same question with one plan on the branch, and in the second case the brief still had the person's note. A daemon killed during the step's model call came back the same way.
  - A reject after the approval drafts the phase again.
  - `new --goal` without a daemon or with a goal that is too long leaves the project and says why no run started. `add --goal` starts a run, and a second one is refused as unfinished.
- **Read and found right:** the state machine for a reject of an infra, quota or budget park before, during and after the plan; the undo, which the scope shares with the drafts; an old ledger, whose missing goal reads as none.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. No test holds that `edit_file` stays in the docs during the scope step, that a goal is checked before the models are tried, or that the overview calls the step `scope`. The code is right in all three.
  2. A control character in a goal is taken out and not replaced, so a tab joins the words beside it: `a<TAB>tab` is kept as `atab`, in the brief and in the milestone's name.
  3. A README with only a line break in it is taken as a plan.
  4. `--goal "- a list"` is refused as an unknown argument, and the tip that comes with it does not help. `--goal="- a list"` works.
  5. When the architect asks something with `blocked`, the person can answer only with a reject and its note, and the next brief then says that they rejected the last plan and that it is undone, though there was none. An approval drops its note. The drafts do the same.
  6. In the chat, `--goal "a" and "b"` loses its first and last quote, and a milestone beside `--goal` is refused as a milestone without a README.
- **Calibration:** none

### Update — 2026-12-30 (bug-10b2-1 and 2 fixed by the architect; ready for review)

Commits: `b43421c7` (the fix and the tests), `f78ad21b` (one test made stricter).

- **A start with neither is refused** by the daemon, with `--goal` in the message, and by the command line before it asks the daemon. The repository itself is no milestone however it is called: `.` and `./` had the same effect as the empty word.
- **The three rules have tests.** The role runner's fixture now lives in a directory with a space, so the test runs the command from the question with `sh`. Two older tests put that path in a shell command without quotes, and now quote it.
- **From the notes:** `edit_file` in the scope step and the goal's check before the models have tests (part of 1); a tab becomes a space (2); the note's heading says that the step was sent back and what it wrote is undone, which holds after a `blocked` too (5, for the scope step). The others stand.

**Gates** at `b43421c7`: format, build and clippy clean; `cargo test --no-fail-fast` exit 0; library `test result: ok. 5652 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 577.66s`. `f78ad21b` changes two lines of one test, which passes; format and clippy are clean there too. `daemoneye factory start shop ''` prints `Error: name a milestone, or say what you want with --goal "<text>"`.

**Red runs.** Bug 1's test with both checks of the daemon taken out, as before the fix:

```
thread 'daemon::server::factory::tests::a_start_without_a_milestone_or_a_goal_is_refused' (1856160) panicked at src/daemon/server/factory_tests.rs:273:13:
"" is no milestone: FactoryStarted { run: "r20261230-023619-3e94", queued: false }
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5663 filtered out; finished in 0.42s
```

Each check alone, and the three changes of bug 2 (lines cut at 240 characters; the last was green until `f78ad21b`, since the first half of the key was long enough to be masked by itself):

```
a start with neither is taken:
thread 'daemon::server::factory::tests::a_start_without_a_milestone_or_a_goal_is_refused' (1770674) panicked at src/daemon/server/factory_tests.rs:275:9:
the repository itself is no milestone: name one in it
test result: FAILED. 7 passed; 1 failed; 0 ignored; 0 measured; 5656 filtered out; finished in 1.27s

the repository is a milestone:
thread 'daemon::server::factory::tests::a_start_without_a_milestone_or_a_goal_is_refused' (1771113) panicked at src/daemon/server/factory_tests.rs:273:13:
"." is no milestone: FactoryStarted { run: "r20261230-021952-59ba", queued: false }
test result: FAILED. 7 passed; 1 failed; 0 ignored; 0 measured; 5656 filtered out; finished in 1.62s

every repository's runs count:
thread 'daemon::factory::tests::another_projects_runs_leave_the_number_free' (1771558) panicked at src/daemon/factory/mod_tests.rs:722:5:
assertion `left == right` failed
  left: "docs/dev/milestones/M9-a-page"
test result: FAILED. 17 passed; 1 failed; 0 ignored; 0 measured; 5646 filtered out; finished in 1.70s

the path in the command is not quoted:
thread 'daemon::factory::role_runner::tests::the_command_to_read_the_scope_works_in_a_directory_with_a_space' (1772298) panicked at src/daemon/factory/role_runner_tests.rs:1430:5:
Output { status: ExitStatus(unix_wait_status(32768)), stdout: "", stderr: "fatal: cannot change to '/tmp/.tmpujatdU/a': No such file or directory\n" }
test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 5662 filtered out; finished in 1.03s

masked before the control characters go:
thread 'factory::scope::tests::a_control_character_does_not_hide_a_secret_in_a_goal' (1855800) panicked at src/factory/scope_tests.rs:96:5:
use sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789
test result: FAILED. 4 passed; 1 failed; 0 ignored; 0 measured; 5659 filtered out; finished in 0.12s
```

### Review verdict — 2026-12-29 (second round)

- **Verdict:** escalated
- **Bounces:** 1 (bug-10b2-1 major, -2 minor). The architect wrote the phase and fixed the bugs in `b43421c7` and `f78ad21b`. This second review filed none.
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `bb4e6c5a`, each run once (lib `5652 passed; 0 failed; 12 ignored`, every other binary ok, in one `--no-fail-fast` run). No test wrote to the real `~/.daemoneye` outside `var/`, there is no `var/factory` in it, and its `config.toml` is unchanged.
- **End to end, the built binary with a temporary home and a provider double:** in a repository with a committed `README.md` at its top, a start with `''`, `' '`, `.`, `./`, `././`, `.//`, `docs/..` or the repository's own path is refused. After all of them the provider had no call, and there was no run and no branch. `M0` and `./docs/dev/milestones/M0-old/` still start. The scenarios of the first review were run again and end the same way, with a tab in the goal now a space and the brief's note in its new words.
- **Mutations, in a scratch worktree, each alone:** 12 on the new code. Nine make a test fail: both daemon checks gone, the repository compared before its path is tidied, every repository's runs counted, the path not quoted, a goal masked only before the control characters go, a tab dropped, the scope step editing anywhere, a goal checked after the models, the command line not checking an empty word. Two do not: note 1. One proves nothing: it masked a goal before the control characters go and again after, which is no change in what is kept.
- **A correction to bug-10b2-2:** the first review's change 3 was that same double masking, so its green run proved nothing. The rule did have no test, since the goal's secret had no control character in it, and the new test holds it.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. No test holds the new words of the note in the scope's brief, or that the command line takes a blank word as empty (without that the daemon refuses it as a milestone without a README).
  2. Notes 3, 4 and 6 of the first review stand, and so does the step word `scope` of note 1. Of note 5, an approval still drops its note, and the drafts' brief still says that a proposal was rejected.
- **Calibration:** none
