# Bug 3 on phase-07e3b: after a reject, a person's own commit is undone by the next draft

**Severity:** major
**Status:** fixed (e3b14ba4, takeover)
**Filed:** 2026-12-28

## What's wrong

A person fixes what a step was blocked on, commits it on the run branch and approves. When the run had a rejected change before that, the next draft takes the person's commit off the branch without a word.

Measured through `drive` with the real `RoleRunner`:

1. `p01-draft-1` writes `src/x.rs` and is `Proposed`. The person rejects.
2. `p01-draft-2` undoes that change and submits `blocked`: "docs/dev/STANDARDS.md needs a line". The branch is at the base commit.
3. The person adds the line to `docs/dev/STANDARDS.md` in the worktree, commits it, and approves.
4. `p01-draft-3` ends `Drafted`. The person's commit is no longer on the branch and the line is gone from the file. It is left only in `p01-draft-3/dropped-1.patch`, and no park, notice or detail names that.

This is the way the factory asks for: the system prompt tells the architect to submit `blocked` for a change to a protected path, since a person has to make it, and an uncommitted change is refused by `begin`. From the code, not run: it also hits a setup park. When `undo_to` has no milestone README, the person's commit of one is undone each time, and the run can never go on.

Without a reject before it there is no `undo_to`, and by the code the person's commit stays.

## What should happen

An undo takes back the rejected change, once. Work a person commits after it stays.

## Root cause

The phase doc asks for `restore(branch, undo_to)` whenever `undo_to` is set and the step has no `start.json`. `undo_to` stays set over a park (`src/factory/state.rs`), so each new step does the undo again, also when an earlier step has done it. This is a fault of the spec, not only of the code.

## Constraints on the fix

- An undo that a crash cut off, before the `start.json` of its step, must still be done or finished by the next run of the step.
- An undo that failed must be tried again by the next step.
- A second reject, with a later `undo_to`, still undoes its own change. The two can name the same commit.
- If `state.rs` or another file outside the scope has to change, the phase doc's scope and its `git diff` criterion change first.

## Definition of done

- [x] `a_persons_commit_after_the_undo_stays` in `src/daemon/factory/role_runner_tests.rs` passes: after a reject, a draft that undoes the change and parks, and a commit by a person, the next draft starts from the person's commit. It fails on `fa32bc9c`.
- [x] `a_rejected_change_is_undone_first` and `a_finished_step_is_not_run_again` still pass.
- [x] The phase doc's sentence on the undo says when it is not done again.
