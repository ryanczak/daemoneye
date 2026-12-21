# Bug 2 on phase-02a: one named test checks less than its spec, and one existing assertion was loosened

**Severity:** minor
**Status:** fixed (architect takeover, 2026-12-20)
**Filed:** 2026-12-20

## What's wrong

Measured at 53f11d0a.

1. `an_allow_names_its_source_to_the_client` (`src/daemon/approval/ask_tests.rs`) checks the id, `where_label` and `lines` only for the config and `safe` cases. For the session grant and YOLO it checks the source alone. With `send_approved` changed to send empty `lines` for those two sources, the test still passes: `test result: ok. 1 passed; 0 failed`. It also counts only `ToolApproved` frames, so an extra frame of another kind goes unseen.
2. `the_restart_route_carries_the_turns_human` (`src/daemon/executor/dispatch_config_tests.rs:820`) asserted that the client received nothing. It now asserts only that no `ApprovalPrompt` came, and skips lines that do not parse. A `CredentialPrompt`, a `ToolResult` or a broken frame would pass.

## What should happen

1. The phase doc's Tests section: "exactly one frame each, `ToolApproved` with the call's id, the right `source`, and the call's `where_label` and `lines`", for all four sources.
2. Fact 2: drop the `ToolStarted`, `ToolApproved` and `ToolFinished` frames, and keep every assertion as it is.

## Root cause

1. The four cases were written as separate blocks, and the last two copied only the source assertion.
2. The test reads the raw writer. The file's `frames` helper, which already drops the three kinds, was not used for it.

## Definition of done

- [ ] Mutation check 6 of the phase doc fails `an_allow_names_its_source_to_the_client`. Today that test passes under it.
- [ ] In all four cases the whole frame list has length 1.
- [ ] `grep -c 'matches!(r, Response::ApprovalPrompt(_))' src/daemon/executor/dispatch_config_tests.rs` prints `0` (today `1`), and the test asserts that no frame other than the three kinds was sent.
- [ ] The four gates pass.
