# Bug 2 on phase-02a: a chat's cloud-profile refusal now says "sandbox shells run locally"

**Severity:** minor
**Status:** fixed (dda07479, architect takeover)
**Filed:** 2026-12-16

## What's wrong

`src/daemon/executor/ghost_sandbox.rs`, `ensure_sandbox`, lines 237–240. The cloud refusal is one arm for two kinds:

```rust
            SandboxKind::Chat | SandboxKind::Shell => {
                return Err(format!(
                    "sandbox unavailable: profile {:?} is a cloud profile \
                     (it has a `cloud = {{ … }}` table), and sandbox shells run locally",
```

Before this phase the `Chat` refusal ended "and chat sandboxes run locally". A chat `wait: false` command whose profile is a cloud profile is now told that "sandbox shells run locally", which names a feature the user did not ask for. The Update Log says this replaced the chat wording on purpose. The spec asked for the `Shell` sentence only: Edit order step 5, "A cloud profile is refused … `and sandbox shells run locally`. Otherwise it behaves as `Chat` does."

`chat_sandbox_on_a_cloud_profile_is_refused` (`src/daemon/executor/ghost_sandbox_cloud_tests.rs:125`) checks only that the error contains `cloudy` and `cloud`, so it did not catch the change.

## What should happen

A `Chat` refusal keeps its pre-phase sentence, which ends "and chat sandboxes run locally". A `Shell` refusal says "and sandbox shells run locally". Both are refused before any sbx call, as today.

## Root cause

The executor merged the `Shell` case into the existing `Chat` arm, which shares one format string, and changed that string to the `Shell` wording.

## Definition of done

- [ ] `grep -c "chat sandboxes run locally" src/daemon/executor/ghost_sandbox.rs` prints `1` or more (today `0`).
- [ ] `chat_sandbox_on_a_cloud_profile_is_refused` asserts that the error contains `chat sandboxes run locally`: `grep -c "chat sandboxes run locally" src/daemon/executor/ghost_sandbox_cloud_tests.rs` prints `1` or more (today `0`).
- [ ] `a_cloud_profile_is_refused_for_a_shell_sandbox` is unchanged and passes.
- [ ] `cargo test` passes, and so do the four gates.
