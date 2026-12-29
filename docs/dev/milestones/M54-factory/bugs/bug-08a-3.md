# Bug 3 on phase-08a: a repository left in the worktree undoes nothing, and what the executor committed is never checked

**Severity:** major
**Status:** fixed (07d099ac, takeover)
**Filed:** 2026-12-28

## What's wrong

When the worktree holds a git repository, `commit_work` fails and `end_dispatch` calls `put_back`. `StepTree::restore` refuses a nested repository as well, so nothing is undone and no patch is written. Measured, with an executor that commits a `Cargo.toml` (a watched manifest), writes `one.rs` and leaves a repository in `sub/`:

```
Park { gate: Blocker, detail: "the worktree could not be put back: sub is a git repository inside the worktree, and its files cannot be kept with the run's; move it out or remove it; nothing was reset\nThe step had ended: the executor's work cannot be kept: ..." }
head at start: false   dropped-1.patch: false
```

The person does as the park says: removes `sub`, and `one.rs`, which the next try would call not clean. They approve, and `p01-dispatch-2` starts from the executor's commit:

```
next: Dispatched { status: Complete }
```

The changed manifest is on the branch without a proposal. The park says nothing of the commit or of the manifest.

## What should happen

- § Ending it: "Work that cannot be committed (a branch switched, a repository inside the worktree) is undone, with a patch, and the step parks on `Blocker`." For a repository inside the worktree this is not true.
- "The boundary check applies to every end."

## Root cause

`restore` resets nothing it cannot first save, on purpose (07e2). A step whose `put_back` fails leaves the branch where the executor put it, and the next step takes that commit for a start that was checked. `a_dispatch_whose_work_cannot_be_kept_is_undone` tries only the switched branch.

## Constraints on the fix

- Nothing of the nested repository is lost. That rule of 07e2 stays.
- What the executor committed is not on the branch for the next step unless it was checked, or the person was asked about it.
- The text of § Ending it says what happens.

## Definition of done

- [x] `a_repository_left_by_the_executor_hides_no_change` in `src/daemon/factory/role_runner/dispatch_tests.rs` passes: after the case above, with `sub` and `one.rs` removed by hand, the next dispatch does not end as a plain `Dispatched` with the manifest on the branch. It fails on `3aca8a4f`.
- [x] § Ending it agrees with the code for both of its examples.
