# Bug 5 on phase-10c: eight changes to what the phase states leave the tests green

**Severity:** minor
**Status:** fixed (22dabbbc, takeover)
**Filed:** 2026-12-29

## What's wrong

The second acceptance criterion says that behaviours 1 to 5 and 7 have a test that fails without them. Each of these changes, made alone in a scratch worktree of `cc221350`, leaves `cargo test --lib factory` at `506 passed; 0 failed`:

1. `run` passes `human: true` and not `ctx.human`. Behaviour 5: with no person to answer, both are refused. No test has a turn without a person.
2. `RUNS_SHOWN` is 1. Behaviour 1: the newest five runs.
3. The line for the older runs is never printed.
4. `run_text` prints no phase. Behaviour 1: the phases so far.
5. The overview does not say that a repository is not there.
6. `error` does not mask or escape. Behaviour 7.
7. `shown_lines` does not mask or escape, so the panel does not. Behaviour 7.
8. `in_newest_commit` (`src/daemon/factory/mod.rs`) has no `GIT_NO_LAZY_FETCH`. The Update Log states the rule: a fetch before the question would run what the repository names.

The code is right in all eight today; a trial with `human: false` was refused for both tools with no panel. Numbers 3 and 5 are not in the phase document's words.

## What should happen

A rule of the phase doc has a test that fails without it (`STANDARDS.md` § 3 and the phase's own criterion).

## Root cause

The tests' one `call` helper always has a person, the fixture's project has one run with no finished phase, and only the park's text has a secret and a control character in it.

## Definition of done

- [x] `with_nobody_to_ask_both_are_refused` passes, and fails with change 1.
- [x] `a_project_shows_its_newest_five_runs_and_their_phases` passes, and fails with changes 2, 3 and 4.
- [x] `refusals_and_panels_are_masked_and_escaped` passes, and fails with change 6 and with change 7.
- [x] `the_look_for_a_milestone_fetches_nothing` passes, and fails with change 8.
- [x] The red runs are in the Update Log.
