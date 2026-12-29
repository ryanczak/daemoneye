# Bug 1 on phase-08a: a cut-off dispatch whose rerun cannot start gets its commits past the boundary check

**Severity:** major
**Status:** fixed (07d099ac, takeover)
**Filed:** 2026-12-28

## What's wrong

`set_up_dispatch` (`src/daemon/factory/role_runner/dispatch.rs`) puts back what a crash left only when it reaches `tree.begin`. The daily cap (`cost_gate` at the top of `dispatch`), the repo config, the phase doc, the search for `rexymcp` and the model all come before it, and each of them ends the step. The step then has an outcome, so the next try is a new step, with no `start.json` of its own. It takes the branch as it stands for its start.

Measured, with the fixture of `dispatch_tests.rs`: `p01-dispatch-1` has its `start.json`, the executor had committed a `Cargo.toml` (a watched manifest), and the daemon died. The rerun of `p01-dispatch-1` meets the daily cap, then `p01-dispatch-2` runs an executor that adds `one.rs`:

```
rerun: Park { gate: Quota, detail: "Daily spend cap reached: $1.00 of the $0.50 per-day limit. ..." }
next: Dispatched { status: Complete }
```

The manifest is on the branch and nobody was asked. The executor's own commit is there too, beside `feat: phase 01`. The same happens when `rexymcp` is not on the `PATH` of the restarted daemon (a `Blocker` park, which a person approves once the `PATH` is right). An executor does commit by itself: rexyMCP makes a commit when a phase completes.

When the crash left files that are not committed, the next try parks instead, and each one after it, until a person cleans the worktree by hand:

```
next: Park { gate: Blocker, detail: "the worktree on factory/r20260102-030405-ab12 is not clean: half.rs" }
```

## What should happen

- "The boundary check applies to every end. A changed manifest or protected path makes the outcome a proposal for a person."
- "A daemon restart ends the executor. The step runs again from its start, with the earlier work in a patch."

## Root cause

A rerun of a cut-off step can end before the worktree is put back, and nothing later knows that the branch holds unchecked work. `set_up_draft` and `set_up_review` have the same order (the agent and the repo config are read before `begin`). That is older than this phase, but a fix should cover it or say why not.

## Constraints on the fix

- A step that has a `start.json` does not end with the branch or the worktree elsewhere than at that start, whatever stops it.
- The earlier work is in a patch.
- A dispatch that never began still leaves the worktree as it was: a person's own uncommitted file is not undone.

## Definition of done

- [x] `a_cut_off_dispatch_that_cannot_start_is_put_back` in `src/daemon/factory/role_runner/dispatch_tests.rs` passes. After a crash with a committed manifest, and after one with an uncommitted file, a rerun that the daily cap stops and one that finds no `rexymcp` each leave the branch at the start, a clean worktree and a patch. It fails on `3aca8a4f`.
- [x] `a_dispatch_that_cannot_start_parks_for_a_person` and `a_dispatch_that_was_cut_off_runs_again` still pass.
