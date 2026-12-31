# Phase 07: Long runs

**Milestone:** M55 Native executor
**Status:** done
**Depends on:** 06
**Estimated diff:** ~1,100 lines, half of them tests
**Tags:** language=rust, kind=feature, size=l

Written by the architect, with no dispatch.

## Goal

An hour of the executor's work survives a restart of the daemon, a gap in the network, a person's stop, and a command that throws files away.

## Behaviour

**1. A state to go back to.** Each time the quick check or the build passes, the driver notes the files as they are, in the step's directory. `run_checks` with `go_back: true` puts the files back to the newest such state. When all that the step changed is gone from the files, as after `git checkout .`, the executor is told so and of the way back. The files that the step began with are no such state, though they pass as well.

**2. A step goes on after a restart.** The conversation is written to `conversation.jsonl` in the step's directory, masked, a reply at a time.

- The next daemon runs the open step from there, on the worktree as it is. No reply is asked for again. Turns, cost and the task list are counted on.
- A call that had no result yet is told so, and to look before it is made again.
- The phase doc and its criteria are those of the step's start, whatever the executor wrote into the doc.
- A step that cannot go on, since a setting changed, keeps its work on the branch as `wip` and parks.
- A step that said nothing yet, or whose conversation cannot be read, begins anew. Its work is in a patch, as before.

This is for the executor. The other roles' steps are short and begin anew, as before.

**3. The network.** When a model does not answer, or its answer breaks off, the same is asked again after 10, 30, 60, 120, 240 and 300 seconds. Then the run parks as `infra`. Each good reply begins the count again. This holds for every role. A limit of the provider's or a refused request parks at once, as before.

**4. Stop.** `factory stop` ends the step of a role at once: the wait for the model, the wait for the network, and the command. What an executor or a takeover wrote is on the branch as `wip`. The files of a sandboxed command that was cut off do not come back. A draft or a review is undone. The gates go to their end first.

## Out of scope

What a person sees of a running conversation (phase 09).

## Acceptance criteria

- [x] Going back: `the_files_go_back_to_where_the_check_last_passed`, `work_that_a_command_threw_away_comes_back`
- [x] Going on: `a_step_that_a_restart_cut_off_goes_on`, `a_command_that_a_restart_cut_off_is_told`, `a_step_goes_on_with_what_it_had_said`
- [x] The file: `a_cut_off_conversation_goes_on`, `a_whole_conversation_only_gets_the_note`
- [x] Not going on: `a_cut_off_step_that_cannot_go_on_keeps_its_work`, `a_step_that_said_nothing_yet_begins_anew`
- [x] The network: `a_failure_of_the_network_is_waited_out`
- [x] Stop: `a_stop_ends_a_step_at_work_and_keeps_what_it_wrote`, `a_stop_ends_the_wait_for_the_network_and_for_the_model`, `a_draft_that_a_stop_ends_is_undone`

## Update Log

### Update — 2026-12-31 (architect)

- Written with the tests named above.
- Only the newest good state is kept. An executor that throws away a part of its work and then has a check pass can go back only to that.
- A model call that a stop or a restart cuts off is not in the run's cost: the provider names the tokens at the end of a reply.

### Update — 2026-12-31 (architect, after the review)

- `bugs/bug-07-1.md` is fixed.
- Known and left: with `allow_host`, a daemon that is killed leaves the running command alive, and it can write while the step goes on. "All that you changed is gone" is said only when the files equal the start: a step that made a new file is not told after `git checkout .`.

### Update — 2026-12-31 (architect)

- The third independent review approved this phase.
