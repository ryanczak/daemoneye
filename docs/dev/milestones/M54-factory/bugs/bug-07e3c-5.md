# Bug 5 on phase-07e3c: a commit of the reviewer that changes no file is not noticed

**Severity:** minor
**Status:** fixed (58551abe, takeover)
**Filed:** 2026-12-28

## What's wrong

§ Ending it: a review is not kept when the reviewer changed "a tracked file or a commit in its checkout, or anything in the run worktree". `Review::outcome` (`src/daemon/factory/role_runner/review.rs:128-143`) looks only at files: at the names that differ from `start`, and at whether the restore wrote a patch, which it does only for another tree.

Measured, each with a verdict of `approved`. In all of them the review was kept:

- `git commit --allow-empty` in the checkout
- `git commit --amend -m mine` in the checkout
- the run branch moved with `git update-ref` to a new commit with the same files
- the run branch deleted
- a change staged in the run worktree and undone in the file

No work is lost and nothing of the reviewer's stays: the checkout is removed, and the branch and the index are put back. So this is minor. But the rule as written does not hold, and nobody is told that a reviewer moved the run branch.

## What should happen

What the phase doc says. Or, if only a change of files is meant to count, the phase doc says that.

## Root cause

A commit is compared by its tree and never by its id.

## Definition of done

- [x] `a_reviewer_that_moves_a_commit_is_parked` in `src/daemon/factory/role_runner_tests.rs` passes for the first four cases above, and it fails on `99c3d250`; or § Ending it is changed to name files only, with the reason.
