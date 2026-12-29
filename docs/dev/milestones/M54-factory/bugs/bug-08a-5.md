# Bug 5 on phase-08a: no test holds the boundary check of an infra end, or the count of failed polls

**Severity:** minor
**Status:** fixed (07d099ac, takeover)
**Filed:** 2026-12-28

## What's wrong

The code is right in both places, but a rule can be taken out and every test of `factory::` stays green (289 passed; 0 failed; 1 ignored, each time):

1. **The boundary check of a run that ended as an infra park.** In `end_dispatch`, with this arm put first:

   ```rust
   Ok(_) if matches!(ran.end, RunEnd::Infra(_)) => outcome,
   ```

   an executor whose endpoint dies after it changed a manifest gets the change past the person. The next try begins after the change, so it is never seen again. `an_executor_that_changes_a_manifest_waits_for_a_person` tries `complete` and `hard_fail` only. `a_kept_change_of_a_step_the_endpoint_ended_runs_on` begins with a proposal that is already made.
2. **Five failed polls "in a row".** Without `failures = 0` in `drive`, five failures spread over a run of hours end it. `a_lost_connection_is_an_infra_park` never has a good poll between the failed ones.

## What should happen

"Every test of the Spec exists and passes, and each fails when its rule is taken out." The first is the boundary that decision 12 of the milestone rests on.

## Root cause

Both tests take the straight case of their rule and not the one that tells it from a simpler rule.

## Definition of done

- [x] `an_executor_that_changes_a_manifest_waits_for_a_person` also covers an endpoint that died and a connection that was lost, and fails with the first mutation.
- [x] `failed_polls_count_only_in_a_row` in `src/daemon/factory/role_runner/dispatch_tests.rs` passes, and fails with the second mutation.
- [x] The Update Log pastes both red runs.
