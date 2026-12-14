# Bug 2 on phase-09a: an `.expect()` in production code

**Severity:** minor
**Status:** fixed (e0ce9178, architect)
**Filed:** 2026-12-14

## What's wrong

`src/config/fit_apply.rs:148–150`, in `merge_bindings`:
```rust
    let meaningful = existing.is_some_and(|t| !t.trim().is_empty());
    let file: CredentialsFile = if meaningful {
        serde_saphyr::from_str(existing.expect("checked above")).map_err(|e| {
```
It cannot fire today, because `meaningful` is only true when `existing` is `Some`. It is
still an `.expect()` in a production path.

## What should happen

`STANDARDS.md` §1: "No error-suppressing idioms (`.unwrap()`, `.expect()`, `panic!()`
…) in production paths." The phase doc's Required behaviour also says the module "never
panics". The check and the use should be one pattern, so there is nothing to expect.

## Root cause

The emptiness check and the unwrap of the `Option` were written as two steps.

## Definition of done

- [x] This prints `0` (today it prints `1`):
      `sed -n '1,/^#\[cfg(test)\]/p' src/config/fit_apply.rs | grep -cE '\.(unwrap|expect)\(|panic!\('`
- [x] `merge_bindings_adds_to_the_file_sbx_wrote` and
      `merge_bindings_refuses_a_file_it_does_not_understand` still pass.
- [x] Optional (nit, the executor may decline with a reason): `plan_apply`'s refusal for a
      runbook target with no text says `runbook fit-rb-disk-check not found`, the draft
      name. The runbook the user knows is `disk-check`, which the panel line
      `runbook <name>: profile: <profile>` already names from the target. Naming the
      runbook from the target would read better. `plan_apply_refuses_a_runbook_it_cannot_read`
      only asserts `not found`, so it holds either way.
