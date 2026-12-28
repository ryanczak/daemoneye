# Bug 2 on phase-07e3b: the brief follows a milestone README that links out of the worktree

**Severity:** major
**Status:** fixed (e3b14ba4, takeover)
**Filed:** 2026-12-28

## What's wrong

`set_up_draft` reads `<worktree>/<milestone>/README.md` with `std::fs::read_to_string`, which follows symbolic links and has no size limit. A role can write that file.

Measured: the first draft runs `rm README.md && ln -s <a file in the person's home> README.md`, writes its doc and submits it. The outcome is `Drafted`, with no park, because the README is under the docs root. The next draft's brief then holds the content of the file outside the worktree, and the brief goes to the provider and into `brief.md`.

From the code, not run: the same read has no end when the link leads to `/dev/zero` (the daemon's memory grows until it is killed) and blocks its thread for good on a pipe. After a restart the open step would run again and read the same link.

## What should happen

Phase doc, § Setting up a draft: the README is "read from the worktree", and a failure parks on `Blocker` with a detail that names what is wrong. `read_file` of the same step already refuses this file: "resolves outside the checkout", "is not a regular file", "over the 8 MiB read cap" (`read_source`, `src/factory/role_tools.rs`).

## Root cause

The driver's own read has none of the checks that the role's read has.

## Constraints on the fix

- The link can be the README or a directory above it.
- A README that is a plain file still works.

## Definition of done

- [x] `a_readme_outside_the_worktree_is_not_read` in `src/daemon/factory/role_runner_tests.rs` passes: with the README a link to a file outside, and with the milestone directory a link to one outside, the draft parks on `Blocker` naming the README, the client is never called, and no `brief.md` holds the outside text. It fails on `fa32bc9c`.
- [x] The read has a size limit, and what is not a regular file is refused before it is opened.
