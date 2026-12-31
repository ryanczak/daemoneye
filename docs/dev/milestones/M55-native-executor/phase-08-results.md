# Phase 08: Results

**Milestone:** M55 Native executor
**Status:** done
**Depends on:** 07
**Estimated diff:** ~1,400 lines, half of them tests
**Tags:** language=rust, kind=feature, size=l

Written by the architect, with no dispatch.

## Goal

A person can see from the ledgers whether an executor's model is good enough, why phases failed, where time and money went, and how big it all was. The architect's next doc avoids what reviews found before.

## Behaviour

**1. The ledger's facts.** The outcome of a step that called a model has `facts`, kept over a crash as the outcome is:
- the model and its thinking setting;
- how the step ended, in a fixed word, and for one that was stuck the rule;
- turns, calls and tokens; the time in the model, in the repository's checks and in commands. A step that a restart cut off counts both parts;
- for a review, each finding's kind and severity and the size of the phase: files and lines without the phase doc, and the doc's size tag.

A ledger from before is read as it is. Nothing of a finding's text is in the ledger, since the phase doc has it.

**2. A finding has a kind**, which the reviewer's result needs: `missing_test`, `false_claim`, `out_of_scope`, `bug`, `quality`, `doc_wrong`. The review in the phase doc shows it.

**3. `daemoneye factory results [PROJECT|RUN] [--model TEXT]`** reads the ledgers and needs no daemon. For each model with its thinking setting it shows quality, failures, findings, time, cost and size, each with the number of phases behind it. Time and cost are means, their parts too. After that come the phases, and what the person sent back with their notes.
- A phase counts once its executor's work was judged by the gates, or its executor failed.
- "Approved at the first review" counts only without the architect's help before it: a new or changed doc, or a takeover.
- A review whose grave findings are all `doc_wrong` is told apart: that is the architect's, not the executor's.

**4. The architect's brief** for a draft names the kinds that reviews found in two phases of the project or more, three at most, each with what a doc can do about it.

**5. Old conversations go.** 30 days after a run finished, the hourly sweep removes what its roles said and were told. The ledger, the results and the patches of undone work stay.

## Out of scope

A page for the results in `top`. rexyMCP's turns, time and end, of which its ledger entry has only the model and the tokens; it goes in phase 11.

## Acceptance criteria

- [x] The facts: `a_reviews_findings_are_in_its_facts`, `a_steps_end_has_a_fixed_word`, `tokens_and_time_go_to_their_place`, `the_docs_size_is_read_from_its_tags`
- [x] From a real step into its report and over a crash or a restart: `the_repositorys_checks_run_while_it_works`, `a_review_is_written_into_the_phase_doc`, `a_step_that_a_restart_cut_off_goes_on`
- [x] From the report into the ledger, in each of the driver's ways: `a_crash_mid_step_is_reconciled_without_rerunning_finished_steps`, `an_open_step_with_no_artifact_runs_again`
- [x] The count: `a_phase_that_went_well`, `a_phase_that_did_not_go_well`, `help_before_the_review_counts`, `a_phase_that_was_drafted_again_did_not_succeed_at_once`, `an_older_ledger_is_read`, `a_persons_no_is_kept_with_its_phases`
- [x] The text and the choice: `the_results_answer_their_questions`, `a_project_a_run_or_a_model_is_picked`
- [x] The hints: `what_reviews_found_most_comes_first`, `a_brief_says_where_the_run_is`
- [x] The sweep: `old_conversations_go_and_the_ledger_stays`, `the_hourly_sweep_removes_old_conversations_of_the_factory`

## Update Log

### Update — 2026-12-31 (architect)

- Written with the tests named above.
- **Real ledgers:** the command was run on copies of the ledgers of M54's live runs, which have no facts. It read them all: "gates green the first time 6 of 6 · approved at the first review 4 of 6 · sent back 2 times", with time and cost by role and the notes that were sent.
- `log`, `results` and `show` cannot name a new project any more. A project that has such a name keeps it.

### Update — 2026-12-31 (architect, after the review)

- `bugs/bug-08-1.md` and `bugs/bug-08-2.md` are fixed.
- A step's time is from its start to its end, with the hours in which the daemon was down.
- A step that parked the run is not under failures: it says nothing of the work.
- The second review bounced it again: `bugs/bug-08-1.md` has the rest, fixed.
- A `factory.toml` that cannot be read is named in the error now.
- The third review approved this phase.
