# Phase 08f1 — restart-tool: the approval-gated `restart_daemon` AI tool

**Milestone:** M46 — Configuration management
**Status:** done
**Drafted:** 2026-12-06
**Depends on:** 08e2 (done)
**Estimated diff:** about +600 lines
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-06 — drafted (todo).
- 2026-12-07 — in-progress (executor started).
- 2026-12-07 — hard_fail (NoProgressStall at 425 turns) → done: architect takeover.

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

### Update — 2026-12-07 03:40 (started)

Work on 08f1 has begun. Task breakdown:

1. `ConfigHandle::pending_restart_keys()` in `src/config/handle.rs`, sharing
   `reload`'s restart-section diff helper, plus its tests (a changed
   restart-only key is named, a live key is not, the running config is
   untouched).
2. A shared checks-and-handover function in `src/daemon/restart.rs`;
   `handle_restart` switches to it (08e1/08e2 tests stay green).
3. Tool plumbing: `ConfigCall::RestartDaemon` in `pending.rs` /
   `pending_wire.rs` / `pending_summary.rs`, args + defs (deferred `config`
   group, `Write`, `APPROVAL_GATED_TOOLS`) + dispatch arm, `SessionCtx`
   gains the run registry, IPC `Response::RestartPrompt` /
   `Request::RestartResponse` with round-trip tests and `kind()` names.
4. `dispatch_config_restart.rs` and its tests (ghost refusal, error
   refusal, in-flight refusal, prompt naming `cancel_runs`, denial records
   nothing, approval records the intent and names the keys).
5. `stream_prompts_restart.rs` (pure body lines + test), wired into
   `stream_ask.rs` (and `ask.rs`'s raw-mode auto-deny).
6. The after-turn trigger in `handle_ask`, refusal branch covered by a
   test with a presence registry and a config with an `Error`.
7. `assets/prompts/sre.toml`, CLAUDE.md (row + counts), README (config
   row + counts), then the gates and mechanical evidence.

### Update — 2026-12-07 (escalation)

- **Executor result:** hard_fail, NoProgressStall (100 consecutive
  read-only calls) after 425 turns. Edit-order steps 1, 3 and 4 and the
  docs were in the tree; the client panel (5) and the after-turn trigger
  (6) were missing. The executor was stuck on the approval test, which
  needed waiting keys while no `ConfigHandle` is installed in unit tests.
- **Lever:** session takeover. GLM re-dispatches on a partial tree have
  stalled repeatedly in M46.
- **Fixes to the executor's work:**
  - The shared checks and handover were in `server/handlers.rs`, and the
    tool reached into `daemon::server` for them. They are now in
    `src/daemon/restart.rs` as specified: `config_check`, `preflight`
    (config, then `check_in_flight`), `ghost_runs_in_flight`,
    `signal_handover` (the `daemon_restart` event + SIGTERM) and
    `after_turn_restart`. `handle_restart` calls `preflight` and
    `signal_handover`; the server re-exports are gone.
  - The prompt id was the literal `"restart"`, and a reply of any id
    approved. It is now the call id, and a reply for another prompt is a
    denial (`a_reply_for_another_prompt_is_a_denial`).
  - The tool's ghost-run filter duplicated the predicate; it uses
    `ghost_runs_in_flight`.
  - `config::installed_handle()` became `config::pending_restart_keys()`
    (empty when no handle is installed). The panel-and-record step is
    `ask_and_record`, which the approval test drives with a waiting key.
  - `restart_section_diff` takes `&Config`, not `&mut`.
- **New:** `stream_prompts_restart.rs` (the yes/no panel, a pure
  `restart_prompt_lines`, `a` is a no); the after-turn trigger in
  `handle_ask` (`restart_after_turn` + `take_restart_intent`, a
  helper so `handle_ask` stays within the 150-line function cap);
  `after_turn_restart`'s refusal-branch test on a test presence
  registry.
- **Outside the closed list, with reason:** `src/cli/commands/stream.rs`
  (the module declaration of the new panel file);
  `src/cli/commands/ask.rs` (raw `ask` auto-denies every prompt and
  would otherwise leave a `RestartPrompt` unanswered until timeout, plus
  its test); `src/cli/program_status_emit.rs` (a `RestartPrompt` is a
  blocked/permission state like every other prompt frame).
- **Criterion 5's filter:** the panel's tests live at
  `cli::commands::stream::prompts_restart`, so the filter is
  `prompts_restart`; `stream_prompts_restart` matches nothing (architect
  error in the criterion).

### Review — 2026-12-07 (review: takeover, done)

Captured evidence, unedited, except one line. The first capture of
criterion 1's `APPROVAL_GATED_TOOLS` check used `pub const` in the sed
range, but the item is a `pub static`, so it matched nothing. That command and its output were
replaced by the corrected command's own captured run. A `grep` that
prints nothing exits 1; `pgrep` with no match exits 1. Splice reds,
each file then copied back from a saved copy:
`presence.broadcast(&reason)` removed from `after_turn_restart` and the
ghost-run refusal condition forced false in `restart_daemon`; both
`after_turn_restart_broadcasts_a_refusal_and_does_not_hand_over` and
`a_ghost_run_in_flight_is_refused_and_names_it` FAILED (`0 passed; 2
failed`), then `2 passed` restored.

```
$ grep -c '"restart_daemon"' src/ai/tools/defs.rs
2
[exit 0]
$ sed -n '/pub static APPROVAL_GATED_TOOLS/,/];/p' src/ai/tools/defs.rs | grep -c '"restart_daemon"'
1
[exit 0]
$ cargo test --lib -- config::handle 2>&1 | grep '^test result'
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 3739 filtered out; finished in 0.13s
[exit 0]
$ cargo test --lib -- config::handle::tests::pending_restart_keys 2>&1 | grep -E '^test |^test result'
test config::handle::tests::pending_restart_keys_is_empty_when_the_file_fails_to_load ... ok
test config::handle::tests::pending_restart_keys_is_empty_when_nothing_changed ... ok
test config::handle::tests::pending_restart_keys_names_a_changed_restart_only_key_and_keeps_the_running_config ... ok
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 3755 filtered out; finished in 0.02s
[exit 0]
$ cargo test --lib -- dispatch_config 2>&1 | grep '^test result'
test result: ok. 24 passed; 0 failed; 0 ignored; 0 measured; 3734 filtered out; finished in 0.19s
[exit 0]
$ cargo test --lib -- dispatch_config::tests::a_ 2>&1 | grep -E '^test .*(ghost|error|denial|approval|another_prompt|nothing_waiting)|^test result'
test daemon::executor::dispatch_config::tests::a_denial_records_no_intent ... ok
test daemon::executor::dispatch_config::tests::a_config_with_an_error_is_refused_and_names_it ... ok
test daemon::executor::dispatch_config::tests::a_ghost_is_refused_with_no_restart_prompt ... ok
test daemon::executor::dispatch_config::tests::a_ghost_is_refused_before_any_prompt ... ok
test daemon::executor::dispatch_config::tests::a_ghost_run_in_flight_is_refused_and_names_it ... ok
test daemon::executor::dispatch_config::tests::a_reply_for_another_prompt_is_a_denial ... ok
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 3747 filtered out; finished in 0.10s
[exit 0]
$ cargo test --lib -- dispatch_config::tests::cancel_running_names 2>&1 | grep -E '^test |^test result'
test daemon::executor::dispatch_config::tests::cancel_running_names_the_ghost_run_in_cancel_runs ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3757 filtered out; finished in 0.01s
[exit 0]
$ cargo test --lib -- daemon::restart 2>&1 | grep -E 'after_turn|^test result'
test daemon::restart::tests::after_turn_restart_broadcasts_a_refusal_and_does_not_hand_over ... ok
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 3743 filtered out; finished in 0.06s
[exit 0]
$ cargo test --lib -- prompts_restart 2>&1 | grep -E '^test |^test result'
test cli::commands::stream::prompts_restart::tests::the_panel_offers_no_session_approval ... ok
test cli::commands::stream::prompts_restart::tests::the_panel_names_each_waiting_key_and_each_run_to_cancel ... ok
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 3756 filtered out; finished in 0.00s
[exit 0]
$ cargo test --lib -- server::ask::tests raw_mode_denies_a_restart_prompt 2>&1 | grep -E '^test |^test result'
test cli::commands::ask::tests::raw_mode_denies_a_restart_prompt ... ok
test daemon::server::ask::tests::the_restart_intent_is_taken_once ... ok
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 3756 filtered out; finished in 0.00s
[exit 0]
$ cargo test --lib -- ipc 2>&1 | grep -E 'restart_|^test result'
test ipc::tests::ipc_restart_prompt_round_trips ... ok
test ipc::tests::ipc_restart_response_round_trips ... ok
test ipc::tests::request_restart_roundtrip ... ok
test ipc::tests::request_restart_with_cancel_running_roundtrips ... ok
test ipc::tests::request_restart_without_the_field_defaults_to_false ... ok
test ipc::tests::restart_prompt_and_response_carry_kind_names ... ok
test result: ok. 128 passed; 0 failed; 0 ignored; 0 measured; 3630 filtered out; finished in 0.20s
[exit 0]
$ cargo test --test doc_truth 2>&1 | grep '^test result'
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
[exit 0]
$ cargo test --test isolation -- restart 2>&1 | grep -E '^test |^test result'
test status_shows_a_failed_restart_with_no_daemon ... ok
test restart_refuses_on_a_config_with_errors ... ok
test restart_with_cancel_running_hands_over_when_nothing_is_in_flight ... ok
test restart_hands_over_to_a_new_daemon ... ok
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 15 filtered out; finished in 1.49s
[exit 0]
$ git diff HEAD -- src/ipc.rs | grep PROTOCOL_VERSION
[exit 1]
$ git diff --stat HEAD -- Cargo.toml Cargo.lock tests/*allowlist*
[exit 0]
$ cargo fmt --all -- --check
[exit 0]
$ cargo build 2>&1 | tail -1
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 22.40s
[exit 0]
$ cargo clippy --all-targets --all-features -- -D warnings 2>&1 | tail -1
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 17.87s
[exit 0]
$ touch /tmp/de-08f1-marker; cargo test > /tmp/claude-1000/s/772821253255/scratchpad/t2.log 2>&1; echo cargo-test-exit=$?; grep -c '^test result: ok' /tmp/claude-1000/s/772821253255/scratchpad/t2.log; grep -E 'FAILED|panicked' /tmp/claude-1000/s/772821253255/scratchpad/t2.log | grep -vc run_once_does_not_restart_a_panicked_task
cargo-test-exit=0
16
0
[exit 1]
$ find ~/.daemoneye/etc ~/.daemoneye/agents ~/.daemoneye/var/run -newer /tmp/de-08f1-marker
[exit 0]
$ pgrep -af '^/home/matt/src/daemoneye/target'
[exit 1]
```
