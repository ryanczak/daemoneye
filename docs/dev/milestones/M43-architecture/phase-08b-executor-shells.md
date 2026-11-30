# Phase 08b — executor-shells: the tool executor reads the shell registry from `SessionCtx`, never `crate::shell::registry()`

**Milestone:** M43 — Architecture & debt
**Status:** todo
**Drafted:** 2026-11-30
**Depends on:** phase 08a2 (done)
**Estimated diff:** about ±300 lines across `src/daemon/executor/`, two
callers and `src/shell/mod.rs`
**Tags:** language=rust, kind=refactor, size=m

## Goal

Ledger row A2, the 08b/08b2 split of the design note's "08b shells" row
([`docs/design/m43-daemon-state.md`](../../../design/m43-daemon-state.md),
PE decisions D1/D2 2026-11-30).

The tool executor is handed its shell registry in `SessionCtx.shells`
(`src/daemon/executor/mod.rs`), then ignores it. About 27 places under
`src/daemon/executor/` reach for the process-wide `crate::shell::registry()`
instead, or for `crate::shell::registry_lookup`, which reads the same
static. The two production callers that build a `SessionCtx`, the chat
turn and the ghost turn, pass `crate::shell::registry()` into it.

This phase makes the executor use the registry its context carries:
- every executor site reads the `&ShellRegistry` from its `SessionCtx`, or
  from a parameter threaded down from one;
- `registry_lookup` takes the registry as an argument;
- the two `SessionCtx::new` callers pass `&state.shells`.

The refactor **preserves behaviour**. In production, `state.shells` and
`crate::shell::registry()` are the same `Arc`. **The static itself stays**
for now. 08b2 converts its non-executor users and deletes it.

## Facts (pre-verified 2026-11-30; do not re-derive)

- **`SessionCtx<'a>`** has three fields: `session_id: Option<&'a str>`,
  `sessions: &'a SessionStore` and `shells: &'a ShellRegistry`. It is
  `Copy`, and is destructured once in `execute_tool_call`.
- **`SessionCtx::new` has two production callers:**
  `src/daemon/stream/conversation_helpers.rs` (`execute_chat_tool_batch`)
  and `src/daemon/ghost/turn_helpers.rs` (`execute_ghost_tool_batch`).
  Both pass `crate::shell::registry()`. Both have `state:
  &Arc<DaemonState>` (from 08a2), whose field is `state.shells`.
- **The executor's `crate::shell::registry()` / `registry_lookup` sites,
  by file**, with the enclosing function (✓ = it already has `ctx` or
  `shells` in its signature):
  - `dispatch_foreground.rs`: `pick_shell_for_run`, `dispatch` ✓,
    `run_approved` ×3, `run_on_named_host` ×3, `finish_run`
    (`registry_lookup`)
  - `dispatch_background.rs`: `start_approved` ×4 (one is
    `registry_lookup`)
  - `dispatch_send_input.rs`: `resolve_send_input_shell` ×2, `dispatch` ×2
  - `ghost_exec_helpers.rs`: `run_ghost_remote_branch`,
    `run_ghost_sandbox_branch`, `run_ghost_local_pty_branch`
  - `ghost_remote.rs`: `run_ghost_remote` ✓ (`registry_lookup`)
  - `file_ops/ops.rs`: `execute_remote_host_write`, `run_remote_edit`
  - `file_ops/read.rs`: `run_read_file`
  - `knowledge/shell.rs`: `hosts_context_block`
  - `knowledge/shell_screen.rs`: `read_shell_screen`
  - `knowledge/shell_input.rs`: `send_input`
  - `knowledge/shell_watch.rs`: `watch_shell`

  Each of these is reached from a family dispatcher (`dispatch_*.rs` /
  `route.rs`) that holds the `SessionCtx`. Where a function has no `ctx`,
  thread `shells: &ShellRegistry` (or the `SessionCtx`) down from its
  caller.
- **`registry_lookup<T>(owner, f)`** (`src/shell/mod.rs`) reads
  `registry()`. Its users are the three executor sites above, plus tests in
  `file_ops/ops_tests.rs`, `ops_config_tests.rs` and `read_tests.rs`.
- **`hosts_context_block`** is also called from outside the executor
  (`src/daemon/prompt.rs`). Find its callers with grep. A non-executor
  caller passes `crate::shell::registry()` for now; 08b2 changes it.
- **Tests that build a `SessionCtx`** (a literal, or `::new`) already
  choose its `shells`. If a test spawned its shell into the **global**
  registry, and then called a function that used to read the global, give
  that test's `SessionCtx` `crate::shell::registry()`. Then it keeps
  reading the same registry its shell is in.

## Required behaviour

1. **No `crate::shell::registry()` call and no `registry_lookup(` call
   without an explicit registry argument remain** in production code
   under `src/daemon/executor/`. Every site uses the `SessionCtx`'s
   `shells`, or a `&ShellRegistry` parameter threaded from it.
2. **`registry_lookup`** becomes
   `registry_lookup<T>(reg: &ShellRegistry, owner: &Owner, f: impl FnOnce(&ShellId) -> T) -> Option<T>`.
   - Its test callers pass `crate::shell::registry()`, which is the
     registry their shells are in.
   - No new comment. Its doc comment may drop "in the daemon's registry".
3. **The two `SessionCtx::new` callers** (chat and ghost turn) pass
   `&state.shells`.
4. **A test proves the executor reads the registry it was given.**
   1. Add `list_shells_reads_the_context_registry` beside the existing
      `list_shells` tests in `knowledge/shell_tests.rs`, or wherever
      `list_shells` is already tested.
   2. The test spawns nothing into the global registry. It builds a fresh
      `ShellRegistry::default()` holding one record for a test session.
      To insert it, use the registry's test seams (`registry_tests.rs`
      shows how a record is built without a real host).
   3. It calls the `list_shells` path with a `SessionCtx` whose `shells`
      is that registry, and asserts that the record's id appears.
   4. Separately: `list_shells` may already have read `ctx.shells` before
      this phase. If so, pick an executor function this phase converts
      (`read_shell_screen`'s "no such shell" path, or `send_input`'s shell
      resolution) whose result differs when the shell is only in the
      context registry. Name the function you chose in the Update Log.
      **The test must fail on the pre-phase tree.** Show it red first,
      then green.
5. **Docs.** None. The CLAUDE.md rows do not name the static.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log before you edit it.
- Everything under `src/daemon/executor/`, including its `*_tests.rs`
- `src/shell/mod.rs`, for `registry_lookup` only
- `src/daemon/stream/conversation_helpers.rs`,
  `src/daemon/ghost/turn_helpers.rs`
- `src/daemon/prompt.rs`, only if `hosts_context_block`'s signature
  forces it
- This doc, the milestone README's 08b row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change.
- **First edit, by turn 10:** the red test (rule 4). Run it, and confirm
  it fails.
- **Then convert file by file,** in the Facts order:
  1. `dispatch_foreground.rs` first, the largest;
  2. then `dispatch_background.rs`, `dispatch_send_input.rs`,
     `ghost_exec_helpers.rs` / `ghost_remote.rs`, `file_ops/`, and
     `knowledge/`;
  3. then `registry_lookup`;
  4. last, the two `SessionCtx::new` callers.
- After each signature change, `cargo build`'s error list is the work
  queue.
- **Make a file edit at least every 10 turns.**
- **To check what is left**, read only up to the file's test module:
  `for f in $(grep -rl 'shell::registry()' src/daemon/executor); do sed -n '1,/#\[cfg(test)\]/p' $f | grep -Hn --label=$f 'shell::registry()'; done`.
  That excludes test modules inline in the file; `*_tests.rs` files may
  keep the call.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites of source files.
- Never run `git stash`, `git checkout` or `git reset`.
- **Add no new comments.**
- `tests/layering.rs` must stay green.
- **The post-write `cargo clippy --fix` hook removes imports that only
  tests use.** If a `use` vanishes after your edit, gate it with
  `#[cfg(test)]`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `for f in $(grep -rl 'shell::registry()' src/daemon/executor); do case $f in *_tests.rs) continue;; esac; sed -n '1,/#\[cfg(test)\]/p' $f | grep -c 'shell::registry()'; done | grep -v '^0$'`
      prints nothing.
- [ ] `grep -rn 'pub fn registry_lookup' -A1 src/shell/mod.rs | grep -c 'ShellRegistry'`
      prints `1`.
- [ ] `grep -n 'shell::registry()' src/daemon/stream/conversation_helpers.rs src/daemon/ghost/turn_helpers.rs`
      prints nothing.
- [ ] The new test shows red, then green. Paste its red `test result:`
      line from the pre-change run, then its green one:
      `cargo test --lib <its name> 2>&1 | grep -E '^test result:'`.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints into an Update Log
      entry headed `### Update — <date> (evidence)`.
      - The lib count rises by the new test only, from **3292**.
      - `integration` stays at 45 and `isolation` at 13.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when `cargo build`
   and `cargo test --no-run` succeed.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- Changing `registry_lookup`'s signature, and the signatures of the
  private and `pub(crate)` executor functions in Facts (ledger A2; PE
  decision D2, 2026-11-30).

## Out of scope

- Deleting `shell::REGISTRY` / `registry()`, and its users outside the
  executor (`prompt.rs`, `chat_presence.rs`, `startup.rs`, `scheduled.rs`,
  `program_notices.rs`). That is 08b2.
- The bus, the alerts, and the runs (08c, 08d).

## Update Log

<!-- entries appended below this line -->
