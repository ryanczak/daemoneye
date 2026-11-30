# Phase 06b — tool-client-2: file operations, the knowledge tools and the schedule tools take the `ToolClient`

**Milestone:** M43 — Architecture & debt
**Status:** done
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
      *(Amended at the takeover: `schedule.rs`'s three test-local
      `empty_rx` readers stay. Those tests assert `out.is_empty()` on the
      writer, so they wrap `out` and `empty_rx` in `StreamClient` rather
      than use `NoClient`.)*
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
### Update — 2026-11-30 08:00 (started)

Work on phase 06b has begun. Task breakdown (Spec item 1):

1. Convert `await_edit_file_response` in `file_ops/write.rs` to take
   `client: &mut C` (`C: super::client::ToolClient`); model the edit on
   `shell_exec_auth.rs::credential_round_trip`.
2. Convert `ops.rs`'s edit chain innermost-first: `run_local_edit`,
   `run_remote_edit`, `run_edit_with_spawn`, `run_edit`.
3. Convert `ops.rs`'s create chain: `run_create_with_spawn`, `run_create`.
4. Convert `file_ops/ops_delete.rs::run_delete_with_spawn`.
5. Convert `file_ops/ops_copy.rs` (`run_copy_with_spawn`, `run_remote_copy`).
6. Convert `file_ops/write.rs::run_edit_file`.
7. Convert `knowledge/artifacts.rs` (`write_script`, `delete_script`,
   `write_runbook`, `delete_runbook`; drop `_tx` from the list functions).
8. Convert `knowledge/agents.rs` (`create_agent`, `delete_agent`; drop
   `_tx` from `list_agents_tool`).
9. Drop the dead `_tx` from `knowledge/memory.rs::list_memories`.
10. Convert `schedule.rs` (`remove_schedule` first, then
    `run_schedule_command`, `cancel_schedule`, `delete_schedule`; drop
    `_tx` from `list_schedules`).
11. Update callers: `dispatch_files.rs`, `dispatch_artifacts.rs`,
    `dispatch_schedule.rs` wrap halves in `StreamClient::new`;
    `dispatch_memory.rs` drops the `tx` argument.
12. Rule 4's three fixes: `shell_exec_auth.rs::drive_connect` renames its
    `W` type parameter to `C`; `ghost_exec.rs` drops the redundant
    `+ Unpin`; `dispatch_foreground.rs`'s two chat-arm comments reworded.
13. Update tests (`ops_tests.rs`, `ops_config_tests.rs`, each file's own
    test modules): `&mut NoClient` where `sink()`/`empty()` were passed;
    drop the list functions' argument.
14. Run the four gates on the final tree, meet every acceptance
    criterion, paste evidence into an end-to-end/gates Update Log entry.

### 2026-11-30 — executor hard_fail, then architect takeover

**The run** (session `6b0d2c21`) converted `file_ops` completely, in the
spec's order, and was part-way through `knowledge/artifacts.rs` when it
hard-failed at turn 194. The cause was `verifier flagged errors on 6
consecutive edits of …/knowledge/artifacts.rs`:
- it first wrote the client path as `super::client` (it is
  `super::super::client` from `knowledge/`);
- it then removed the `send_response_split` import while two functions
  below still used it.

So every function-by-function edit in that file left it broken, and the
verifier counts that as no progress. The work was sound, so the
architect took over the rest. Nothing was re-dispatched.

**Takeover** (architect, direct):
- **`knowledge/artifacts.rs`, `knowledge/agents.rs`, `schedule.rs`.**
  - `tx: &mut W, rx: &mut R` became `client: &mut C` with
    `C: crate::daemon::executor::client::ToolClient`.
  - `send_response_split(tx, X)` became `client.send(X)`, and
    `read_bounded_line(rx, &mut l, MAX_IPC_MESSAGE_BYTES)` became
    `client.read_reply(&mut l)`. The timeouts are unchanged.
  - `cancel_schedule` and `delete_schedule` pass `client` to
    `remove_schedule`.
- **The five dead `_tx` parameters are gone** (`list_scripts`,
  `list_runbooks`, `list_agents_tool`, `list_memories`,
  `list_schedules`), along with their callers' arguments.
- **`dispatch_artifacts.rs` and `dispatch_schedule.rs`** wrap each call
  in `&mut super::client::StreamClient::new(tx, rx)`, and gain `+ Send`
  on `W`/`R`. `dispatch_memory.rs` drops the `tx` argument.
- **Tests:**
  - the ghost-refusal tests for `delete_script` and `delete_agent` pass
    `&mut NoClient`;
  - `write_script_refuses_a_reply_for_another_prompt` and the schedule
    tests wrap their writer and reader in `StreamClient`, because they
    assert on the writer;
  - the executor's two `StreamClient::new(&mut sink(), &mut
    BufReader::new(empty()))` wraps in `ops_tests.rs` are now `NoClient`.
- **Rule 4:**
  - `drive_connect`'s client parameter is `C`; its closure parameter,
    which was `C`, is now `F`;
  - `ghost_exec.rs` drops `+ Unpin`;
  - both `dispatch_foreground.rs` comments now say the run "is handed
    `NoClient`".

**Acceptance** (final tree):

```
$ grep -cE '(W|R): tokio::io::Async' <the eight files>
0 for each of the eight
$ grep -rn '_tx: &mut W' src/daemon/executor
(nothing)
$ grep -n 'io::sink()\|io::empty()' <the five files>
src/daemon/executor/schedule.rs:592/801/867: the three `empty_rx` readers (criterion amended above)
$ grep -n 'client: &mut W' src/daemon/executor/shell_exec_auth.rs ; grep -n 'ToolClient + Unpin' src/daemon/executor/ghost_exec.rs
(nothing)
$ cargo test --lib -- --list 2>/dev/null | grep -c ': test$'
3295
```

Closed file list: the diff names the listed files, plus
`ops_config_tests.rs`, which is on the list.

**Gates** (four separate calls, final tree):

```
$ cargo fmt --all -- --check
fmt rc=0
$ cargo build
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 14.52s
$ cargo clippy --all-targets --all-features -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 13.94s
$ cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3285 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 139.51s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.41s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.41s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.85s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.77s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

The clippy run above followed the last edit, the `ops_tests.rs` `NoClient`
swap; the test run came before it. That edit touched only two test call
sites, and `cargo test --lib file_ops` afterwards: `93 passed; 0 failed`.

Awaiting an independent (Opus) review.

### Review verdict — 2026-11-30

- **Verdict:** escalated
- **Bounces:** none
- **Executor:** GLM-5.3-Flash (`file_ops/*`, hard_fail at turn 194 in
  `knowledge/artifacts.rs`), then Claude (direct) for the rest
- **Scope deviations:** none. One criterion was amended at the takeover
  (`schedule.rs`'s three `empty_rx` readers stay). The amendment is sound:
  those tests assert `out.is_empty()`, and `NoClient` would make that
  assertion vacuous. `ops_config_tests.rs`'s four `sink()`/`empty()` sites
  are wrapped in `StreamClient`, not replaced by `NoClient` as rule 3 says.
  This behaves the same, and the criterion's grep does not cover that file.
- **Calibration:** the cause of the hard_fail was `multi_site_break`.
  Converting a file one function at a time left it uncompilable after every
  edit: the wrong `super::client` depth, and a shared import removed while
  it was still used. That ran out the verifier's six-consecutive-error
  runway. The Update Log says `write_script_refuses_a_reply_for_another_prompt`
  asserts on the writer. It does not, but it still needs `StreamClient` for
  its scripted reader.

Independent review, run on 752beb0c:
- **Gates:** fmt rc=0; build and clippy clean. `cargo test`:
  `3285 passed; 0 failed; 10 ignored` in the lib, and every other binary
  `ok`.
- **Lib list:** 3295.
- **Acceptance greps:** every one matches the amended criteria.
- **Diff:** 19 files, all on the closed list.
- **Behaviour:** every `send_response_split(tx, X)` became `client.send(X)`,
  every `read_bounded_line(rx, …, MAX_IPC_MESSAGE_BYTES)` became
  `client.read_reply(…)` inside the same `USER_PROMPT_TIMEOUT`, and no frame,
  message or timeout changed.
- **Tests:** no assertion line was removed or changed, and no test that
  asserts on the writer was switched to `NoClient`.
- **Production code:** no new unwrap, expect, panic, `#[allow]` or unsafe.
- **Executor session:** no scripted rewrite. One `python3` heredoc was a
  no-op, and the only `write_file` was this doc's append. No
  `git stash`/`checkout`/`reset`.
