# Bug 1 on phase-04a: an `[A]` answer to a whole-gate request records the label "this session" as a scope, so the grant never covers the gate

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-18)
**Filed:** 2026-12-18

## What's wrong

`prompt_and_read` in `src/daemon/approval/ask.rs` records the grant from the **offer label**, not from the request's scope:

```rust
// src/daemon/approval/ask.rs:279-284
if let Some(scope) = offer {
    ...
    let _ = entry.approvals.grant(gate, Some(scope));
```

For a whole-gate request (`GateRequest::new(gate)`, `scope: None`), `session_offer` (ask.rs:152) returns the label `Some("this session")`. The grant is then recorded as the scope `"this session"`. `SessionGrants::covers` (`src/daemon/approval/gate.rs:269-276`) treats a `Some(granted)` grant as covering only that exact scope, so the next whole-gate request (`scope: None`) is not covered and prompts again.

Measured at review with a probe test appended to `ask_tests.rs` (removed afterwards): `commands = "ask"`, a whole-gate `commands` request, a `Session` answer, then a second whole-gate `commands` request on an empty reader:

```
assertion `left == right` failed: a whole-gate [A] 'this session' grant covers the next whole-gate request; frames: [ApprovalPrompt(ApprovalPromptFrame { id: "call-1", gate: "commands", ... session_offer: Some("this session") })]
  left: None
 right: Some(Approved(Session))
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4798 filtered out; finished in 0.01s
```

The second call sent a fresh `ApprovalPrompt` and hit EOF (`Err`) instead of returning `Approved(Session)`. Every whole-gate `[A]` the user gives (`commands`, `scripts`, `mcp`, …) would be silently forgotten.

## What should happen

Phase doc § What to build: "`Session` → record the grant (gate, scope) in the session under the lock". The grant recorded is the **request's** scope: `None` (whole gate) for a whole-gate request, `Some(path)` for a scoped one. The label "this session" is only what the panel shows. A `Session` answer when no offer was made still records nothing.

## Root cause

The offer label and the grant scope are two different things that happen to be equal for a scoped request; ask.rs uses the label for both. `a_session_answer_records_a_grant` exercises only scoped requests (`/etc/hosts`, `/etc/passwd`, `s0`), so no test holds the whole-gate case.

## Definition of done

- [x] A new test `a_whole_gate_session_answer_covers_the_gate` in `src/daemon/approval/ask_tests.rs`: `commands = "ask"`, a whole-gate `commands` request answered `Session` returns `Approved(User)`; a second whole-gate `commands` request then returns `Approved(Session)` and writes no frame; and a scoped `commands` request (any scope) is covered too (`Approved(Session)`, no frame). Run it against the current tree first: it FAILS (paste the `test result:` line).
- [x] `cargo test --lib daemon::approval::ask 2>&1 | grep 'test result'` prints one line containing `ok. 8 passed`.
- [x] `a_session_answer_records_a_grant` and `the_session_offer_follows_the_gate` still pass unchanged (the offer label stays "this session").
- [x] The four gates pass.
