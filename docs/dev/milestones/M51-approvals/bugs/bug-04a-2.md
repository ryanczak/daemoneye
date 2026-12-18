# Bug 2 on phase-04a: the chat client never answers an `ApprovalPrompt` — the new `Deny` arm is unreachable

**Severity:** minor
**Status:** fixed (architect takeover, 2026-12-18)
**Filed:** 2026-12-18

## What's wrong

The phase added an `ApprovalPrompt → ApprovalResponse { answer: Deny }` arm inside `handle_tool_or_cred_prompt` (`src/cli/commands/stream_ask.rs:96-107`). That function is only called from `handle_stream_frame`'s arm

```rust
// src/cli/commands/stream_ask.rs:554-555
Response::ToolCallPrompt { .. } | Response::CredentialPrompt { .. } => {
    handle_tool_or_cred_prompt(msg, tx, renderer, stdin, sb, approval, status).await?;
```

so an `ApprovalPrompt` never reaches it. It falls to `handle_stream_frame`'s `_ => Ok(false)` (stream_ask.rs:604): the chat client sends no reply, and the daemon's `run_gate` waits the full `APPROVAL_TIMEOUT` (60 s) before refusing.

Measured at review:

```
$ awk '/^async fn handle_stream_frame\(/,/^}$/' src/cli/commands/stream_ask.rs | grep -c 'Response::ApprovalPrompt'
0
```

(The `--raw` path in `src/cli/commands/ask.rs` is correct: `auto_deny_raw_prompt` is called on every frame.)

## What should happen

Phase doc Fact 4: "A new `Response` variant may hit the client's frame matches. There, an `ApprovalPrompt` is answered `Deny` for now, until phase 04b draws the panel." The chat client's frame dispatch (`handle_stream_frame`) answers an `ApprovalPrompt` with `Request::ApprovalResponse { id, answer: Deny }` at once.

## Root cause

The arm was added to the inner handler's match (which has its own `_ => {}` at line 119, so the compiler never asked for it), not to the dispatch that routes frames to that handler.

## Definition of done

- [x] `awk '/^async fn handle_stream_frame\(/,/^}$/' src/cli/commands/stream_ask.rs | grep -c 'Response::ApprovalPrompt'` prints a number other than `0` (today `0`), and that arm sends the `Deny` reply. No unreachable `ApprovalPrompt` arm is left behind.
- [x] The four gates pass.
