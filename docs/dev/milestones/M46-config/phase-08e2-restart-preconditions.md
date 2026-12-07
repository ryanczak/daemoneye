# Phase 08e2 — restart-preconditions: in-flight ghost runs and chat turns

**Milestone:** M46 — Configuration management
**Status:** todo
**Drafted:** 2026-12-06
**Depends on:** 08e1 (done)
**Estimated diff:** about +350 lines
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-06 — drafted (todo).

## Goal

08e1 made `Request::Restart` fail closed on a config `Error`. A restart
also throws away the work in flight. This phase builds the rest of
design § 3.7's fail-closed rule:
- **Ghost runs in flight refuse the restart.** The refusal names each
  run. `daemoneye restart --cancel-running` cancels them first, and
  each one ends `Cancelled`.
- **Chat turns in flight are waited for,** for up to 30 s. A turn still
  running at that bound refuses the restart, named.

The daemon keeps running on every refusal. The AI restart tool, the
"wait for the asking turn" rule and the post-restart chat notice are
08f.

## Architecture references

- `docs/design/m46-config.md` § 3.7, "Fail closed" and "Ordering".
- **What a restart loses** (design § 3.7): in-flight ghost runs, in-flight
  chat turns. Shells, sandboxes a live shell owns, schedules and
  sessions survive, so they are not preconditions.
- **Analogues:**
  - `handle_restart` (`src/daemon/server/handlers.rs`) and the pure
    `decide` / `restart_errors` (`src/daemon/restart.rs`): this phase
    extends both;
  - `Request::Cancel`'s handler (`src/daemon/server/mod.rs`) and
    `RunRegistry::cancel_session` / `cancel_run`: how a run is
    cancelled today;
  - the test `two_run_registries_do_not_share_runs`
    (`src/daemon/run/registry.rs`): how a test registers a run on its
    own registry.

## Current state (what you cannot cheaply derive)

- **Every in-flight run is in `DaemonState.runs`** (`RunRegistry`,
  `src/daemon/run/registry.rs`):
  - its `cancels` map holds every running run, keyed by run id. Chat
    turns register there in `run_conversation_loop`
    (`src/daemon/stream/conversation.rs`); ghost runs register through
    `register_ghost_run` (`src/daemon/ghost.rs`).
  - its `active` map is session id → run id. Ghost runs always register
    their session there. A chat turn registers only when it has a
    session id.
  - A ghost session id starts `ghost-` (`daemon::is_ghost_session_id`).
  - The guards remove a run from both maps when it ends.
- **Cancelling a run** is `RunRegistry::cancel_run(&run_id,
  CancelReason::UserStop)`. A cancelled ghost run finishes its current
  stage, records `Cancelled` and drops its guards; that is the only
  sign it has stopped.
- **`Request::Restart` is a unit variant today,** added in 08e1 and not
  yet released. Giving it a field changes no released peer, so there is
  no `PROTOCOL_VERSION` bump (CLAUDE.md, the `PROTOCOL_VERSION`
  invariant, counts released peers).
- **`src/main.rs` has 787 production lines against the 800 cap**
  (`tests/hygiene.rs`). The `--cancel-running` flag must fit in what
  is left: a doc line, `#[arg(long)]` and the field, plus passing it on.
- **`handle_restart` replies only after its checks,** so the CLI's
  `recv` waits through the chat-turn wait. The CLI's 75 s wait for the
  successor starts after the reply and does not change.

## Required behaviour

1. **`Request::Restart { cancel_running: bool }`**, the field
   `#[serde(default)]`.
   - `daemoneye restart --cancel-running` sends `true`; plain
     `daemoneye restart` sends `false`.
   - `--help` names the flag: "cancel in-flight ghost runs first".
2. **`RunRegistry::in_flight()`** returns every run in the `cancels`
   map, each with the session the `active` map gives it, or `None` when
   it has none. Order: by run id, so refusals are stable.
3. **The restart preconditions,** in `src/daemon/restart.rs`, checked
   in `handle_restart` after the config check and before the spawn:
   1. Split `in_flight()` into ghost runs (a session that
      `is_ghost_session_id`) and chat turns (every other run, a
      session-less one included).
   2. **Ghost runs, without `cancel_running`:** refuse at once, with no
      wait:
      `restart refused: ghost runs in flight: <run_id> (<session>), … — run "daemoneye restart --cancel-running" to cancel them first`.
   3. **Ghost runs, with `cancel_running`:** cancel each one with
      `CancelReason::UserStop`, log it, and add it to the wait in 4.
   4. **The wait:** poll `in_flight()` every 100 ms until none of the
      chat turns and cancelled ghost runs seen in step 1 remain, for up
      to `RUN_WAIT` (30 s, one `pub const` in `src/daemon/restart.rs`).
      A run that started after step 1 is not waited for.
   5. **At the bound,** refuse with the runs still there:
      `restart refused: still running after 30 s: <run_id> (<session or "no session">), …`.
      Ghost runs that were cancelled stay cancelled.
   6. With nothing in flight, the restart goes on at once, as in 08e1.
4. **The wait is testable without a daemon.** It takes the
   `RunRegistry` and the bound as parameters. The decision that maps
   in-flight runs and `cancel_running` to refuse / cancel-and-wait /
   go is a pure function.
5. **Every refusal keeps the daemon running** and goes back as
   `Response::Error`, which `daemoneye restart` prints before exiting 1
   (already 08e1's path).

## Scope

**Closed file list** (log a reason in the Update Log before touching
any other file):
- `src/daemon/run/registry.rs` or `src/daemon/run/active.rs`
  (`in_flight()`, and its tests)
- `src/daemon/restart.rs` (the decision, the wait, `RUN_WAIT`, tests)
- `src/daemon/server/handlers.rs`, `src/daemon/server/mod.rs`
  (`handle_restart` takes the state and the flag)
- `src/ipc.rs`, `src/ipc_tests.rs` (the field and its round trip)
- `src/main.rs` (the flag only), `src/cli/commands/restart.rs`
- `tests/isolation.rs` (one test)
- this phase doc (Update Log, task breakdown)

**Edit order** (make your first edit by turn 30):
1. `in_flight()` and its test.
2. The pure decision and the wait in `src/daemon/restart.rs`, with
   tests.
3. The IPC field, the CLI flag, then `handle_restart`.
4. The isolation test, then the gates.

## Gotchas

- **Each unit test owns its own `RunRegistry::default()`.** Tests run
  in parallel. A test that uses `run::global()` sees other tests' runs,
  and its "nothing in flight" check fails at random. Take the HOME
  guard the same way `two_run_registries_do_not_share_runs` does.
- **Time-bound tests use `#[tokio::test(start_paused = true)]`** and a
  short bound parameter, so the 30 s wait never runs in real time.
- **A refusal test asserts substrings,** for example the run id and
  `--cancel-running`, never the whole message.
- **There is no in-flight ghost run in an `IsolatedEnv`** without a
  model. The end-to-end test covers only the flag's path: nothing in
  flight, `--cancel-running`, and the handover still happens.

## Acceptance criteria

1. `target/debug/daemoneye restart --help 2>&1 | grep -c -- '--cancel-running'`
   prints `1` (today: `0`).
2. `cargo test --lib -- daemon::run` passes, including a test of
   `in_flight()`. That test registers a chat run with a session, a
   chat run without one, and a ghost run on its own registry. It sees
   all three with their sessions, and sees none once the guards drop.
3. `cargo test --lib -- daemon::restart` passes, including tests that:
   - a ghost run without `cancel_running` refuses, naming the run id
     and `--cancel-running`;
   - with `cancel_running`, every ghost run's `RunCancelSignal` reports
     `CancelReason::UserStop`, and the wait returns once its guards
     drop;
   - a chat turn whose guards drop before the bound lets the restart go;
   - a chat turn still running at the bound refuses, naming its run id;
   - nothing in flight goes with no wait.
4. `cargo test --lib -- ipc` passes, with a round trip of
   `Request::Restart { cancel_running: true }` and a test that
   `{"Restart":{}}` reads as `cancel_running: false`.
5. `cargo test --test isolation -- restart` passes: the three 08e1
   tests, and a new one that starts the daemon, runs
   `daemoneye restart --cancel-running` (exit 0, prints
   `restarted: pid`), and stops it.
6. **Preservation:**
   - `git diff HEAD -- src/ipc.rs | grep PROTOCOL_VERSION` prints
     nothing;
   - `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/*allowlist*`
     prints nothing.
   - `cargo test --test hygiene` passes (`src/main.rs` stays within
     800 production lines).
7. **Real-HOME check:**
   `touch /tmp/de-08e2-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents ~/.daemoneye/var/run -newer /tmp/de-08e2-marker`
   prints nothing.
8. The four gates pass: `cargo fmt --all -- --check`, `cargo build`,
   `cargo clippy --all-targets --all-features -- -D warnings` and
   `cargo test`. After them,
   `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.
9. **Mechanical evidence.** Every command above is run with its output
   redirected to a file, and the file is pasted into the Update Log
   unedited (whole `test result:` lines).

## Test plan

- Unit tests as in criteria 2–4, on per-test registries with paused
  time.
- The isolation test drives the real binary under the harness's own
  `HOME` and stops every daemon it starts.

## Authorizations

- `src/ipc.rs`: a `#[serde(default)]` field on the unreleased
  `Request::Restart`, with no protocol bump.
- No new dependencies. No new `unsafe`.

## Out of scope

- The AI restart tool, its panel, and waiting for the asking turn to
  end (08f).
- The post-restart notice in chat, and showing a failed restart in the
  next `chat` (08f).
- CLAUDE.md and README (phase 09).

## Spec

1. **Break down** — read this doc, `src/daemon/run/registry.rs` and
   `active.rs`, `src/daemon/restart.rs` and `handle_restart`; write a
   task breakdown into the Update Log.
2. **Implement** — Required behaviour 1–5, in the edit order above.
3. **DoD** — the four gates and acceptance criteria 1–8.
4. **Evidence** — criterion 9: each criterion's command and its
   captured output in the Update Log.

You have up to 1200 turns; use them efficiently. Read the scoping
hints first and widen only if you must, logging why.

## Update Log
