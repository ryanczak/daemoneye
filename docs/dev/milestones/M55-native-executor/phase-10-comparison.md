# Phase 10: The comparison

**Milestone:** M55 Native executor
**Status:** done
**Depends on:** 05, 06, 07, 08
**Estimated diff:** ~150 lines, and what the runs show
**Tags:** language=rust, kind=test, size=m

Written by the architect. The executors run the phases below, not this one.

## Goal

rexyMCP goes only when the native executor is at least as good. Six phases that this project has built are built again by each, and the results are read from the ledgers.

## The six phases

Chosen before the first run, from the roughly 120 dispatched since M50. Three were approved at the first try, one was sent back, and two ended as hard failures.

| Phase | Kind, size | Starts at | rexyMCP at that time |
|---|---|---|---|
| M54 02d repo-config | feature, m | `b4e78fcf` | 52 turns, approved |
| M52 11d localhost-shell | fix, m | `da34b878` | 221 turns, approved |
| M52 03c2 tail-removal | refactor, s | `f8fb7771` | 129 turns, approved |
| M54 05a host-gates | feature, m | `afdd6f6c` | 157 turns, sent back |
| M54 04 driver | feature, m | `f07a97dd` | 221 turns, hard failure |
| M52 02c sudo-reuse | bugfix, m | `1e4ff14c` | 108 turns, hard failure |

## Behaviour

**1. The same for both.** `tests/factory_compare_live.rs` (on demand) runs the factory's own dispatch, gates and review on one phase, from its doc as it was. Nothing goes back to an architect: a failed dispatch or a red gate ends the run.

**2. The same model.** GLM-5.3-Flash with `reasoning_effort = "medium"`. The factory's `rexymcp.toml` now says that too; it left it out, so an executor of a factory run never thought. rexyMCP also gets the settings that this project has tuned for it, from its own `rexymcp.toml`.

The reviewer of both is deepseek-v4.1-flash, the one of M54's live runs.

**3. Nobody can look it up.** Each clone has the history up to the start and nothing after it. The runs have processes, a home and a `/tmp` of their own, and do not see this repository.

**4. The start is checked.** The gates of each start commit run once with no change. A test that fails there does not count against an executor.

## To pass

Set before the runs, as the milestone's README has it:

- green gates in at least as many of the six as rexyMCP
- approved at the first review in at least as many

A difference of one is a reason to read the runs, not proof. Turns and times are reported and not required.

## Out of scope

The sandbox and the cloud (phase 13).

## Acceptance criteria

- [x] The twelve runs are in the Update Log, with how each that failed did so. For the reviewer
- [x] What they show is fixed, or listed with the reason why not. For the reviewer
- [x] `rexymcp.toml` has the thinking level. Check: test `the_thinking_level_reaches_rexymcp`

## Update Log

### Update — 2026-12-31 (architect, tuning while the runs go on)

All twelve runs use one build, without what follows.

- **A test that hangs was taken for a slow one.** Phase 11d, native: a test of the model's own waited for ever, was run again with 600 s and 900 s, and 120 turns went into looking at its processes until the step was stuck. A command that its limit ended says now that it hangs more often than it is slow, and what to look at: `a_timed_out_command_keeps_its_output`.
- **A `git checkout` took a fix along.** Phase 03c2, native: the model made a test right, broke the code to see it fail, and undid that with `git checkout -- client.rs`, which undid the test too. Every check passed, and the report said what was no longer so. The executor is told now how many of its changes a command undid, for each file: `a_command_that_undoes_more_than_the_last_change_is_told`.
- **A report pointed at what nobody can see, and a wrong edge case had green gates.** Phase 05a, native: the notes said that the evidence was "quoted above", in a conversation that the reviewer never gets, and a function panicked with exactly two paths. The first `done` that passes its checks is now answered once with the changed files and four things to look for, as the reviewer will read them; `submit_work` says that its readers see only its text: `work_that_passes_is_read_once_more_before_it_is_done`.
- **An hour for a test that hangs.** Phase 04, native: the same test filter was given 600 s, 900 s and 3600 s in turn, the first two into `| tail`, which shows nothing of a command that is ended. A command has at most what a gate has now, 1800 s, and one that was ended with nothing shown is told why: `a_timed_out_command_keeps_its_output`.
- **All of a phase on another branch.** Phase 03c2, rexyMCP: its executor made a branch `phase-03c2`, committed there, and the driver could keep nothing. The native executor without a sandbox could end the same way. A `done` from another branch is answered with the command that goes back and keeps the files: `work_on_a_branch_of_its_own_comes_back_to_the_runs`.
- **The same test run again and again.** Phase 02c, native: one test failed, and the model ran it some 50 times with few changes between, often with `git stash` around it. Replies that only run the checks did not count as a stall, and the times in their output made each another call. They have a limit of their own now: told at 10 since the last change, ended at 45. Most runs had 6 at most; this one had 24, 28 and 30 and came out of each, so the first limit, 25, would have ended a run with green gates: `checks_alone_end_the_step_when_nothing_comes_of_them`.
- **Git's upkeep beside the next command.** CI, not a run: a fetch into a checkout in a sandbox could leave git's upkeep running, which made `.git/info` again under the next script, and what the command changed did not come back. The upkeep is off there: `git_starts_no_upkeep_in_a_checkout`.
- **The date.** One test's fixture expired on 2026-12-31. Phase 02c was started again on both executors, and the OpenAI runs of 04, from a start with only that date changed.

### Update — 2027-01-01 (architect, the results)

Twelve runs with GLM-5.3-Flash, reviewed by deepseek-v4.1-flash, no assists. Times are those of the dispatch.

| Phase | Native | rexyMCP |
|---|---|---|
| M54 02d repo-config | gates green, **approved** (32 min) | gates green, sent back (54 min) |
| M52 11d localhost-shell | hard failure: stuck, no change (62 min) | gates green, **approved** (86 min) |
| M52 03c2 tail-removal | gates green, sent back (53 min) | parked: committed on a branch of its own, nothing kept (59 min) |
| M54 05a host-gates | gates green, sent back (77 min) | hard failure: 100 turns that only read (12 min) |
| M54 04 driver | gates green, sent back (138 min) | hard failure: 100 turns that only read, the tests not compiling (46 min) |
| M52 02c sudo-reuse | gates green, sent back (260 min) | hard failure: its stall rule, turn 859 (321 min) |
| **Gates green** | **5 of 6** | **2 of 6** |
| **Approved at the first review** | **1** | **1** |

By the rule above the native executor passes. What to know about that:

- **The approvals are level, at one each.** The independent review upheld both. There is no margin in it.
- **rexyMCP's 03c2 was done, and could not be kept.** By hand, its format, lint and tests pass: 3 of 6 if that is counted.
- **rexyMCP's 02c was stopped fairly.** Its last change of a file was 100 turns before, and it had five of the nine named tests. (An earlier version of this entry said otherwise, and was wrong.)
- **rexyMCP's 02d was sent back for its evidence, not its code.** One of the two mutations that the doc asks for was not done, and another was shown in its place under a wrong description. Approved, it would have made the approvals 1 to 2, and the native executor would not pass. The independent reviewer, who was not told who had built what, sent it back for the same reason, and approved native's 02d and rexyMCP's 11d. It found no serious fault in the code of any of the three.
- **The start commits have one or two commits on top of those in the table:** a test harness that waits for a stopped daemon, and for 02c and the OpenAI runs the date. A first native run of 02d was stopped at turn 34 and begun again for the first of these: a test of the start itself failed now and then.
- **Some runs overlapped,** so the times are not exact. Turns, in the table's order: native 23, 177, 126, 164, 70, 422; rexyMCP 54, 248, 221, 100, 221, 859.
- **Each clone had nothing after its start, but the other clones were readable** from a run. No command of any run went there.
- **None of these runs had the fixes listed above.** They come from these same phases, so a second comparison on them would not be a fair one.

Why native's were sent back, each read in the code by the architect:

- **02c:** a sudo edit picks the chat's authorized shell and then runs as another owner, which may not use it, so it fails just where it should reuse. The named test never runs an edit. A wait of 50 ms can lose part of a frame.
- **04:** a ledger of one torn line is read wrong.
- **05a:** a panic with exactly two paths; a private key is masked line by line; the cleanup takes other runs' checkouts.
- **03c2:** the keepalive test no longer tests what it says.

**The reviewer.** Seven reviews for $3.26, 24 minutes to 4 h 25 min each. 02c's alone took $1.50 and 1.1 million tokens. Every major finding about code or a test that the architect checked was real. What it misses is not known.

**Phase 04 again with `gpt-6.2-sol`, medium** (asked for by the PE, outside the rule). Both had green gates. Native: 26 min, $0.44, sent back for its evidence, not its code. rexyMCP: 44 min, $0.84, approved. Each had one earlier try that does not count: native was blocked by the expired date, and rexyMCP by the translator between it and the model's API.

### Update — 2027-01-01 (architect, after the first review)

Sent back with two findings in the code and two in this doc. All are put right:

- A thinking level that rexyMCP does not have made a config that it refuses. It gets the nearest of its three: `the_thinking_level_reaches_rexymcp`.
- The limit for replies that only run the checks, and this doc's account of 02c and of the starts: above.
- The last look at finished work could be ended by the stall rule: `a_last_look_has_the_replies_it_needs`. On the last turn, or at the cost cap, it still can. Rare, and the work is kept as `wip`.
- The prompt named the old limit of a command. It and the gates' limit are one now, and a test holds the prompt to it.
- A sandbox shell's wait had no test: `a_sandbox_shell_whose_prompt_is_on_its_way_is_reused`.

### Review verdict — 2027-01-01

- **Verdict:** approved_after_1
- **Reviewer:** Claude Opus, independent, at `b01d46bc`. A second one, not told who had built what, looked at the three reviews of 02d and 11d again.
- **The comparison:** passed, 5 to 2 on green gates and 1 to 1 on approvals, with no margin on the approvals.
- **Left:** the description of `run_terminal_command` tells a factory role another limit than its prompt does.
