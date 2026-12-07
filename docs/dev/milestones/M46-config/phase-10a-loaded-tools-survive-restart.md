# Phase 10a — loaded-tools-survive-restart: a session keeps its loaded tool groups across a daemon restart

**Milestone:** M46 — Configuration management (patch 2.18.1)
**Status:** todo
**Drafted:** 2026-12-07
**Depends on:** 09b (done)
**Estimated diff:** about +80 / −5 lines

## Status history

- 2026-12-07 — drafted (todo). The PE asked for the three 09b chat
  findings to be fixed as patch 2.18.1. This is finding 1.

## Goal

A chat session that loaded a deferred tool group (`load_tools`) still has
it after the daemon restarts. In 09b's live chat, the `config` group was
gone after `restart_daemon`. So when the PE asked for a value back,
DaemonEye changed it by running `daemoneye config set` through
`run_terminal_command`. That skipped the always-asked masked-diff panel.

## Architecture references

- CLAUDE.md § Key files: `src/daemon/session.rs`, the `src/ai/tools/`
  row (`load_tools`, `ToolSelection`), and `src/daemon/restart.rs`.
- `docs/architecture.md` § 2.7 (the agent configures itself; the
  self-restart).

## Current state (what you cannot cheaply derive)

- `SessionEntry.loaded_tools` (`HashSet<String>`, in
  `src/daemon/session.rs`) holds tool names, not group names. Both the
  built-in deferred tools and the mangled `mcp__<server>__<tool>` names
  go in it. `load_tools` (`src/daemon/executor/dispatch_meta.rs`) inserts
  them.
- `SessionMeta` (same file) is what survives a restart. It is written to
  `<sessions_dir>/<id>.meta.json` at the end of each chat turn, in
  `src/daemon/stream/conversation_helpers.rs`, and read back by
  `SessionEntry::from_disk` when the successor rebuilds the session. It
  has no field for the loaded tools, so `from_disk` starts with an empty
  set.
- A restart approved with `restart_daemon` begins after the turn's final
  answer, once the turn has persisted. So the meta written at turn end is
  what the successor reads.
- Old meta files exist on users' disks. A meta file without the new field
  must still load, with an empty set.

## Required behaviour

1. `SessionMeta` carries the loaded tool names. The field has a serde
   default, so an old meta file still loads, and it is skipped when
   empty.
2. The turn-end meta write includes the entry's loaded tools, sorted so
   the file is stable.
3. `SessionEntry::from_disk` restores them into `loaded_tools`.
4. Every other place that builds a `SessionMeta` compiles and keeps its
   behaviour. The compiler finds them.

## Scope

**Closed file list.** Log a reason in the Update Log before you touch
any other file.
- `src/daemon/session.rs`, `src/daemon/session_tests.rs`
- `src/daemon/stream/conversation_helpers.rs`
- `src/daemon/server/chat_presence.rs` (only its test that builds a
  `SessionMeta`)
- this phase doc (Update Log)

**Edit order.** Make your first edit by turn 30.
1. `session_tests.rs`: the new tests, red (they fail to compile until
   the field exists, which counts as red).
2. `session.rs`: the field and `from_disk`.
3. `conversation_helpers.rs`: the write.
4. The gates.

## Gotchas

- **Real HOME.** Every test that writes meta takes
  `crate::test_home_guard()` once (it is not re-entrant), points `HOME`
  at a `tempfile::tempdir()`, and runs `Config::ensure_dirs()`. Copy the
  setup of the existing `entry_recreation_seeds_from_meta` test. Never
  write under the real `~/.daemoneye`.
- **Old files.** Test the old shape with a literal JSON meta that has
  no loaded-tools field, written to `meta_file(id)`. Do not build it
  from the struct.
- **The `lint_fix` hook.** A post-write `cargo clippy --fix` can delete
  an import that only tests use. Put test-only imports inside the test
  module.

## Acceptance criteria

1. `cargo test --lib -- daemon::session` passes, with these new tests:
   - `loaded_tools_survive_a_meta_round_trip`: write a meta whose loaded
     tools are `["find_config_keys", "mcp__rexy__executor_health",
     "set_config"]`, then build `SessionEntry::from_disk` for that id. Its
     `loaded_tools` holds exactly those three names.
   - `a_meta_file_without_loaded_tools_still_loads`: a hand-written
     meta JSON with only the pre-10a fields (`started_at`, `turn_count`,
     `last_prompt_tokens`, `token_scale`, `tool_calls_this_session`).
     `from_disk` keeps its `turn_count`, and `loaded_tools` is empty.
   - `an_empty_loaded_tools_set_is_not_written`: write a meta with no
     loaded tools. The file's text does not contain the field's name.
2. `cargo test --lib -- chat_presence` passes.
3. **Preservation:**
   `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/*allowlist* src/ipc.rs src/ipc_types.rs`
   prints nothing.
4. **Real-HOME check:**
   `touch /tmp/de-10a-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents -newer /tmp/de-10a-marker`
   prints nothing. (The PE's running daemon writes `var/log/sessions`,
   so that directory is not a signal.)
5. The four gates pass: `cargo fmt --all -- --check`, `cargo build`,
   `cargo clippy --all-targets --all-features -- -D warnings` and
   `cargo test`. After them,
   `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.
6. **Mechanical evidence.** Each command above runs with its output
   redirected to a file, and you paste the file into the Update Log
   unedited, with whole `test result:` lines.

## Test plan

- Unit tests in `src/daemon/session_tests.rs` (criterion 1).
- The existing chat-presence restart-sequence test, updated for the new
  field (criterion 2).

## Authorizations

- No new dependency, no IPC change, no new `unsafe`.

## Out of scope

- Named sessions (`session_store`, `meta.toml`). Loading a saved session
  still starts with no loaded groups.
- Ghost sessions, which never write meta.
- CLAUDE.md, the CHANGELOG and the release. The architect does them at
  review.

## Spec

1. **Break down** — read this doc, `src/daemon/session.rs` and
   `src/daemon/session_tests.rs`, then write a task breakdown into the
   Update Log.
2. **Implement** — Required behaviour 1–4, in the edit order above.
3. **DoD** — the four gates and acceptance criteria 1–5.
4. **Evidence** — criterion 6: each criterion's command and its captured
   output in the Update Log.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log
