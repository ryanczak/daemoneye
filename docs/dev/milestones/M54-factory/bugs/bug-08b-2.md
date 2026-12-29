# Bug 2 on phase-08b: no test holds the protected paths of a takeover's edits, or the masking of the phase doc and the entries

**Severity:** minor
**Status:** fixed (c97c6f8c, takeover)
**Filed:** 2026-12-29

## What's wrong

The code is right in all three places, but each rule can be taken out and every test of `factory::` stays green (312 passed; 0 failed; 1 ignored, each time):

1. **`edit_file` of a takeover refuses a protected path.** In `src/daemon/factory/role_runner.rs`, with the `protected` of the edit scope empty for `Task::Takeover`. The diff check would still make a proposal of the change, so a person is asked, but the architect is no longer stopped before.
2. **The phase doc is masked in the brief.** In `set_up_phase_work`, with `text: read_checkout_file(..)?` in place of `mask_sensitive(..)`. A key in a phase doc would go to the provider and into `brief.md`.
3. **The driver's entry is masked.** In `PhaseWork::commit`, with `entry` in place of `&mask_sensitive(entry)`. A key that the architect repeats in a `reason` or a `summary` would be committed to the branch.

## What should happen

"`edit_file` works anywhere in the checkout but `.git`, `.daemoneye` and the protected paths." "Text from the repository or the executor is masked and quoted." The acceptance criterion: "Every test of the Spec exists and passes, and each fails when its rule is taken out."

## Root cause

`an_escalation_is_told_what_happened` puts a secret in the executor's words only. The takeover tests edit no protected path; the test that does so is a draft's.

## Definition of done

- [x] `a_takeover_cannot_edit_a_protected_path` in `src/daemon/factory/role_runner/escalate_tests.rs` passes, and fails with the first mutation.
- [x] `a_secret_stays_out_of_the_brief_and_the_entry` in the same file passes, covers an escalation's entry and a takeover's, and fails with the second and with the third mutation.
- [x] The Update Log pastes the three red runs.
