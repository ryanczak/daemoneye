# Phase 06b — tool-client-2: file operations, the knowledge tools and the schedule tools take the `ToolClient`

**Milestone:** M43 — Architecture & debt
**Status:** todo
**Drafted:** 2026-11-30
**Depends on:** phase 06 (done)
**Estimated diff:** about +200 / −200 lines
**Tags:** language=rust, kind=refactor, size=m

## Goal

This is ledger row A5, the second of three phases.

Phase 06 added `src/daemon/executor/client.rs` and converted the command
path to it:
- the `ToolClient` trait, with `send` and `read_reply`;
- `StreamClient::new(tx, rx)`, which wraps a chat connection;
- `NoClient`, the ghost's absent client, where frames vanish and reads
  are EOF.

Phase 06 also converted `prompt_and_await_approval` and `approval_reply`
in `executor/mod.rs`. **Those two are done. Do not convert them again.**

**This phase converts the remaining helpers beneath the dispatchers**:
`file_ops`, `knowledge/{artifacts,agents,memory}` and `schedule.rs`.
- Their callers still hold `tx`/`rx`, so they wrap them in
  `&mut super::client::StreamClient::new(tx, rx)` as phase 06's callers
  do. 06c removes those wraps.
- **Five tools take a `tx` they never use:** `list_scripts`,
  `list_runbooks`, `list_agents_tool`, `list_memories` and
  `list_schedules`. That parameter is removed.

**Behaviour is unchanged.** Every frame sent, every reply read, every
timeout and every error message stays the same.

## Facts (pre-verified 2026-11-30; do not re-derive)

- **The conversion is phase 06's, verbatim:**
  - `tx: &mut W, rx: &mut R` becomes `client: &mut C`, with
    `C: super::client::ToolClient` (`super::super::client` from
    `file_ops/` and `knowledge/`).
  - `send_response_split(tx, X)` becomes `client.send(X)`.
  - `crate::ipc::read_bounded_line(rx, &mut l, crate::ipc::MAX_IPC_MESSAGE_BYTES)`
    becomes `client.read_reply(&mut l)`, inside the same timeout as
    before.
  - A test that passed `sink()`/`empty()` passes `&mut NoClient`. A test
    that passed a real duplex or a scripted reader wraps it in
    `StreamClient`.

  Read `shell_exec_auth.rs::credential_round_trip` once, as the model.
- **The functions, with the calls each one makes that also change**
  (phase 06's review: a function whose body calls an unconverted helper
  forces that helper too):
  - **`file_ops/write.rs`**
    - `await_edit_file_response(id, rx)`: reads only. Its four callers,
      in `ops.rs`, `ops_copy.rs` and `ops_delete.rs`, pass `rx` today.
    - `run_edit_file`: calls `ops::run_create`, `run_delete`, `run_copy`
      and `run_edit`.
  - **`file_ops/ops.rs`**
    - `run_edit`, then `run_edit_with_spawn`, then `run_local_edit` and
      `run_remote_edit`;
    - `run_create`, then `run_create_with_spawn`.

    Each sends with `send_response_split` and reads through
    `await_edit_file_response`. `execute_remote_host_write` takes no
    client. Leave it alone.
  - **`file_ops/ops_copy.rs`:** `run_copy_with_spawn` and
    `run_remote_copy`. `ops.rs` re-exports `run_copy` from it.
  - **`file_ops/ops_delete.rs`:** `run_delete_with_spawn`. `ops.rs`
    re-exports `run_delete` from it.
  - **`knowledge/artifacts.rs`:** `write_script`, `delete_script`,
    `write_runbook` and `delete_runbook`. Each sends a prompt and reads a
    reply. `list_scripts(_tx)` and `list_runbooks(_tx)` drop the
    parameter.
  - **`knowledge/agents.rs`:** `create_agent` and `delete_agent`.
    `list_agents_tool(_tx)` drops the parameter.
  - **`knowledge/memory.rs`:** `list_memories(…, _tx)` drops the
    parameter.
  - **`schedule.rs`:**
    - `run_schedule_command` and `remove_schedule` send and read;
    - `cancel_schedule` and `delete_schedule` call `remove_schedule`;
    - `list_schedules(store, _tx)` drops the parameter.
- **Callers that wrap**, keeping their halves: `dispatch_files.rs`,
  `dispatch_artifacts.rs` and `dispatch_schedule.rs`.
  - `dispatch_memory.rs` only drops the `tx` argument to `list_memories`.
    It keeps `tx` for its `with_keepalive` call.
  - `server/handlers.rs` calls different functions
    (`crate::memory::list_memories`, `crate::runbook::list_runbooks`).
    Leave it alone.
- **Tests that pass `sink()`/`empty()`** live in these files' own test
  modules, plus `file_ops/ops_tests.rs` and
  `file_ops/ops_config_tests.rs`. `cargo test --no-run` names them all.

## Required behaviour

1. **Every function in the Facts list** is converted, or drops its dead
   `_tx` parameter, as listed.
2. **Callers** wrap their halves, or drop the dead argument. They gain
   `+ Send` on `W`/`R` only where the compiler asks.
3. **Tests** pass `&mut NoClient` where they passed `sink()`/`empty()`,
   and drop the argument for the five list functions. Every assertion
   stays.
4. **Three small fixes from phase 06's review:**
   - In `shell_exec_auth.rs`, `drive_connect` names its `ToolClient` type
     parameter `W` (`client: &mut W`). Rename it `C`.
   - In `ghost_exec.rs`, `C: super::client::ToolClient + Unpin` drops the
     redundant `+ Unpin`.
   - In `dispatch_foreground.rs`, the two chat-arm comments say "the
     client is a ghost's `NoClient`". Each now says the run uses
     `NoClient` because it never touches the transport.

## Statement of work

**Closed file list.** If the compiler names another file, write down why
in the Update Log before you edit it.
- `src/daemon/executor/file_ops/write.rs`, `ops.rs`, `ops_copy.rs`,
  `ops_delete.rs`, `ops_tests.rs`, `ops_config_tests.rs`
- `src/daemon/executor/knowledge/artifacts.rs`, `agents.rs`, `memory.rs`
- `src/daemon/executor/schedule.rs`
- `src/daemon/executor/dispatch_files.rs`, `dispatch_artifacts.rs`,
  `dispatch_schedule.rs`, `dispatch_memory.rs`
- `src/daemon/executor/shell_exec_auth.rs`, `ghost_exec.rs`,
  `dispatch_foreground.rs` (rule 4 only)
- This doc, the milestone README's row 06b, and `docs/dev/NEXT.md`.

**How to work** (phase 06's re-dispatch worked this way; keep to it):
- **Your first edit, before you read anything else,** is
  `await_edit_file_response` in `src/daemon/executor/file_ops/write.rs`.
  Read only that function and `credential_round_trip`.
- **Run `cargo test --no-run` after every function.** Fix only what it
  names, and read a file only at the line it names.
- **Order:**
  1. `await_edit_file_response`;
  2. `ops.rs`'s edit chain, innermost first;
  3. `ops.rs`'s create chain;
  4. `ops_delete.rs`;
  5. `ops_copy.rs`;
  6. `run_edit_file`;
  7. `artifacts.rs`;
  8. `agents.rs`;
  9. `memory.rs`;
  10. `schedule.rs`, with `remove_schedule` first;
  11. the five dead `_tx` parameters;
  12. rule 4.
- **Do not read** these files; they are phase 06c's:
  - `src/daemon/executor/mod.rs`;
  - `route.rs`;
  - `src/daemon/stream/*`;
  - `src/daemon/ghost/*`;
  - `src/daemon/utils/keepalive.rs`;
  - any dispatcher the compiler does not name.
- Make a file edit at least every 10 turns.

**Running commands:**
- Pass `timeout_secs: 600` for every `cargo` call.
- Never background a command and then poll it.
- **`cargo build` does not compile tests.** Use `cargo test --no-run`.
- **No scripted rewrites of source files.** No `python`/`perl`/`awk`
  `str.replace` and no `sed -i`, even for a one-line change; phases 05c
  and 06 each did it. Use the edit tools.
- **Never run `git stash`, `git checkout` or `git reset`.** To undo a
  broken file, run `git show HEAD:<path>`, write that content back with
  the whole-file write tool, and redo your edits.
- **Edit the narrowest span you can.** Before you finish, check that
  `cargo test --lib -- --list 2>/dev/null | grep -c ': test$'` still
  prints `3295`, phase 06's final value.
- The post-write lint hook can delete an import that only tests use. Keep
  any test-only `use` inside a `#[cfg(test)]` item.
- **A test killed by a timeout is a hang, not a slow test.**
- **Run every acceptance command on the final tree.**

**Budget:** you have **1200 turns** (`max_turns`). Phase 06 took 313
turns for a similar number of sites.

## Acceptance criteria

- [ ] `grep -cE '(W|R): tokio::io::Async' src/daemon/executor/file_ops/write.rs src/daemon/executor/file_ops/ops.rs src/daemon/executor/file_ops/ops_copy.rs src/daemon/executor/file_ops/ops_delete.rs src/daemon/executor/knowledge/artifacts.rs src/daemon/executor/knowledge/agents.rs src/daemon/executor/knowledge/memory.rs src/daemon/executor/schedule.rs`
      prints `0` for each file.
- [ ] `grep -rn '_tx: &mut W' src/daemon/executor` prints nothing.
- [ ] `grep -n 'io::sink()\|io::empty()' src/daemon/executor/knowledge/artifacts.rs src/daemon/executor/knowledge/agents.rs src/daemon/executor/knowledge/memory.rs src/daemon/executor/schedule.rs src/daemon/executor/file_ops/ops_tests.rs`
      prints nothing.
- [ ] `grep -n 'client: &mut W' src/daemon/executor/shell_exec_auth.rs`
      and `grep -n 'ToolClient + Unpin' src/daemon/executor/ghost_exec.rs`
      both print nothing.
- [ ] **The lib count is unchanged at 3295.** Paste the number.
- [ ] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above, plus the files you wrote down.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]` / `unsafe`**
      in production code.
- [ ] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints. A `panicked` line
      that ends in `... ok` is a test name, not a failure. If the only
      failure is `a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run it by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when step 12
   compiles.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- Changing the listed functions' signatures, removing the five dead `_tx`
  parameters, and adding `+ Send` to callers' bounds (ledger A5).
- Rule 4's three fixes.

## Out of scope

- `execute_tool_call`, `route`, the dispatchers' own signatures,
  `with_keepalive`/`maybe_keepalive`, and the ghost turn loop. All are
  phase 06c's.
- `execute_remote_host_write`, which takes no client.
- Any change to a timeout, a frame, or a message.

## Update Log

<!-- entries appended below this line -->
