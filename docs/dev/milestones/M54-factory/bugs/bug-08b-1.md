# Bug 1 on phase-08b: after a takeover, the architect is never told again why the executor failed

**Severity:** major
**Status:** fixed (c97c6f8c, takeover)
**Filed:** 2026-12-29

## What's wrong

`executor_words` (`src/daemon/factory/role_runner/escalate.rs`) gives `None` when any takeover of the phase ended as `TakenOver`, whatever came after it. A phase whose takeover failed its gates can be refined and sent back, and then the executor can fail again. The brief of the escalation that follows says nothing of that failure, and shows the old gate run of the takeover as the newest thing that happened.

Measured with the whole loop over the scripted model and executor of `escalate_tests.rs`, `max_assists` at its default of 3, and a test gate that fails:

```
STEPS ["p01-draft-1", "p01-dispatch-1", "p01-escalate-1", "p01-takeover-1", "p01-gates-1", "p01-escalate-2", "p01-dispatch-2", "p01-escalate-3"]
```

Both dispatches ended as `hard_fail`, the second with the briefing `FAILURE-1`. The brief of `p01-escalate-3` has no section "The executor's last run failed", and `FAILURE-1` is nowhere in it. It has this:

```
## The newest gate run (by the driver): failed
...
test: failed(1)
cat: two.rs: No such file or directory
```

That gate run was before `p01-dispatch-2`. The architect spends the last assist on a failure it is not told of, and is pointed at a different one. A takeover chosen there has the same gap in its brief. By the same check (read, not run), it also happens when the takeover passed its gates and the reviewer bounced it.

## What should happen

"Its brief has the phase doc, where the phase began, the files changed since, the executor's own briefing when its run failed, ..." The function's own comment says it too: "when that run failed and nothing was done since".

## Root cause

The check asks whether a takeover was ever finished in the phase, not whether one was finished after the newest dispatch. `an_escalation_is_told_what_happened` takes only the case without a later dispatch.

## Constraints on the fix

- A takeover that was finished after the newest dispatch still hides that dispatch's words.
- The brief does not present a gate run that is older than the newest failed dispatch as if it were about the present work.

## Definition of done

- [x] `a_new_failure_after_a_takeover_is_told` in `src/daemon/factory/role_runner/escalate_tests.rs` passes. It goes through the steps above and finds the second briefing in the brief of `p01-escalate-3`. It fails on `609ac6dd`.
- [x] `an_escalation_is_told_what_happened` still passes.
