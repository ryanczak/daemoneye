# Bug 1 on phase-06b: an `#[allow]` hides a dead import, a dead MCP arm, and an undeclared fix

**Severity:** minor
**Status:** fixed (architect takeover, 2026-12-02)
**Filed:** 2026-12-02

## What's wrong

The feature is right. The review re-ran all four gates on `192ed3e8`, and
each passed. The `mcp_key` mutation goes red, the raw-mode deny is right,
and the handler does the status bookkeeping. Three things in the diff are
not right.

### 1. An `#[allow(unused_imports)]` hides an unused import (DoD)

`src/cli/commands/stream.rs:332-333`:

```rust
#[allow(unused_imports)]
use prompts_mcp::*;
```

Nothing uses this glob import. The `pub(super) use
prompts_mcp::prompt_mcp_call_ratatui;` on line 331 is how the prompt
reaches `stream_ask.rs`. The review removed only the `#[allow]` line and
ran `cargo clippy --all-targets --all-features -- -D warnings`. It failed
for both the lib and the lib test:

```
error: unused import: `prompts_mcp::*`
   --> src/cli/commands/stream.rs:332:5
```

STANDARDS §1 forbids an `#[allow]` that hides a diagnostic. This one hides
a line that does nothing.

### 2. An `McpCallPrompt` arm that can never run

`src/cli/commands/stream_ask.rs:231-233`. The phase added this arm inside
`handle_script_or_schedule_prompt`:

```rust
        Response::McpCallPrompt { .. } => {
            handle_mcp_call_prompt(msg, tx, renderer, stdin, sb, approval, status).await?;
        }
```

That function has one caller, `handle_stream_frame` (line 543). It passes
only the five script, schedule and ghost-spawn variants, and line 547
sends `McpCallPrompt` straight to `handle_mcp_call_prompt`. So this arm is
dead code. If anything ever reached it, it would run the status
bookkeeping twice: `status.blocked`, `sb.prompt_opened`, `status.reply`
and `sb.prompt_answered` happen both in the outer function and in
`handle_mcp_call_prompt`.

The completion note says the MCP prompt went into its own
`handle_mcp_call_prompt` *so that* `handle_script_or_schedule_prompt`
stays under the function cap. That is true, but the diff also added an
arm to that function, and the note does not mention it.

### 3. An undeclared change: `ScheduleRemovePrompt` now reaches the chat

`src/cli/commands/stream_ask.rs:541`. The phase added
`| Response::ScheduleRemovePrompt { .. }` to the `handle_stream_frame`
arm that calls `handle_script_or_schedule_prompt`.

The change is **correct**, and it fixes a real bug. `051e6c5d` (`fix:
refuse schedule removals to ghosts and approval-gate them in chat`)
added the `ScheduleRemovePrompt` arm inside
`handle_script_or_schedule_prompt`, but it never added the variant to
the dispatcher. Since then the frame has fallen through to
`_ => Ok(false)`, so the chat never showed the prompt for
`cancel_schedule` or `delete_schedule`. Each such call waited out the
approval timeout and was declined.

But the phase doc's Spec does not ask for this change. No Update Log
entry and no completion note mentions it. WORKFLOW.md § "A completion
summary is a claim too" treats an undeclared change as a finding, even
when the change is right.

## What should happen

- No `#[allow(unused_imports)]` is left in `stream.rs`, and the four
  gates pass without it. The `#[allow(clippy::too_many_arguments)]` on
  the new handler and the new prompt follows the convention of the
  existing prompt functions. It stays.
- Only `handle_stream_frame` dispatches `McpCallPrompt`, and it does so
  once. `handle_script_or_schedule_prompt` has no `McpCallPrompt` arm.
- **Keep the `ScheduleRemovePrompt` dispatch.** Record it in the Update
  Log as a scope deviation: what it fixes and since which commit.

## Root cause

1. The glob line was added next to the `pub(super) use` re-export, which
   is what is really used. The unused-import error was then silenced
   instead of the line being removed.
2. The first attempt put the MCP arm inside the existing handler. Moving
   it into its own handler left that first arm behind.
3. The executor saw the missing dispatch while editing the match, fixed
   it, and never wrote it down.

## Definition of done

- [x] `grep -n 'allow(unused_imports)' src/cli/commands/stream.rs` prints
      nothing. Today it prints `332:#[allow(unused_imports)]`.
- [x] `grep -c 'handle_mcp_call_prompt(msg' src/cli/commands/stream_ask.rs`
      prints `1`. Today it prints `2`.
- [x] `grep -c 'Response::ScheduleRemovePrompt { .. }' src/cli/commands/stream_ask.rs`
      still prints `1`. This passes today: keep it.
- [x] A new Update Log entry, headed
      `### Update — <date> (evidence, bug-06b-1)`, names the
      `ScheduleRemovePrompt` dispatch as a scope deviation and says what it
      fixes. It also holds the four gates, each run once on the final
      tree and pasted from a captured file.
- [x] The lib count stays 3365 passed and 10 ignored, unless you add a
      test. Integration 45, isolation 14, layering 13 and mcp_client 28
      stay the same. `git diff --stat 192ed3e8 -- tests/hygiene_allowlist.txt`
      prints nothing.
