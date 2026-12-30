# Bug 6 on phase-11b: a takeover's command can remove the architect's own new files from the worktree, without a word

**Severity:** major
**Status:** fixed
**Filed:** 2026-12-30

## What's wrong

The architect makes a new file with `edit_file`, and a command that does not touch it makes git pass over it. The way back then takes it for removed, and removes it from the worktree. After the next edit it is gone from the sandbox too, so nothing has it. The result of the command says nothing. This is new in `cb3125b6`, from the fix of bug-11b-2.

Tried in a scratch worktree over the fake `sbx`. **A command that writes ignore rules,** as a generator does, and the architect who then puts them right:

```
edit_file: lib/code
$ printf 'lib/\nout/\n' >> .gitignore   -> exit 0, ""     worktree: lib/code is gone
edit_file: .gitignore without lib/
$ ls                                    -> "one\ntwo\n"   lib/code is gone on both sides
```

**A command that leaves a directory closed,** such as a test that was cut off:

```
edit_file: mine/code
$ chmod 000 mine                        -> exit 0, ""     worktree: mine/code is gone
edit_file: one
$ chmod 755 mine; ls                    -> "chmod: cannot access 'mine'…\none\ntwo\n"   gone on both sides
```

Mode 111 did the same to the worktree. So did mode 000 on a tracked directory, to a new file in it; the tracked ones stay.

With the code of `de324f7f` the file stays in the worktree in both cases. With the sandbox off it stays as well: the commands work in the worktree itself, so once the ignore rule or the mode is put right, the step's commit has the file.

## What should happen

Behaviour 3: what a command *changes* comes back. A file that no command removed is not removed in the worktree, and an edit of the step is never lost without a word. Bugs 11b-2 and 11b-5 stay fixed.

## Root cause

`PACK_SCRIPT` (`src/daemon/factory/work_box.rs`) compares with `$1`, the worktree's files before the command, but its index begins at the step's start (`index` in `SYNC_SCRIPT`), which does not have the step's own new files. Those count only when `git add -A` finds them again. When it passes over one, because it is ignored now or in a directory that cannot be opened (a warning, and exit code 0, so `again` does not try once more), the packed tree lacks it. `StepTree::take` cannot tell that from a removal, and `read-tree --reset -u` removes the file here. The next `BRING_SCRIPT` then makes the sandbox the same.

## Definition of done

- [x] A test in `work_box_tests.rs` has a new file from the worktree, and a takeover's command that adds it to `.gitignore`. The file is still in the worktree. When the rule is taken out in the worktree, the next command sees the file. (At review it is on neither side.)
- [x] The same for a command that leaves the file's directory with mode 000, followed by an edit of another file. (At review it is on neither side.)
- [x] A file that a command did remove is removed in the worktree, new and ignored ones included.
- [x] `a_tracked_file_that_git_ignores_is_kept` and `what_nothing_can_read_or_remove_stops_no_command` still hold what bugs 11b-2 and 11b-5 ask for.
