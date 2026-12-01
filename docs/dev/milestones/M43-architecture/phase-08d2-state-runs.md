# Phase 08d2 — state-runs: the daemon uses `state.runs`; the `RunRegistry` global and the run free functions become test-only

**Milestone:** M43 — Architecture & debt
**Status:** todo
**Drafted:** 2026-11-30
**Depends on:** phase 08d (done)
**Estimated diff:** about ±150 lines across `src/daemon/ghost.rs`,
`src/daemon/stream*`, `src/daemon/server/` and `src/daemon/run/`
**Tags:** language=rust, kind=refactor, size=s

## Goal

Ledger row A2, the second half of the design note's "08d runs" row
([`docs/design/m43-daemon-state.md`](../../../design/m43-daemon-state.md),
PE decisions D1/D2, 2026-11-30).

Phase 08d gave the run maps one owner, `RunRegistry`, and the field
`DaemonState.runs`. The daemon still reaches the maps through the free
functions in `crate::daemon::run`, which delegate to `run::global()`.

This phase:
- moves every production caller onto the `RunRegistry` it is handed
  (`state.runs`, or a parameter);
- has startup build the registry rather than clone the global;
- makes `global()` and the free functions `#[cfg(test)]`, as
  `shell::registry()` was in 08b2. A non-test `cargo build` is the proof.

Behaviour in production is unchanged: one registry, now passed in.

## Facts (pre-verified 2026-11-30 — do not re-derive)

Each method on `RunRegistry` has the same name and arguments as its free
function (08d). Rewrite each call as `<registry>.<name>(…)`.

**The production call sites.** All are outside `src/daemon/run/`, and
every enclosing function's caller holds an `Arc<DaemonState>`, or a
context that carries one:

1. **`src/daemon/ghost.rs`:**
   - **`trigger_ghost_turn`** holds `daemon_state`. It calls:
     - `register_ghost_run(session_id, run_id)`;
     - `tokio::spawn(crate::daemon::run::watch_stop_sentinel(…))`;
     - `cancel_stage(run_log.run_id())`.
   - **`register_ghost_run`** calls `register_run` and `register_active`.
     Give it a `runs: &RunRegistry` first parameter.
   - **`park_while_paused(run_id, signal)`** calls `is_paused` and
     `take_pause_notice`, and **`typed_notice(run_id)`** calls
     `take_typed_notice`. Give each a `runs: &RunRegistry` first
     parameter.
   - **`cancel_stage(run_id)`**, at about l.767, calls `take_cancel_door`.
     Give it a `runs: &RunRegistry` first parameter.
   - **The watcher spawn.** The method borrows `self`, so clone first:
     `let runs = daemon_state.runs.clone();
     tokio::spawn(async move { runs.watch_stop_sentinel(id, poll).await })`.
2. **`src/daemon/ghost/turn_helpers.rs`, `prepare_ghost_turn_step`:**
   calls `park_while_paused` and `typed_notice`. Give it
   `runs: &RunRegistry`. Its caller, `do_ghost_turn` in
   `src/daemon/ghost/turn.rs`, passes its state's `&….runs`.
3. **`src/daemon/stream/conversation.rs`, `run_conversation_loop`:** the
   `register_run`, `watch_stop_sentinel` and `register_active` calls use
   `ctx.state.runs`. The watcher needs the same clone-then-spawn as above.
4. **`src/daemon/stream.rs`, `cancel_stage(run_id)`,** at about l.42:
   give it `runs: &RunRegistry`. Its caller,
   `src/daemon/stream/conversation_helpers.rs` `handle_turn_cancelled`,
   passes `&ctx.state.runs`.
5. **`src/daemon/server/mod.rs`:** the `cancel_session(…)` call in
   `dispatch_client_request` becomes `state.runs.cancel_session(…)`.
6. **`src/daemon/server/shells.rs`:**
   - `handle_shell_input` and `handle_shell_signal` gain
     `runs: &RunRegistry` after `reg`. Their callers in `server/mod.rs`
     pass `&state.runs`.
   - `record_user_input(reg, id, bytes)` calls `note_owner_typed`, and
     `record_pause(…)` calls `pause_owner_run` / `resume_owner_run`. Each
     takes `runs`.
   - `handle_shell_signal` also calls `cancel_owner_run` directly.
7. **`src/daemon/startup.rs`:** `DaemonState::new(…, run::global().clone(), …)`
   becomes `RunRegistry::default()`.

**Inside `src/daemon/run/`:** after 08d, the free functions are one-line
`global().<method>(…)` delegations, and `registry::global()` is their only
user. Gate them, `global()` and its `OnceLock` with `#[cfg(test)]`. If the
`pub use` re-exports in `run/mod.rs` then warn as unused in a non-test
build, gate those lines with `#[cfg(test)]` too.

**Tests.**
- Tests that call the changed helpers (`ghost.rs`'s tests near l.1357,
  1397, 1415 and 1425, and `stream.rs`'s tests near l.290–332) pass
  `crate::daemon::run::global()`. That is the registry their free-function
  `register_run` / `cancel_session` calls already use, so behaviour is
  identical.
- `server/shells_tests.rs` (10 calls) and `executor/sbx_tests.rs` (3)
  keep calling the free functions. Where a test drives
  `handle_shell_input` / `handle_shell_signal`, it passes `global()`.
- `tests/integration.rs` uses none of them.
- **Never change an assertion.**

## Required behaviour

1. **No production code calls a run free function or `run::global()`.**
   With them `#[cfg(test)]`, a non-test `cargo build` succeeds. Production
   builds one `RunRegistry`, in `run_daemon`, and every chat turn, ghost
   run, cancel, pause and stop-sentinel watcher uses it.
2. **Rewrite the doc comments.** Rewrite `global()`'s doc comment, and the
   free functions' doc comments, to say they are the unit tests' shared
   registry; the daemon's is `DaemonState.runs`.
3. **No new test, and no assertion changed.**
4. **Docs.**
   - The design note § 2's run line becomes "(one `RunRegistry` since
     08d; production use of its global removed in 08d2, kept
     `#[cfg(test)]`)".
   - CLAUDE.md: if a row names a run free function as the daemon's route,
     reword it to `DaemonState.runs`. Check with
     `grep -n 'register_run\|cancel_session\|run::global' CLAUDE.md`.
   - Nothing else.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- Production:
  - `src/daemon/ghost.rs`, `src/daemon/ghost/turn_helpers.rs`,
    `src/daemon/ghost/turn.rs`
  - `src/daemon/stream.rs`, `src/daemon/stream/conversation.rs`,
    `src/daemon/stream/conversation_helpers.rs`
  - `src/daemon/server/mod.rs`, `src/daemon/server/shells.rs`,
    `src/daemon/startup.rs`
  - `src/daemon/run/{registry,active,cancel,pause,mod}.rs`
- Tests: those `cargo build --all-targets` names.
- Docs: `CLAUDE.md`, `docs/design/m43-daemon-state.md`, this doc, the
  milestone README's 08d2 row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change. **Do not survey;**
the Facts list every site.
- **Edit 1, by turn 3:** add `#[cfg(test)]` to `registry::global()` and
  the free functions. Run `cargo build`. Its errors are the sites in
  Facts.
- **Then:**
  1. fix the sites in Facts order, running `cargo build` after each file;
  2. run `cargo build --all-targets`, and fix the test calls it names;
  3. run `cargo test --lib run:: ghost:: stream:: server::`.
- **Make a file edit at least every 10 turns.** Once the build is green,
  go to the gates.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **Add no new comments** beyond the rewritten doc comments.
- **The `clippy --fix` hook removes test-only imports.** Gate any such
  import with `#[cfg(test)]`.
- **Too many arguments.** If a function passes 7 parameters, prefer
  passing `&DaemonState` over adding `#[allow(clippy::too_many_arguments)]`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -n -B1 'pub(crate) fn global' src/daemon/run/registry.rs | grep -c 'cfg(test)'`
      prints `1`.
- [ ] `grep -rnE 'crate::daemon::run::(register_run|register_active|cancel_session|cancel_owner_run|note_owner_typed|pause_owner_run|resume_owner_run|is_paused|take_pause_notice|take_typed_notice|take_cancel_door|watch_stop_sentinel|global)\(' src/daemon/startup.rs src/daemon/server/mod.rs src/daemon/stream/conversation.rs`
      prints nothing.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      `cargo build` succeeding is the proof of rule 1. Paste **every** line
      into an Update Log entry headed `### Update — <date> (evidence)`.
      - The lib count stays **3295**. Integration stays 45 and isolation
        13.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when
   `cargo build` and `cargo build --all-targets` succeed.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- Gating the run free functions and `run::global()` behind
  `#[cfg(test)]`.
- The added `&RunRegistry` parameters.

All under ledger A2, PE decisions D1/D2 (2026-11-30).

## Out of scope

- Per-test run registries in the unit tests.
- `RunLogGuard` and the run log files.

## Update Log

<!-- entries appended below this line -->
