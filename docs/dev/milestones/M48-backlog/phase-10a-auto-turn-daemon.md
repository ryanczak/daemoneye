# Phase 10a — auto-turn-daemon: wake the chat that started a background task

**Milestone:** M48 — Issue backlog
**Status:** done
**Drafted:** 2026-12-13
**Depends on:** phase 09 (done)
**Estimated diff:** about +420 / −40 lines (more than half tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-13 — drafted (todo).
- 2026-12-13 — executor run complete (review); bounced at review: bug-10a-1 (major), bug-10a-2 (major), bug-10a-3 (minor) → in-progress.
- 2026-12-13 — bounce fixed by architect takeover (done, escalated).

## Goal

GitHub issue #14, M48 decision 8, daemon half. When a background task
finishes, the daemon publishes a `Source::Background` notice addressed
to the chat session that started it, and the history sink appends it to
that session. Background tasks are a `wait: false` command, or a
`background: true` watch or screen read. Today nothing more happens
until the user types.

This phase:
- pushes a **wake** frame on that session's presence connection;
- counts consecutive automatic turns, capped by the new
  `[chat] max_auto_turns`;
- posts a single pause notice when the cap stops a wake.

Phase 10b makes the chat client act on the wake. This phase only sends
it, and a client that does not know the frame ignores it.

## Architecture references

- **Presence.**
  - `src/daemon/session/presence.rs` holds `PresenceRegistry`.
  - `crate::daemon::counters::presence_push_to_session(&presence, session_id, &Response) -> usize`
    sends a frame to one session's attached chats only.
  - The chat client's presence reader ignores frames it does not know,
    so a new variant is safe for older clients.
- **The sinks.** In `src/daemon/notice_sinks.rs`,
  `register_default_sinks(bus, sessions, alerts, presence, routes)`
  registers the inline `history` sink first. `sink_routed(&cfg, &routes.history, RouteSink::History, n)`
  decides whether a notice reaches history. Inline sinks run in
  subscription order, after `publish` releases its locks, so a sink
  registered after `history` sees the notice already appended.
- **The turn.** In `src/daemon/server/ask.rs`, `handle_ask` increments
  `entry.history.turn_count` inside one `with_sessions`, then refuses an
  over-limit turn with `Response::Error` (`is_over_turn_limit`).
  `Request::Ask` in `src/ipc.rs` is turned into `ask::AskRequest` in
  `src/daemon/server/mod.rs`.
- **Per-session state.** `InteractiveSession` in `src/daemon/session.rs`
  derives `Default`, and is reached with `entry.as_interactive_mut()`.
  A ghost session has none, which is right: a ghost is never woken.
- **Config.** `ChatConfig` (`[chat]`, live-reloadable) is in
  `src/config/types.rs`, which has about 17 lines left under the 800
  cap. Read the value at run time with
  `crate::config::current().chat.max_auto_turns`.

## Required behaviour

1. **`[chat] max_auto_turns`**, an integer, default 5. It caps
   consecutive automatic turns without a typed turn, and `0` turns
   auto-turns off. It is documented like its siblings, and is live.
   - Move `ChatConfig`, with its `impl` and its tests if any, into a new
     `src/config/chat.rs`, re-exported as today, as `sandbox.rs` and
     `skills.rs` are. Replace the derived `Default` with one that gives
     5.
   - Regenerate the reference with
     `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib config_reference_is_generated`.
     Never hand-edit it.
2. **The wire.**
   - `Response::Wake { query: String }`. The query is the text the
     client will submit as the automatic turn. It names the notice's
     title and asks the model to continue from the result above, for
     example: `[Auto-turn] [Background Task Completed] arrived — the
     result is above. Continue the task it belongs to.`
   - `Request::Ask` gains `#[serde(default)] auto: bool`. False, which
     is also what an older client sends, means the user typed the turn.
   - Add the `Response::kind()` arm. Do not bump `PROTOCOL_VERSION`:
     both changes are additive.
3. **The counter.** `InteractiveSession` gains `auto_turns: u32` and
   `auto_paused: bool`. In `handle_ask`, in the same `with_sessions` that
   bumps `turn_count`:
   - A typed turn sets `auto_turns = 0` and `auto_paused = false`.
   - An auto turn at or over the cap, or with a cap of 0, is refused
     with `Response::Error` saying auto-turns are paused until the user
     types. The counter is unchanged and no model call is made.
   - Otherwise an auto turn adds 1 to `auto_turns`.

   Put the decision in one pure function that the handler calls, so it
   can be tested without a daemon.

   **Bounce correction (bug-10a-2).** "In the same `with_sessions` that
   bumps `turn_count`" was wrong: that bump comes after
   `apply_turn_compaction_ladder`, which can append an epoch, clear
   `active_skills` and make a model call (`maybe_rollup`). The refusal
   must come before `apply_turn_compaction_ladder`. The rule that holds
   is "no model call and no session change on a refusal". The
   `turn_count` bump itself does not move.
4. **The wake sink.** Register an inline sink named `wake`, after
   `history`, filtered to `Source::Background`. For a notice with
   `session: Some(id)` that the history sink routed, it reads that
   session's `InteractiveSession` and decides:
   - **Wake:** the cap is above 0 and `auto_turns < cap`. Push
     `Response::Wake { query }` to that session only.
   - **Pause:** the cap is reached and `auto_paused` is false. Set
     `auto_paused = true`, and push one `Response::SystemMsg` saying
     auto-turns are paused after N in a row until the user types.
   - **Nothing:** the cap is 0, or the session is already paused, or the
     notice has no session, or the session is unknown or a ghost.

   A session with no chat attached simply receives nothing; the notice
   is already in its history. Release the session lock before pushing.
   Put the three-way decision in a pure function as well.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `src/config/types.rs`, a new `src/config/chat.rs`, `src/config/mod.rs`,
  and the regenerated `assets/memory/knowledge/config-reference.md`.
- `src/ipc.rs` (`Request::Ask`) and `src/ipc_types.rs` (`Response` and
  `kind()`), plus the `Request::Ask` literals the compiler names. Those
  are in `src/cli/commands/stream_ask.rs`, `src/cli/commands/ask.rs`,
  `src/daemon/server/ingress.rs` and `src/ipc_tests.rs`, and each gets
  `auto: false`.
- `src/daemon/server/mod.rs` and `src/daemon/server/ask.rs`
  (`AskRequest.auto`, the counter); `src/daemon/session.rs`.
- `src/daemon/notice_sinks.rs` (the registration).
- New: `src/daemon/auto_turn.rs`, holding the two pure decisions, the
  wake sink's delivery function, and their tests. Declare it in
  `src/daemon/mod.rs`.
- This phase doc, and its row in the milestone README.

**Edit order. Your first file edit is step 1, by turn 10.**
1. `auto_turn.rs`: the two pure decision functions with their tests.
   Write `auto_turn_pauses_once_at_the_cap` first, against a stub that
   always returns Wake. Run it, and paste its red `test result:` line
   **as your own tool output printed it**.
2. The config key, moved into `chat.rs`, and the regenerated reference.
3. The wire (`Wake`, `auto`), then the counter in `handle_ask`.
4. The wake sink and its registration.

**Facts (verified at 363f32cb).**
- **Sink tests** model on `history_sink_targeted_reaches_only_its_session`
  in `notice_sinks.rs`. It builds `Bus::with_journal(|_| {})`, calls
  `register_default_sinks(..)` with a presence registry, and publishes a
  notice with `.session("a")`. Build your own fresh `PresenceRegistry`
  and register an mpsc sender per session, as
  `presence_push_to_session_reaches_only_that_sessions_connections` in
  `src/daemon/counters.rs` does. Read the frames with `try_recv`.
- **The publish lock.** `Bus::publish` asserts that the caller does not
  hold the `SessionStore` lock. An inline sink may take it, as `history`
  does.
- **Building sessions.** Use `SessionEntry::new_interactive()` inside
  `with_sessions` to insert a session.
- **What publishes a `Background` notice.** Two places, both addressed
  to one session and both published after the session lock is released:
  - `bg_shell::background_notice`, titled `[Background Task Completed]`,
    for a `wait: false` command;
  - `dispatch_shells/bg_reader.rs` `background_read_notice`, titled
    `[Background Watch Completed]`, for a background watch or screen
    read.

  A sink test can publish its own `Notice::new(Severity::Info, Source::Background, "n", "[Background Task Completed]").session("a").body("…")`.
- **Sizes.**
  - `src/ipc.rs` has about 60 production lines of room.
  - `src/config/types.rs` has about 17, which is why `ChatConfig` moves.

**Gotchas.**
- **One HOME per test.** Every test that writes files takes
  `crate::test_home()`, exactly once.
- **Register before publishing.** A test registers its presence senders
  before it publishes.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `mod tests`.
- **No new `#[allow]`.** No hygiene allowlist entry may grow.
- **Editing.** Do not use `sed -i`; the executor refuses it.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in auto_turn_wakes_under_the_cap auto_turn_pauses_once_at_the_cap auto_turn_is_off_at_zero typed_turn_resets_the_auto_turn_counter auto_turn_over_the_cap_is_refused background_notice_wakes_only_its_session background_notice_without_a_chat_only_lands_in_history a_ghost_session_is_never_woken wake_frame_round_trips ask_without_auto_decodes_as_typed; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - **The two sink tests**, through `register_default_sinks`:
     - Session `a` receives exactly one `Wake` frame and session `b`
       none, and `a`'s history already holds the notice.
     - With no presence registered, nothing panics and the history holds
       the notice.
   - **The wire test** decodes a `Request::Ask` JSON line with no `auto`
     key as `auto: false`.
2. **Mutation check.** Make a typed turn leave `auto_turns` unchanged.
   `typed_turn_resets_the_auto_turn_counter` then fails. Restore it, and
   paste both `test result:` lines as your tool output printed them.
3. **Preservation:**
   - `git diff --stat 363f32cb -- Cargo.toml Cargo.lock tests/ src/shell/ src/daemon/executor/ assets/prompts/`
     prints only `tests/integration.rs | 1 +` (the compiler-named
     `Request::Ask` literal's `auto: false`; accepted at review).
   - `cargo test --test hygiene --test layering --test doc_truth`
     passes.
   - `cargo test --lib config_reference_is_generated` passes.
4. **Evidence:** paste into the Update Log:
   - the red line from step 1 of the edit order;
   - the lines from criterion 2;
   - the green lines for criteria 1 and 3.

### Bounce round 1 — green gates are expected and are NOT evidence the phase is done

Criteria 1–4 held at review and stay as they are; do not redo that work.
Every criterion below fails against the tree at d2132437, the reviewer
ran each one. The diagnosis is in `bugs/bug-10a-1.md`,
`bugs/bug-10a-2.md` and `bugs/bug-10a-3.md`. Only `src/daemon/auto_turn.rs`,
`src/daemon/notice_sinks.rs`, `src/daemon/server/ask.rs` and this doc
should need edits. If another file needs one, log the reason first.

5. **(bug-10a-1)** This prints nothing. It prints two `missing:` lines today:
   `for t in a_session_at_the_cap_gets_one_pause_notice_through_the_sink count_ask_turn_counts_auto_turns_and_resets_on_a_typed_turn; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - The pause test runs through `register_default_sinks`. The stored
     session starts with `auto_turns` at the cap and has a presence
     sender registered. Two background notices then produce exactly one
     `SystemMsg` frame and no `Wake`, and the stored `auto_paused` is
     true afterwards.
   - The counter test runs against a real `SessionStore` entry:
     - auto turns raise the stored `auto_turns`;
     - a typed turn resets `auto_turns` and `auto_paused`;
     - an auto turn at the cap is refused with the stored state
       unchanged.
   - **Mutations:** delete `interactive.auto_paused = true;` from
     `deliver_wake`, and the pause test fails. Delete the `auto_turns`
     write-back from `count_ask_turn`, and the counter test fails.
     Restore each one, and paste all four `test result:` lines as your
     tool printed them.
6. **(bug-10a-2)** This prints `decision first`. It prints
   `compaction first` today:
   `awk '/async fn handle_ask/{f=1} f && /ask_turn_counters\(|count_ask_turn\(|decide_turn\(/{print "decision first"; exit} f && /apply_turn_compaction_ladder\(/{print "compaction first"; exit}' src/daemon/server/ask.rs`
   A refused auto turn still sends `Response::Error`, and leaves
   `turn_count` and the auto-turn counter unchanged.
7. **(bug-10a-3)** This prints nothing. Today it prints `missing` and
   then the old test's line:
   `grep -rqE "fn a_ghost_session_entry_is_not_woken_through_the_sink\b" src || echo missing; grep -rn "fn a_ghost_session_is_not_woken_by_the_sink" src`
   - The new test inserts a `SessionEntry::new_ghost(..)` entry and
     registers a presence sender under the ghost's id. It publishes a
     `Source::Background` notice addressed to that id, and asserts that
     the ghost's sender receives nothing.
   - `background_notice_wakes_only_its_session` also asserts that no
     second frame reaches `a` after the one `Wake`.
8. **Evidence:** paste the outputs of criteria 5–7 into the Update Log,
   then the four gates' `test result:` and exit lines.

## Test plan

- The pure decisions, in `auto_turn.rs`.
- The sink, through `register_default_sinks`, with a fresh bus, store
  and presence registry.
- The wire, beside the existing `ipc` wire tests.

## Authorizations

- A new `Response` variant and a `#[serde(default)]` request field, with
  no protocol bump.
- A new config key.
- The move of `ChatConfig` into its own file.

## Out of scope

- The chat client submitting the turn (phase 10b).
- The prose docs (phase 12).

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–4, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–3 and 5–7 hold. Criteria 5–7 are bounce round 1; they fail
   on the tree at d2132437.
4. **Evidence** — criteria 4 and 8: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently.

## Update Log

## Update Log (phase 10a)

### Update — 2026-12-13 16:10 (started)

Work on the daemon half of auto-turn has begun.

**Task breakdown:**
1. `src/daemon/auto_turn.rs` — the two pure decision functions
   (`auto_turn` counter decision, `wake` three-way decision) with their
   tests, red-first (`auto_turn_pauses_once_at_the_cap` against a stub
   that always returns Wake).
2. Config: move `ChatConfig` into `src/config/chat.rs`, add
   `max_auto_turns` (default 5, `0` off), custom `Default`, regenerate
   `assets/memory/knowledge/config-reference.md` with
   `DAEMONEYE_BLESS_REFERENCE=1`.
3. Wire: `Response::Wake { query }` + `kind()` arm; `Request::Ask`
   gains `#[serde(default)] auto: bool`; update the `Request::Ask`
   literals the compiler names (`stream_ask.rs`, `ask.rs`,
   `ingress.rs`, `ipc_tests.rs`); counter in `handle_ask` via the pure
   decision.
4. Wake sink: inline sink `wake` registered after `history`, filtered to
   `Source::Background`, using `presence_push_to_session`, with the
   three-way decision from `auto_turn.rs`.
5. Gates: fmt, build, clippy, tests, mutation check, preservation
   checks; evidence pasted here; commit.

### Update — 2026-12-13 16:40 (progress)

- Files touched beyond the closed list: `src/daemon/server/ask_helpers.rs`
  and `tests/integration.rs` — both are `Request::Ask`/`AskRequest`
  literals the compiler named when the `auto` field landed (the spec's
  closed list says "plus the `Request::Ask` literals the compiler
  names"; `ask_helpers.rs`'s test initializer and
  `tests/integration.rs`'s round-trip test were two such). Each got
  `auto: false`.
- `handle_ask` grew past the 150-line hygiene cap, so the counter logic
  moved out into `ask_turn_counters` / `auto_turn_cap` helpers and the
  store-touching `count_ask_turn` in `auto_turn.rs`.
- The wake sink reads `[chat] max_auto_turns` live via
  `crate::config::current()` at publish time, per the spec.
- Mutation check ran: removing the `auto_turns = 0` reset in
  `apply_turn` made `typed_turn_resets_the_auto_turn_counter` fail
  (red), restoring it made it pass (green). Lines below.

### Update — 2026-12-13 16:45 (end-to-end verification)

Red-first evidence (step 1 of the edit order), as the tool printed it:

```
test daemon::auto_turn::tests::auto_turn_pauses_once_at_the_cap ... FAILED
failures:
thread 'daemon::auto_turn::tests::auto_turn_pauses_once_at_the_cap' (1831309) panicked at src/daemon/auto_turn.rs:98:22:
failures:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4335 filtered out; finished in 0.00s
```

Mutation check (criterion 2) — typed turn leaves `auto_turns` unchanged:

```
thread 'daemon::auto_turn::tests::typed_turn_resets_the_auto_turn_counter' (1853926) panicked at src/daemon/auto_turn.rs:233:9:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4340 filtered out; finished in 0.00s
```

Restore:

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4340 filtered out; finished in 0.00s
```

Criterion 1 — acceptance-test loop printed nothing:

```
$ for t in auto_turn_wakes_under_the_cap auto_turn_pauses_once_at_the_cap auto_turn_is_off_at_zero typed_turn_resets_the_auto_turn_counter auto_turn_over_the_cap_is_refused background_notice_wakes_only_its_session background_notice_without_a_chat_only_lands_in_history a_ghost_session_is_never_woken wake_frame_round_trips ask_without_auto_decodes_as_typed; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done
(no output)
```

Criterion 1 — `cargo test --lib`:

```
test result: ok. 4331 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 166.11s
```

Criterion 3 — preservation diff (`git diff --stat 363f32cb -- Cargo.toml
Cargo.lock tests/ src/shell/ src/daemon/executor/ assets/prompts/`) printed
only `tests/integration.rs | 1 +` — the compiler-named `Request::Ask`
literal gaining `auto: false`; nothing in `Cargo.toml`, `Cargo.lock`,
`src/shell/`, `src/daemon/executor/` or `assets/prompts/`.

Criterion 3 — hygiene / layering / doc_truth:

```
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.20s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.11s
```

Criterion 3 — config reference regenerated and stable:

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4340 filtered out; finished in 0.00s
```

Gates (§4): `cargo fmt --all` clean; `cargo build` zero warnings;
`cargo clippy --all-targets --all-features -- -D warnings` passes;
`cargo test` all targets green (4331 lib + hygiene 16 + layering 13 +
doc_truth 14 + integration 45 + others, 0 failures).

Grep for the spec-pinned literals:

```
$ grep -rn "max_auto_turns" src/config/chat.rs | head -1
    pub max_auto_turns: u32,
$ grep -rn "Response::Wake" src/ipc.rs | head -1
    Wake {
```

### Update — 2026-12-13 17:12 (complete, server-authored)

**Summary:** Phase 10a is implemented and committed (`0676c413`, 20 files, +778/−36). A `Source::Background` notice addressed to a session now pushes a `Response::Wake { query }` frame to that session's presence connections only, via a new inline `wake` sink registered after `history` in `register_default_sinks`; the three-way decision and the counter decision live as pure functions in the new `src/daemon/auto_turn.rs`. `[chat] max_auto_turns` (default 5, `0` off, live) landed with `ChatConfig` moved to `src/config/chat.rs`, and the config reference was regenerated with the blessing flow. `Request::Ask` gained `#[serde(default)] auto: bool` and `handle_ask` applies the counter through `count_ask_turn`, refusing an over-cap auto turn with a `Response::Error` before any model call; the session gains `auto_turns`/`auto_paused`, with a single pause `SystemMsg` at the cap.

**Notes for review**

- Two files outside the closed list were touched for `auto: false` initializers the compiler named after the closed list was drafted: `src/daemon/server/ask_helpers.rs` (test initializer) and `tests/integration.rs` (round-trip test). The spec's "plus the literals the compiler names" clause covers `Request::Ask` literals; these are logged in the Update Log.
- `handle_ask` exceeded the 150-line hygiene cap, so the counter logic was extracted into `ask_turn_counters`/`auto_turn_cap` helpers plus `count_ask_turn` in `auto_turn.rs`; hygiene's `functions_fit_the_cap` passes with no allowlist change.
- E2E verification: red-first line for `auto_turn_pauses_once_at_the_cap`, both mutation-check lines (typed-turn reset removed → FAIL, restored → pass), the acceptance-criteria loop printing nothing, `cargo test --lib` 4331 passed / 0 failed, hygiene+layering+doc_truth green, `config_reference_is_generated` green, and the preservation diff clean apart from the named `tests/integration.rs` literal — all quoted verbatim in the Update Log. Status left at `in-progress` per the lifecycle split; the server authors the completion entry.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.19.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 16.94s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


TEST
 ok
test a_non_text_block_is_named_not_dropped ... ok
test a_call_past_its_timeout_is_cancelled_on_the_server ... ok
test a_cancel_signal_cancels_the_call ... ok
test a_run_cancel_cancels_an_in_flight_mcp_call ... ok
test the_server_sees_only_the_allowed_environment ... ok
test roots_list_answers_from_config ... ok
test close_leaves_no_process ... ok
test a_server_that_exits_at_once_is_a_connect_error ... ok
test an_unreachable_http_server_is_a_connect_error ... ok
test http_connects_lists_and_calls ... ok
test http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_sends_the_static_headers ... ok
test http_a_bad_or_reserved_header_is_refused_by_name ... ok
test http_an_authorization_header_is_refused_by_name ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
test http_a_call_past_its_timeout_is_timed_out ... ok
test supervisor_connects_every_enabled_server ... ok
test supervisor_catalog_lists_a_connected_servers_tools ... ok
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.29s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-347930ae2dec15d4)
kill: (1910486): No such process
kill: (-1911171): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-469a35b959ee11ce)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-47afa0c75851a92d)
     Running tests/config_cli.rs (target/debug/deps/config_cli-537425107c4affd8)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-4aad92c6a153f9c1)
     Running tests/hygiene.rs (target/debug/deps/hygiene-b55d94ab253ee89a)
     Running tests/integration.rs (target/debug/deps/integration-dabbfde6b1287bf1)
     Running tests/isolation.rs (target/debug/deps/isolation-4d2097aeb9cb45bf)
     Running tests/layering.rs (target/debug/deps/layering-eaaaf92d8cf8b254)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-fd1bbc2e604701e9)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-7b96aec5980a4c82)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-d93c028ac0e77eff)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-0c044ea363227023)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-1a3bd84d006814e6)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-6a806e059bd8323b)
   Doc-tests daemoneye

```

**Files changed:**

- `assets/memory/knowledge/config-reference.md` — +1 -0
- `docs/dev/milestones/M48-backlog/README.md` — +1 -1
- `docs/dev/milestones/M48-backlog/phase-10a-auto-turn-daemon.md` — +117 -1
- `src/cli/commands/ask.rs` — +1 -0
- `src/cli/commands/stream_ask.rs` — +1 -0
- `src/config/chat.rs` — +47 -0
- `src/config/mod.rs` — +2 -0
- `src/config/types.rs` — +0 -22
- `src/daemon/auto_turn.rs` — +315 -0
- `src/daemon/mod.rs` — +1 -0
- `src/daemon/notice_sinks.rs` — +171 -0
- `src/daemon/server/ask.rs` — +47 -12
- `src/daemon/server/ask_helpers.rs` — +1 -0
- `src/daemon/server/ingress.rs` — +3 -0
- `src/daemon/server/mod.rs` — +2 -0
- `src/daemon/session.rs` — +5 -0
- `src/ipc.rs` — +15 -0
- `src/ipc_tests.rs` — +46 -0
- `src/ipc_types.rs` — +1 -0
- `tests/integration.rs` — +1 -0

**Commit:** 0676c413b5f12ca35d58471f9a468cc08ac33d90

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-13 (bounced, round 1)

- **Verdict:** bounced
- **Bounces:** 1 (bugs: bug-10a-1, bug-10a-2, bug-10a-3 — max major)
- **Executor:** GLM-5.3-Flash
- **Gates (reviewer re-run):**
  - `cargo fmt --all -- --check` passes, and so do `cargo build` and
    `cargo clippy --all-targets --all-features -- -D warnings`.
  - `cargo test` passes: lib 4331 passed / 10 ignored, integration 45,
    and every target is green.
  - hygiene 16, layering 13 and doc_truth 14 pass, and so does
    `config_reference_is_generated`.
  - The leak check is clean, and the real `sre.toml` is still 35251
    bytes.
- **Evidence:** the pasted red, mutation and `cargo test --lib` lines
  match the executor's own tool output in the session log. Its prose
  labels the three gate counts out of order (doc_truth has 14, hygiene
  16, layering 13), but the numbers are real.
- **Findings:**
  - **bug-10a-1 (major).** No test fails when either of these lines is
    deleted: the counter write-back in `count_ask_turn`
    (`auto_turn.rs:141`) and the pause flag in `deliver_wake`
    (`auto_turn.rs:184`). The reviewer deleted both together, and 283
    tests in the touched modules still passed.
  - **bug-10a-2 (major).** The auto-turn refusal comes after the session
    upsert and `apply_turn_compaction_ladder`. At the emergency
    threshold, that ladder appends an epoch, can make a model call
    (`maybe_rollup`) and clears `active_skills`. This was
    spec-induced: the spec placed the counter at the `turn_count` bump.
  - **bug-10a-3 (minor).** `a_ghost_session_is_not_woken_by_the_sink`
    uses an unknown id and asserts on a receiver the code never writes
    to. "Exactly one `Wake`" is never asserted.
- **Scope deviations:** the executor logged two files outside the closed
  list, `ask_helpers.rs` (an `AskRequest` literal) and
  `tests/integration.rs` (a `Request::Ask` literal). Both are
  `auto: false` and nothing else, and both fall within "the literals the
  compiler names", so both are accepted. Criterion 3's preservation diff
  was updated to match.
- **Calibration:** two architect lessons.
  - A spec that pins where a check goes must check that placement
    against the check's own "no side effect" rule. Here the `turn_count`
    bump site comes after compaction.
  - "Pure decision + test" leaves untested the glue that writes the
    decision back. The spec should name a store-level test for each
    write-back.

### Update — 2026-12-13 (architect takeover: bug-10a-1..3)

The bounce was taken over directly instead of re-dispatched: three small
fixes, and GLM has stalled on small bounces before.

- **bug-10a-1.** Two new tests:
  - `count_ask_turn_counts_auto_turns_and_resets_on_a_typed_turn`
    (`auto_turn.rs`) runs against a real `SessionStore` entry. Auto turns
    raise the stored counter, a turn at the cap is refused with the
    stored state unchanged, and a typed turn resets both fields.
  - `a_session_at_the_cap_gets_one_pause_notice_through_the_sink`
    (`notice_sinks.rs`) goes through `register_default_sinks`. Two
    notices to a capped session give exactly one pause `SystemMsg`, no
    `Wake`, and a stored `auto_paused == true`.
- **bug-10a-2.** The cap check moved to the top of `handle_ask`, right
  after the `/skill` resolution. A refused auto turn now runs no upsert,
  no compaction ladder and no model call, and leaves `turn_count` and
  the auto-turn counter unchanged.
  - `ask_turn_counters` became `bump_turn_count`, which only bumps
    `turn_count`.
  - `handle_ask` imports the auto-turn names so it stays within the
    150-line cap. The first try was 155 lines and failed hygiene.
- **bug-10a-3.**
  - `a_ghost_session_is_not_woken_by_the_sink` is replaced by
    `a_ghost_session_entry_is_not_woken_through_the_sink`. That test
    builds a `SessionEntry::new_ghost` entry with presence registered
    under its id.
  - `background_notice_wakes_only_its_session` now asserts that no
    second frame reaches `a`.

Mutations, each restored from a scratchpad copy:

```
== mutation A (no auto_paused write)
thread 'daemon::notice_sinks::tests::a_session_at_the_cap_gets_one_pause_notice_through_the_sink' (1931430) panicked at src/daemon/notice_sinks.rs:1257:9:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4342 filtered out; finished in 0.04s
== mutation B (no auto_turns write-back)
thread 'daemon::auto_turn::tests::count_ask_turn_counts_auto_turns_and_resets_on_a_typed_turn' (1931731) panicked at src/daemon/auto_turn.rs:331:9:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4342 filtered out; finished in 0.00s
== restored
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 4341 filtered out; finished in 0.04s
```

Criterion 6: the awk printed `compaction first` before the move and
`decision first` after it. Criteria 5 and 7, and criterion 1's loop,
print nothing.

Gates:
- `cargo fmt --all -- --check` is clean.
- `cargo build` and `cargo clippy --all-targets --all-features -- -D
  warnings` finish with no warnings.
- `cargo test`: lib `4333 passed; 0 failed; 10 ignored`, integration
  `45 passed; 0 failed; 2 ignored`. hygiene 16, layering 13 and
  doc_truth 14 all pass, and no target fails.
- The leak check (`find ~/.daemoneye -newer /tmp/de-m48-10a-marker -not
  -path '*/var/*'`) prints nothing. The real `sre.toml` is still 35251
  bytes.

### Review verdict — 2026-12-13

- **Verdict:** escalated
- **Bounces:** 1 (bug-10a-1, bug-10a-2, bug-10a-3), fixed by architect takeover
- **Executor:** GLM-5.3-Flash (phase); Claude Opus 5.5 (bounce takeover)
- **Scope deviations:** none beyond the two accepted `auto: false`
  literals
- **Calibration:** see the bounce verdict above
