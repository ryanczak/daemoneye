# Bug 8 on phase-11b: the test against the sandbox being off cannot see a lost file that git ignores

**Severity:** minor
**Status:** fixed
**Filed:** 2026-12-30

## What's wrong

`a_takeover_leaves_what_it_leaves_without_a_sandbox` (`src/daemon/factory/work_box_tests.rs`) passes with bug-11b-6 in the code: with the `work_box.rs` of `cb3125b6`, its 3 seeds pass, and so do 40 (`DE_WALKS=40`, 128 s). It does not see bug-11b-7 either.

## What should happen

The Update Log offers it as the check that the two ways end the same. It should fail for a fault in the way back that loses or replaces a file of the step.

## Root cause

It does compare with the sandbox being off: the same edits and commands in one plain directory, and git's view of both from the step's start. But `would_keep` lists only what `git add -A` finds, and the walk adds ignore rules and never takes one out. A new file that is ignored by then is in neither list, so its loss does not show, and nothing later brings it to light. The walk also has no closed directories and no links.

## Definition of done

- [x] The test fails with the `work_box.rs` of `cb3125b6` and with that of `ad00d966`, at the seeds that the suite runs.
- [x] It passes with the fix of bug-11b-7. What differs by design is left out by a rule that the test states: a file that git ignored when it was changed goes neither way.
