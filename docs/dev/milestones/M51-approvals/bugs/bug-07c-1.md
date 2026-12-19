# Bug 1 on phase-07c: the push tests hang on a missing push and assert nothing for an unknown session or a ghost; an unknown session gets a default state pushed

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-19)
**Filed:** 2026-12-19

## What's wrong

Measured at `15c20594`. The four gates are green, and the phase doc's six mutations each make their named test FAIL. Three findings, each checked against the tree:

1. **A missing push hangs `the_approval_state_push_reaches_the_session`; it does not fail it.** `src/daemon/server/approvals_tests.rs:142` reads the push with `let line = rx.recv().await.expect("the push arrives");`, with no bound. The registry holds the sender, so the channel never closes. The reviewer's mutation, `push_approval_state` with its `presence_push_to_session` call removed, left the test running past `timeout 120` (exit 124, "has been running for over 60 seconds"), not failing. The sibling test `the_approvals_request_pushes_the_new_state` bounds its read with a 5 s `tokio::time::timeout` and fails in 5 s under mutation 5. That is the shape every pushed-frame read needs.
2. **The "pushes nothing" half of the test asserts nothing.** `approvals_tests.rs:149-158`:
   ```rust
   assert_eq!(push_approval_state(&state, "missing"), (), "an unknown session pushes nothing");
   assert_eq!(push_approval_state(&state, "ghost-x-0"), (), "a ghost id pushes nothing");
   ```
   `push_approval_state` returns `()`, so both asserts compare `()` with `()`. No connection is registered for either id, so nothing could be observed anyway. Reviewer mutation: delete the ghost check (`if crate::daemon::is_ghost_session_id(session_id) { return; }`) from `push_approval_state`. The test still passes (`ok. 1 passed`).
3. **An unknown session does get a push: `ApprovalState::default()`.** `src/daemon/server/approvals.rs:20-32` builds the view with `store.get(session_id).map(…).unwrap_or_default()`, then calls `presence_push_to_session` either way. Goal 1 says "An unknown session or a ghost id pushes nothing", and the function's own doc comment says so too. The default state has no gates, and the client's `GrantSummary::from_state` reads an absent `commands` gate as `CmdGrant::Gated`. So a client that received it would light the grants segment as gated, which is a wrong reading of the session.

Accepted deviations, recorded here so they are not re-raised:

- `src/ipc_types.rs` (+1, the `kind()` arm for `Response::ApprovalState`) is outside the closed file list. The exhaustive match forces it.
- `src/cli/status_bar_tests.rs` stays at 2008 lines because two blank lines were removed (after `busy_model` and inside `wide_form_carries_the_words`). No assertion changed; only `yolo: false` was added to the two literals. The Update Log's note that "`deletes: true,`" was removed is wrong, and the fix should correct it.
- The ask.rs `send_turn_limit_error` helper, extracted to keep `handle_ask` under the 150-line cap, keeps the refusal text unchanged.

## What should happen

- Every test that reads a pushed frame bounds the wait, with `try_recv` or a `tokio::time::timeout`. A missing push is then a failure within seconds, not a hang.
- `push_approval_state` sends nothing to a session the store does not hold, and nothing to a ghost id, even when a presence connection is registered under that id.
- A test registers a connection with a kept receiver under each of those ids: an id with no session entry, and a `ghost-` id that **does** have a session entry, so the ghost check is what stops it. It calls `push_approval_state` for each and asserts that nothing arrived (`try_recv()` is `Err(TryRecvError::Empty)`).
- The Update Log pastes each mutation's `FAILED` test name and its `test result:` line (Spec step 4). Today it says only "All six mutation checks ran".

## Root cause

1. The first test copied the channel read without the timeout its sibling has.
2. "Pushes nothing" was written as a statement about the return value, which is `()`, rather than about the channel.
3. `unwrap_or_default()` turns "no such session" into "a session with nothing set", and the push below it is unconditional.

## Definition of done

- [ ] `grep -cE 'rx\.recv\(\)\.await' src/daemon/server/approvals_tests.rs` prints `0`. Today it prints `1`.
- [ ] `grep -cE '^\s*\(\),$' src/daemon/server/approvals_tests.rs` prints `0`. Today it prints `2`.
- [ ] `grep -rqE "fn an_unknown_session_or_a_ghost_gets_no_push\b" src/daemon/server || echo missing` prints nothing. Today it prints `missing`.
- [ ] New mutation 7 (remove the `presence_push_to_session` call from `push_approval_state`) makes `the_approval_state_push_reaches_the_session` FAIL, exit 101 under `timeout 120`, not 124.
- [ ] New mutation 8 (remove the ghost check from `push_approval_state`) makes `an_unknown_session_or_a_ghost_gets_no_push` FAIL.
- [ ] New mutation 9 (push `ApprovalState::default()` for a session the store does not hold, as today) makes `an_unknown_session_or_a_ghost_gets_no_push` FAIL.
- [ ] Mutations 1–6 still fail their named tests.
- [ ] `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass.
