# Bug 4 on phase-11b: the sandbox does not know the ignore rules that the host goes by

**Severity:** minor
**Status:** fixed
**Filed:** 2026-12-30

## What's wrong

On the host a step's git also goes by the person's own ignore file (`core.excludesFile`, else `~/.config/git/ignore`) and the repository's `.git/info/exclude` (`own_git` and `make_own_git`, `src/factory/step_git.rs`). The checkout in the sandbox has neither. A file that only these cover comes back from a takeover's command although git ignores it here, and is then removed in the sandbox before the next command, without a word. Tried in a scratch worktree with `mybuild/` in `~/.config/git/ignore`:

```
$ mkdir mybuild; echo x > mybuild/o; ls   -> "mybuild\none\ntwo\n"   worktree has mybuild/o, git status is empty
$ ls                                      -> "one\ntwo\n"
```

So a build directory that is ignored only there is carried out after each command that writes it, counts against the size limit under which the real changes come back, and is gone when the next command needs it.

## What should happen

Behaviour 2: "ignored ones not". The prompt tells the model that ignored files do not come back, and `BRING_SCRIPT`'s comment says that they stay in the sandbox. Both hold for every rule that the host goes by.

## Root cause

A bundle carries commits and no ignore rules other than the `.gitignore` files in them.

## Definition of done

- [x] A test in `work_box_tests.rs` has a file that only the person's ignore file covers, and one that only `.git/info/exclude` covers. After a takeover's command makes them, neither is in the worktree, and both are still in the sandbox at the next command. (At review the first is in the worktree and gone from the sandbox; the second was not tried.)
