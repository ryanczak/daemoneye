# Phase 09 — background-readers: `background: true` on `watch_shell` and `read_shell_screen`

**Milestone:** M48 — Issue backlog
**Status:** done
**Drafted:** 2026-12-13
**Depends on:** phase 08
**Estimated diff:** about +420 / −40 lines (more than half tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-13 — drafted (todo).
- 2026-12-13 — two executor runs stalled (NoProgressStall): the first after step 1, the second with no edits. Architect takeover (assist 2); done (escalated).

## Goal

GitHub issue #14, M48 decision 7. Today `watch_shell` and a waiting
`read_shell_screen` hold the chat turn until the wait ends. This phase
adds `background: true` to both:
- the call returns at once;
- the wait runs in a daemon task;
- when the wait ends, its result is published on the notice bus,
  addressed to the session that asked, as a `Background` notice.

Starting a turn from that notice is phase 10a, so this phase does not.
The prose docs (CLAUDE.md, README, `sre.toml`) are phase 12. The tool
schema's own parameter text belongs to this phase.

## Architecture references

- **The two readers** take no session, owner or client, and both return
  a `String`. An `Error: …` text is a refusal or a failure.
  - `knowledge::watch_shell_with(reg, shell, pattern, timeout_secs, poll, grace)`
    is in `src/daemon/executor/knowledge/shell_watch.rs`. Production
    passes `WATCH_POLL` and `WATCH_START_GRACE`.
  - `knowledge::read_shell_screen_in(reg, shell, lines, scrollback, pattern, annotated, wait_for, settle_ms, timeout_secs, timeout)`
    is in `knowledge/shell_screen.rs`. Production passes
    `SCREEN_TIMEOUT`. It waits only when `wait_for` or `settle_ms` is set.
- **The executor arms** are `src/daemon/executor/dispatch_shells.rs`
  `dispatch(shells_call, client, session_id, shells, is_ghost)`, called
  from `route.rs` with `ctx.shells`. `SessionCtx` (`executor/mod.rs`)
  also carries `bus: &Arc<Bus>` and `sessions: &SessionStore`. The arm
  does not take them yet.
- **The model to follow** is a `wait: false` completion,
  `src/daemon/executor/bg_shell.rs` `await_and_notify`:
  - it clones owned handles into a `tokio::spawn`;
  - when the work ends it checks `with_sessions(&sessions, |s| s.contains_key(&session_id))`;
  - after the lock is released, it runs `bus.publish(background_notice(..))`.

  `background_notice` builds the notice:
  `Notice::new(sev, Source::Background, name, title).source_id(..).session(..).body(..).label(..)`.
- **Delivery.** The default routes send a `Source::Background` notice to
  the history sink. For a notice with a session, the sink appends a
  `user` message (title, newline, body) to that session only.

## Required behaviour

1. **The parameter.** Both tools take an optional `background` boolean,
   default false. Add it to:
   - each `ToolDef` in `src/ai/tools/defs.rs`, describing what it does
     and that the result arrives later as a message;
   - the args structs and their `impl_tool_args!` field lists in
     `src/ai/tools/args.rs`;
   - the `ShellCall::WatchShell` and `ShellCall::ReadShellScreen`
     variants, and their wire and summary arms. The summary marks a
     background call.

   With `background` false or omitted, both tools behave exactly as
   today.
2. **Refusals come back at once, with no task started.** A
   `background: true` call is refused, as an `Error: …` result, when:
   - the caller is a Ghost Shell. The message says a ghost has no idle
     chat to wake, and to call without `background`.
   - there is no session id.
   - it is a `read_shell_screen` call with neither `wait_for` nor
     `settle_ms`, since there is nothing to wait for. The message says
     to call without `background`.
   - the foreground call would refuse before waiting: an unknown shell,
     or an invalid `pattern` / `wait_for` regex. The text is the
     foreground call's own.

   Do not copy those foreground checks. Extract each reader's up-front
   checks into one function that both the foreground reader and the
   background path call.
3. **An accepted call returns at once.** The result names the shell and
   says the result will arrive in this conversation as a
   `[Background Watch Completed]` message. The task runs the same reader
   with the same arguments, the same production poll, grace and
   timeouts, and owned clones of the registry, bus, sessions and session
   id.
4. **Delivery when the wait ends.**
   - If the origin session is no longer in the `SessionStore`, nothing is
     published.
   - Otherwise one notice is published, after the session lock is
     released:
     - `Source::Background`;
     - name `<tool>:<shell>`, for example `watch_shell:s3`;
     - title `[Background Watch Completed]`;
     - addressed to the origin session only (`.session(id)`);
     - body: the reader's result text, unchanged (it is already masked);
     - labels `tool` and `shell`;
     - severity `Error` when the result starts with `Error:`, otherwise
       `Info`.
5. **A shell that goes away ends the wait.** The readers already end on
   their own: `watch_shell` reports the host gone or the shell ended,
   and a failed screen read returns an `Error:` text within
   `SCREEN_TIMEOUT`. The task delivers whatever result comes back. It
   never waits past the reader's own bound.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `src/ai/tools/defs.rs`: the two tools' entries only.
- `src/ai/tools/args.rs`.
- `src/ai/types/pending.rs` (the variants and the test literals the
  compiler names), `pending_wire.rs` and `pending_summary.rs`.
- `src/daemon/executor/dispatch_shells.rs` and `route.rs`, to thread
  `ctx.bus` and `ctx.sessions` in.
- `src/daemon/executor/knowledge/shell_watch.rs` and `shell_screen.rs`,
  for the extracted up-front checks.
- New: `src/daemon/executor/bg_reader.rs`, with the notice builder, the
  delivery function and the spawn, plus its tests. Declare it in
  `src/daemon/executor/mod.rs`.
- This phase doc, and its row in the milestone README.

**Edit order. Your first file edit is step 1, by turn 10.**
1. The parameter, across `defs.rs`, `args.rs` and the three `pending*`
   files. Run `cargo build`, and fix every literal the compiler names
   with `background: false`.
2. Write `watch_shell_background_is_refused_to_a_ghost` first. It goes
   through `dispatch_shells::dispatch` with
   `crate::daemon::executor::client::NoClient`, a ghost caller, and a
   short `timeout_secs`. Run it against the arm that still ignores
   `background`, and paste its red `test result:` line **as your own
   tool output printed it**. Then do the refusals.
3. `bg_reader.rs`, then the two arms' background branches.

**Facts (verified at 23773959).**
- **Test helpers.**
  - `crate::daemon::notice_sinks::test_bus(sessions.clone(), Severity::Warning)`
    gives a bus wired to that store's history sink.
  - A store with one live session: `SessionStore::new()`, then
    `with_sessions(&sessions, |s| { s.insert(id.to_string(), SessionEntry::new_interactive()); })`.
    `bg_shell.rs` tests have `store_with_entry`, which is private to
    that module, so build your own the same way.
  - Read a session's messages with `entry.history.messages.last()`
    (`role`, `content`).
- **Shell fixtures to model yours on.** These live in
  `knowledge/shell_observer_tests.rs` and `knowledge/shell_tests.rs`.
  They are private to those test modules, so write small copies in
  `bg_reader.rs`'s own `mod tests`:
  - `insert`, a `ShellRecord` literal put into the registry;
  - `append_event(&cast_path(id, ts), t, payload)`, which writes output
    that `watch_shell` sees;
  - `hold_lock`, which acquires
    `crate::daemon::instance::InstanceLock::acquire(&crate::shell::lock_path(id))`
    so that `host_is_alive` reads the shell as live.

  `hold_lock` leaks its guard with `mem::forget`. The shell-gone test
  must **keep** the guard and drop it to make the host go away.

  Call the readers with a short poll and zero grace, as those tests do.
  A test of the delivery function can pass the reader's result text in
  directly.
- **Parse it leniently.** Models often send a boolean as a string.
  Declare the new field `#[serde(default, deserialize_with = "lenient_bool")]`
  as `Option<bool>`, as `RunTerminalCommandArgs` does in `args.rs`. An
  absent value means false.
- **The bus lock.** `Bus::publish` must not run while the `SessionStore`
  lock is held. Read `contains_key` inside `with_sessions`, return the
  bool, then publish.
- **Owned handles.** `ShellRegistry` and `SessionStore` are cheap
  `Clone`s around an `Arc`, and the bus is an `Arc<Bus>`.

**Gotchas.**
- **One HOME per test.** Every test that writes files takes
  `crate::test_home()`, exactly once.
- **A hang is a bug.** A background test that waits for delivery polls
  the session with a deadline of 10 s or less. A test killed by a
  timeout is a hang, not slowness.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `mod tests`.
- **No new `#[allow]`.** Group arguments if a signature grows too long.
- **Editing.** Do not use `sed -i`; the executor refuses it.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in watch_shell_background_is_refused_to_a_ghost read_shell_screen_background_needs_a_wait background_watch_refuses_an_unknown_shell_at_once background_watch_returns_at_once_and_delivers_later background_watch_of_a_shell_that_goes_away_ends_with_a_notice background_read_for_a_gone_session_publishes_nothing background_read_reaches_only_the_origin_session background_read_error_is_an_error_notice; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - **The returns-at-once test** asserts the dispatch returned in under
     1 s, before the watched output exists. It then writes the output
     and sees the `[Background Watch Completed]` message in the session
     within 10 s.
   - **The shell-gone test** drops the lock guard it held, and sees a
     message naming the shell within 10 s.
   - **The gone-session and origin-only tests:**
     - The gone-session test asserts nothing is published.
     - The origin-only test uses two sessions in one store, and asserts
       the second session gets nothing.
2. **Mutation check.** Remove the session-exists check from the delivery
   function. `background_read_for_a_gone_session_publishes_nothing` then
   fails. Restore it, and paste both `test result:` lines as your tool
   output printed them.
3. **Preservation:**
   - `git diff --stat 23773959 -- Cargo.toml Cargo.lock tests/ src/cli/ src/config/ src/bus/ src/daemon/notice_sinks.rs src/daemon/executor/bg_shell.rs assets/`
     prints nothing.
   - `cargo test --test hygiene --test layering --test doc_truth`
     passes.
4. **Evidence:** paste into the Update Log:
   - the red line from step 2 of the edit order;
   - the lines from criterion 2;
   - the green lines for criteria 1 and 3.

## Test plan

- **Refusals:** through `dispatch_shells::dispatch`, with `NoClient`.
- **Delivery:** the delivery function, with `test_bus` and stores built
  in the test.
- **End to end:** the shell fixtures, through the arm.

## Authorizations

- One detached daemon task per accepted background call.
- A new `bg_reader` module.
- A new optional tool parameter, `#[serde(default)]`. There is no IPC
  change and no new tool, so the tool counts stay the same.

## Out of scope

- Starting a chat turn from the notice (phase 10a).
- The prose docs and `sre.toml` (phase 12).
- A cap on concurrent background reads.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–5, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–3 hold.
4. **Evidence** — criterion 4: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently.

## Update Log

### Update — 2026-12-13 14:52 (started)

Work begun on phase 09 (background-readers). Status flipped to `in-progress`
here and in the milestone README.

**Task breakdown:**
1. The parameter: `background` on `watch_shell` / `read_shell_screen` across
   `defs.rs` (ToolDef param), `args.rs` (arg structs + `impl_tool_args!`
   field lists), and the three `pending*` files (`ShellCall` variants, wire
   arms, summary arms). `cargo build` and fix every literal the compiler
   names with `background: false`.
2. Refusals: write `watch_shell_background_is_refused_to_a_ghost` first and
   run it red against the arm that ignores `background`; extract each
   reader's up-front checks into one function both callers use; implement
   the ghost / no-session / no-wait / unknown-shell / bad-regex refusals.
3. `bg_reader.rs`: the notice builder, the delivery function (session-exists
   check under the lock, publish after release), the spawn; then the two
   arms' background branches in `dispatch_shells.rs` (threading
   `ctx.bus` / `ctx.sessions` in via `route.rs`).
4. Verification: the eight named tests, the mutation check, the preservation
   diff, the three integration tests, the four gates; evidence into this log.

### Update — 2026-12-13 15:10 (progress: step 1 of the edit order done)

The `background` parameter is threaded end to end:

- `defs.rs`: a `background` `ParamDef` on both `read_shell_screen` and
  `watch_shell`, describing the deferred `[Background …Completed]` delivery.
- `args.rs`: `#[serde(default, deserialize_with = "lenient_bool")] background:
  Option<bool>` on both arg structs; both now build their `ShellCall` variant
  through hand-written `ToolArgs` impls (`WatchShellArgs` and
  `ReadShellScreenArgs`) rather than the `impl_tool_args!` field-list macro,
  so `self.background.unwrap_or(false)` resolves at one place per tool.
- `pending.rs`: `background: bool` on `ShellCall::WatchShell` and
  `ShellCall::ReadShellScreen`; the three test literals the compiler named
  fixed with `background: false`.
- `pending_wire.rs`: both wire arms now serialize `"background"`.
- `pending_summary.rs`: both summary arms append `" background"` on a
  background call.
- `dispatch_shells.rs`: the two arms' patterns extended (foreground
  behaviour unchanged so far).

`cargo build` clean with zero warnings; `cargo clippy --all-targets
--all-features -- -D warnings` passes; `cargo test --lib` passes (4309
passed, 0 failed); `git diff --stat 23773959 -- <preservation paths>` prints
nothing.

Notable: `WatchShell` had no summary or wire test literal of its own, so the
compiler named only `ReadShellScreen` literals; both variants were updated
anyway.

### Notes for executor — re-dispatch 1 (architect, 2026-12-13)

The first run committed step 1 (`4efa4c1b`, the parameter plumbing), then
read for 100 turns without an edit and was stopped. **Step 1 is done. Do
not re-read the plumbing. Start at step 2, and make your first file edit
by turn 5.** Everything the first run went looking for is answered
below.

- **A "ghost caller" is just `is_ghost: true`.** It is the last argument
  of `dispatch_shells::dispatch`. No ghost session, `GhostSession`,
  `GhostConfig` or `Owner::Ghost` set-up is needed. `session_id` can be
  any string, such as `Some("bg-test")`.
- **Where the tests live.** Create `src/daemon/executor/bg_reader.rs`
  holding only a `#[cfg(test)] mod tests` at first, and add
  `mod bg_reader;` to `src/daemon/executor/mod.rs` beside `mod bg_shell;`.
  `dispatch_shells::dispatch` is `pub(super)`, so it is visible from
  `bg_reader`'s tests as `crate::daemon::executor::dispatch_shells::dispatch`.
  The client is `crate::daemon::executor::client::NoClient`.
- **The first red test, in shape.** It calls `dispatch` with:
  - `&ShellCall::WatchShell { shell: "s9".into(), pattern: None, timeout_secs: 1, background: true }`;
  - `&mut NoClient`, `Some("bg-test")`, `&ShellRegistry::default()`, `true`.

  It takes `crate::test_home()` once, matches
  `ToolCallOutcome::Result(text)`, and asserts `text` starts with
  `Error:` and mentions `background`. Against today's arm it returns the
  unknown-shell error, which never mentions `background`, so it is red.
  Paste that `test result:` line.
- **Threading the handles.** Add two parameters to
  `dispatch_shells::dispatch`:
  - `bus: &std::sync::Arc<crate::bus::Bus>`;
  - `sessions: &crate::daemon::session::SessionStore`.

  `route.rs` passes `ctx.bus, ctx.sessions`. `SessionCtx` already has
  both fields with exactly those types. Update the red test's call when
  the signature changes.
- **The publish lock.** Do not investigate `Bus::publish` further.
  Follow `bg_shell::await_and_notify`: take a bool from
  `with_sessions(&sessions, |store| store.contains_key(&session_id))`,
  return it, and only then call `bus.publish(notice)` outside that
  closure.
- **The notice title** is `[Background Watch Completed]` for both tools.
  The `tool` label says which tool it was.
- **The up-front checks.** Each reader starts with the shell lookup and
  then the regex compiles: `unknown_shell_error(reg, shell)` in
  `shell_watch.rs`, and the `pattern` / `wait_for` compiles at the top
  of `read_shell_screen_in`. Move those lines into
  `pub(crate) fn watch_shell_precheck(reg, shell, pattern) -> Option<String>`
  and `pub(crate) fn read_shell_screen_precheck(reg, shell, pattern, wait_for) -> Option<String>`,
  which return the refusal text. Each reader calls its own precheck
  first, so the foreground behaviour is unchanged.

### Takeover — steps 2 and 3, 2026-12-13 (Claude Code, direct)

**What I kept.** The executor's step-1 plumbing (`4efa4c1b`): the
parameter in the two `ToolDef`s, the `ShellCall` fields, and the wire
and summary arms. The re-dispatch made no edits.

**What I added.**
- **`watch_shell_precheck` and `read_shell_screen_precheck`**
  (`knowledge/shell_watch.rs`, `shell_screen.rs`). Each holds the
  reader's up-front refusals, moved out unchanged, and returns the
  compiled regexes or the refusal text. Each foreground reader now
  calls its own precheck, so its behaviour is unchanged.
- **`src/daemon/executor/bg_reader.rs`**, a child of
  `dispatch_shells.rs` (its only caller), which holds:
  - `background_session`: the ghost and no-session refusals;
  - `start`: the read-needs-a-wait refusal, the precheck, the spawn, and
    the at-once answer;
  - `background_read_notice`: `Source::Background`, name
    `<tool>:<shell>`, title `[Background Watch Completed]`, origin
    session only, the result as the body, `Error` on an `Error:`
    result;
  - `deliver_background_read`: no publish for a gone session, and the
    publish happens after the lock is released;
  - `spawn_background_read`.
- **`dispatch_shells::dispatch`** takes `ctx: SessionCtx` in place of
  `shells`. Its first arm, `background: true` on either tool, hands off
  to `bg_reader::start`, and the foreground arms are untouched. In
  `route.rs` the call stays one line.

**Line caps.** Four hygiene failures, each fixed at its own seam:
- `args.rs` was 822 lines. The step-1 commit had hand-written two
  `ToolArgs` impls only to unwrap an `Option<bool>`. A new
  `lenient_flag` (lenient, absent means false) lets `impl_tool_args!`
  cover both tools again. `update_skill`'s `force` and
  `set_config_secret`'s `move_literal`, which had the same hand-written
  unwrap, now use it too.
- `executor/mod.rs` was 801. `bg_reader` is declared from
  `dispatch_shells.rs` instead.
- The `dispatch` function was 221 lines and `route` was 157. The
  background branches moved into `bg_reader::start`, and the arm takes
  `ctx`.

The allowlist is unchanged.

**Deviations.**
- The refusal and accept tests call `bg_reader::start`, which is the
  whole of the `background: true` arm, rather than `dispatch`. Building
  a `SessionCtx` in a test needs the sandbox, MCP and run registries,
  and those add nothing here.
- The shell-gone test holds the per-id lock as a guard and drops it.

**Red line.** `watch_shell_background_is_refused_to_a_ghost`, against
the arm that ignored `background`:

```
a ghost's background call is refused by name: Error: no shell with id "s9" is in the registry. …
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4319 filtered out; finished in 0.01s
```

**Criterion 2.** The session-exists check was replaced with `true ||`,
then restored:

```
MUTATED:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4326 filtered out; finished in 0.04s
RESTORED:
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4326 filtered out; finished in 0.01s
```

**Criterion 1.**
- The name loop prints nothing.
- `cargo test --lib bg_reader` gives
  `test result: ok. 8 passed; 0 failed; … finished in 3.34s`.

**Criterion 3.**
- The preservation `git diff --stat 23773959 -- …` prints nothing.
- Hygiene, layering and doc_truth pass (16, 14 and 13 passed).

**Gates.** fmt, build and clippy are clean. `cargo test` passed 4495
and failed 0, across 16 binaries.

**Leak check.** `find ~/.daemoneye -newer /tmp/de-m48-09t-marker -not
-path '*/var/*'` prints nothing. Two files that the dispatch-time
marker lists are real chat use from 2026-12-12 (`bender-zfs-check.py`
and its knowledge note), and are not test leaks.

### Review verdict — 2026-12-13

- **Verdict:** escalated
- **Bounces:** none. There were two `hard_fail`s (NoProgressStall at
  100 read-only turns), the second after a refined re-dispatch.
- **Executor:**
  - GLM-5.3-Flash did step 1 (`4efa4c1b`), and that commit broke the
    hygiene line cap on `args.rs` without noticing.
  - Steps 2 and 3, and the cap fixes, were done by Claude Code
    (direct).
- **Scope deviations, accepted:**
  - `bg_reader.rs` is declared from `dispatch_shells.rs`, not
    `executor/mod.rs`.
  - `lenient_flag` also covers `force` and `move_literal`.
  - The refusal tests go through `bg_reader::start`.
- **Calibration:**
  - **Fact sheets don't stop the stall.** The refined re-dispatch
    re-read every file the notes had already answered (100 turns, 0
    edits). On a phase that adds a module plus a detached task plus bus
    delivery, take over after the first stall rather than refining.
  - **Plumbing near a line cap.** A plumbing step that adds fields to a
    file near the cap should name the cap. The step-1 commit left
    hygiene red, with no gate run before it committed.

