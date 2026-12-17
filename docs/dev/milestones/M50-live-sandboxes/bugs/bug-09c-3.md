# Bug 3 on phase-09c: nothing pins the client's ask-every-time wiring for an action prompt

**Severity:** minor
**Status:** fixed (97c98a67, architect takeover)
**Filed:** 2026-12-17

## What's wrong

Goal 5 makes an action prompt ask every time. In `handle_sandbox_shell_prompt` (`src/cli/commands/stream_prompts_sandbox.rs:129-140`) that rests on two expressions:

```rust
    let input =
        if command.is_none() && action.is_none() && approval.sandbox_profiles.contains(&profile) {
            None
        } else {
            read_approval_input(renderer, stdin, &prompt_text, sb, deadline).await
        };
    let (approved, user_message, commit_lines) = decide_sandbox_shell(
        &profile,
        input.as_deref(),
        command.as_deref().or(action.as_deref()),
        approval,
    );
```

The code is correct today, but no test reaches it. Measured at review, each mutation run against `cargo test --lib prompts_sandbox`:

- Drop `action.is_none() &&` from the skip-the-read condition — an action prompt on a granted profile is auto-approved without asking: `test result: ok. 8 passed; 0 failed`.
- Pass `command.as_deref()` alone as `decide_sandbox_shell`'s `command` — an `a` answer to an action prompt writes the session grant: `test result: ok. 8 passed; 0 failed`.

`an_action_prompt_never_uses_the_session_grant` calls `decide_sandbox_shell` directly with `Some(action)` as `command`, which is the 04b run-prompt path already covered, so it cannot see either mutation.

## What should happen

A test fails when an action prompt on a profile the session has granted would skip the question, and when an action prompt's `a` would write the grant. The decision the handler makes from `(command, action, profile, approval)` — whether to read input, and what it hands `decide_sandbox_shell` — must be reachable from a unit test (the handler itself takes a concrete renderer, stdin and socket half). Keep the panel and the wire behaviour unchanged.

## Root cause

The phase doc's test 10 and mutation check 3 target `decide_sandbox_shell`, not the handler's wiring, so the review's "likely bug spot" had no test (architect spec gap).

## Definition of done

- [ ] `grep -cE 'fn an_action_prompt_is_asked_even_with_the_profile_granted\b' src/cli/commands/stream_prompts_sandbox.rs` prints `1` (prints `0` today); the test drives the handler's decision with `approval.sandbox_profiles` holding the prompt's profile and an action prompt, and asserts whole values.
- [ ] Mutation: drop `action.is_none()` from the skip-the-read decision → that test FAILS.
- [ ] Mutation: hand `decide_sandbox_shell` the `command` alone (not `command` or `action`) → a named test FAILS.
