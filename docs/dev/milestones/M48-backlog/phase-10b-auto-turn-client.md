# Phase 10b — auto-turn-client: an idle chat submits the woken turn

**Milestone:** M48 — Issue backlog
**Status:** in-progress
**Drafted:** 2026-12-13
**Depends on:** phase 10a (done)
**Estimated diff:** about +220 / −30 lines (about half tests)
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-13 — drafted (todo). The PE confirmed the mid-typing rule (behaviour 3).

## Goal

GitHub issue #14, M48 decision 8, client half. Phase 10a's daemon pushes
`Response::Wake { query }` on a chat's presence connection when a
background task the chat started finishes. This phase makes the chat
client act on it:
- at an empty input prompt, the client submits `query` as an automatic
  turn (`Request::Ask` with `auto: true`). That turn runs through the
  same path as a typed one, so approvals, rendering and Ctrl-C work
  unchanged.
- while the user is mid-typing, the wake waits for them (behaviour 3).

## Architecture references

- **The presence reader**, `src/cli/commands/chat_presence.rs`:
  - `PresencePush { Text, Alerts, Counters }`;
  - the parked reader task, which maps each decoded `Response` to a
    push and ignores anything else.
- **The input wait**, `src/cli/commands/chat_loop.rs`:
  - `read_input_line_inner_ratatui` selects over the presence pushes,
    SIGWINCH, a redraw tick and the keyboard, and returns
    `Option<String>`, the submitted line.
  - The main loop in `run_chat_ratatui` takes `queued_message`, or else
    a read line. It runs `dispatch_local_or_slash` and `echo_user_turn`,
    then `ask_with_session_ratatui(QueryArgs { query, prompt_override, skill }, …)`.
- **The turn's arguments.** `QueryArgs` is in
  `src/cli/commands/stream.rs`. `send_initial_ask_request` in
  `stream_ask.rs` builds `Request::Ask` from it.
- **The input line.** `InputState` (`src/cli/input/editor.rs`) has
  `current_line()`, an `InputLine` with `is_empty()`.

## Required behaviour

1. **The push.**
   - Add `PresencePush::Wake(String)`.
   - The reader maps `Response::Wake { query }` to it. Every other frame
     is handled as today.
2. **An empty prompt submits.** When a `Wake` arrives while the input
   wait is running and the input line is empty, the wait ends with an
   automatic turn carrying `query`. The main loop runs it as follows:
   - **Skip** `dispatch_local_or_slash` (it is not a slash command) and
     the input history (the user did not type it).
   - **Show** one line marking it as automatic, for example
     `⚙ auto-turn — <query>`, in place of `echo_user_turn`.
   - **Run** `ask_with_session_ratatui` with `QueryArgs.auto = true`.
     `send_initial_ask_request` passes that into `Request::Ask.auto`.

   Every other turn keeps `auto: false`: typed lines, queued type-ahead,
   the greeting turn, and `daemoneye ask`.
3. **Mid-typing waits for the user.** When a `Wake` arrives and the
   input line is not empty, nothing is submitted. One line is shown:
   `⚙ a background result arrived — your next message will see it`.
   - The wake is dropped. The user's own next turn already has the
     notice in its history, so a second, automatic turn would answer
     the same result twice.
   - This is how this phase reads decision 8's "the wake waits until
     they submit". Their submission is that turn. The PE confirmed this
     reading on 2026-12-13.
4. **A turn in progress.** A `Wake` that arrives during a turn stays in
   the push channel, as every push does today. It is handled by rule 2
   or 3 at the next input wait.

Put the rule 2/3 choice in one pure function, for example
`wake_action(input_is_empty: bool) -> WakeAction { Submit, Defer }`, so
it can be tested without a terminal.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `src/cli/commands/chat_presence.rs`: the push and the reader arm.
- `src/cli/commands/chat_loop.rs`: the input wait's `Wake` arm, the
  auto turn in the main loop, the pure decision, and their tests.
- `src/cli/commands/stream.rs`: `QueryArgs.auto`.
- `src/cli/commands/stream_ask.rs`: `send_initial_ask_request`.
- `src/cli/commands/ask.rs`: its `QueryArgs` literal gets `auto: false`.
- This phase doc, and its row in the milestone README.

**Edit order. Your first file edit is step 1, by turn 10.**
1. The pure decision with `wake_while_typing_is_deferred` and
   `wake_on_an_empty_prompt_submits`. Write the deferred test first,
   against a stub that always returns `Submit`. Run it, and paste its
   red `test result:` line **as your own tool output printed it**.
2. `PresencePush::Wake` and the reader arm, with its test.
3. `QueryArgs.auto` and `send_initial_ask_request`. Extract the request
   building into a pure function returning the `Request`, so it can be
   tested.
4. The input wait's arm and the main loop's auto turn.

**Facts (verified at 88d5de9c).**
- **The daemon half is in.** `Response::Wake { query }` and
  `Request::Ask.auto` exist (phase 10a). `send_initial_ask_request`
  currently hard-codes `auto: false`; this phase passes `qa.auto` there.
  The wake's `query` already starts with `[Auto-turn] `, so the client
  shows it as it is.
- **A refused auto turn.** When the daemon's cap refuses an auto turn it
  answers `Response::Error`. The existing error path prints it, like any
  failed turn. No new handling is needed.
- **The reader test** models on
  `parked_presence_forwards_session_counters_frames` in
  `chat_presence.rs`. It feeds a raw JSON line through
  `park_with_daemon_held` and reads the push channel.
- **The input wait's return.**
  `read_input_line_inner_ratatui` returns `Ok(None)` at end of input,
  and the main loop `break`s on it. To return an automatic turn, change
  the return type to carry both kinds, for example an enum with
  `Typed(String)` and `Auto(String)`. Do not overload the string.
- **Typeahead.** `settle_typeahead` handles text the user typed during a
  turn: it either queues the text or puts it back into the input line. A
  wake read after that sees the restored line, so rule 3 applies to it.

**Gotchas.**
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `mod tests`.
- **No new `#[allow]`.** No hygiene allowlist entry may grow.
- **Editing.** Do not use `sed -i`; the executor refuses it.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in wake_on_an_empty_prompt_submits wake_while_typing_is_deferred presence_reader_forwards_wake_frames auto_turn_request_carries_the_auto_flag typed_turn_request_is_not_auto; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
2. **Mutation check.** Make the decision return `Submit` whatever the
   input holds. `wake_while_typing_is_deferred` then fails. Restore it,
   and paste both `test result:` lines as your tool output printed them.
3. **Preservation:**
   - `git diff --stat 88d5de9c -- Cargo.toml Cargo.lock tests/ src/daemon/ src/config/ src/ipc.rs src/ipc_types.rs assets/`
     prints nothing.
   - `cargo test --test hygiene --test layering --test doc_truth`
     passes.
4. **Evidence:** paste into the Update Log:
   - the red line from step 1 of the edit order;
   - the lines from criterion 2;
   - the green lines for criteria 1 and 3.

## Test plan

- The pure decision and the request builder, as unit tests.
- The reader arm, through `park_with_daemon_held`.
- The live auto-turn chain is checked at the milestone close, phase 12,
  on pinky.

## Authorizations

- A new `PresencePush` variant, `QueryArgs.auto`, and a change to the
  input wait's return type.

## Out of scope

- The daemon side (phase 10a).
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

### Update — 2026-12-13 17:35 (started)

Status flipped to `in-progress` here and in the milestone README.

Task breakdown:
1. Break down — this entry.
2. Implement, in the spec's edit order:
   a. `wake_action` pure decision in `chat_loop.rs`, with the deferred test
      written first against a stub that always returns `Submit` (red line
      captured), then the real implementation and the submit test.
   b. `PresencePush::Wake` + reader arm in `chat_presence.rs`, with a reader
      test through `park_with_daemon_held`.
   c. `QueryArgs.auto` in `stream.rs`; extract request building in
      `send_initial_ask_request` into a pure function returning the
      `Request`; `ask.rs` literal gets `auto: false`.
   d. Input wait's `Wake` arm (return type enum `Typed`/`Auto`) and the main
      loop's auto turn in `chat_loop.rs`.
3. Definition of done — fmt/build/clippy/test, mutation check, preservation diff.
4. Evidence — paste red line, mutation lines, green lines into the Update Log.

### Update — 2026-12-13 18:05 (evidence, acceptance criteria 1–4)

**Criterion 4 — the red line from step 1 of the edit order** (stub
`wake_action(_input_is_empty) -> Submit`, `wake_while_typing_is_deferred`
written first):

```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4344 filtered out; finished in 0.00s
thread 'cli::commands::chat::chat_loop::tests::wake_while_typing_is_deferred' panicked at src/cli/commands/chat_loop.rs:702:9:
assertion `left == right` failed: a non-empty input line defers the wake
  left: Submit
 right: Defer
```

**Criterion 2 — mutation check.** The decision made to return `Submit`
whatever the input holds (`if true { Submit } else { Defer }`):

```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4347 filtered out; finished in 0.00s
thread 'cli::commands::chat::chat_loop::tests::wake_while_typing_is_deferred' panicked at src/cli/commands/chat_loop.rs:787:9:
assertion `left == right` failed: a non-empty input line defers the wake
  left: Submit
 right: Defer
```

Decision restored; the phase's tests are green again:

```
running 6 tests
test cli::commands::chat::chat_loop::tests::wake_on_an_empty_prompt_submits ... ok
test cli::commands::chat::chat_loop::tests::wake_while_typing_is_deferred ... ok
test cli::commands::stream::ask::tests::auto_turn_request_carries_the_auto_flag ... ok
test cli::commands::stream::ask::tests::typed_turn_request_is_not_auto ... ok
test ipc::tests::wake_frame_round_trips ... ok
test cli::commands::chat_presence::tests::presence_reader_forwards_wake_frames ... ok
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 4342 filtered out; finished in 0.00s
```

**Criterion 1 — the missing-test loop prints nothing, and `cargo test --lib`:**

```
$ for t in wake_on_an_empty_prompt_submits wake_while_typing_is_deferred presence_reader_forwards_wake_frames auto_turn_request_carries_the_auto_flag typed_turn_request_is_not_auto; do grep -rqE "fn $t\b" src || echo "missing: $t"; done
(no output)
test result: ok. 4338 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 167.08s
```

**Criterion 3 — preservation.** The diff against 88d5de9c over the closed
files prints nothing, and the three hygiene suites pass:

```
$ git diff --stat 88d5de9c -- Cargo.toml Cargo.lock tests/ src/daemon/ src/config/ src/ipc.rs src/ipc_types.rs assets/
(no output)
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s   (layering)
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.20s   (hygiene)
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.16s   (doc_truth)
```

**Gates.** `cargo fmt --all` clean; `cargo build` zero warnings;
`cargo clippy --all-targets --all-features -- -D warnings` clean;
`cargo test` 15/15 suites ok, 4493 passed, 0 failed.

Notes:
- Files touched, all on the closed list: `chat_loop.rs` (the pure decision,
  the input wait's return-type enum `SubmittedLine`, the wake arm, the auto
  turn in the main loop — the turn tail extracted into `run_chat_turn` to
  keep `run_chat_ratatui` under the hygiene function cap), `chat_presence.rs`
  (`PresencePush::Wake` + reader arm + test), `stream.rs` (`QueryArgs.auto`),
  `stream_ask.rs` (`initial_ask_request` pure builder + two tests),
  `ask.rs` (`auto: false`). This phase doc and the milestone README row.
- The deferred line is emitted through `renderer.commit` as
  `⚙ a background result arrived — your next message will see it`.
- The live auto-turn chain is phase 12's check on pinky, per the test plan.
