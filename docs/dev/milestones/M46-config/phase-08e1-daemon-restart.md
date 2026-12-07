# Phase 08e1 — daemon-restart: `daemoneye restart` and the successor handover

**Milestone:** M46 — Configuration management
**Status:** in-progress
**Drafted:** 2026-12-06
**Depends on:** 08d (done)
**Estimated diff:** about +550 lines
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-06 — drafted (todo).

## Goal

This phase builds the first half of design § 3.7: the daemon restarts
itself so a restart-only key applies without the user leaving the chat.
Three pieces:
- **`Request::Restart`.** It fails closed on an `Error` in the config
  file on disk. Otherwise it answers `Restarting { pid }`, spawns
  `daemoneye daemon --successor` detached, and shuts itself down through
  the normal SIGTERM path.
- **The successor** waits, with a bound, for the instance `flock`, then
  starts normally. A successor that cannot start records why, where
  `daemoneye status` shows it.
- **`daemoneye restart`** sends the request and waits for the new daemon.
  It prints `restarted: pid A → pid B`, or the recorded failure.

The in-flight preconditions (ghost runs, `--cancel-running`, chat
turns) are 08e2. The AI tool and the chat notice are 08f.

## Architecture references

- `docs/design/m46-config.md` § 3.7, "How it works": the fail-closed
  rule and "The handover".
- **The CLAUDE.md invariants this phase must keep:**
  - **Exactly one daemon per `$HOME`.** The `flock` on
    `default_pid_path()` (`src/instance.rs`) is the only authority. The
    PID in the file is diagnostic payload: never branch on it.
  - **Liveness probes are reports, never authorizations.**
  - **`main()` is synchronous so the fork happens before the tokio
    runtime.** The successor is a new process started with
    `std::process::Command`, not a fork of the running daemon.
  - **A non-console `daemoneye daemon` reports success only after its
    forked child has bound the socket** (`src/daemon/ready.rs`). The
    successor goes through the same path. Its parent's exit status goes
    to nobody, so the *child* records any failure.
- **Analogues:**
  - `handle_shutdown` in `src/daemon/server/handlers.rs`: the `Ok`
    reply, then a SIGTERM to self;
  - `handle_reload` and `run_reload` (`src/cli/commands/reload.rs`):
    the request/response pair and the CLI's IPC call;
  - `config::Config::check_file()` / `check_config_text`, which give
    the config-on-disk diagnostics with their severities.

## Current state (what you cannot cheaply derive)

- **`InstanceLock::acquire` only tries once** (`try_lock`). The
  successor needs `acquire_waiting(path, timeout)`: poll `try_lock`
  every 100 ms until it succeeds or `timeout` passes, then return the
  last `AcquireError::Held`.
  - `flock` is per open file description. A second `File::open` +
    `try_lock` in the same process *does* contend, so a unit test can
    hold the lock and release it from another thread.
- **`run_daemon(log_file)`** (`src/daemon/startup.rs`) acquires the lock
  right after logging starts. Thread a `successor: bool` through. A
  successor waits up to `SUCCESSOR_LOCK_WAIT` (60 s: the old daemon's
  shutdown includes the MCP supervisor's 15 s stop); a normal start
  stays `acquire`.
- **`std::env::current_exe()`** on Linux reads `/proc/self/exe`. After
  an upgrade has replaced the binary, it returns a path ending in
  `" (deleted)"`.
  - Strip that suffix, so the successor is the installed binary, which
    picks up an upgrade.
  - Use a pure function, unit-tested.
- **Spawning the successor:**
  - `Command::new(exe).args(["daemon", "--successor"])`;
  - stdin, stdout and stderr set to null;
  - `CommandExt::process_group(0)`, a safe API, so it leaves the old
    daemon's group;
  - the environment inherited: the daemon's own environment, not a
    client's, which is the design's point about API keys in env vars;
  - never `wait`ed.
  Its fork-parent exits once the child is ready or fails, and the old
  daemon is gone by then.
- **The failure record:** `var/run/restart-failed`
  (`config::var_run_dir()`), holding one line, `<unix-ts> <reason>`.
  - A successor that fails to acquire the lock or to start writes it
    before exiting non-zero.
  - A successful start (the socket bound) removes it.
  - `daemoneye status` prints `last restart failed: <reason>` when it is
    present.
  - The path is new: the path-audit inventory
    (`src/config/path_audit.rs`) needs it, and so may the lifecycle
    table. Add what their gates name.
- **`main.rs` has about 771 production lines; the cap is 800.** The
  hygiene allowlist may not grow. The `--successor` flag (hidden from
  `--help`) and a `Restart` command fit; anything larger moves out of
  `main.rs`.
- **Protocol:** adding `Request::Restart` and `Response::Restarting { pid }`
  is adding variants, so `PROTOCOL_VERSION` does **not** change.
- **Gotchas:**
  - No unit test may start a real daemon, send a real SIGTERM, or touch
    the real `~/.daemoneye`. Unit tests hold `crate::test_home()`.
  - The end-to-end test uses `tests/harness/mod.rs`'s `IsolatedEnv`
    (its own `HOME`, its own socket, `start_daemon`), as
    `tests/isolation.rs` does.
  - Stop every daemon a test starts, including the successor. After the
    tests, `pgrep -af '^/home/matt/src/daemoneye/target'` must print
    nothing.
  - **A harness timing flake exists:** `daemon_webhook_returns_200`
    can lose its ephemeral webhook port to a race. Do not "fix" it in
    this phase. Re-run once, and name it in the Update Log if it
    happens.

## Required behaviour

1. **`InstanceLock::acquire_waiting(path, timeout)`**, as above, with
   unit tests: it succeeds once the holder drops the lock, and it gives
   up with `Held` when the lock stays held past `timeout`.
2. **`Request::Restart` in the daemon:**
   1. Check the config file on disk. Any `Error` diagnostic gives
      `Response::Error("restart refused: config.toml has errors — <each
      error>")`, and the daemon keeps running.
   2. Otherwise reply `Response::Restarting { pid: <this pid> }`, spawn
      the successor, and send SIGTERM to self as `handle_shutdown`
      does.
   3. If the spawn fails, reply `Response::Error("restart refused:
      could not start the successor: <e>")` and do not shut down.
   - Put the decision (refuse with the errors, or go) in a pure function
     over the check result, unit-tested with an `Error`, a `Warning`
     only, and a clean config.
3. **`daemoneye daemon --successor`** waits for the lock (Required
   behaviour 1, 60 s) and otherwise starts as `daemoneye daemon` does.
   - It records and removes `var/run/restart-failed` as described above.
   - It logs `successor of a restart` in its startup line.
4. **`daemoneye restart`:**
   1. With no daemon running, it prints `the daemon is not running —
      start it with: daemoneye daemon` and exits 1.
   2. Otherwise it sends `Request::Restart`. An `Error` reply is
      printed, and the command exits 1.
   3. On `Restarting { pid: old }`, it waits up to 75 s, polling the
      socket, for a daemon that answers `Status`/`Ping` with a
      different pid.
      - If one does, print `restarted: pid <old> → pid <new>` and exit
        0.
      - Otherwise, print the `restart-failed` record if present (or
        `the daemon did not come back within 75 s — see daemoneye
        logs`) and exit 1.
5. **`daemoneye status`** prints the failure line when the record
   exists.

## Scope

**Closed file list** (log a reason in the Update Log before touching
any other file):
- `src/instance.rs`
- `src/daemon/startup.rs`, `src/daemon/server/mod.rs`,
  `src/daemon/server/handlers.rs`, and a new `src/daemon/restart.rs`
  (the decision, the exe-path fix, the spawn, the failure record), with
  `src/daemon/mod.rs` declaring it
- `src/ipc.rs` and `src/ipc_types.rs` (the two variants and their
  `kind()` names)
- `src/main.rs` (the hidden flag, the `Restart` command, the
  `run_daemon` argument)
- `src/cli/commands/restart.rs` (new), `src/cli/commands/mod.rs`,
  `src/cli/status.rs`
- `src/config/load.rs` (the record's path), `src/config/path_audit.rs`
  and `src/config/lifecycle.rs` only as their gates ask
- `tests/isolation.rs` (the end-to-end test)
- this phase doc (Update Log, task breakdown)

**Edit order** (make your first edit by turn 30):
1. `acquire_waiting` and its tests.
2. `src/daemon/restart.rs`: the pure decision and exe-path functions,
   with tests.
3. The two IPC variants and the daemon handler.
4. `--successor` through `main.rs` and `run_daemon`, with the failure
   record.
5. `daemoneye restart` and the `status` line.
6. The end-to-end test, then the gates.

## Acceptance criteria

1. `cargo test --lib -- instance` passes, including the two
   `acquire_waiting` tests.
2. `cargo test --lib -- daemon::restart` passes. It covers:
   - the decision: an `Error` refuses and names the error, while a
     `Warning` only or a clean config goes;
   - the `" (deleted)"` strip, in both its present and absent cases.
3. `cargo test --test isolation` passes. It includes a test that, in an
   `IsolatedEnv`:
   1. starts the daemon;
   2. runs `daemoneye restart`, which exits 0 and prints
      `restarted: pid`;
   3. checks that `daemoneye status` then succeeds against a daemon
      whose pid differs from the first;
   4. stops it.
   Another test writes a config with an `Error` into the env and shows
   that `daemoneye restart` exits 1 with `restart refused`, after which
   the original pid still answers.
4. **Preservation:**
   - `git diff HEAD -- src/ipc.rs | grep PROTOCOL_VERSION` prints
     nothing;
   - `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/*allowlist*`
     prints nothing.
5. **Real-HOME check:**
   `touch /tmp/de-08e1-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents ~/.daemoneye/var/run -newer /tmp/de-08e1-marker`
   prints nothing.
6. The four gates pass: `cargo fmt --all -- --check`, `cargo build`,
   `cargo clippy --all-targets --all-features -- -D warnings` and
   `cargo test`. After them,
   `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.

## Test plan

- Unit tests as in criteria 1–2.
- The two `tests/isolation.rs` tests drive the real binary under the
  harness's own `HOME` and stop every daemon they start.

## Authorizations

- `src/ipc.rs`: two new variants, with no protocol bump.
- No new dependencies. No `unsafe` beyond the existing SIGTERM-to-self
  pattern (`handle_shutdown`), if the handler reuses it.

## Out of scope

- Refusing on in-flight ghost runs or chat turns, and
  `--cancel-running` (08e2).
- The AI restart tool, waiting for the asking turn to end, and the
  post-restart chat notice (08f).
- CLAUDE.md and README (phase 09).

## Spec

1. **Break down** — read this doc, `src/instance.rs`, `run_daemon`'s
   start in `src/daemon/startup.rs`, `handle_shutdown`, and
   `tests/harness/mod.rs`'s `IsolatedEnv`; write a task breakdown into
   the Update Log.
2. **Implement** — Required behaviour 1–5, in the edit order above.
3. **DoD** — the four gates and acceptance criteria 1–6.
4. **Evidence** — paste each criterion's command and its output (the
   `test result:` line for test runs) into the Update Log.

You have up to 1200 turns; use them efficiently. Read the scoping
hints first and widen only if you must, logging why.

## Update Log

### Update — 2026-12-07 00:57 (started)

Work has begun on Required behaviour 1–5 in the phase's edit order.

**Task breakdown:**
1. `InstanceLock::acquire_waiting(path, timeout)` + unit tests (succeeds after
   the holder drops; `Held` past the timeout).
2. `src/daemon/restart.rs`: the pure restart decision over a `ConfigCheck`,
   the `current_exe()` `" (deleted)"` strip, the successor spawn, and the
   `var/run/restart-failed` record — each with unit tests.
3. IPC: `Request::Restart` and `Response::Restarting { pid }` (no protocol
   bump), the daemon handler, and `Request::Restart` dispatch.
4. `--successor` (hidden) through `main.rs` → `run_daemon(successor)`, with
   `acquire_waiting(SUCCESSOR_LOCK_WAIT)` and the failure record
   write/remove.
5. `daemoneye restart` (`src/cli/commands/restart.rs`) and the
   `last restart failed:` line in `daemoneye status`.
6. The two `tests/isolation.rs` end-to-end tests, then path-audit /
   lifecycle rows and the four gates.

### Update — 2026-12-07 01:20 (end-to-end verification)

All evidence gathered in one session against the real binary.

**Criterion 1 — `cargo test --lib -- instance`:**
```
test instance::tests::acquire_waiting_succeeds_once_the_holder_drops ... ok
test instance::tests::acquire_waiting_gives_up_with_held_past_the_timeout ... ok
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 3717 filtered out
```

**Criterion 2 — `cargo test --lib -- daemon::restart`:**
```
test daemon::restart::tests::an_error_refuses_and_names_the_error ... ok
test daemon::restart::tests::a_warning_only_config_goes ... ok
test daemon::restart::tests::a_clean_config_goes ... ok
test daemon::restart::tests::deleted_suffix_is_stripped_when_present ... ok
test daemon::restart::tests::deleted_suffix_is_left_alone_when_absent ... ok
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured
```

**Criterion 3 — `cargo test --test isolation`** (real binary, harness HOME):
```
test restart_hands_over_to_a_new_daemon ... ok
test restart_refuses_on_a_config_with_errors ... ok
test result: ok. 16 passed; 0 failed; 1 ignored; 0 measured
```
`restart_hands_over_to_a_new_daemon` is the positive control for itself: it
reads the first daemon's pid from the pid file, asserts the CLI printed
`restarted: pid`, then asserts the pid file's pid *differs* and `status`
succeeds against the successor. `restart_refuses_on_a_config_with_errors`
appends `bogus_key = 1` to the env's config.toml and asserts exit 1,
`restart refused` on stderr, the pid file unchanged, and `ping` still
answering from the original daemon.

**Criterion 4 — preservation:**
```
$ git diff HEAD -- src/ipc.rs | grep PROTOCOL_VERSION   → no output (exit 1)
$ git diff --stat HEAD -- Cargo.toml Cargo.lock 'tests/*allowlist*'  → no output
```

**Criterion 5 — real-HOME check:**
```
$ touch /tmp/de-08e1-marker; cargo test; find ~/.daemoneye/etc \
    ~/.daemoneye/agents ~/.daemoneye/var/run -newer /tmp/de-08e1-marker
```
`find` printed nothing; the full suite passed (3890 passed, 0 failed across
all targets).

**Criterion 6 — the four gates:**
```
$ cargo fmt --all -- --check          → ok
$ cargo build                         → Finished `dev` profile, no warnings
$ cargo clippy --all-targets --all-features -- -D warnings
                                      → Finished, no warnings
$ cargo test                          → 3890 passed, 0 failed
$ pgrep -af '^/home/matt/src/daemoneye/target'  → no output (exit 1)
```
No `daemon_webhook_returns_200` timing flake was observed in any run.
