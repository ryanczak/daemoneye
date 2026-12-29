# Bug 1 on phase-07e3c: a phase whose first dispatch did not start can never be reviewed

**Severity:** major
**Status:** fixed (58551abe, takeover)
**Filed:** 2026-12-28

## What's wrong

`src/daemon/factory/role_runner/review.rs:51` takes the diff's base from `p<NN>-dispatch-1` and from no other step. A dispatch step that parks before it starts keeps no `start.json`, and the next try is `p<NN>-dispatch-2`. When that one does the work, every review of the phase parks:

```
there is no diff to review: step p01-dispatch-1 kept no start commit
```

Measured, with the fixture of `role_runner_tests.rs`: with `p01-dispatch-1/start.json` removed and `p01-dispatch-2/start.json` there, the review parks on `Blocker` with that text. Resuming it runs into the same park, so the run cannot go on until a person writes the file by hand.

Every run started with today's daemon goes this way. Driven through `drive` with the `RoleRunner`, a run drafts, then `p01-dispatch-1` parks as below, with no `start.json` in its directory. The park is `Infra`, so it also resumes itself.

```
"gate":"infra", ... "resume":{"action":"step","step":"p01-dispatch-2","phase":1,"kind":"dispatch"}
```

Once 08a runs dispatches, such a run's first real one has a later number. The same will happen to any dispatch that parks while it is set up, for instance on a worktree that is not clean.

## What should happen

The review shows the whole phase: the diff since the first dispatch of the phase that did start.

## Root cause

The phase doc names `p<NN>-dispatch-1` and says 08a must write its start. A step writes its start only when its setup succeeds, and a step that parks is run again under the next number (`park_and_retry` and `next_step_id` in `src/factory/state.rs`). This is a fault of the spec, not only of the code.

## Constraints on the fix

- A second round still shows the whole phase: a later dispatch is taken only when no earlier one has a start.
- A `start.json` that is there and cannot be read still parks. It is not passed over.
- With no start in any dispatch of the phase, the step still parks and says so.

## Definition of done

- [x] `a_review_finds_the_first_dispatch_that_started` in `src/daemon/factory/role_runner_tests.rs` passes: with a start only in `p01-dispatch-2`, the review runs and its diff begins there. It fails on `99c3d250`.
- [x] `a_review_sees_the_whole_diff_and_no_secret` still passes.
- [x] § Setting up a review, item 3, says which dispatch is meant.
