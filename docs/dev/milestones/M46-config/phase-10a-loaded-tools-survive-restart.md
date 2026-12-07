# Phase 10a — loaded-tools-survive-restart: a session keeps its loaded tool groups across a daemon restart

**Milestone:** M46 — Configuration management (patch 2.18.1)
**Status:** in-progress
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

### Update — 2026-12-07 (started)

Work has begun on phase 10a.

**Task breakdown:**
1. Write the three new tests in `src/daemon/session_tests.rs`
   (`loaded_tools_survive_a_meta_round_trip`,
   `a_meta_file_without_loaded_tools_still_loads`,
   `an_empty_loaded_tools_set_is_not_written`), red — they fail to
   compile until the field exists.
2. `src/daemon/session.rs`: add `loaded_tools: Vec<String>` (serde
   default, skipped when empty) to `SessionMeta`; restore it into
   `entry.loaded_tools` in `SessionEntry::from_disk`.
3. `src/daemon/stream/conversation_helpers.rs`: include
   `entry.loaded_tools` (sorted) in the turn-end meta write.
4. `src/daemon/server/chat_presence.rs`: update its test's `SessionMeta`
   literal for the new field.
5. Gates and acceptance criteria 1–5, with captured evidence (criterion
   6).

All edits stay within the closed file list; no other file touched.

### Update — 2026-12-07 (end-to-end verification)

Every acceptance criterion was run with its output redirected to a file;
the files are pasted below unedited.

**Criterion 1 — `cargo test --lib -- daemon::session`** (the three new
tests plus the existing ones; whole `test result:` line):

```
test daemon::session::tests::a_meta_file_without_loaded_tools_still_loads ... ok
test daemon::session::tests::an_empty_loaded_tools_set_is_not_written ... ok
test daemon::session::tests::loaded_tools_survive_a_meta_round_trip ... ok
test result: ok. 39 passed; 0 failed; 0 ignored; 0 measured; 3750 filtered out; finished in 0.02s
```

**Criterion 2 — `cargo test --lib -- chat_presence`** (the
restart-sequence tests included; whole `test result:` line):

```
test result: ok. 31 passed; 0 failed; 0 ignored; 0 measured; 3758 filtered out; finished in 0.10s
```

**Criterion 3 — preservation**:
`git diff --stat HEAD -- Cargo.toml Cargo.lock 'tests/*allowlist*' src/ipc.rs src/ipc_types.rs`

```
exit=0
```

(7 bytes of output: the echo'd exit line only — no diff lines, i.e.
nothing printed.)

**Criterion 4 — real-HOME check**:
`touch /tmp/de-10a-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents -newer /tmp/de-10a-marker`
— `cargo test` exit 0 (log `/tmp/de-10a/test2.txt`), and the `find`
printed nothing (`/tmp/de-10a/real_home.txt` is just `exit=0`, zero
matching paths).

**Criterion 5 — the four gates**, each redirected and pasted:

`cargo fmt --all -- --check` → `/tmp/de-10a/fmt.txt`:

```
exit=0
```

`cargo build` → `/tmp/de-10a/build.txt`:

```
   Compiling daemoneye v2.18.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debugprofile] target(s) in 15.78s
exit=0
```

`cargo clippy --all-targets --all-features -- -D warnings` →
`/tmp/de-10a/clippy.txt`:

```
    Checking daemoneye v2.18.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debugprofile] target(s) in 20.49s
exit=0
```

`cargo test` → `/tmp/de-10a/test.txt`, all 16 `test result:` lines:

```
test result: ok. 3779 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 150.96s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.08s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.17s
test result: ok. 20 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 3.33s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.20s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.33s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s (x2)
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.30s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

After the gates, `pgrep -af '^/home/matt/src/daemoneye/target'`
(`/tmp/de-10a/pgrep.txt`) printed only its own `exit=1` line — no
daemon or test process left running.

