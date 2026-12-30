# Bug 7 on phase-11b: a takeover's command can put an old copy over the architect's newer edit, without a word

**Severity:** major
**Status:** fixed
**Filed:** 2026-12-30

## What's wrong

A new file that git starts to ignore stays in the sandbox as it was, and what the architect then does to it does not go in. When a later command takes the ignore rule out again, the sandbox's old copy counts as the command's change. It comes back over the architect's edit, and a file that the architect removed comes back too. The result of the command says nothing.

Tried in a scratch worktree over the fake `sbx`, at `ad00d966`:

```
edit_file: lib/code = v1, lib/other = v1
$ echo lib/ >> .gitignore      -> exit 0, ""
edit_file: lib/code = v2; lib/other removed
$ cat lib/code                 -> "v1"
$ sed -i /lib/d .gitignore     -> exit 0, ""
worktree: lib/code = v1, lib/other = v1
```

With the code of `de324f7f` the same steps leave `v2` and no `lib/other`, and so does a sandbox that is off, where both work on the same files. This is new in `ad00d966`: at `cb3125b6` the file was lost at the first command (bug-11b-6). When the rule comes from `edit_file` and not from a command, the end is right also at `ad00d966`.

## What should happen

As for bug-11b-6: what a command *changes* comes back (behaviour 3), and an edit of the step is never lost without a word. Here the command changed `.gitignore` alone.

## Root cause

After the first command the sandbox and the worktree both have `lib/code`, now ignored. `StepTree::files_now` on the host leaves it out, since its index begins at the step's start. `BRING_SCRIPT` (`src/daemon/factory/work_box.rs`) begins its index at the step's start too (`files "$start"`), so `git add -A` passes over the file there, `read-tree --reset -u "$1"` does not know it, and `git clean` leaves it as the build's. The sandbox now has a file that came from the step, is not the worktree's, and is in no commit that either side compares with. Once the rule is gone, `PACK_SCRIPT` finds it as a new file, and `StepTree::take` writes it over the worktree's.

## Definition of done

- [x] A test in `work_box_tests.rs` does the steps above, and the worktree ends with `v2` and without `lib/other`. (At review: `v1`, and `lib/other` is back.)
- [x] `a_file_that_git_passes_over_is_not_a_removed_one`, `a_tracked_file_that_git_ignores_is_kept` and `the_persons_own_ignore_rules_hold_there` still hold what bugs 11b-2, 11b-4 and 11b-6 ask for. What a build made and git ignores still stays in the sandbox.
