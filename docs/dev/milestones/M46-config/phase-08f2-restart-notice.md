# Phase 08f2 — restart-notice: the reconnected chat is told what the restart did

**Milestone:** M46 — Configuration management
**Status:** todo
**Drafted:** 2026-12-07
**Depends on:** 08f1 (done)
**Estimated diff:** about +350 lines

## Status history

- 2026-12-07 — drafted (todo).

## Goal

After a restart, the chat that reconnects shows what happened, without
the user asking (design § 3.7, "Afterwards"):
- **Success:** the daemon restarted, old pid → new pid, and the config
  keys it applied.
- **Failure:** a restart whose successor failed leaves no daemon. The
  next daemon to start, started by hand, tells the next chat why the
  restart failed. Today every start clears the failure record before
  any chat can see it.

## Architecture references

- `docs/design/m46-config.md` § 3.7, "The handover" and "Afterwards".
- **Analogues:**
  - the failure record (`failure_record_path`, `record_failure`,
    `clear_failure_record`, `failure_record_line` in
    `src/daemon/restart.rs`), a one-line file in `var/run`;
  - the away digest (`src/daemon/away_digest.rs`,
    `take_away_digest_on_attach`), a one-time text delivered in the
    chat attach reply;
  - `handle_chat_attach` and `join_brief_and_digest`
    (`src/daemon/server/chat_presence.rs`), which build the attach
    reply.

## Current state (what you cannot cheaply derive)

- **Every handover goes through `daemon::restart::signal_handover(pid)`**:
  - `handle_restart` (`src/daemon/server/handlers.rs`), for
    `daemoneye restart`;
  - `after_turn_restart` (`src/daemon/restart.rs`), for the
    `restart_daemon` tool.

  It writes the `daemon_restart` event and sends SIGTERM to self. The
  successor is already spawned by then, and it waits for this daemon's
  instance `flock`, so anything written before the SIGTERM is on disk
  before the successor's startup runs.
- **The keys a restart applies** are `crate::config::pending_restart_keys()`
  in the old daemon at the moment of the handover.
- **The sessions with a live chat** are `PresenceRegistry::session_ids()`
  (`state.presence`).
- **Every start, normal or successor, clears the failure record** in
  `run_daemon_after_lock` (`src/daemon/startup.rs`), before the socket
  binds.
- **A reconnecting chat client attaches again** (`Request::ChatAttach`,
  `src/cli/commands/chat_presence.rs`). It shows the attach reply's
  `SystemMsg`, if there is one. The client's attach parser accepts
  **zero or one** `SystemMsg` and then `Ok`, nothing else.

## Required behaviour

1. **The old daemon writes a restart notice** at the handover: a file
   `var/run/restart-notice` holding the old pid, the keys waiting
   (`pending_restart_keys()`), the session ids with a live chat, and a
   timestamp. It is written by the shared handover, so both entry points
   write it, before the event and the SIGTERM. A failed write is
   logged, and the restart goes on.
2. **Every daemon start reads it.** In `run_daemon_after_lock`, before
   the failure record is cleared:
   - read and remove `restart-notice`;
   - read the failure record;
   - build at most one pending notice, held on `DaemonState`.

   An unreadable or malformed notice file is removed and logged, never
   fatal. Its text:
   - **Notice, no failure record:** names the restart, the old pid and
     the new pid (this process), and the keys applied, or says that no
     keys were waiting.
   - **Notice and a failure record:** names the old pid, the new pid,
     and the failure reason. The restart's own successor failed, and
     this daemon was started afterwards.
   - **Failure record only:** the `failure_record_line()` text.
   - **Neither:** no notice.
3. **Delivery.** When a chat attaches (`handle_chat_attach`), the
   pending notice's text is part of the attach reply's single
   `SystemMsg`, joined with the catch-up brief and the away digest.
   The rules:
   - each session gets it at most once;
   - only the sessions the notice names get it, or any session when it
     names none (`daemoneye restart` with no chat attached);
   - nothing is delivered once the notice is older than a bound
     (a named const, 10 minutes, measured from this daemon's start).

   The delivery decision is a pure function of the notice, the session
   id and the time, so it is unit-tested without a socket.
4. **No new IPC.** There are no new `Request`/`Response` variants and no
   `PROTOCOL_VERSION` bump.

## Scope

**Closed file list** (log a reason in the Update Log before touching
any other file):
- a new `src/daemon/restart_notice.rs`, declared in `src/daemon/mod.rs`:
  the file format, write and take, the text, and the delivery rule;
- `src/daemon/restart.rs` (`signal_handover` takes what the notice needs);
- `src/daemon/server/handlers.rs` (`handle_restart`'s call);
- `src/daemon/state.rs` (the pending notice field: initialised inside
  `new` and `new_for_test`, so no constructor gains a parameter);
- `src/daemon/startup.rs` (read before the failure record is cleared,
  then install on the state);
- `src/daemon/server/chat_presence.rs` (delivery into the attach reply);
- `tests/isolation.rs`;
- this phase doc (Update Log, task breakdown).

**Edit order** (make your first edit by turn 30):
1. `restart_notice.rs`: the type, the text, write and take, the delivery
   rule, and their unit tests.
2. `signal_handover` writes the notice; `handle_restart` and
   `after_turn_restart` pass what it needs.
3. `startup.rs` reads the notice before the failure record is cleared;
   `state.rs` holds it.
4. `chat_presence.rs` delivers it, with a test.
5. The isolation tests, then the gates.

## Gotchas

- **One `SystemMsg`, then `Ok`.** The notice joins the brief and digest
  in the same `SystemMsg`. A second `SystemMsg` frame breaks the client's
  attach parser.
- **Order at start:** the notice and the failure record are read before
  `clear_failure_record()` runs, or the failure is lost.
- **No test may signal the test process or spawn a successor.**
  `signal_handover` itself is not unit-tested; the write it calls is.
  The isolation test proves the whole path against a real daemon.
- **Real HOME.** Unit tests that write `var/run` files use
  `crate::test_home()`. 08d's tests once wrote the real
  `~/.daemoneye/etc/config.toml`.
- **Each test owns its state.** Use a fresh `PresenceRegistry` and
  `DaemonState::new_for_test(..)` (or the `drive` helper's `new_for_test_parts`) per test, never a shared global.
- **Pin substrings, not whole strings.** A test asserts that the text
  contains the old pid, the new pid, each key and the reason. It does
  not paste the rendered text.

## Acceptance criteria

1. `test -f src/daemon/restart_notice.rs` succeeds (today: no such
   file).
2. `cargo test --lib -- restart_notice` passes, with tests that:
   - the success text names both pids and each key, and says so when no
     keys were waiting;
   - with a failure record, the text names both pids and the reason;
   - with a failure record alone, the text is `failure_record_line()`'s;
   - write then take round-trips the old pid, keys and sessions, and
     removes the file;
   - take with no files gives no notice, and a malformed notice file is
     removed and gives no notice from the notice;
   - delivery: once per session; an unnamed session gets nothing when
     sessions are named; any session gets it when none are named;
     nothing after the bound.
3. `cargo test --lib -- server::chat_presence` passes, with a test that
   an attach for a named session gets one `SystemMsg` containing the
   notice, then `Ok`, and that a second attach for the same session gets
   no notice.
4. `cargo test --test isolation -- restart` passes:
   - `restart_hands_over_to_a_new_daemon` also attaches a chat
     (`Request::ChatAttach`) to the successor, and its `SystemMsg`
     contains the old pid and the new pid;
   - a new test: with a `restart-notice` and a `restart-failed` file
     written into `var/run` before the daemon starts, a `ChatAttach`
     gets a `SystemMsg` containing the failure reason, and both files
     are gone afterwards.
5. **Preservation:**
   - `git diff HEAD -- src/ipc.rs src/ipc_types.rs` prints nothing;
   - `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/*allowlist*`
     prints nothing.
6. **Real-HOME check:**
   `touch /tmp/de-08f2-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents ~/.daemoneye/var/run -newer /tmp/de-08f2-marker`
   prints nothing.
7. The four gates pass: `cargo fmt --all -- --check`, `cargo build`,
   `cargo clippy --all-targets --all-features -- -D warnings` and
   `cargo test`. After them,
   `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.
8. **Mechanical evidence.** Every command above runs with its output
   redirected to a file, and the file is pasted into the Update Log
   unedited (whole `test result:` lines).

## Test plan

- Unit tests in `restart_notice.rs` (criterion 2) under `test_home()`.
- One `handle_chat_attach` test (criterion 3) on a test state,
  driving the attach the way the existing `chat_presence.rs` tests do.
- Two isolation tests (criterion 4). The existing
  `daemon_start_replays_active_alerts` shows how to talk to an isolated
  daemon's socket with the crate's own `send_request` / `recv`.

## Authorizations

- No IPC change, no new dependency, no new `unsafe`.

## Out of scope

- The client: it already shows the attach reply's `SystemMsg`.
- `run_successor_daemon` records a failure whenever
  `run_daemon_after_lock` returns `Err`, even after a successful start.
  Leave it as it is.
- CLAUDE.md, `docs/architecture.md` (phase 09).

## Spec

1. **Break down** — read this doc, `src/daemon/restart.rs`,
   `src/daemon/away_digest.rs` and `handle_chat_attach`; write a task
   breakdown into the Update Log.
2. **Implement** — Required behaviour 1–4, in the edit order above.
3. **DoD** — the four gates and acceptance criteria 1–7.
4. **Evidence** — criterion 8: each criterion's command and its
   captured output in the Update Log.

You have up to 1200 turns; use them efficiently. Read the scoping
hints first and widen only if you must, logging why.

## Update Log
