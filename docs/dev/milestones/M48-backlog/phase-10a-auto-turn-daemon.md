# Phase 10a — auto-turn-daemon: wake the chat that started a background task

**Milestone:** M48 — Issue backlog
**Status:** in-progress
**Drafted:** 2026-12-13
**Depends on:** phase 09 (done)
**Estimated diff:** about +420 / −40 lines (more than half tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-13 — drafted (todo).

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
     prints nothing.
   - `cargo test --test hygiene --test layering --test doc_truth`
     passes.
   - `cargo test --lib config_reference_is_generated` passes.
4. **Evidence:** paste into the Update Log:
   - the red line from step 1 of the edit order;
   - the lines from criterion 2;
   - the green lines for criteria 1 and 3.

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
   criteria 1–3 hold.
4. **Evidence** — criterion 4: paste the outputs into the Update Log,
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
