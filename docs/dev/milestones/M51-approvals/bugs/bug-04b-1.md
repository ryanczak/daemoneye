# Bug 1 on phase-04b: the floor line tells the user `[A]` grants the session, but a floor prompt never offers a grant

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-18)
**Filed:** 2026-12-18

## What's wrong

`approval_panel_body` (`src/cli/commands/stream_prompts_approval.rs:20-24`) writes this line on every floor frame:

```rust
if frame.floor {
    body.push_str(
        "  ⚠ this gate is always asked — [A] approves for this session ([approvals])\n",
    );
}
```

The daemon never offers a session grant on a floor ask. `session_offer` (`src/daemon/approval/ask.rs:149-161`) returns `None` whenever `floor` is set:

```rust
fn session_offer(call: &GateCall, floor: bool) -> Option<String> {
    if floor || !call.request.gate.grantable() {
        return None;
    }
```

So on every real floor prompt — credentials, `[approvals]` edits, restart, new hosts, the sandbox escape — the answer line reads `[Y]es  [N]o  or type to redirect` (no `[A]`), while the body above it says `[A] approves for this session`. A user who presses `a` gets `Once`, not the session grant the panel promised. These are the highest-stakes prompts in the milestone, and the text misstates what the floor means: the floor exists so that it is asked **every** time.

Measured at review with a throwaway probe test (added to a copy of the file, run, file restored from the copy, `cmp` clean) on the frame the daemon actually sends for a floor ask (`floor: true`, `session_offer: None`):

```
BODY<<  set models.x.api_key
  ⚠ this gate is always asked — [A] approves for this session ([approvals])
ANSWER_A=Once
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4803 filtered out; finished in 0.00s
```

The phase's tests did not catch it because their fixture pairs `floor: true` with `session_offer: Some("file_edits")` (`stream_prompts_approval.rs` `tests::frame`), a combination `run_gate` never sends.

## What should happen

Phase doc § What to build: "when `floor`, a line saying the gate is always asked, which names `[approvals]`". Milestone README § decisions 1 and "Precedence": the floor is always asked; YOLO, a config `allow` and a session grant do not lift it. The floor line says the gate is always asked and names `[approvals]`, and says nothing about `[A]` or a session grant.

## Root cause

The line's wording was written against the test fixture (an offer present on a floor frame) rather than against `run_gate`'s `session_offer`, which withholds the offer on every floor ask.

## Definition of done

- [x] `grep -c 'approves for this session' src/cli/commands/stream_prompts_approval.rs` prints `0` (today `1`).
- [x] `grep -qE "fn a_floor_body_offers_no_session_grant\b" src/cli/commands/stream_prompts_approval.rs || echo missing` prints nothing (today `missing`). The test builds the frame a floor ask sends — `floor: true`, `session_offer: None` — and asserts the body contains `[approvals]` and contains neither `[A]` nor `this session`.
- [x] `cargo test --lib cli::commands::stream::prompts_approval 2>&1 | grep 'test result'` prints one line containing `ok. 4 passed`.
- [x] The four gates pass: `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`.
