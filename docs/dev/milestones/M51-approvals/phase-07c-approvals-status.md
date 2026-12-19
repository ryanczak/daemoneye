# Phase 07c — approvals-status: the status bar's grants and YOLO badge from a daemon push

**Milestone:** M51 — One approval gate
**Status:** in-progress
**Drafted:** 2026-12-19
**Depends on:** phases 07a (the view) and 07b (`SessionApproval` gone)
**Estimated diff:** about +400 lines, most of it tests. One IPC variant, one push helper, one client mapping, and a badge.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-19 — drafted (todo).
- 2026-12-19 — started (in-progress).

## Goal

Since phase 07b the status bar's grants segment stays at its default, which is hidden, because nothing feeds it. After this phase the daemon pushes the session's `ApprovalState`, and the bar draws it.

1. **`Response::ApprovalState { state: ApprovalState }`** is a new variant. A new `push_approval_state(state: &DaemonState, session_id: &str)` in `src/daemon/server/approvals.rs` builds the view (`view::approval_state` from `crate::config::current().approvals` and the session's `approvals`) and sends it to that session's presence connections through `crate::daemon::counters::presence_push_to_session`. An unknown session or a ghost id pushes nothing.
2. **The daemon pushes at three points:**
   - at the chat attach, next to `record_attach_counters` in `src/daemon/server/chat_presence.rs`;
   - after `handle_approvals` runs a command;
   - after each chat turn, once `stream::run_conversation_loop` returns in `src/daemon/server/ask.rs` (a prompt answer may have recorded a grant), for an interactive session.
3. **The client.**
   - `chat_presence.rs` forwards the frame as `PresencePush::Approvals(ApprovalState)`.
   - The chat loop's push arm (beside `PresencePush::Counters` in `chat_loop.rs`) sets `sb.grants = GrantSummary::from_state(&state)`.
   - When YOLO turns on (the previous `sb.grants.yolo` was false and `state.yolo` is true), it commits one notice line: `⚠ ` followed by `crate::daemon::approval::command::YOLO_WARNING`.
4. **`GrantSummary`** (`src/cli/status_grants.rs`) gains `yolo: bool` and `from_state(&ApprovalState) -> GrantSummary`. Only the **session's** grants count; a config `allow` is not a grant. The rules:
   - **`cmds`.** `regular` = `commands`'s mode is `allow` or `safe` (any source). `sudo` = `sudo`'s mode is `allow` with source `session`. Map them as today: (true, true) → `All`, (false, true) → `Sudo`, (true, false) → `Auto`, (false, false) → `Gated`. So the default config, where `commands` is `safe`, stays `Auto` and hidden.
   - **`scripts`, `runbooks`, `files` (the `file_edits` gate) and `agents`.** `All` when the gate reads `allow` / `session`. Otherwise `Named(n)` for `n` scopes other than `*`. Otherwise `None`.
   - **`schedules` and `deletes`.** True when the gate reads `allow` / `session` or has a scope.
   - **`hosts`.** The distinct scopes of `remote_commands` and `remote_sudo`.
   - **`yolo`.** `state.yolo`.
5. **The YOLO badge.** While `yolo` is true, `is_default()` is false, and `grants_parts` puts a `YOLO` part first: the text `YOLO` in both forms, in `palette.red()`, at a new `RANK_YOLO: u16 = 21` in `status_bar_fit.rs`, above `RANK_STATE`. The fit drops the lowest ranks first, so the badge is the last part dropped. The rest of the segment is unchanged.

## You have 1200 turns (max_turns). Use them efficiently.

**Make the first edit by turn 5:** the `Response::ApprovalState` variant in `src/ipc.rs`. Edit order: the variant → the push helper and its three call sites → the client forwarding → `GrantSummary` → the badge → the chat loop arm. Run `cargo build` after each.

## Facts (checked at drafting against `3129b440`)

1. **The presence seams.**
   - `crate::daemon::counters::presence_push_to_session(&state.presence, session_id, &Response) -> usize` serialises the frame and `try_send`s it to each of the session's connections.
   - A test registers a connection with `state.presence.register("s1", conn)`, where `conn` is a `PresenceConnection { push: tx }` built from its own `tokio::sync::mpsc::channel::<String>(8)`. Keep the receiver and read the pushed JSON line from it. (`PresenceConnection::test_conn()` drops its receiver, so it cannot be read.)
2. **The client side.**
   - `chat_presence.rs`'s tests already show a fake daemon frame forwarded as a push: `parked_presence_forwards_session_counters_frames`. Copy that pattern.
   - `status_bar_line(model, now, palette, width)` in `src/cli/status_bar.rs` renders the bar.
   - `StatusModel.grants` is the `GrantSummary`.
3. **The status bar tests are at their cap.** `src/cli/status_bar_tests.rs` is on `tests/hygiene_allowlist.txt` at 2008 lines and may not grow. Put the new status tests in a new `src/cli/status_grants_tests.rs`, declared from `status_grants.rs` with `#[cfg(test)] #[path = "status_grants_tests.rs"] mod tests;`. Its existing tests build `GrantSummary` field by field, and they keep compiling once `yolo` is added if each literal gains `yolo: false` or uses `..Default::default()`. **Change no assertion in them.**
4. **Layering.** `cli` is the top layer, so it may name `crate::daemon::approval::command::YOLO_WARNING` and `crate::daemon::approval::view::approval_state` (`tests/layering.rs`).
5. **HOME guard.** A test that reaches `log_event` or the config takes `crate::test_home()` **once**; it is not reentrant, and a test that hangs is deadlocked on a second guard, not slow.
6. **Lint fix.** The hook deletes imports that only tests use. Import test-only items inside the test module.
7. **Caps.**
   - `status_bar.rs` is 731 lines, including inline tests. Keep its production lines under 800, or put the badge code in `status_grants.rs` (213 lines).
   - `server/ask.rs` and `server/chat_presence.rs` gain a line each.
8. **Timing.** `cargo build` takes about 40 s; the full suite takes about 4 minutes.

## Closed file list

- `src/ipc.rs`, `src/ipc_tests.rs`
- `src/daemon/server/approvals.rs` and its tests, `src/daemon/server/chat_presence.rs`, `src/daemon/server/ask.rs`
- `src/cli/commands/chat_presence.rs`, `src/cli/commands/chat_loop.rs`
- `src/cli/status_grants.rs`, the new `src/cli/status_grants_tests.rs`, `src/cli/status_bar_fit.rs`, and `src/cli/status_bar.rs` only if the badge needs it
- `src/cli/status_bar_tests.rs` and `src/cli/status_bar_snapshot_tests.rs`, only to add `yolo` to `GrantSummary` literals
- This phase doc, and the M51 README row

## Tests (named; none exists today)

- `the_approval_state_push_reaches_the_session` (`server/approvals.rs` tests):
  - Set YOLO on session `s1` and register a connection. `push_approval_state` sends one `Response::ApprovalState` whose `state.yolo` is true.
  - An unknown session and a ghost id push nothing.
- `the_approvals_request_pushes_the_new_state`. `handle_approvals` with `yolo on` also pushes `ApprovalState` with `yolo` true to the registered connection.
- `parked_presence_forwards_approval_state_frames` (`cli/commands/chat_presence.rs`). An `ApprovalState` frame arrives as `PresencePush::Approvals`.
- `the_grant_summary_reads_the_daemons_state` (`status_grants_tests.rs`). Build each `ApprovalState` with `view::approval_state`:
  - Defaults give `is_default()`.
  - A whole-gate session grant of `scripts` gives `scripts == Scope::All`.
  - Two scoped `scripts` grants give `Named(2)`.
  - `scripts = "allow"` in the config alone gives `Scope::None`.
  - Two `remote_commands` scopes give `hosts == 2`.
  - The session's YOLO on gives `yolo` and not `is_default()`.
- `the_yolo_badge_shows_at_every_width`. With `grants.yolo` true, the text of `status_bar_line` contains `YOLO` at width 200 and at width 30.
- `yolo_notice_fires_only_when_yolo_turns_on`. This tests a pure `yolo_notice(was_on: bool, state: &ApprovalState) -> Option<String>` in `chat_loop.rs`:
  - (false, on) → `Some`, containing `restart`;
  - (true, on) → `None`;
  - (false, off) → `None`.

## Mutation checks (run each once; copy the file first, restore from the copy, and confirm with `cmp`; the named, kept test must FAIL)

1. `from_state` leaves `yolo` false → `the_grant_summary_reads_the_daemons_state` fails.
2. `from_state` counts a config `allow` as `Scope::All` → `the_grant_summary_reads_the_daemons_state` fails.
3. The badge part takes `RANK_GRANT_DETAIL` instead of `RANK_YOLO` → `the_yolo_badge_shows_at_every_width` fails.
4. `yolo_notice` ignores `was_on` → `yolo_notice_fires_only_when_yolo_turns_on` fails.
5. `handle_approvals` skips the push → `the_approvals_request_pushes_the_new_state` fails.
6. `chat_presence.rs` drops `ApprovalState` frames → `parked_presence_forwards_approval_state_frames` fails.

**Do not report a mutation as failing unless the kept, named test is what failed.**

## Spec

1. **Break down.** Make the first edit by turn 5, then seed tasks per the edit order.
2. **Implement** the push, the client side, the badge and the six tests.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run every mutation check.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in the_approval_state_push_reaches_the_session the_approvals_request_pushes_the_new_state parked_presence_forwards_approval_state_frames the_grant_summary_reads_the_daemons_state the_yolo_badge_shows_at_every_width yolo_notice_fires_only_when_yolo_turns_on; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `grep -c 'push_approval_state' src/daemon/server/chat_presence.rs src/daemon/server/ask.rs` prints at least `1` for each file.
3. `grep -c 'RANK_YOLO' src/cli/status_bar_fit.rs` prints `1`.
4. (Preservation) `grep -c 'test src/cli/status_bar_tests.rs 2008' tests/hygiene_allowlist.txt` prints `1`; the file does not grow.
5. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- `Response::ApprovalState` (an added variant, so no protocol bump).
- The new test file.
- No new dependency.

## Out of scope

- A push on `daemoneye reload` when `[approvals]` changes. The next turn's push carries it.
- The diff styling (07d).
- Docs (08).

## Update Log

### Update — 2026-12-19 09:03 (started)

Work on phase 07c has begun: the `Response::ApprovalState` variant, the
`push_approval_state` helper and its three call sites, the client forwarding,
`GrantSummary::from_state`, the YOLO badge, and the six named tests are in;
verification and mutation checks are running.
