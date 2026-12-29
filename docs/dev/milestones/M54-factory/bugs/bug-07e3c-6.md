# Bug 6 on phase-07e3c: no test holds that the run worktree is put back after a review without a verdict

**Severity:** minor
**Status:** fixed (58551abe, takeover)
**Filed:** 2026-12-28

## What's wrong

§ Ending it: "The run worktree is put back at the commit, whatever the end was." With the restore done only for a finished review, all 241 tests of `factory::` pass:

```
let ended = if matches!(end, StepEnd::Review(ReviewerResult::Reviewed(_))) {
    put_back(place, dir, start, step_outcome(end, None))
} else {
    step_outcome(end, None)
};
```

```
test result: ok. 241 passed; 0 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 33.54s
```

The code is right today. `a_review_without_a_verdict_leaves_nothing` misses it because its reviewer damages only the checkout. The Spec asks for a mutation of each rule under § Ending it, and this one is not in the evidence.

## Definition of done

- [x] `a_review_without_a_verdict_leaves_nothing` also changes a file of the run worktree, and fails with the change above. The Update Log pastes that run.
