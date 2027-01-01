# M55 — Native executor

**Goal:** DaemonEye writes the code itself. The factory's executor becomes a role of DaemonEye, beside the architect and the reviewer, and rexyMCP is no longer needed: not by a factory run, and not to build DaemonEye. The executor works in the run's worktree, has its commands run in a local or a cloud sandbox, is told at once when its code does not compile, is stopped when it is stuck, and goes on where it was after a restart.

**Status:** todo. Behaviour approved by the PE 2026-12-30, after a review of rexyMCP's history. Scoped 2026-12-30 against `9a710bfa` (2.26.1).

**Release:** 2.27.0

**Depends on:** M54 (2.26.1): the ledger and driver, the role loop, `StepTree`, `FollowsWorktree`, the gates, the escalation and the project page.

## Decisions (PE, 2026-12-30)

1. **The native executor replaces rexyMCP.** rexyMCP leaves the factory within this milestone; it does not stay as an option.
2. **It also replaces the `/rexymcp` workflow** that builds DaemonEye.
3. **GLM on the local network stays the main executor model**, and the tuning is for it. Any configured model can be the executor.
4. **The comparison is six phases**, each built once by either executor.
5. **Old rexyMCP settings are refused** at load, with the new setting named.
6. **It is a solution for DaemonEye's factory, not a port.** A feature of rexyMCP comes over only when the factory needs it. A doubtful one is asked about.
7. **What results are captured, and how, is designed anew:** behaviours 21 to 25, approved as written.
8. **The executor needs a sandbox**, and so does an architect's takeover, unless the user allows the host (behaviour 18).
9. **Each acceptance criterion names its check:** a test, a command, or "for the reviewer" (behaviour 8).
10. **The architect is shown the project's own most frequent review findings** before it drafts a phase (behaviour 24). Nothing else of rexyMCP's model profiles comes over.

## Findings at scoping (2026-12-30, against `9a710bfa`)

- **A takeover is nearly an executor already.** `Task::Takeover` writes product code in the worktree, runs its commands through `FollowsWorktree` in a sandbox, gets their changes back, and has its work committed, diff-checked, gated and reviewed. The executor is that step with another model, a longer run and more feedback.
- **The model loop moves out of the sandbox.** rexyMCP edits and runs commands in one process, so the whole of it has to be where the commands are, and it must reach the model from there. A role's model calls come from the daemon. So the executor's commands can run in a cloud sandbox while GLM is reachable only from the local network, and no model key goes into a sandbox.
- **What the role loop lacks for this:**
  - A role step has 200 turns. GLM's runs under rexyMCP took 212 on average, and this project allows 1200.
  - A model call that fails for a network reason after the client's own retries ends the step.
  - A daemon restart runs the step again from its start. For a run of an hour that is too much to lose.
  - It has no stall detection and no feedback after an edit.
- **A model entry has no setting for thinking.** rexyMCP sends GLM `reasoning_effort = medium` with thinking on, and allows 65,536 tokens a reply. A `[models.*]` entry can set only the second. GLM's server takes the level as the usual `reasoning_effort` too, and with none sent it does not think at all, so a role on GLM has never thought so far (measured 2026-12-30). All of the project's 387 scored GLM runs used thinking.
- **What rexyMCP's record says** is in the next section.
- **The repository has no `factory.toml`**, and its `.gitignore` leaves out all of `.daemoneye/`, so one could not be committed. DaemonEye has never been built by its own factory. Phase 12 changes both.

## What rexyMCP's history says

Read for this: its CLAUDE.md, REXYMCP.md and architecture, the goal of each of its 51 milestones, the READMEs of those about the loop, the governor and the context (M10, M12, M18 to M24, M27, M28, M30, M34, M37, M45, M47 to M51), and its issue reports. The accounting milestones (M35 to M46) were read by their goals only. Its Claude memory is not on this machine. Measured: the 387 GLM runs of this project in its store, and the last 250 session logs (4 to 29 December, 57,543 tool calls).

**Where the time went** (250 runs, 261 hours):

| What | Share |
|---|---|
| Waiting for the model, 7.6 seconds a turn | 47% |
| `cargo test`, the whole suite | 27% |
| `cargo test`, chosen tests | 11% |
| Builds, clippy, all else | 15% |

- **One tool call a turn, always.** rexyMCP runs the first call of a reply and drops the others without a word (`agent/mod.rs`, `native_call.is_none()`). GLM does send several: asked for three reads or three edits, it sent all three in 16 of 16 tries, told so or not. DaemonEye's role loop already runs every call of a reply. This is the largest gain on offer.
- **The whole suite ran 3,061 times in 250 runs**, 1,969 of them with no edit by an edit tool since the last time. Those took 44 hours, a sixth of all the time. GLM pipes the output through `tail` or `grep`, then runs it all again to see another part.
- **42% of all calls were a shell search or read** (`grep`, `sed -n`, `cat`).
- **One `patch` in six was refused by rexyMCP's own rule** that a file must be read before an edit and not have changed since: 1,249 of 8,013. Most (799) were "changed on disk since you read it"; its formatter runs after every edit, so it is a likely cause. DaemonEye's `edit_file` needs the old text to be there exactly once, which is guard enough.
- **63 of the 70 hard failures were the read-only stall.** In 27 of them the executor had made ten edits or more; in 18, none.
- **Why reviews failed a phase** (469 reviews, a review can name several): a test the doc asked for is missing 118, a claim that is not true 105, the doc itself was wrong 77, work outside the scope 66, an `unwrap` in production code 23. No stall rule sees any of these.
- **Not needed for GLM:** 7 replies of 57,747 could not be parsed, no run compacted its context, and the output filter saved 0.04% of the input.

**What rexyMCP learned, and what becomes of it here:**

| rexyMCP | Lesson | Here |
|---|---|---|
| All gates before "done" (M19) | It ended "done" with a red gate | **Bring** |
| The task list, checked at the end (M12, M21) | It caught phases left half done, docs above all | **Bring**, with the check on what the doc asks (behaviour 8) |
| A reply cut off at the token limit is told so (M23) | It was read as "done" before | **Bring** |
| An error of a tool says what to do next (M24, M28) | A bare error is repeated until the run dies | **Bring** for the tools the executor has |
| A nudge before an end (M51) | 7 of 8 nudges were heeded | **Bring**, for every stall rule |
| Same file, errors that do not fall (M47) | The first rule killed seven good runs of eight | **Bring** the corrected rule |
| Progress is a change of the tree (M50) | A list of edit tools missed edits by the shell | **Bring**, without the phase doc (#20) |
| Work is not thrown away by `git checkout` or `git stash` (M22, M34) | Small models did it with good work | **Bring**, in another way: the driver keeps the work as it goes (behaviour 12) |
| Results that cannot be reproduced from prose | The model's name, test counts and evidence were made up | **Bring** as a rule: the driver writes all that it can know |
| A fresh start with a brief instead of the old conversation (M27) | A stuck conversation is part of the problem | **Bring** for a phase sent back; a restart of the daemon goes on with the conversation |
| Format and `clippy --fix` after each edit (M9) | The fixer removed imports that only tests used | **Change:** format only, once after a reply |
| Read before edit (M4) | One patch in six refused | **Leave** |
| One call a turn | Two calls of three dropped | **Leave** |
| Forgiving parser, filter of output, context eviction (M3, M10) | Little to do with GLM | **Leave** |
| Six more stall rules: novelty, oscillation, cycles, floods, checkpoints (M34, M37, M51) | Each was tuned again and again; one fired in 70 failures | **Leave** |
| Tiers, calibration, model profiles (M18, M20, M34) | This project uses one model and set none of them | **Leave** |
| Token discount ledger, dashboard (M8, M13 to M17, M35 to M46) | DaemonEye has costs, `top` and the project page | **Leave** |
| `symbols`, `patch_lines`, `find_files`, `move_file` | `symbols` was not called once; the others under 0.5% of calls | **Leave** |
| MCP server, jobs, root check, stop file (M5, M30, M41) | There is no boundary to cross any more | **Leave** |

## Behaviour

### The role

1. **The executor is the agent `factory-executor`**, seeded like the other two, with its prompt in the agent file and its model set there. `[factory.roles] executor` names the agent. Any provider will do.
2. **It starts from the phase doc.** Its brief has the phase doc, the STANDARDS doc, the gate commands, the protected paths and the manifests. After a bounce or an escalation it also has the review or the architect's reason, what the phase changed so far, and its task list.
3. **It has five tools:** `read_file`, `edit_file`, `run_terminal_command`, `update_tasks`, and `run_checks` (behaviour 6). It is told that several calls go into one reply, and each is run. The task list begins as the numbered items of the doc's `## Spec`.
4. **It ends with `submit_work`** (a summary and notes for the reviewer) or `blocked` (what it needs). The driver writes the phase doc's Update Log and commits. The executor commits nothing and writes no status.
5. **Its limits are the driver's.** A protected path or a manifest parks the run, as today. The executor never judges its own work: the driver's gates and the reviewer do.

### Feedback while it works

6. **`run_checks` runs the repository's gates for it**, all or some, with a test filter when wanted. The full output is kept in a file that it can search with a command, and the result shows the failures and the end. Asked again with nothing changed, it gives the result it has and says so. This is for the 44 hours above.
7. **After a reply that edited files,** the format fix runs, then the check command, once for all its edits. Errors go back with the results of that reply. Both are in `factory.toml` (`[gates] fix`, `[gates] check`) with a preset for each toolchain; Rust has `cargo fmt --all` and `cargo check --all-targets`. An empty value turns one off.
8. **`submit_work` is checked before the step ends:**
   - all gates pass (a result for the same tree counts);
   - every task is done;
   - every acceptance criterion holds. The architect writes each with its check: a named test, a command, or "for the reviewer". The driver looks that the test exists and passed, and runs the command. The rest it lists for the reviewer as not checked.

   A phase doc with a criterion that names no check goes back to the architect when it submits the draft. In a doc from before this rule such a criterion counts as "for the reviewer".

   What fails goes back, and the step goes on. The driver still runs its own gates on the commit afterwards, in a fresh checkout. This is for the two most frequent review findings.

### When it is stuck

9. **Progress is a change of the product's files**, however it was made. The phase doc and the task list do not count. A check that ran is neither progress nor a stall (#21).
10. **Four rules. Each first sends one message that says what is wrong, and ends the step only when that does not help:**
    - the same call with the same result;
    - many replies with no change of a product file;
    - the same file edited again and again while its errors do not fall;
    - replies with nothing in them, or cut off.

    An ended step goes to the architect with the work so far, the last errors and what was tried.
11. **Few settings.** `[factory.executor]` has `max_turns` (1200), `stall_replies` and `allow_host` (false). The other limits are constants, tested against the recorded sessions.

### Long runs

12. **The work is safe as it goes.** The driver keeps a snapshot of the worktree in the step's own git directory whenever the check passes, so nothing the executor does to its tree loses good work.
13. **A step goes on after a restart.** The conversation is written to the step's directory as it grows. The executor goes on from the last whole reply, on the worktree as it is. A command that was cut off is told as such.
14. **A network failure is waited out** for a bounded time before the run parks as `infra`.
15. **Stop works in the middle of a step.** What the executor did is kept on the branch as `wip`.
16. **The cost cap holds within the step**, as for the other roles.

### Where it runs

17. **Model calls and file edits are on the host**, in the run's worktree. **Commands run in a sandbox** of the run, local first, then cloud, by the limits of `[factory.sandboxes]`. It is kept between phases and gives way to a step that waits, as today.
18. **Without a sandbox there is no executor, unless the user allows it.** With `[sandbox]` off, a start is refused with a message that names both ways out: turn the sandbox on, or set `[factory.executor] allow_host = true`. The same rule holds for a takeover. If the sandbox is turned off during a run, the next such step parks as `blocker`. With `allow_host` the commands run on the host as the user, and the start says so. The reason: on 8 November an executor's loop of `kill` ended the PE's session, and in M54 one stopped the real daemon. There is no list of refused commands, since a command can get past one.

### What a person sees

19. **The project page and `top` show the executor at work:** its turn, its current task, the last command, when the code last changed, and its cost.
20. **`daemoneye factory log <project>`** shows a step's conversation, masked, and follows a running one.

### Results

rexyMCP kept a long record for each run in a store of its own, and a second one for each review, written by a command that the architect had to remember. Its failure classes were free text and drifted (`stall`, `oscillation_stall`, `no_progress_stall`; `spec_gap`, `spec_miss`, `spec_bug`). Here the ledger is the only store, the driver writes it, and a field is kept only when it answers one of four questions:

21. **What is kept, by question:**

    | Question | Kept |
    |---|---|
    | Is this model with these settings good enough? | model, thinking settings; for each phase: gates green at the first commit, approved at the first review, times sent back, taken over by the architect |
    | Why did a phase fail? | how the step ended and by which rule; which gate failed; the reviewer's findings, each with a kind |
    | Where do the time and the money go? | time in the model, in checks and in commands; turns, calls, tokens, cost |
    | How big was it? | files and lines changed, the doc's size tag |

22. **A finding has a kind from a fixed list,** which the reviewer's result tool enforces: a missing test, a claim that is not true, outside the scope, a bug, quality, and **the doc was wrong**. The last counts against the architect, not the executor.
23. **A person's word counts too:** a rejected milestone and its note are kept with the phases they were about.
24. **`daemoneye factory results`** reads the ledgers and shows this for a project, a model or a run, always with the number of phases behind each figure. The architect's brief gets the kinds of finding that came up most in this project, so that the next doc avoids them.
25. **The ledger is kept for good, the conversations are not:** a finished run's go after 30 days. rexyMCP's logs of this project are 1.3 GB.

### DaemonEye built by its own factory

26. **This repository gets a `factory.toml`**, with its gates and its protected paths. The gates run the plain tests; the live contracts stay on demand.
27. **The workflow docs name the factory.** `REXYMCP.md` becomes `docs/dev/FACTORY.md`, and WORKFLOW.md loses what is only true of rexyMCP. These are contract docs, so the PE approves the text before it is committed.
28. **The person's part stays:** the scope, the parks, the milestone's end, the merge and the push.

## Phases

| # | Phase | Status |
|---|---|---|
| 01 | [model settings](phase-01-model-settings.md): `reasoning_effort` on a model entry, thinking on and off in one key, sent as each provider wants it; a reply cut off at the token limit is known as such | done |
| 02 | [the role](phase-02-role.md): `Task::Execute`, the agent, the prompt, the brief, the task list, `submit_work` | done |
| 03 | [the step](phase-03-step.md): the native dispatch behind a setting that is off, with the commit, the diff check and the outcome of today's dispatch; commands in a local or cloud sandbox; the rule for the host, for a takeover too | done |
| 04 | [checks while it works](phase-04-checks.md): `run_checks`, the format fix and the check after an edit | done |
| 05 | [done means that it holds](phase-05-done.md): the checks at `submit_work`: gates, tasks, acceptance criteria; the architect's prompt and the check of its draft | done |
| 06 | [when it is stuck](phase-06-stuck.md): the four stall rules, with a replay of recorded sessions that shows which runs they would have ended | done |
| 07 | [long runs](phase-07-long-runs.md): a state to go back to, going on after a restart, waiting out the network, stop | done |
| 08 | [results](phase-08-results.md): the ledger's fields, the kinds of finding, `factory results`, the brief's hints | done |
| 09 | [what a person sees](phase-09-what-a-person-sees.md): the page, `top`, `factory log` | done |
| 10 | [the comparison](phase-10-comparison.md) (below), and tuning by what it shows | done |
| 11 | [the switch](phase-11-the-switch.md): the native executor is the only one; rexyMCP's code, config and docs go | done |
| 12 | [built by the factory](phase-12-built-by-the-factory.md): DaemonEye's own `factory.toml` and workflow docs, and one real phase of DaemonEye built by the factory | in-progress |
| 13 | live close | todo |

Until phase 12 the milestone is built as M54 was: the `/rexymcp` workflow, with a skeleton committed before a dispatch and the wiring written by the architect.

## The comparison (phase 10)

- **What:** six phases that this project has already built, of different kinds and sizes, each from its own starting commit and with its own doc. Each runs once through rexyMCP and once through the native executor, on the same GLM settings.
- **Measured:** green gates, the reviewer's verdict on the first commit, turns, time by the split above, and how a failed run failed. The native executor is expected to be faster; that is reported, not required.
- **To pass:** the native executor has green gates in at least as many of the six as rexyMCP, and at least as many first-try approvals. Six is few, so a difference of one is a reason to look at the runs, not proof.
- **It costs** about 11 hours of GLM at the recorded mean of 53 minutes a run, and twelve reviews by the paid reviewer.
- **If it fails,** the cause is fixed and the comparison is run again. rexyMCP is not removed before it passes.

## Exit criteria

- A factory run takes a small milestone from its goal to the boundary park with `rexymcp` not installed, with the sandbox on, with it off and `allow_host` set, and with the executor's commands in the cloud and GLM on the local network.
- The comparison has passed.
- A daemon restart in the middle of an executor step goes on with it, and repeats no finished reply.
- With the sandbox off and `allow_host` not set, a start is refused, and no command of an executor or a takeover runs on the host.
- A stuck executor is ended by a stall rule and reaches the architect; a long check does not count as a stall, and an edit by a command counts as progress.
- A reply with several calls has each of them run.
- `submit_work` with a red gate, an open task or a named test that does not exist goes back to the executor; a draft with a criterion that names no check goes back to the architect.
- `factory results` answers its four questions for the runs of the comparison.
- A dependency that the executor adds parks the run.
- With the sandbox on, no model key and no file of the user's is in the sandbox.
- One phase of DaemonEye, not made up for the test, is built by the factory and approved.
- No production code, setting, seed or user doc needs rexyMCP. History stays as it is.
- All four gates are green, here and in CI.

## Notes

- **Out of scope:** the Claude Code and Codex runners, several executors on one repository at once, repair of malformed tool calls, and DaemonEye as an MCP server, which comes after this milestone.
- **For users who run the factory with the sandbox off:** their next start is refused until they choose. The changelog and `docs/` say so, and `doctor`'s factory row warns.
- **Watch:** `an_old_copy_does_not_come_back_over_a_newer_one` failed once in CI (run 52864539809) for a reason not yet found. It tests `FollowsWorktree`, which the executor will use for every command. It was not reproduced in 1,130 runs, so phase 03 made it say what it finds; read that at its next failure.
