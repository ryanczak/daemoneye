# Phase 05: Done means that it holds

**Milestone:** M55 Native executor
**Status:** done
**Depends on:** 04
**Estimated diff:** ~1100 lines, half of them tests
**Tags:** language=rust, kind=feature, size=l

Written by the architect, with no dispatch.

## Goal

The executor cannot say that a phase is done when it is not. Of the reviews that sent work back, most named a test that was missing or a claim that was not true. The driver can see both before a review is paid for.

## Behaviour

**1. The form of an acceptance criterion.** Each item under `## Acceptance criteria` ends with its check:
- ``Check: test `name` `` — the test is there and passes. It can name several.
- ``Check: run `command` `` — the command ends with 0.
- `Check: gates`
- `Check: reviewer` — only a reader can judge it.

An item has one check. What is not in exactly one of these forms counts as no check, so nothing is passed over without a word.

**2. The architect's draft** goes back to it when the doc has no criteria, or one that names no check. The prompt, the workflow doc of a new project and the refusal show the form.

**3. `submit_work` with `done`** is accepted only when all of this holds, in the checkout where the step's commands run:
- every task of the list is done;
- the format fix ran, and all gates pass on the files as they are;
- each command of a criterion ends with 0;
- each named test ran in the test gate and was not passed over. A test tool that does not name the tests that passed cannot show that. Then the name, without its path, has to be in the code outside the docs, and the reviewer is told that this is all that was seen.

What does not hold comes back as the call's error, all of it at once, and the step goes on. This is no invalid result, so it does not count toward the two that end a step. The turns and the cost cap limit it. `blocked` is never checked.

The criteria are those of the doc as it was when the step began. If the executor changed them in the doc, the doc is committed as it was, with the executor's entry: it cannot make them easier for the next try or for the reviewer.

**4. The reviewer** gets the list of the criteria that no check covered. It gets none after a takeover or from rexyMCP, since nothing is checked there.

**5. The driver's own gates** still run after the step. No word of the executor counts, and none of these checks stands for them.

## Out of scope

Rules for an executor that is stuck (phase 06). Checks at the end of a takeover.

## Acceptance criteria

- [x] The form is read: `each_criterion_names_its_check_at_its_end`, `the_items_of_the_section_are_the_criteria`, `the_form_that_is_asked_for_is_understood`
- [x] A draft that cannot be checked goes back: `a_draft_without_its_checks_goes_back`, `a_draft_that_cannot_be_checked_goes_back_to_the_architect`
- [x] Open tasks, gates, commands and tests keep a step from ending: `work_with_an_open_task_is_not_done`, `work_is_done_when_the_gates_pass`, `each_criterion_with_a_check_has_to_hold`
- [x] A test is found by its whole name, and one that was passed over is not a pass: `a_test_is_found_by_its_name_alone`, `a_test_that_no_log_names_has_to_be_in_the_code`, `a_filtered_run_has_a_log_of_its_own`
- [x] A refusal of what does not hold is not an invalid result: `a_result_that_does_not_hold_is_no_refused_form`
- [x] The reviewer's list: `the_reviewer_is_told_what_no_check_covered`

## Update Log

### Update — 2026-12-31 (architect)

- Written with the tests named above.
- **A real model:** GLM-5.3-Flash did `a_real_model_does_a_phase_in_a_sandbox` in 79 s. Its doc has a named test, a command and one item for the reviewer. It marked its tasks, ran all gates once and its `done` was accepted the first time, with no gate run again.

### Update — 2026-12-31 (review and fixes)

- An independent review bounced it: [bug 1](bugs/bug-05-1.md), [bug 2](bugs/bug-05-2.md), [bug 3](bugs/bug-05-3.md). Not changed: a doc that the architect rewrites in an escalation is not looked at for its form. The architect fixed it.

### Update — 2026-12-31 (architect, after the second review)

- `bugs/bug-05-1.md` and `bugs/bug-05-2.md` had more to them, and `bugs/bug-05-4.md` is new. All are fixed.

### Update — 2026-12-31 (architect)

- The third independent review approved this phase.
