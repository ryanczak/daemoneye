# Phase 03d — tmux poller: the daemon stops polling tmux

**Milestone:** M42 — Performance & concurrency
**Status:** todo
**Drafted:** 2026-11-29
**Depends on:** phase 03c (done)
**Estimated diff:** ~−900 lines (about 600 of them production)
**Tags:** language=rust, kind=cleanup, size=m

## Goal

This is the fourth of six phases that remove the tmux observer
(milestone decision 6; [`tmux-reevaluation.md`](../../../design/tmux-reevaluation.md)
§ 8, F2 and F9, and its addendum). Since phase 03c **nothing reads** the
2 s `SessionCache` poller's state. The daemon still pays for it:
- it runs 4+N tmux subprocesses every 2 s, synchronously, on a Tokio
  worker. This is the audit's P1 finding;
- it picks a tmux session to adopt at startup;
- it threads an `Arc<SessionCache>` through the executor, ghost,
  schedule and webhook code.

This phase deletes all of it. The milestone's tmux exit criterion holds
after it: **the daemon starts no `tmux` subprocess.**

`[daemon] tmux_session` and `daemon --session NAME` become
**warn-and-ignore** for one release (PE decision 4). They still parse,
log one `warn!` when set, and change nothing.

## Facts (pre-verified 2026-11-29 — do not re-derive)

- **What goes, in `src/tmux/`:**
  - `cache.rs` and `cache_tests.rs` (`SessionCache`, `PaneState`, the
    refresh, bell recovery, `evict_missing`, `is_home_pane`), and their
    `mod` lines in `tmux/mod.rs`;
  - `window.rs`, used only by the cache;
  - in `pane.rs`, `RichPaneInfo` and `list_panes_detailed`, plus
    anything else there with no caller left. **`query_pane_width` stays**:
    the CLI uses it;
  - in `session.rs`, `session_exists` and `client_dimensions`, if their
    only callers are startup's (they are). **Keep** `current_session_name`,
    `session_name_from_tmux_env`, `client_supports_rgb` and the
    passthrough helpers, which the CLI uses;
  - `ansi.rs` stays.
- **Startup (`src/daemon/startup.rs`).** Delete:
  - `resolve_initial_tmux_session` (:195);
  - `seed_initial_viewport` (:267);
  - `tmux_wanted` (:478) and `startup_session` (:483), with their tests
    (:494–520);
  - `let cache = Arc::new(SessionCache::new(..))` (:426), and its
    `DaemonState` argument (:455);
  - the `spawn_cache_poller_task` call (:431), and the function itself
    in `src/daemon/startup_tasks.rs:18`.

  Also fix the module doc (line 1: "…and the tmux-session choice it
  makes") and `run_daemon`'s step list (:381–382).
- **`src/daemon/mod.rs`.** Delete:
  - `detect_session` (~:256), re-exported to startup;
  - the four `*_WINDOW_PREFIX` constants;
  - `is_daemon_window`, `is_ghost_window` and `is_targetable_pane`,
    with their tests.

  `is_ghost_session_id` and `resolve_is_ghost` **stay**. They are about
  ghost session ids, not windows.
- **`DaemonState.tmux_cache`** (`src/daemon/state.rs:27, 43, 55, 72`)
  goes, along with every `cache: &Arc<SessionCache>` /
  `Arc<SessionCache>` parameter the compiler then names:
  - `route` (`_cache`) and `execute_tool_call`;
  - `trigger_ghost_turn` (`ghost.rs:457`) and `ghost/turn*.rs`;
  - `scheduled.rs` and `webhook/server.rs` / `trigger.rs`;
  - `server/handlers.rs:390`, `server/ask.rs`, `ask_helpers.rs` and
    `stream.rs`;
  - `dispatch_files.rs`, `dispatch_foreground.rs`,
    `dispatch_open_shell.rs` and `dispatch_send_input.rs`.

  There are 17 `SessionCache::new` sites, test fixtures included:
  - `tests/integration.rs`: 4 sites;
  - `tests/isolation.rs`: 2 sites;
  - `src/daemon/scheduled_tests.rs`;
  - the rest.

  Delete each one, and the argument it fed.
- **The config: warn-and-ignore.**
  - `[daemon] tmux_session` (`src/config/types.rs:489–500`) becomes
    `#[serde(default)] pub tmux_session: Option<String>`, defaulting to
    `None`.
  - Add a `DaemonConfig::validate()` that logs one `log::warn!` when it
    is `Some`: "`[daemon] tmux_session` is ignored: the daemon no longer
    observes tmux. Delete the line." Copy the pattern of
    `ExecutionConfig::validate` (`src/config/sandbox.rs:297`), and call it
    beside `startup_config.execution.validate();` (`src/daemon/startup.rs:139`).
  - **`src/daemon/server/ask.rs:56–60`** falls back to
    `config.daemon.tmux_session.clone()` for the session entry's name.
    Make that `.unwrap_or_default()` on the client's value. Phase 03e
    removes the field it fills.
- **`daemon --session NAME`** (`src/main.rs:23–26`). The clap arg stays,
  and its help changes to "Ignored (deprecated): the daemon no longer
  observes tmux". `run_daemon`'s `session_override` goes; when the flag
  is set, `main` logs one `warn!` (or `eprintln!` before logging starts;
  use whichever is available at that point) and does not pass it on.
  - The test harness (`tests/harness/mod.rs:232`) passes
    `--session <s>`. Leave it; the warning is harmless.
- **Tests to keep:**
  - `tests/isolation.rs::an_empty_session_starts_no_tmux_server` and
    `daemon_installs_no_tmux_hooks`. They still hold; drop only their
    cache fixtures if they have any;
  - `tests/tmux_read_only.rs`. It must still pass. If it lists a deleted
    file or function by name, drop that entry.
- **Docs:**
  - `CLAUDE.md`:
    - the Important Invariants bullet "Legacy `de-*` tmux windows …
      `is_daemon_window`": delete it;
    - the key-files rows: `src/daemon/startup.rs` (drop "with
      `tmux_wanted()` / `startup_session()`, the tmux-session choice"),
      `src/daemon/mod.rs` (drop "D6 predicates"), and `src/tmux/cache.rs`
      (delete the row);
    - the Ghost conventions bullet "**Session validation**:
      `session_exists()` …": delete it.
  - `README.md`:
    - the `daemoneye daemon --session NAME` CLI row (~:431);
    - the `tmux_session` config-table row (~:1153) and the commented
      config line (~:798): each says it is ignored and deprecated;
    - the "Outside tmux, `[daemon] tmux_session` can name…" bullet
      (~:303): delete it.
  - `src/cli/commands/setup.rs:209`: delete the `tmux_session = …`
    comment line it prints.

**Clippy lesson from phase 03b:** when clippy reports a lint you
haven't seen, apply its `help:` line's suggestion. Use no `#[allow]`,
rebuild **at once**, and don't read around it.

## Required behaviour

- `run_daemon` constructs no `SessionCache`, spawns no poller, and runs
  no tmux command. That includes `detect_session`'s `display-message`
  and `session_exists`'s `has-session`.
- A config with `[daemon] tmux_session = "x"` loads. It logs exactly one
  warning and changes nothing. Pin it with one test: `validate()` on
  `Some` warns, and on `None` stays silent. If the crate has no log
  capture, test a pure `fn tmux_session_warning(&DaemonConfig) -> Option<String>`
  that `validate` logs.
- `daemoneye daemon --session x` starts normally, ignores `x`, and warns.
- Ghosts, schedules, webhooks and chat behave as before. The model's
  context already stopped reading the cache in phase 03c.

## Statement of work

**Closed file list.** If the compiler or a test names another file,
note why in the Update Log before you edit it.

- `src/tmux/mod.rs`, `cache.rs` (deleted), `cache_tests.rs` (deleted),
  `window.rs` (deleted), `pane.rs`, `session.rs`
- `src/daemon/startup.rs`, `startup_tasks.rs`, `mod.rs`, `state.rs`,
  `ghost.rs`, `ghost/turn.rs`, `ghost/turn_helpers.rs`, `scheduled.rs`,
  `scheduled_tests.rs`, `stream.rs`
- `src/daemon/server/mod.rs`, `handlers.rs`, `ask.rs`, `ask_helpers.rs`
- `src/daemon/executor/mod.rs`, `route.rs`, `dispatch_files.rs`,
  `dispatch_foreground.rs`, `dispatch_open_shell.rs`,
  `dispatch_send_input.rs`
- `src/webhook/server.rs`, `src/webhook/trigger.rs`
- `src/config/types.rs`, `src/config/tests.rs` (the new warning test), `src/main.rs`,
  `src/cli/commands/setup.rs`
- `tests/integration.rs`, `tests/isolation.rs`, `tests/tmux_read_only.rs`
  (only if it names a deleted item)
- `CLAUDE.md`, `README.md`
- `tests/hygiene_allowlist.txt`, only if `tests/hygiene.rs` says "remove
  it"
- this doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`

**How to work.** This is a deletion phase, so let the compiler find the
edges.

1. **First edit by turn 5:** delete the `tmux_cache` field from
   `DaemonState` (`src/daemon/state.rs`). Then run
   `cargo build --all-targets` and remove each `cache` parameter it
   names, and that parameter's callers' arguments. Work outward from
   `state.rs`, rebuilding after every few files.
2. Then do the rest in this order, building after each:
   1. delete the startup pick and the poller task;
   2. delete `cache.rs`, `cache_tests.rs`, `window.rs` and the `pane.rs` /
      `session.rs` helpers;
   3. delete the `daemon/mod.rs` predicates and `detect_session`;
   4. make the config and `--session` warn-and-ignore, with the new
      test;
   5. update the docs.
3. **Never** delete a test that covers code which stays. If an error
   names one, update it and say so in the Update Log.
4. Make a file edit at least every 10 turns.

**Running commands (lessons from phase 02):**
- The bash tool kills a command after **30 s** unless it gets
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy`.
- **Never** background a command (`nohup … &`) and then poll it.
- A run that ends at exactly its timeout is a **hang**.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 300.

## Acceptance criteria

- [ ] `grep -rnwE 'SessionCache|PaneState|RichPaneInfo|list_panes_detailed|tmux_cache|spawn_cache_poller_task|resolve_initial_tmux_session|seed_initial_viewport|tmux_wanted|startup_session|detect_session|is_daemon_window|is_ghost_window|is_targetable_pane|client_dimensions|set_client_size|bell_recovery' src tests`
      prints nothing. Today it prints 129 lines.
- [ ] `ls src/tmux/` lists exactly `ansi.rs mod.rs pane.rs session.rs`.
- [ ] **The exit criterion:** `grep -rn 'Command::new("tmux")\|crate::tmux::' src/daemon src/webhook src/scheduler.rs src/shell`
      prints nothing. Today it prints 20 lines. Paste the output.
- [ ] The new tmux_session-warning test passes. Name it.
- [ ] **No behaviour change outside the Goal:**
      - the lib suite's passed count changes only by the tests you
        deleted, plus the one you added. Give both counts, and name the
        deleted tests by group. The baseline is 3270 (after
        phase 03c);
      - the `tests/isolation.rs` and `tests/integration.rs` pass counts
        are unchanged.
- [ ] **Closed file list:** `git diff --stat` against this doc's
      drafting commit names only the files above.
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
2. **Implement.** Delete in the "How to work" order, building after
   each, and add the warning test. Done when
   `cargo build --all-targets` is clean.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste the results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- Deleting the items above, and the tests that exercise only them.
- Changing `[daemon] tmux_session` to `Option<String>` with
  warn-and-ignore, and `--session` to a warn-and-ignore flag.
- The doc edits listed above.

## Out of scope

- **Phase 03e:**
  - `Request::Ask.tmux_pane` / `chat_pane` / `tmux_session` and
    `AskTmuxCtx`;
  - the session entry's `chat_pane` / `tmux_session` and
    `new_interactive`'s parameter;
  - `SessionCtx.session_name` / `chat_pane` and
    `ConversationLoopCtx`'s copies;
  - `notify_chat_panes`'s unused `_sessions`.

  Leave them compiling, even where this phase makes them unused.
- **Phase 03f:** the client extras, `ansi.rs`'s move,
  `docs/architecture.md`, and README's remaining tmux prose.
- **Kept:** the `var/log/panes` and `var/log/pipe` sweeps, which stay one
  more release.

## Update Log

<!-- entries appended below this line -->
