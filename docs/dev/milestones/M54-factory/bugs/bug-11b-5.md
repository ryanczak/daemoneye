# Bug 5 on phase-11b: a file that a command made unreadable ends every later command of the step

**Severity:** minor
**Status:** fixed
**Filed:** 2026-12-30

## What's wrong

After a command that leaves a tracked file unreadable, or a directory with a new file read-only, no other command of the step runs, the one that would put it right included. A test that checks how a program takes such a file, and is cut off by its time limit, leaves this. Tried in a scratch worktree, in a takeover and in another step alike:

```
$ chmod 000 one   -> exit 0
$ cat two         -> Err("the command did not run: the sandbox did not get the worktree's files: error: open(\"one\"): Permission denied …")
$ chmod 644 one   -> the same error
```

and in a step whose changes are dropped:

```
$ echo y > d/y; chmod 555 d   -> exit 0
$ ls d new                    -> Err("the command did not run: … warning: unable to unlink 'd/y': Permission denied …")
```

The model is told each time, but it has no way out: its commands are what fails. The step runs to its turn limit, or ends without having checked anything.

## What should happen

Behaviour 4: "the next command starts from the worktree again." The sandbox is the step's own, so its files can always be made those of the worktree. `CHECKOUT_SCRIPT` (`src/daemon/factory/sandbox.rs`) already allows for it: "A step may leave a directory that nothing can be removed from."

## Root cause

`BRING_SCRIPT` (`src/daemon/factory/work_box.rs`) ends at the first file that git cannot read or remove (`set -e`, then `git add -u`, `git read-tree`), and nothing makes the checkout anew when it fails.

## Definition of done

- [x] A test in `work_box_tests.rs` leaves a tracked file with mode 000 and, in another case, a new file in a directory with mode 555. The next command runs and sees the worktree's files, with `comes_back` on and off. (At review it does not run, but for the directory with `comes_back` on.)
