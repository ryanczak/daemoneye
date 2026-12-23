# Phase 09b1: top-chats

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** 09a
**Estimated diff:** ~400 lines, about half of them tests
**Tags:** language=rust, kind=feature, size=m

## Goal

`top` gets one row per live chat session holding the chat status bar's facts. The daemon answers a new read-only request with those rows, plus the runs in flight (phase 09b2 uses them to find dead runs). `top` fetches them into its snapshot, and turns each row into a `StatusModel`, so phase 09c can draw it with the bar's own `status_bar_line`. This phase draws nothing new.

## Design

- **Wire** (`src/ipc.rs`, `src/ipc_types.rs`): add `Request::TopState` and `Response::TopState(TopState)`. Adding variants does not bump `PROTOCOL_VERSION`. `TopState { chats: Vec<ChatRow>, in_flight_runs: Vec<String> }`. `ChatRow` carries:
  - `session` (the id), `name: Option<String>` (the saved name), `model`, and `turn`;
  - `prompt_tokens`, `context_window`, `cost_usd` and `has_untracked`;
  - `busy` (a turn is in flight for it), `attached` (it has a live presence connection) and `started_unix`;
  - `shells`, `background` and `sandboxes` (from `counters_for_session`);
  - `approvals: ApprovalState`.
  Every field that is not in the first list is `#[serde(default)]`.
- **Daemon** (a new `src/daemon/server/top.rs`, dispatched from `handle_client` beside `Request::Status`): `build_top_state(state, config)`, pure over its inputs. It lists the interactive sessions only (`SessionMode::Interactive`, never a ghost), sorted by `started_unix`, newest first. For each row:
  - `model`: the session's `/model` override, else the configured default, as `handle_ask` resolves it (`config.resolve_model`);
  - `context_window`: that model entry's `context_window()`;
  - `prompt_tokens`, `cost_usd` and `has_untracked`: from the session's `ledger`;
  - `busy`: the run registry maps the session to a run;
  - `attached`: the presence registry holds a connection for it;
  - `approvals`: `approval_state(&config.approvals, &entry.approvals)`.
  `in_flight_runs` is `state.runs.in_flight()`'s run ids. Do any blocking work in `spawn_blocking`, as `handle_status` does, and never hold the session lock while reading the shell registry or the presence registry: copy what you need out first.
- **Client** (`src/cli/commands/top_load.rs` and `top.rs`): `TopSnapshot` gains `chats: ChatsPanel` (`Rows(Vec<ChatRow>)` or `DaemonDown`, like `ShellsPanel`) and `in_flight_runs: Option<Vec<String>>` (`None` when the daemon did not answer). One `Request::TopState` per snapshot, with the same timeout the shells panel uses. `render_once` and the TUI ignore the new fields for now.
- **Bar model** (`src/cli/status_bar.rs`, or a small new `src/cli/status_from_row.rs` if `status_bar.rs` would pass its cap): `StatusModel::from_chat_row(row, glyphs, now_unix)` fills the fields the row has. Its state is `Thinking` when `busy`, else `Idle`. Every other field keeps its default: no alerts, no flash, no last-turn throughput.

## Facts

1. `SessionStore` is reached only through `with_sessions`. The run registry's session map is `RunRegistry` in `src/daemon/run/registry.rs` (`active.rs` adds the per-session lookup); `PresenceRegistry` is in `src/daemon/session/presence.rs`. `counters_for_session(reg, session, ghosts_active)` is in `src/daemon/counters.rs`.
2. `GrantSummary::from_state` (`src/cli/status_grants.rs`) builds the bar's grants from an `ApprovalState`. Use it in `from_chat_row`.
3. `status_bar_line(model, now, palette, width)` (`src/cli/status_bar.rs`) is the bar's one renderer. Phase 09c calls it on these models; this phase only tests that it can.
4. Tests take `crate::test_home()` at most once each and never set an environment variable. Any test that reaches a real path (`socket_path`, `lock_path`, `host_is_alive`, the runs directory) holds `test_home()` for its whole body; the last phase leaked into the real `~/.daemoneye` by missing this. A daemon-side test builds a `DaemonState` the way the other `server/` tests do.
5. File sizes: `src/ipc.rs`, `src/ipc_types.rs`, `src/daemon/server/mod.rs` and `src/cli/commands/top.rs` are large. Check each against the 800-line production cap and the allowlist before growing it. Put new code in the new files where you can, and add an allowlist line with a reason for a file pushed over.

**Closed file list:** `src/ipc.rs`, `src/ipc_types.rs`, `src/daemon/server/mod.rs`, a new `src/daemon/server/top.rs` (and its tests), `src/cli/commands/top.rs`, `src/cli/commands/top_load.rs`, `src/cli/status_bar.rs` or a new `src/cli/status_from_row.rs`, test files of these, `src/cli/commands/top_tui_tests.rs` and `src/cli/commands/top.rs`'s tests only where a `TopSnapshot` literal needs the new fields, `CLAUDE.md` (a row for the new files), `tests/hygiene_allowlist.txt` (only if the gate says so), this phase doc. Widen only if a gate demands it, and log why.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: the `ChatRow` / `TopState` types and the two wire variants. Edit order: wire types, `build_top_state` and its tests, the dispatch arm, the client snapshot, `from_chat_row`. Commit after each step that builds.

## Spec

1. **Break down** — read this doc and the files it names; list the steps in your Update Log.
2. **Implement** — the Design above, in the edit order given.
3. **DoD** — the four gates green; the acceptance criteria below pass.
4. **Evidence** — paste the mutation runs below into the Update Log.

## Tests (names are fixed)

- `top_state_lists_interactive_sessions_only` (`server/top.rs`): a store with two interactive sessions and one ghost session gives two rows, newest first, with no ghost.
- `top_state_row_carries_the_ledger_and_model` : a session with a `/model` override and a ledger of 12 000 prompt tokens and $0.42 gives a row naming that model, its context window, 12000 and 0.42. A session with no override names the configured default.
- `top_state_marks_busy_and_attached`: a session the run registry maps to a run is `busy`; a session with a presence connection is `attached`; a third with neither is neither. The run shows in `in_flight_runs`.
- `top_state_round_trips_on_the_wire`: a `Response::TopState` serialises and parses back equal. A `ChatRow` JSON holding only the first-list fields parses, with the rest at their defaults.
- `a_chat_row_draws_through_the_status_bar` (beside `from_chat_row`): a row with model `glm-5`, turn 7 and cost 0.42 becomes a model whose `status_bar_line` at width 120 contains `glm-5` and `0.42`. A `busy` row's model is `Thinking`.

## Acceptance criteria

- `cargo test --lib -- top_state_ a_chat_row_draws_through_the_status_bar 2>&1 | grep -E 'test result: ok. [5-9] passed'` prints one line.
- `grep -c 'TopState' src/ipc.rs` is at least 2.
- The four gates are green.

## Mutations (run each, paste the failing output, restore, and show the restore with `cmp`)

1. In `build_top_state`, keep ghost sessions too. `top_state_lists_interactive_sessions_only` fails.
2. In `build_top_state`, set `busy` to `false` always. `top_state_marks_busy_and_attached` fails.

## Out of scope

Drawing the rows (09c), dead runs and the run cache (09b2), jobs, failures and spend (09b3), and `daemoneye status` (09e).

## Update Log

### Update — 2026-12-23 06:50 (started)

**Executor plan (breakdown):**
1. Wire (`src/ipc_types.rs`, `src/ipc.rs`): `ChatRow` + `TopState` payload structs, `Request::TopState`, `Response::TopState(TopState)`, the `kind()` arm, no protocol bump.
2. Daemon: new `src/daemon/server/top.rs` with `build_top_state(state, config)` — interactive sessions only, newest first, ledger/model/approvals/presence/run facts; shells and presence read outside the session lock; plus its tests (the five fixed test names).
3. Dispatch: `Request::TopState` arm beside `Request::Status` in `src/daemon/server/mod.rs`, blocking work in `spawn_blocking` like `handle_status`.
4. Client: `TopSnapshot.chats: ChatsPanel` + `TopSnapshot.in_flight_runs: Option<Vec<String>>`, one `Request::TopState` per snapshot in `top_load.rs` (same timeout as shells), the `TopSnapshot` literals in `top.rs`/`top_tui_tests.rs` updated; `render_once` and the TUI ignore the new fields.
5. Bar model: `StatusModel::from_chat_row(row, glyphs, now_unix)` in a new `src/cli/status_from_row.rs` (status_bar.rs is at 747 lines and near the 800 cap), with the `a_chat_row_draws_through_the_status_bar` test beside it.
6. Gates: fmt/build/clippy/test; mutations 1 and 2 with `cmp` restores; `grep -c 'TopState' src/ipc.rs` ≥ 2; allowlist touch-ups only if a gate demands.

### Update — 2026-12-23 07:30 (end-to-end verification)

**Gates (full sequence, this session):**
- `cargo fmt --all -- --check` → clean (`FMT_OK`).
- `cargo build` → `Finished dev profile` — zero new warnings.
- `cargo clippy --all-targets --all-features -- -D warnings` → `Finished dev profile` — clean (three executor-introduced diagnostics fixed at source, no lint directives added).
- `cargo test` → 17 suites, all `test result: ok`; lib `5010 passed; 0 failed` (was 5001 before the phase). One hygiene failure during the phase (`top_tui_tests.rs` at 2002 test lines) fixed by deduplicating that file's snapshot helpers — no allowlist change.

**Acceptance criteria:**
- `cargo test --lib -- top_state_ a_chat_row_draws_through_the_status_bar 2>&1 | grep -E 'test result: ok. [5-9] passed'` prints exactly one line:
  `test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 5014 filtered out; finished in 0.02s`
- `grep -c 'TopState' src/ipc.rs` → `4` (≥ 2): the request doc comment, the request variant, the response doc comment and the response variant.

**Mutations (each run, observed failing, then restored with `cmp`):**
1. `build_top_state` keeps ghost sessions (filter replaced by `true`):
   `top_state_lists_interactive_sessions_only` FAILED — `left: ["ghost-abc-1", "newer", "older"], right: ["newer", "older"]`.
   Restored: `cmp src/daemon/server/top.rs /tmp/top.rs.bak` → `RESTORED_IDENTICAL`.
2. `build_top_state` sets `busy` to `false` always:
   `top_state_marks_busy_and_attached` FAILED — `assertion failed: by_session.get("busy").expect("busy row").busy` (top_tests.rs:140).
   Restored: `cmp src/daemon/server/top.rs /tmp/top.rs.bak` → `RESTORED_IDENTICAL`.

**Live-check note:** `build_top_state`'s acceptance evidence runs against a `DaemonState::new_for_test` state with real registries (SessionStore, PresenceRegistry, ShellRegistry, RunRegistry) and the real wire serde, not a fake; the one path not exercised against a live daemon process is the socket round-trip of `Request::TopState` itself, which 09c's live `top` run covers.

<!-- entries appended below this line -->
