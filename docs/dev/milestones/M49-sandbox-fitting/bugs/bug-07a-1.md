# Bug 1 on phase-07a: a new `#[allow]` and an `unreachable!` panic path in `sbx_trial.rs` production

**Severity:** minor
**Status:** fixed (architect takeover, 2026-12-14, b4fac77e)
**Filed:** 2026-12-14

## What's wrong

The production half of `src/daemon/executor/sbx_trial.rs` (lines 1–305) has two
constructs that STANDARDS §1 does not allow, and that the phase doc also rules out:

1. **A new lint silencer.** At `sbx_trial.rs:245`:
   ```rust
   #[allow(clippy::too_many_arguments)]
   async fn run_after_create(
   ```
   The phase doc's *Gotchas* say "add no new `#[allow]`", and the DoD forbids
   `#[allow(...)]` shims that hide a diagnostic. The helper takes eight arguments
   (`run, cfg, input, profile, name, workload, mixins, report`), so clippy fires and the
   attribute hides it.
2. **A panic in a production path.** At `sbx_trial.rs:217–218`:
   ```rust
   let mut profile: SandboxProfile = toml::from_str(&draft.profile_toml)
       .unwrap_or_else(|e| unreachable!("the draft validated, so its profile parses: {e}"));
   ```
   The invariant does hold today: `check_profile` (`src/config/fit_drafts.rs:308–312`)
   pushes a P1 Error when the profile does not parse, so `validation.is_valid()` is
   false before this line is reached. But `unreachable!` is `panic!`, and STANDARDS §1 / §2
   forbid error-suppressing panics in production paths. The trial runs inside the daemon,
   and a later change to `check_draft` could make the panic reachable.

Check (prints `2` today):
```
sed -n '1,/^#\[cfg(test)\]/p' src/daemon/executor/sbx_trial.rs | grep -cE '#\[allow|unreachable!|panic!|\.unwrap\(|\.expect\('
```

## What should happen

STANDARDS §1: no `#[allow(...)]` to mask a diagnostic, and no `unwrap` / `expect` /
`panic!` (or equivalent) in production paths. The phase doc's fallback for a long
`run_trial` was to split out the teardown-and-return path; whatever the split is, it
must pass clippy with no `#[allow]`.

A profile that does not parse at step 3 is a refusal like any other: the report comes back
with `refused` set and no sandbox created, never a panic.

## Root cause

The helper's signature carries every value `run_trial` computed as a separate argument.
The profile parse treats an impossible-today error as a panic instead of a refused
report.

## Definition of done

- [x] The grep above prints `0`. It prints `2` against the current tree.
- [x] `cargo clippy --all-targets --all-features -- -D warnings` passes.
- [x] Every existing `sbx_trial` test passes unchanged (`cargo test --lib sbx_trial`).
