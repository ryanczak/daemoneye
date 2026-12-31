# Phase 09: What a person sees

**Milestone:** M55 Native executor
**Status:** done
**Depends on:** 07, 08
**Estimated diff:** ~900 lines, half of them tests
**Tags:** language=rust, kind=feature, size=m

Written by the architect, with no dispatch.

## Goal

A person sees what the executor does while it works, and can read what it said.

## Behaviour

**1. The project's page** (`top`, `daemoneye factory show`) has `AT WORK` while a role's step runs: the step with its turn and cost, the task under way with how many are done, the last call and when it was made, when the code last changed, and the command that follows it. What is not known is left out. A run that asks something does not have it.

**2. The lists** (`top`, `daemoneye status`, `factory status`, `/factory`) say the turn beside the step's time, and the cost counts the step at work. `top` and `status` also say its task, or else its last call.

**3. `daemoneye factory log PROJECT|RUN [STEP] [--full]`** shows what the role of a step said, called and was told. It needs no daemon.
- Without a step it is the newest one that has a conversation. A name that is wrong is answered with those there are.
- It follows a step at work, and ends with it and says how it ended. A step that begins again after a restart is shown again.
- Long texts are cut in their middle, since a command says at its end what failed. `--full` shows all, and the calls' arguments.
- Secrets are masked and control characters shown as text.

**4. Every role's step** keeps its conversation as it grows. For the executor it is also what a restart goes on from; the others begin again as before, with what they used until then. It stays when the step ended.

## Out of scope

The conversation in `top`. A step of rexyMCP, which keeps none here.

## Acceptance criteria

- [x] What is read of a step at work: `what_a_step_does_is_read_from_its_end`, `a_call_is_one_line`
- [x] It gets there from a real step, of the executor and of another role: `a_step_that_a_restart_cut_off_goes_on`, `the_architects_step_is_followed_while_it_works`, and to the client: `a_run_at_work_says_which_step_and_since_when`
- [x] The page, the lists, `top`: `the_page_says_what_the_step_at_work_does`, `each_project_is_under_what_it_needs`, `a_project_at_work_says_what_it_does`
- [x] The log: `a_running_step_is_followed_to_its_end`, `a_step_that_begins_again_is_shown_again`, `the_newest_step_is_shown_unless_one_is_named`, `a_projects_unfinished_run_comes_before_its_newest`

## Update Log

### Update — 2026-12-31 (architect)

- Written with the tests named above.
- `top` reads no more than the last mebibyte of a conversation, since it asks again and again.

### Update — 2026-12-31 (architect, after the review)

- `bugs/bug-09-1.md` is fixed.
- A reply without a call is kept in the conversation now, for the model too.
- The second review bounced it again: `bugs/bug-09-1.md` has the rest, fixed.
- The third review approved this phase.
- What became of a step is added to its conversation only when its result was kept: `a_step_without_a_kept_result_can_go_on`.
