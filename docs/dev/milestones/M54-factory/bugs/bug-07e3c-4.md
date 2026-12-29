# Bug 4 on phase-07e3c: a review makes git forget the person's worktree on a disk that is not mounted

**Severity:** minor
**Status:** fixed (58551abe, takeover)
**Filed:** 2026-12-28

## What's wrong

`remove_worktree` (`src/factory/workspace.rs:58`) ends with `git worktree prune`, which works on the whole repository and with no age limit. Any worktree of the person's whose directory is not there at that moment, and which they did not lock, loses its directory under `.git/worktrees`: its index with what was staged, and its `HEAD`, which for a detached one is the only name of its commits.

Measured: a worktree `usb` on the branch `mine`, its directory moved away as an unmounted disk would, then one review. `.git/worktrees/usb` is gone afterwards.

Git's own housekeeping waits three months (`gc.worktreePruneExpire`), and git's manual advises a lock for such a worktree, so this is minor. The call is older than this phase, but until now the daemon reached it only when a start failed. Now each review runs it at least twice, once before there is anything to remove.

## What should happen

The driver removes the entry of its own checkout and no other.

## Root cause

`git worktree prune` cannot be given one path.

## Definition of done

- [x] `removing_a_checkout_leaves_other_worktrees` in `src/factory/workspace_tests.rs` passes: a second worktree whose directory is away keeps its entry through `add_checkout` and `remove_checkout`. It fails on `99c3d250`.
- [x] A checkout whose directory is already gone is still forgotten, so a later one can be made at its path.
