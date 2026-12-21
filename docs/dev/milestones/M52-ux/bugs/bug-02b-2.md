# Bug 2 on phase-02b: the clock restarts when the approval prompt arrives, not when the user answers

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-20)
**Filed:** 2026-12-20

## What's wrong

`src/cli/commands/stream_ask.rs:310`, in `apply_frame`'s `ApprovalPrompt` arm:

```rust
tool.asked = true;
tool.where_label = frame.where_label.clone();
tool.started_at = std::time::Instant::now();
```

`apply_frame` returns `OpenPrompt` after this, and `handle_stream_frame` then waits for the answer in `handle_tool_or_cred_prompt` (line 373). Nothing touches the clock after the answer. A user who takes 40 s to answer would see a command start at `40s`. [bug-02b-1](bug-02b-1.md) hides this today, because no age is read from the clock.

## What should happen

Statement of work 3: the call's clock restarts "once the user has answered, so the elapsed time is the tool's and not the user's". The field's own comment in `running_tool.rs` says the same.

## Root cause

The restart is in the function that only hands the prompt back. The answer is known in `handle_stream_frame`, which has `running` but does not use it after the prompt. No test covers the clock of an asked call.

## Definition of done

- [ ] `the_clock_restarts_when_the_user_answers` exists and passes. It calls the function production calls once the prompt has been answered: a call whose clock is 60 s old when the answer comes reads `0s` right after it. The `ApprovalPrompt` frame alone does not count as the answer.
- [ ] Mutation check 7 of the phase doc fails that test.
- [ ] The four gates pass.
