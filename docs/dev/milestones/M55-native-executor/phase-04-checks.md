# Phase 04: Checks while it works

**Milestone:** M55 Native executor
**Status:** done
**Depends on:** 03
**Estimated diff:** ~1000 lines, half of them tests
**Tags:** language=rust, kind=feature, size=l

Written by the architect, with no dispatch.

## Goal

The executor learns what is wrong while it works, and no check runs twice on the same files.

## Behaviour

**1. `run_checks`** runs the repository's gates where the step's commands run. `checks` names some of `format`, `build`, `lint` and `test`; without it all run, in that order. `filter` runs only the tests with that name, and goes with `test` alone.
- A failed gate stops the ones after it, except `format`.
- A short output is shown whole. A long one is shown without the lines of what went well, from its first failure and at its end. All of it is in `~/checks/<gate>.log`, and the result says so.
- A test gate that passed shows how many tests ran, so a filter that no test has is seen.
- When nothing changed since a gate passed, its result comes from then, and the text says so. A failure is kept only until the executor's next command, since its cause can be what git does not see, and it never refuses `submit_work` without a new run. A gate that was ended or did not run is not remembered.

**2. After a reply that changed a file,** by an edit or a command, `fix` runs and then `check`, once for the whole reply. What they say comes with the reply's last result.
- The files that the fix changed are named.
- The check does not run when `build` and `lint` passed on the same files.
- A reply that changed nothing runs neither. What a check writes itself, such as a lock file, is no change.

**3. `[gates]` in `factory.toml`** has three more keys: `fix`, `check` and `filter`. An empty one is off. Each preset has them. The preset's `fix` goes with its `format`, `check` with its `build` and `filter` with its `test`: a repository that has another command there gets none, unless it names one. Otherwise a formatter it does not use would change all its files.

**4. The setup commands** run when the step begins, since its checkout can be a new one. When they fail, the brief says so, and `run_checks` tries them again first.

**5. The brief** says what `run_checks` is for and what runs by itself.

## Out of scope

Checks at `submit_work` (phase 05). The architect's and the reviewer's steps stay as they are.

## Acceptance criteria

- [x] The choice of gates and the filter: `a_call_names_the_gates_it_wants`, `a_repository_that_names_no_filter_is_told_what_to_do`, `passed_tests_are_counted`
- [x] A failure and what follows it: `a_failed_check_is_shown_and_the_ones_after_it_do_not_run`, `a_long_output_shows_its_first_failure_and_its_end`, `the_words_of_the_usual_tools_are_known`
- [x] Nothing twice on the same files: `nothing_runs_twice_on_the_same_files`, `a_check_that_was_ended_runs_again`, `a_file_that_a_check_writes_is_no_change`
- [x] Once after a reply: `a_changed_file_is_formatted_and_checked_once_for_the_reply`, `gates_that_passed_on_the_files_stand_for_the_check`, `an_empty_command_turns_it_off`, `a_failed_fix_is_told_once`, `a_word_after_the_reply_comes_with_its_last_result`
- [x] The keys: `a_preset_helps_only_with_its_own_gates`, `a_filter_says_where_the_name_goes`
- [x] The setup: `the_setup_runs_first_and_until_it_works`
- [x] All of it in a step, on a real worktree: `the_repositorys_checks_run_while_it_works`

## Update Log

### Update — 2026-12-31 (architect)

- Written with the tests named above.
- **A real model:** GLM-5.3-Flash did the small phase of `a_real_model_does_a_phase_in_a_sandbox` in 75 s and seven replies. It made its three files in one reply, was told once that they compile, and ran all gates with one call. Then it ran `cargo test` by hand to see how many tests there are. That is why a passed test gate now shows its counts.
- The README does not have the three new keys yet, since rexyMCP ignores them. They go in with the switch, in phase 11.

### Update — 2026-12-31 (review and fixes)

- An independent review bounced it: [bug 1](bugs/bug-04-1.md). The architect fixed it.

### Update — 2026-12-31 (architect)

- The independent review of the fixes approved this phase.
