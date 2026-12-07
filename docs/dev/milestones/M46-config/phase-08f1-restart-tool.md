# Phase 08f1 — restart-tool: the approval-gated `restart_daemon` AI tool

**Milestone:** M46 — Configuration management
**Status:** todo
**Drafted:** 2026-12-06
**Depends on:** 08e2 (done)
**Estimated diff:** about +600 lines
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-06 — drafted (todo).

## Goal

A restart-only change (`set_config` reports it under "waiting for a
restart") is applied by an AI-requested self-restart that the user
approves, without leaving the chat (design § 3.7, PE decision
2026-12-04). This phase adds the `restart_daemon` tool:
- **Always asked, never session-approved.** The panel names the keys
  waiting for the restart and any ghost runs it would cancel.
- **Refused to ghosts.**
- **It waits for the asking turn.** On approval the tool only records
  the intent. The restart begins after this turn has sent its final
  answer, through the same checks as `daemoneye restart`.
- A restart refused at that point is told to the user's chats.

The chat notice after the restart (old pid → new pid, the keys applied)
and showing a failed restart in the next chat are 08f2.

## Architecture references

- `docs/design/m46-config.md` § 3.7, "How it works" (entry points, fail
  closed, ordering).
- CLAUDE.md § "Adding a new AI tool (checklist)": every step applies.
  The tool's group is `config` (deferred); its category is `Write`. It
  prompts, so it goes in `APPROVAL_GATED_TOOLS` and is marked `**⚠**`
  in the README.
- **Analogues:**
  - `set_config_secret` (`src/daemon/executor/dispatch_config_secret.rs`,
    a child module of `dispatch_config.rs`): a config-group tool with its
    own file, its ghost refusal (`GHOST_REFUSAL`) and its tests in
    `dispatch_config_tests.rs`;
  - `McpCallPrompt` / `Request::McpCallResponse` and its client panel
    (`src/cli/commands/stream_prompts_mcp.rs`, M44 06b): the newest
    prompt frame with its own panel;
  - `check_in_flight`, `decide`, `restart_errors`, `spawn_successor`
    (`src/daemon/restart.rs`) and `handle_restart`
    (`src/daemon/server/handlers.rs`): the checks and the handover this
    phase reuses;
  - `ConfigHandle::reload` (`src/config/handle.rs`): the restart-only
    section diff.

## Current state (what you cannot cheaply derive)

- **`handle_restart`** runs: the config check (`decide`), then
  `check_in_flight(&state.runs, cancel_running, RUN_WAIT)`, then
  `spawn_successor`, the `Restarting` reply, a `daemon_restart` event and
  SIGTERM to self. The tool's after-turn path needs the same checks and
  handover, minus the reply.
- **The keys waiting for a restart** are computed only inside
  `ConfigHandle::reload`: for each `restart_sections()` section, the
  `dotted_diff` between the running config and the file, kept where
  `reload_class(key) == ReloadClass::Restart`. Nothing exposes that diff
  without also swapping the config.
- **The config dispatcher has no run registry.**
  `dispatch_config::dispatch(call, id, client, is_ghost, session_id)` is
  called from `route` (`src/daemon/executor/route.rs`). `SessionCtx`
  (`src/daemon/executor/mod.rs`) carries `sessions`, `bus`, `mcp`, but
  not `DaemonState.runs`.
- **A chat turn ends** when `stream::run_conversation_loop` returns. It
  is the tail call of `handle_ask` (`src/daemon/server/ask.rs`). The
  turn's run guards (`register_run` / `register_active`) are locals of
  `run_conversation_loop`, so they are gone once it returns.
- **`DaemonState.presence.broadcast(msg)`** pushes a `SystemMsg` frame to
  every live chat presence connection. That is how a refusal after the
  turn reaches the user.

## Required behaviour

1. **`ConfigCall::RestartDaemon { cancel_running: bool }`**, wire name
   `restart_daemon`, `cancel_running` optional and defaulting to
   `false`. Group `config`, category `Write`, in `APPROVAL_GATED_TOOLS`.
   The description says that the tool applies the keys `set_config`
   reported as waiting for a restart, that the user is always asked, and
   that the restart begins after this answer and the chat reconnects by
   itself.
2. **The keys waiting for a restart:** a function in
   `src/config/handle.rs` (for example `ConfigHandle::pending_restart_keys()`)
   that returns that diff without swapping anything. `reload` uses the
   same helper, so the two cannot disagree.
3. **The tool, in order** (in a new `src/daemon/executor/dispatch_config_restart.rs`,
   declared like `dispatch_config_secret.rs`):
   1. A ghost is refused (`GHOST_REFUSAL`'s pattern), with no prompt.
   2. A config file with an `Error` is refused with no prompt, naming
      the errors (`restart_errors` + `decide`).
   3. Ghost runs in flight (`RunRegistry::in_flight()`, the ghost
      predicate in `daemon::restart`), with `cancel_running` false: refused
      with no prompt, naming the runs and saying the call can be repeated
      with `cancel_running: true`.
   4. Otherwise the panel: `Response::RestartPrompt { id,
      restart_required: Vec<String>, cancel_runs: Vec<String> }`, where
      `cancel_runs` names the ghost runs `cancel_running` would cancel.
      The client answers `Request::RestartResponse { id, approved }`.
   5. **Denied:** the result says the daemon was not restarted.
   6. **Approved:** record the intent for this session (for example a
      `pending_restart: Option<bool>` on the session's `SessionEntry`,
      holding `cancel_running`). The result says the restart begins after
      this answer, lists the keys it will apply (or says none are
      waiting), and tells the model to finish its answer now.
4. **The panel** (client, a new `src/cli/commands/stream_prompts_restart.rs`):
   titled as a daemon restart, listing the waiting keys (or "no keys are
   waiting; the daemon restarts as is") and the ghost runs that will be
   cancelled. It offers yes and no only: no session approval. Its body
   is a pure function, so a test pins what it names.
5. **After the turn** (`handle_ask`, once `run_conversation_loop` has
   returned, whatever its result): take this session's intent. If there
   was one, spawn a task that:
   1. runs the same checks as `handle_restart` (config, then
      `check_in_flight(&state.runs, cancel_running, RUN_WAIT)`), through
      one shared function in `src/daemon/restart.rs` that `handle_restart`
      also calls;
   2. on a refusal, or a failed `spawn_successor`: logs it, writes a
      `daemon_restart_refused` event with the reason, and
      `presence.broadcast`s the reason. The daemon keeps running;
   3. otherwise: `presence.broadcast`s `restarting: daemon pid <pid>
      hands over to its successor; this chat reconnects`, writes the
      `daemon_restart` event, and sends SIGTERM to self. This is
      `handle_restart`'s handover without the reply, through the same
      shared code.
6. **IPC:** `Response::RestartPrompt` and `Request::RestartResponse` are
   new variants, so there is no `PROTOCOL_VERSION` bump. Both have
   round-trip tests and `kind()` names.

## Scope

**Closed file list** (log a reason in the Update Log before touching
any other file):
- the tool plumbing: `src/ai/types/pending.rs`, `pending_wire.rs`,
  `pending_summary.rs`, `src/ai/tools/args.rs`, `defs.rs`,
  `dispatch.rs`, `src/ai/tools/dispatch_tests.rs` (its pinned counts)
- `src/daemon/executor/dispatch_config.rs`, a new
  `dispatch_config_restart.rs`, `dispatch_config_tests.rs`,
  `src/daemon/executor/route.rs`, `src/daemon/executor/mod.rs`
  (`SessionCtx` gains the run registry, for example
  `runs: &'a RunRegistry`, and every constructor passes one)
- `src/daemon/session.rs` (the intent on `SessionEntry`)
- `src/daemon/restart.rs`, `src/daemon/server/handlers.rs`,
  `src/daemon/server/ask.rs`, `src/daemon/server/mod.rs`
- `src/config/handle.rs`
- `src/ipc.rs`, `src/ipc_types.rs`, `src/ipc_tests.rs`
- `src/cli/commands/stream_ask.rs`, `stream_prompts.rs`, a new
  `stream_prompts_restart.rs`
- `assets/prompts/sre.toml` (and `src/config/seeds.rs` if it pins the
  text), `CLAUDE.md` (the tool row and the counts line only),
  `README.md` (the config group's row and the three counts)
- the generated config reference, re-blessed only if a gate asks
- this phase doc (Update Log, task breakdown)

**Edit order** (make your first edit by turn 30):
1. `pending_restart_keys` and its test.
2. The shared checks-and-handover function in `src/daemon/restart.rs`;
   `handle_restart` switches to it (the 08e1/08e2 tests stay green).
3. The tool plumbing (checklist steps 1–4), `SessionCtx.runs`, the IPC
   variants.
4. `dispatch_config_restart.rs` and its tests.
5. The client panel and its test.
6. The after-turn trigger in `handle_ask`.
7. `sre.toml`, CLAUDE.md, README; then the gates.

## Gotchas

- **The asking turn must be gone before the after-turn checks.** If the
  checks run while `run_conversation_loop`'s guards are alive, the
  restart waits 30 s on its own turn and then refuses itself. Take the
  intent after the loop has returned, never inside it.
- **Each test owns its own `RunRegistry::default()`** (parallel tests).
- **No test may signal or restart the test process,** or spawn a
  successor. Test the after-turn path through its refusal branch (for
  example a config with an `Error`, or a chat turn still in flight on the
  test's registry with a short paused-time bound), with a test presence
  registry. Leave the SIGTERM branch to the live close (phase 09).
- **Real HOME.** Tests that write a config file use the test HOME guard
  the existing `dispatch_config_tests.rs` tests use. 08d's tests once
  wrote the real `~/.daemoneye/etc/config.toml`.
- **`tests/doc_truth.rs` enforces** the CLAUDE.md row, the counts line
  (53 tools: 31 core + 22 deferred), the README rows and counts, and the
  `**⚠**` mark. `dispatch_tests.rs` pins the counts too.

## Acceptance criteria

1. `grep -c '"restart_daemon"' src/ai/tools/defs.rs` prints at least 1
   (today: `0`), and `restart_daemon` is in `APPROVAL_GATED_TOOLS`.
2. `cargo test --lib -- config::handle` passes, with a test that a
   changed key in a restart-only section of the file is in
   `pending_restart_keys()`, a live key is not, and the running config
   is unchanged.
3. `cargo test --lib -- dispatch_config` passes, with tests that:
   - a ghost is refused and no prompt frame is sent;
   - a config with an `Error` is refused, names the error, and sends no
     prompt;
   - a ghost run in flight with `cancel_running: false` is refused,
     naming the run, and sends no prompt;
   - with `cancel_running: true`, the `RestartPrompt` names the ghost
     run in `cancel_runs`;
   - a denial records no intent;
   - an approval records the intent for the session, and the result
     names the waiting keys.
4. `cargo test --lib -- daemon::restart` passes, with a test that the
   after-turn path, on a refusal, broadcasts the reason to a presence
   connection and does not hand over. The 08e1 and 08e2 tests stay
   green.
5. `cargo test --lib -- stream_prompts_restart` passes: the panel body
   names each waiting key and each run to cancel, and offers no
   session approval.
6. `cargo test --lib -- ipc` passes, with round trips of the two new
   variants.
7. `cargo test --test doc_truth` passes.
8. `cargo test --test isolation -- restart` passes (the four 08e1/08e2
   tests).
9. **Preservation:**
   - `git diff HEAD -- src/ipc.rs | grep PROTOCOL_VERSION` prints
     nothing;
   - `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/*allowlist*`
     prints nothing.
10. **Real-HOME check:**
    `touch /tmp/de-08f1-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents ~/.daemoneye/var/run -newer /tmp/de-08f1-marker`
    prints nothing.
11. The four gates pass: `cargo fmt --all -- --check`, `cargo build`,
    `cargo clippy --all-targets --all-features -- -D warnings` and
    `cargo test`. After them,
    `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.
12. **Mechanical evidence.** Every command above runs with its output
    redirected to a file, and the file is pasted into the Update Log
    unedited (whole `test result:` lines).

## Test plan

- Unit tests as in criteria 2–6, on per-test registries, fake tool
  clients and a test presence registry, with paused time for waits.
- The four isolation restart tests guard the shared handover.

## Authorizations

- `src/ipc.rs`: two new variants, with no protocol bump.
- `CLAUDE.md`: the `restart_daemon` row and the counts line only.
  `README.md`: the config group row and its counts.
- No new dependencies. No new `unsafe` beyond the existing SIGTERM to
  self, reached through the shared handover.

## Out of scope

- The post-restart chat notice (old pid → new pid, keys applied) and
  showing a failed restart in the next chat (08f2).
- CLAUDE.md beyond the tool row, `docs/architecture.md` (phase 09).

## Spec

1. **Break down** — read this doc, the CLAUDE.md tool checklist,
   `dispatch_config_secret.rs`, `stream_prompts_mcp.rs`,
   `src/daemon/restart.rs` and `handle_restart`; write a task breakdown
   into the Update Log.
2. **Implement** — Required behaviour 1–6, in the edit order above.
3. **DoD** — the four gates and acceptance criteria 1–11.
4. **Evidence** — criterion 12: each criterion's command and its
   captured output in the Update Log.

You have up to 1200 turns; use them efficiently. Read the scoping
hints first and widen only if you must, logging why.

## Update Log
