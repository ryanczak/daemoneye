# Phase 03e — tmux session fields: the daemon forgets the client's pane

**Milestone:** M42 — Performance & concurrency
**Status:** in-progress
**Drafted:** 2026-11-29
**Depends on:** phase 03d (done)
**Estimated diff:** ~−250 lines (≈150 production)
**Tags:** language=rust, kind=cleanup, size=m

## Goal

The fifth of six phases removing the tmux observer (milestone decision 6;
[`tmux-reevaluation.md`](../../../design/tmux-reevaluation.md) § 8 and
addendum).

After phases 03c and 03d nothing on the daemon side reads the client's
tmux pane or session, but the plumbing is still there:
- the chat client still sends them on every `Request::Ask`;
- the daemon stores them on the session entry;
- the daemon threads them through every tool call as
  `SessionCtx.session_name` / `chat_pane`.

This phase removes that plumbing. It is the last daemon-side tmux code.

The chat client **keeps** using tmux *locally*. `wait_for_tmux_attachment`
(`src/cli/commands/chat_loop.rs:16`) still reads the tmux session name,
and `query_pane_width` still reads `$TMUX_PANE`. Neither travels to the
daemon any more. Phase 03f moves those client helpers out of
`src/tmux/`.

## Facts (pre-verified 2026-11-29 — do not re-derive)

- **Wire** (`src/ipc.rs`): the `Request::Ask` fields `tmux_pane`,
  `chat_pane` and `tmux_session` all go. Remove them, then their
  builders:
  - `src/cli/commands/ask.rs:122–139`: the `tmux_pane` / `chat_pane` /
    `tmux_session` locals and the `current_session_name()` call. `ask`
    has no other use for them;
  - `src/cli/commands/stream_ask.rs`, `send_initial_ask_request`;
  - `src/daemon/server/ingress.rs` (~:60), which builds an `Ask` with
    them as `None`;
  - `src/daemon/server/mod.rs` (~:338–360), which destructures them into
    `AskRequest`;
  - `src/ipc_tests.rs` and `tests/integration.rs` (~:77–100), the
    round-trips.

  Serde ignores unknown fields here (check that `Request` has no
  `deny_unknown_fields`), so an older client's `Ask` still parses.
- **`AskTmuxCtx`** (`src/cli/commands/stream.rs`). Its only field left is
  `session`, used only to fill `Ask.tmux_session`, so delete the struct
  and its plumbing:
  - `src/cli/commands/chat.rs` (~:176, 213, 256, 269);
  - `src/cli/commands/chat_loop.rs` (~:282, 301, 359–381, 463);
  - `src/cli/commands/stream_ask.rs`.

  **Keep** the chat loop's `tmux_session` value. It still feeds
  `wait_for_tmux_attachment(tmux_session.as_deref())` (chat_loop.rs:371).
- **Daemon request** (`src/daemon/server/ask.rs`): delete
  `AskRequest.chat_pane` and `client_tmux_session`, and the
  `session_name` it computed (~:52–60). Then remove the names they fed:
  - `upsert_ask_session_and_load_state`'s `session_name` / `chat_pane`
    params (`ask_helpers.rs:18–54`);
  - `ConversationLoopCtx.session_name` / `chat_pane` (`src/daemon/stream.rs:75`);
  - the `conversation_helpers.rs` writes (~:187–190) and the
    `SessionCtx::new` args (~:510–511).
- **`SessionCtx`** (`src/daemon/executor/mod.rs:50–52`, the constructor
  at `route.rs:7–22`): delete `session_name` and `chat_pane`. They are
  never read. Update every literal / `::new` site the compiler names:
  - `ghost_exec.rs:418–427` and `:301`;
  - `dispatch_foreground.rs:708`, `dispatch_files.rs:184`,
    `dispatch_send_input.rs:211/275/361`, `dispatch_open_shell.rs:171`;
  - `executor/mod.rs:1181/1239`.
- **Session entry** (`src/daemon/session.rs:33–47`):
  - delete `InteractiveSession.chat_pane`, `tmux_session` and
    `SessionEntry::chat_pane()` (~:503);
  - `SessionEntry::new_interactive(tmux_session)` (~:428) becomes
    `new_interactive()`. Its callers are in `webhook/process.rs`,
    `daemon/session_tests.rs`, `context/estimate.rs`, `notice_sinks.rs`,
    `context/background.rs`, `server/chat_presence.rs` and
    `executor/bg_shell.rs`;
  - **keep** `last_detach`, `detach_time_utc` and `messages_at_detach`.
    Presence-driven catch-up still uses them. Only reword their doc
    comments: "When the chat client last detached (chat presence, N15)",
    in place of the `client-detached` hook.
- **`notify_chat_panes`** (`src/webhook/process.rs`): its
  `_sessions: &SessionStore` param is unused.
  - Drop it, and rename the function `notify_chats`.
  - Its one caller is `deliver_chat_notice` (`src/daemon/notice_sinks.rs:191`).
    `deliver_chat_notice` keeps its `off_runtime` wrapper, but its
    `sessions` param goes if nothing else reads it. Fix the caller at
    `:347`.
  - Its tests in `webhook/process.rs` (~:952) update with it.
- **`[daemon] tmux_session`.** Phase 03d made it a warn-and-ignore
  `Option<String>`. Leave it and its warning test exactly as they are.

**Clippy lesson (phase 03b):** if clippy reports a lint you have not
seen, apply its `help:` suggestion (no `#[allow]`), rebuild **at once**,
and do not read around it.

## Required behaviour

- No behaviour change a user can see:
  - chat inside and outside tmux, `ask`, ghosts, schedules, webhooks and
    the catch-up brief all work as before;
  - alerts still reach attached chats over the presence push.
- An `Ask` frame carrying `tmux_pane` / `chat_pane` / `tmux_session`
  (an older client) still deserializes. Pin it with one new test in
  `src/ipc_tests.rs`: parse a JSON `Ask` holding all three, and get a
  `Request::Ask`.

## Statement of work

**Closed file list.** If the compiler or a test names a file not listed
here, record why in the Update Log before editing it.

- `src/ipc.rs`, `src/ipc_tests.rs`, `tests/integration.rs`
- `src/cli/commands/ask.rs`, `chat.rs`, `chat_loop.rs`, `stream.rs`,
  `stream_ask.rs`
- `src/daemon/server/mod.rs`, `ask.rs`, `ask_helpers.rs`, `ingress.rs`,
  `chat_presence.rs`
- `src/daemon/stream.rs`, `src/daemon/stream/conversation_helpers.rs`
- `src/daemon/executor/mod.rs`, `route.rs`, `ghost_exec.rs`,
  `dispatch_foreground.rs`, `dispatch_files.rs`, `dispatch_send_input.rs`,
  `dispatch_open_shell.rs`, `bg_shell.rs`
- `src/daemon/session.rs`, `src/daemon/session_tests.rs`,
  `src/daemon/context/estimate.rs`, `src/daemon/context/background.rs`
- `src/webhook/process.rs`, `src/daemon/notice_sinks.rs`
- `CLAUDE.md`, but only if a row names a deleted field
- `tests/hygiene_allowlist.txt`, only if `tests/hygiene.rs` says "remove
  it"
- this doc + the status mirrors in the milestone README and
  `docs/dev/NEXT.md`

**How to work.** This is a deletion phase: let the compiler find the
edges.

1. **First edit by turn 5:** delete `SessionCtx.session_name` and
   `chat_pane` (`src/daemon/executor/mod.rs`). Run
   `cargo build --all-targets` and fix each site it names.
2. Then do the rest in this order, building after each step:
   1. `ConversationLoopCtx` and conversation_helpers;
   2. `AskRequest` and `ask_helpers`;
   3. the wire fields and `AskTmuxCtx`;
   4. the session entry and `new_interactive`;
   5. `notify_chat_panes`;
   6. the new compat test.
3. **Never** delete a test that covers code which stays. If an error
   names one, update it, and say so in the Update Log.
4. Make a file edit at least every 10 turns.

**Running commands** (lessons from phase 02):
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy`.
- **Never** background a command (`nohup … &`) and then poll it.
- A run that ends at exactly its timeout is a **hang**.
- **Run every acceptance grep on the final tree**, after your last edit.
  Phase 03c's evidence went stale because a later edit re-introduced a
  match.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 250.

## Acceptance criteria

- [ ] `grep -rnwE 'tmux_pane|chat_pane|client_tmux_session|AskTmuxCtx|notify_chat_panes' src tests`
      prints nothing. Today it prints 80 lines.
- [ ] `grep -rnw 'tmux_session' src tests` prints only lines of these
      kinds:
      - `src/config/` (the warn-and-ignore field and its test);
      - `src/cli/commands/reload.rs` (a key-name string);
      - `src/cli/commands/chat.rs` / `chat_loop.rs`, the local value fed
        to `wait_for_tmux_attachment`.

      Paste the output.
- [ ] `grep -rn 'session_name' src/daemon/executor src/daemon/stream.rs src/daemon/stream src/daemon/server/ask.rs src/daemon/server/ask_helpers.rs | grep -v 'suggest_session_name\|validate_session_name'`
      prints nothing. Today it prints 21 lines.
- [ ] The new old-client `Ask` compat test passes. Name it.
- [ ] **No behaviour change.** The lib suite's passed count changes only
      by the tests you deleted plus the one you added. Give both counts
      and name any deleted test. The baseline is 3263 (after
      phase 03d).
- [ ] **Closed file list:** `git diff --stat` against this doc's drafting
      commit names only the files above.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]`** in
      production code.
- [ ] **All four gates pass**, each run once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints. If the only failure
      is `ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
      or `daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run that test once by its exact name, and paste that;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.** Every pasted output must match a real
      tool result in the session log.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
   Done when that entry is written.
2. **Implement.** Delete in the "How to work" order, building after each
   step, and add the compat test. Done when `cargo build --all-targets`
   is clean.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**, on the final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls and paste the results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- Deleting the fields, params and struct named above, and the tests that
  exercise only them.
- Renaming `notify_chat_panes` to `notify_chats`.

## Out of scope

- **Phase 03f:** moving the client helpers (`current_session_name`,
  `query_pane_width`, `client_supports_rgb`, the OSC passthrough,
  `wait_for_tmux_attachment`, the viewer's `y` copy) and `ansi.rs` out of
  `src/tmux/`; deleting `src/tmux/`; `docs/architecture.md`; README's
  tmux prose.
- `[daemon] tmux_session` and `--session` (phase 03d's warn-and-ignore).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-28 23:29 (started)

Work on phase 03e has begun.

**Task breakdown (Spec item 1):**
1. Break down. — done (this entry).
2. Implement. — delete `SessionCtx.session_name`/`chat_pane` first (done), then in
   order: `ConversationLoopCtx` + conversation_helpers (done), `AskRequest` +
   `ask_helpers` (done), the wire `Ask` fields + `AskTmuxCtx` (done), the session
   entry's `chat_pane`/`tmux_session` + `new_interactive()` (done),
   `notify_chat_panes` → `notify_chats` (done), the old-client `Ask` compat test
   (done: `request_ask_backward_compat_ignores_removed_tmux_fields` in
   `src/ipc_tests.rs`).
3. Meet the acceptance criteria. — pending; greps + counts on the final tree.
4. Capture the evidence. — pending; four gates in four separate tool calls.

**Notes so far:**
- `tests/integration.rs` ~:2929 named a local `chat_pane` (a tmux pane id the
  SIGWINCH test reuses to capture the pane); renamed to `pane_id` — the test
  covers code that stays, so it was updated, not deleted.
- The ghost refusal-gate test helper `drive_run_background_refusal` took an
  unused `session_name` argument; dropped it and its four call-site string args
  (test-only change, no coverage change).
- `SessionEntry::new_interactive` lost its parameter; all callers across
  `webhook/process.rs`, `session_tests.rs`, `context/estimate.rs`,
  `context/background.rs`, `server/chat_presence.rs`, `notice_sinks.rs` and
  `executor/bg_shell.rs` updated to `new_interactive()`.
- `deliver_chat_notice` dropped its `sessions` param (nothing else read it);
  `register_default_sinks` no longer clones the store for the chat-notice task.
- `CLAUDE.md` row for `notice_sinks.rs` named the deleted `notify_chat_panes`;
  updated to `notify_chats`. No other CLAUDE.md row named a deleted field.

### Update — 2026-11-28 23:45 (end-to-end verification)

All acceptance criteria run once, on the final tree, after the last edit.

**AC1** — `grep -rnwE 'tmux_pane|chat_pane|client_tmux_session|AskTmuxCtx|notify_chat_panes' src tests`:
prints nothing (exit 1, zero matches).

**AC2** — `grep -rnw 'tmux_session' src tests`: only the expected kinds remain —
`src/config/types.rs` + `src/config/tests.rs` (the phase-03d warn-and-ignore
field and its warning test), `src/cli/commands/reload.rs:92,94` (the
`daemon.tmux_session` key-name string in a test), and the client-local value in
`src/cli/commands/chat.rs` (fed to `TmuxCtx`/`RatatuiCtx`, which the loop uses
for `wait_for_tmux_attachment`) and `src/cli/commands/chat_loop.rs:16,17,355,367`
(the `wait_for_tmux_attachment` parameter and its one call). 22 lines, all of
those kinds.

**AC3** — `grep -rn 'session_name' src/daemon/executor src/daemon/stream.rs src/daemon/stream src/daemon/server/ask.rs src/daemon/server/ask_helpers.rs | grep -v 'suggest_session_name\|validate_session_name'`:
prints nothing (exit 1, zero matches).

**AC4** — the new old-client compat test is
`ipc::tests::request_ask_backward_compat_ignores_removed_tmux_fields`
(`src/ipc_tests.rs`); it parses an `Ask` JSON frame carrying all three removed
fields and asserts a plain `Request::Ask` comes back. Passes.

**AC5 — no behaviour change:** the lib suite passed **3264**, baseline 3263 =
+1 (the new compat test), −0 deleted tests: no test was deleted; the round-trip
tests that exercised the removed fields (`request_ask_roundtrip`,
`request_ask_optional_fields_none`, `request_ask_backward_compat_no_prompt_field`,
`ipc_ask_round_trip`, ingress's `ask` helper) were updated in place to the new
field set, not removed. One test was renamed for its now-stale doc
(`get_shell_context_without_chat_pane_is_shells_only` →
`get_shell_context_without_a_pane_is_shells_only`); one integration-test local
variable `chat_pane` → `pane_id` (SIGWINCH UI test, no coverage change).

**AC6 — closed file list:** `git diff --stat b917bd30` names only: `CLAUDE.md`
(one row named `notify_chat_panes`), `docs/dev/NEXT.md` + the milestone README
(status mirrors), this phase doc, and the source/test files from the spec's
closed list. Nothing outside the list.

**AC7** — no new `unwrap()`/`expect()`/`panic!`/`#[allow]` in production code:
the phase only deleted code; clippy passes with `-D warnings`.

**AC8 — the four gates, each run once, separate tool calls, `timeout_secs: 600`:**

`cargo fmt --all -- --check` — exit 0, no output.

`cargo build` —
```
   Compiling daemoneye v2.13.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 15.99s
```

`cargo clippy --all-targets --all-features -- -D warnings` —
```
    Checking daemoneye v2.13.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 18.30s
```

`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'` —
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3264 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 136.69s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.39s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.29s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.39s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.82s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.73s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
No failures; neither known-flaky test failed, so no re-run was needed.
