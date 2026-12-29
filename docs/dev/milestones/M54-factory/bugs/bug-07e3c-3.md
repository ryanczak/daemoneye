# Bug 3 on phase-07e3c: a crash while the checkout is being made blocks the rerun of the review

**Severity:** major
**Status:** fixed (58551abe, takeover)
**Filed:** 2026-12-28

## What's wrong

The phase doc says of the checkout: "One that a crash left is removed first." That does not hold for a crash inside `git worktree add`. Git locks a worktree while it makes it ("initializing"), and a killed git leaves the lock. In `remove_checkout` (`src/factory/workspace.rs:48`):

1. `git worktree remove --force` refuses a locked worktree.
2. The fallback deletes the directory and calls `remove_worktree` again. The path is gone, so only `git worktree prune` runs. It passes over a locked entry and reports success.
3. `add_checkout` at the same path then fails.

Measured: a `git worktree add` slowed by a smudge filter, its process group killed with SIGKILL, then `reconcile` (`None`) and `run`:

```
cannot make the reviewer's checkout: git worktree failed: ...
fatal: '<step dir>/checkout' is a missing but locked worktree;
use 'add -f -f' to override, or 'unlock' and 'prune' or 'remove' to clear
```

The step parks on `Blocker`, and running the same step again gives the same. A person who resumes gets the next step number and so a new path, but the locked entry stays in their repository. A reviewer that runs `git worktree lock .` leaves the same entry: its review is kept, and `git worktree list` goes on naming the checkout.

What kills git this way: a kill of the daemon's whole control group, the OOM killer, a power loss, or the driver's own 120 s limit on a slow checkout.

## What should happen

A review that was cut off at any point runs again without a person, and nothing of its checkout stays in the repository.

## Root cause

The fallback takes "the directory is gone" for "git has forgotten it".

## Definition of done

- [x] `a_locked_checkout_is_removed` in `src/factory/workspace_tests.rs` passes: with a locked worktree at the path, once with its directory and once without, `remove_checkout` succeeds, `git worktree list` no longer names it, and `add_checkout` works at the same path. It fails on `99c3d250`.
- [x] A worktree of the person's own that is locked stays.
