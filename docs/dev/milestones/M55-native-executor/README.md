# M55 — Native executor

**Goal:** DaemonEye writes the code itself. The factory's executor becomes a role of DaemonEye, beside the architect and the reviewer, and rexyMCP is no longer needed: not by a factory run, and not to build DaemonEye. The executor works in the run's worktree, has its commands run in a local or a cloud sandbox, is told at once when its code does not compile, is stopped when it is stuck, and goes on where it was after a restart.

**Status:** draft 2026-12-30, for the PE's review. Nothing is built before the behaviour below is approved.

**Release:** 2.27.0

**Depends on:** M54 (2.26.1): the ledger and driver, the role loop, `StepTree`, `FollowsWorktree`, the gates, the escalation and the project page.

## Decisions (PE, 2026-12-30)

1. **The native executor replaces rexyMCP.** rexyMCP leaves the factory within this milestone; it does not stay as an option.
2. **It also replaces the `/rexymcp` workflow** that builds DaemonEye.
3. **GLM on the local network stays the main executor model**, and the tuning is for it. Any configured model can be the executor.

## Findings at scoping (2026-12-30, against `9a710bfa`)

- **A takeover is nearly an executor already.** `Task::Takeover` writes product code in the worktree, runs its commands through `FollowsWorktree` in a sandbox, gets their changes back, and has its work committed, diff-checked, gated and reviewed. The executor is that step with another model, a longer run and more feedback.
- **The model loop moves out of the sandbox.** rexyMCP edits and runs commands in one process, so the whole of it has to be where the commands are, and it must reach the model from there. A role's model calls come from the daemon. So the executor's commands can run in a cloud sandbox while GLM is reachable only from the local network, and no model key goes into a sandbox.
- **What the role loop lacks for this:**
  - A role step has 200 turns. GLM's runs under rexyMCP took 212 on average, and this project allows 1200.
  - A model call that fails for a network reason after the client's own retries ends the step.
  - A daemon restart runs the step again from its start. For a run of an hour that is too much to lose.
  - It has no stall detection and no feedback after an edit.
- **A model entry has no setting for thinking.** rexyMCP sends GLM `reasoning_effort = medium` with thinking on, and allows 65,536 tokens a reply. A `[models.*]` entry can set only the second. All of the project's 387 scored GLM runs used thinking.
- **What rexyMCP's record says** (`rexymcp scorecard`, 387 GLM runs): 73% ended with green gates; 30% were approved at the first try; 53 minutes and 212 turns on average; no reply that could not be parsed, no repaired call, and a mean peak of 11% of the context.
- **Known faults of its stall rules**, not to be copied: the project's own gate runs count as "no progress" (rexyMCP #21), and a write to the phase doc counts as progress (#20). An edit made by a shell command does not count at all, and ten or more new debug tests in a row do.
- **The repository has no `factory.toml`**, and its `.gitignore` leaves out all of `.daemoneye/`, so one could not be committed. DaemonEye has never been built by its own factory. Phase 11 changes both.

## Behaviour (proposed)

### The role

1. **The executor is the agent `factory-executor`**, seeded like the other two, with its prompt in the agent file and its model set there. `[factory.roles] executor` names the agent. Any provider will do.
2. **It starts from the phase doc.** Its brief has the phase doc, the STANDARDS doc, the gate commands, the protected paths and the manifests. After a bounce or an escalation it also has the review or the architect's reason, what the phase changed so far, and its task list.
3. **It has the tools of a takeover** (`read_file`, `edit_file`, `run_terminal_command`), plus `search_files` and `update_tasks`. The task list begins as the numbered items of the doc's `## Spec`.
4. **It ends with `submit_work`** (a summary and notes for the reviewer) or `blocked` (what it needs). The driver writes the phase doc's Update Log and commits. The executor commits nothing and writes no status.
5. **Its limits are the driver's.** A protected path or a manifest parks the run, as today. The executor never judges its own work: the driver's gates and the reviewer do.

### Feedback while it works

6. **After a reply that edited files,** the format fix runs, then the check command. Errors in what it changed go back with the results of that reply. Both commands are in `factory.toml` (`[gates] fix`, `[gates] check`) with a preset for each toolchain; Rust has `cargo fmt --all` and `cargo check --all-targets`. An empty value turns one off. Nothing rewrites code beyond formatting: rexyMCP's `clippy --fix` removed imports that only tests used.
7. **`submit_work` runs all gates first.** When one fails, its output goes back and the step goes on. The driver still runs its own gates on the commit afterwards, in a fresh checkout.

### When it is stuck

8. **Progress is a change of the code**, however it was made: the driver compares the worktree's product files after each reply. The phase doc and the task list do not count. A gate run is neither progress nor a stall.
9. **A stall gets one message that says what is wrong, then ends the step** as a failed dispatch, which goes to the architect. The stalls:
   - the same call with the same result, again and again, or a few calls in turn;
   - many replies without a change of the code;
   - the same gate or check failure after repeated edits;
   - replies with nothing in them.
10. **The limits are in `[factory.executor]`:** `max_turns` (1200) and the stall limits, which start from this project's `rexymcp.toml`.

### Long runs

11. **A step goes on after a restart.** The conversation is written to the step's directory as it grows. After a restart the executor goes on from the last whole reply, on the worktree as it is. A command that was cut off is told as such, and is not run again by itself.
12. **A network failure is waited out** for a bounded time before the run parks as `infra`.
13. **Stop works in the middle of a step**: a stopped run ends its model call and its command. What the executor did is kept on the branch as `wip`.
14. **The cost cap holds within the step**, as for the other roles.

### Where it runs

15. **Model calls and file edits are on the host**, in the run's worktree. **Commands:** with the sandbox off, in the worktree with a throwaway `HOME`; with it on, in a sandbox of the run, local first, then cloud, by the limits of `[factory.sandboxes]`. The executor keeps its sandbox between phases and gives way to a step that waits, as today.

### What a person sees

16. **The project page and `top` show the executor at work:** its turn, its current task, the last command, when the code last changed, and its cost.
17. **`daemoneye factory log <project>`** shows a step's conversation, masked, and follows a running one.
18. **`daemoneye factory models`** shows, for each executor model, the phases, how many had green gates, how many were approved at the first try, and the mean turns, time and cost. It reads the ledgers.

### DaemonEye built by its own factory

19. **This repository gets a `factory.toml`**, with its gates and its protected paths. The gates run the plain tests; the live contracts stay on demand.
20. **The workflow docs name the factory.** `REXYMCP.md` becomes `docs/dev/FACTORY.md`, and WORKFLOW.md loses what is only true of rexyMCP. These are contract docs, so the PE approves the text before it is committed.
21. **The person's part stays:** the scope, the parks, the milestone's end, the merge and the push.

## Phases (proposed)

| # | Phase | Status |
|---|---|---|
| 01 | model settings: thinking and reasoning effort on a model entry, sent as each provider wants them; a tool-calling probe of GLM with them | todo |
| 02 | the role: `Task::Execute`, the agent, the prompt, the brief, `submit_work`, the task list, `search_files` | todo |
| 03 | the step: the native dispatch on the host, behind a setting that is off, with the commit, the diff check and the outcome of today's dispatch | todo |
| 04 | feedback: the format fix and the check after an edit, the gates at `submit_work` | todo |
| 05 | stalls: the rules, and a replay of recorded rexyMCP sessions that shows which runs they would have ended | todo |
| 06 | long runs: going on after a restart, waiting out the network, stop | todo |
| 07 | sandboxes: commands in a local or a cloud sandbox of the run | todo |
| 08 | what a person sees: the page, `top`, `factory log`, `factory models` | todo |
| 09 | the comparison (below), and tuning by what it shows | todo |
| 10 | the switch: the native executor is the only one; rexyMCP's code, config and docs go | todo |
| 11 | DaemonEye's own `factory.toml` and workflow docs, and one real phase of DaemonEye built by the factory | todo |
| 12 | live close | todo |

Until phase 11 the milestone is built as M54 was: the `/rexymcp` workflow, with a skeleton committed before a dispatch and the wiring written by the architect.

## The comparison (phase 09)

- **What:** six phases that this project has already built, of different kinds and sizes, each from its own starting commit and with its own doc. Each runs once through rexyMCP and once through the native executor, on the same GLM settings.
- **Measured:** green gates, the reviewer's verdict on the first commit, turns, time, and how a failed run failed.
- **To pass:** the native executor has green gates in at least as many of the six as rexyMCP, and at least as many first-try approvals. Six is few, so a difference of one is a reason to look at the runs, not proof.
- **It costs** about 11 hours of GLM at the recorded mean of 53 minutes a run, and twelve reviews by the paid reviewer.
- **If it fails,** the cause is fixed and the comparison is run again. rexyMCP is not removed before it passes.

## Exit criteria

- A factory run takes a small milestone from its goal to the boundary park with `rexymcp` not installed, with the sandbox off, with it on, and with the executor's commands in the cloud and GLM on the local network.
- The comparison has passed.
- A daemon restart in the middle of an executor step goes on with it, and repeats no finished reply.
- A stuck executor is ended by a stall rule and reaches the architect; a long gate run and a command's edit do not count as a stall.
- A dependency that the executor adds parks the run.
- With the sandbox on, no model key and no file of the user's is in the sandbox.
- One phase of DaemonEye, not made up for the test, is built by the factory and approved.
- No production code, setting, seed or user doc needs rexyMCP. History stays as it is.
- All four gates are green, here and in CI.

## Open for the PE

1. **The comparison's size.** Six phases, as above, is proposed. Three would take half as long and say less.
2. **Old settings.** `[factory.roles] executor_model` and `[executor] project_id` in `factory.toml` go in phase 10, refused at load with the new key named, as M46 did for its changes. A repository that relied on its own `rexymcp.toml` has to name a model.
3. **rexyMCP's records.** Its scorecard stays in its own store and is not imported; `factory models` starts empty.

## Notes

- **Out of scope:** the Claude Code and Codex runners, several executors on one repository at once, repair of malformed tool calls (none in 387 runs), calibration memory across runs, and DaemonEye as an MCP server, which comes after this milestone.
- **Watch:** `an_old_copy_does_not_come_back_over_a_newer_one` failed once in CI (run 52864539809) for a reason not yet found. It tests `FollowsWorktree`, which the executor will use for every command. Phase 07 settles it.
