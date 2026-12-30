# Bug 2 on phase-11b: a tracked file that git ignores is lost without a word when one command removes it and a later one makes it again

**Severity:** major
**Status:** fixed
**Filed:** 2026-12-30

## What's wrong

A repository can track a file that its `.gitignore` covers: a generated or vendored directory added with `git add -f`. In a takeover, one command removes it and the next makes it again, such as a clean and then a generate. The new file never comes back, and nothing says so. Tried in a scratch worktree, with `gen/` ignored and `gen/a` tracked:

```
$ rm -rf gen                                    -> exit 0, ""        worktree: "D gen/a"
$ mkdir gen; echo v2 > gen/a; cat gen/a         -> exit 0, "v2\n"    worktree: "D gen/a"
$ cat gen/a; git status --porcelain             -> exit 0, "v2\n M gen/a\n"
                                                   worktree: "D gen/a", no gen/a
```

The sandbox has the file, and its git shows it as modified, so the build and the tests pass there. The worktree does not have it. The step's commit then deletes it, under a takeover that said that its gates pass. From reading: the same happens when `edit_file` removes the file and a command makes it.

With the sandbox off this works: the step's commit starts from the index of the start commit (`fill_index`, `src/factory/step_git.rs`), where the file is tracked.

## What should happen

Behaviours 3 and 4: what a command changes in a takeover comes back, or the result says that it does not. What counts as a change is the same on both sides, and the same as at the step's end.

## Root cause

`PACK_SCRIPT` (`src/daemon/factory/work_box.rs`) adds to an index that lives on from one command to the next. Once the removal is in it, the path is no longer tracked there, so `git add -A` passes over the new file as an ignored one and the script prints `same`. The host always starts from the step's start commit, where it is tracked. The two sides have different rules for which files count.

## Definition of done

- [x] A test in `work_box_tests.rs` has a tracked file that `.gitignore` covers. A takeover's command removes it, and the next makes it with other text. The worktree has the new text. (At review it has no such file.)
- [x] The same when the file was removed in the worktree, between two commands.
- [x] `a_file_that_is_the_same_is_not_written_again` still passes.
