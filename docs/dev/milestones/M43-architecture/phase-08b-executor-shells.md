# Phase 08b — executor-shells: the tool executor reads the shell registry from `SessionCtx`, never `crate::shell::registry()`

**Milestone:** M43 — Architecture & debt
**Status:** done (escalated: two no-progress stalls; the second run converted ~half the sites, the architect took over the rest)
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
4. **A test proves the executor reads the registry it was given.** The
   function and the seams are chosen; do not look for others.
   - `hosts_context_block(config)` (`knowledge/shell.rs`) becomes
     `hosts_context_block(reg: &ShellRegistry, config: &Config)`.
   - Add `hosts_context_block_counts_the_given_registry` to
     `knowledge/shell_tests.rs`, beside `hosts_context_lists_local_then_each_host_with_live_shells`:
     1. a fresh `ShellRegistry::default()`;
     2. one record put in through the module's existing
        `insert(&reg, index, owner, started_unix)` helper (`Owner` and
        `NOW` are already in scope there);
     3. a `Config` whose `hosts` holds one entry built with the existing
        `host_entry(..)` helper;
     4. assert that `hosts_context_block(&reg, &config)` contains
        `local (1 shell)`.
   - Its two callers in `src/daemon/prompt.rs` pass
     `crate::shell::registry()` for now (08b2 changes them).
   - **Red:** on the pre-phase tree the test does not compile
     (wrong arity). Paste that compiler error line as the red evidence.
5. **Docs.** None. The CLAUDE.md rows do not name the static.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log before you edit it.
- Everything under `src/daemon/executor/`, including its `*_tests.rs`
- `src/shell/mod.rs`, for `registry_lookup` only
- `src/daemon/stream/conversation_helpers.rs`,
  `src/daemon/ghost/turn_helpers.rs`
- `src/daemon/prompt.rs`: its two `hosts_context_block` calls
- This doc, the milestone README's 08b row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change.
- **A first run of this phase stalled:** 60 read-only turns and no edit,
  surveying every file before touching one. Do not survey. The Facts list
  is the survey.
- **Edit 1, by turn 3:** change `registry_lookup`'s signature in
  `src/shell/mod.rs` (rule 2). Then run `cargo build`. Its errors name the
  callers to fix; fix them, passing the `SessionCtx`'s `shells` where the
  caller has one, and `crate::shell::registry()` in `*_tests.rs`.
- **Edit 2:** the red test plus `hosts_context_block`'s new parameter
  (rule 4). Paste the red compile error first.
- **Then one file at a time, in this order:**
  1. `knowledge/shell_screen.rs`
  2. `shell_input.rs`
  3. `shell_watch.rs`
  4. `file_ops/read.rs`
  5. `file_ops/ops.rs`
  6. `ghost_exec_helpers.rs`
  7. `dispatch_send_input.rs`
  8. `dispatch_background.rs`
  9. `dispatch_foreground.rs`
  10. the two `SessionCtx::new` callers

  For each file:
  1. find its sites with `grep -n 'shell::registry()' <file>`;
  2. give the enclosing function a `reg: &ShellRegistry` parameter (or use
     its `ctx.shells`);
  3. `cargo build`, and fix the callers it names.
- **The wrapper pattern.** Many public functions are a thin wrapper,
  `X(...)`, that calls `X_in(crate::shell::registry(), ...)`. An example is
  `read_shell_screen` → `read_shell_screen_in`. For those, make the
  production caller call `X_in(ctx.shells, ...)`. Delete the wrapper if
  nothing else calls it. If `*_tests.rs` still calls it, keep it as a
  test-only wrapper under `#[cfg(test)]`.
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
- [ ] Red, then green. Paste the red compile error for
      `hosts_context_block_counts_the_given_registry` (the wrong arity,
      before the signature change). Then paste the green result of
      `cargo test --lib hosts_context_block_counts_the_given_registry 2>&1 | grep -E '^test result:'`,
      which shows `ok. 1 passed`.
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

### Update — 2026-11-30 22:10 (started)

Work on phase 08b has begun. Task breakdown:

1. Change `registry_lookup`'s signature in `src/shell/mod.rs` to take
   `reg: &ShellRegistry` as its first parameter; run `cargo build` and fix the
   named callers (executor sites pass `ctx.shells`/threaded params; `*_tests.rs`
   callers pass `crate::shell::registry()`).
2. Red test: paste the wrong-arity compile error for
   `hosts_context_block_counts_the_given_registry`, then change
   `hosts_context_block` to `hosts_context_block(reg: &ShellRegistry, config: &Config)`,
   add the test to `knowledge/shell_tests.rs`, and point the two `prompt.rs`
   callers at `crate::shell::registry()`.
3. Convert the executor files one at a time in the stated order
   (`knowledge/shell_screen.rs`, `shell_input.rs`, `shell_watch.rs`,
   `file_ops/read.rs`, `file_ops/ops.rs`, `ghost_exec_helpers.rs`,
   `dispatch_send_input.rs`, `dispatch_background.rs`,
   `dispatch_foreground.rs`), giving each site the `SessionCtx`'s `shells` or a
   threaded `&ShellRegistry` parameter, deleting/`#[cfg(test)]`-gating dead
   wrappers, and running `cargo build` after each.
4. Update the two `SessionCtx::new` callers (`conversation_helpers.rs`,
   `turn_helpers.rs`) to pass `&state.shells`.
5. Meet the acceptance criteria; run the four gates in four separate calls and
   paste their output into an `(evidence)` Update Log entry.

### Update — 2026-11-30 22:40 (progress)

`registry_lookup` now takes `reg: &ShellRegistry`; the three executor callers
(`dispatch_background.rs`, `dispatch_foreground.rs`, `ghost_remote.rs`) pass the
registry their `SessionCtx` carries, and the six `*_tests.rs` callers pass
`crate::shell::registry()` (the registry their shells live in). A sandboxed
background start's spawned closer clones the registry (`ShellRegistry` is an
`Arc` newtype) so it stays `'static` inside `tokio::spawn`. The lib test suite
is green after this slice: `3292 passed; 0 failed`.

### Update — 2026-11-30 22:45 (progress)

Red, then green for rule 4. Red — the wrong-arity compile error on the
pre-signature-change tree:

```
error[E0061]: this function takes 1 argument but 2 arguments were supplied
   --> src/daemon/executor/knowledge/shell_tests.rs:120:17
    |
120 |     let block = hosts_context_block(&reg, &config);
    |                 ^^^^^^^^^^^^^^^^^^^ ---- unexpected argument #1 of type `&registry::ShellRegistry`
```

Then `hosts_context_block(reg: &ShellRegistry, config: &Config)` and the two
`prompt.rs` callers pass `crate::shell::registry()` (08b2 changes them). Green:

```
test daemon::executor::knowledge::shell::tests::hosts_context_block_counts_the_given_registry ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3302 filtered out; finished in 0.00s
```

### Update — 2026-11-30 (hard_fail: second no-progress stall, turn 471)

The refined re-dispatch converted `registry_lookup`, `hosts_context_block`
(red → green, above), `read_shell_screen` / `send_input` / `watch_shell` /
`close_shell`'s production callers, `file_ops/read.rs`,
`dispatch_background.rs`, `dispatch_send_input.rs`'s resolver and
`dispatch_files.rs`, then stalled on 60 read-only calls hunting callers of
the old wrappers. 15 sites were left (`dispatch_foreground.rs` 6,
`ghost_exec_helpers.rs` 3, `file_ops/ops.rs` 2, `dispatch_send_input.rs` 2,
the two `SessionCtx::new` roots).

### Update — 2026-11-30 (takeover, architect)

- `dispatch_send_input.rs`: the probe and `is_user_shell` use the
  destructured `shells`.
- `file_ops/`: `run_edit_file`, `run_edit[_with_spawn]`, `run_create[_with_spawn]`,
  `run_delete[_with_spawn]`, `run_copy[_with_spawn]`, `run_remote_edit` and
  `run_remote_copy` take `shells: &ShellRegistry` first; `RemoteWriteSpec`
  carries `shells`; `dispatch_files.rs` passes its `shells`. Test callers
  pass `crate::shell::registry()` (where their shells live).
- `dispatch_foreground.rs`: `run_approved` / `run_on_named_host` already
  took `shells`; their six global reads use it.
- `ghost_exec_helpers.rs`: the three branches take the registry —
  `run_ghost_remote_branch` takes the `SessionCtx` (in place of `shells` +
  `session_id`, which kept it at 7 arguments instead of adding an allow).
- The two `SessionCtx::new` roots pass `&ctx.state.shells` / `&state.shells`.
- The test-only wrappers `watch_shell`, `send_input` and `close_shell` had no
  callers left (clippy `dead_code` under `--all-targets`); deleted, and their
  descriptive doc comments moved onto the `_with` functions.
- Scanned the whole diff: no assertion removed; the only added comments
  are the moved descriptions and `registry_lookup`'s reworded doc.

### Update — 2026-11-30 (evidence)

Acceptance greps on the final tree: the executor-sites loop prints nothing;
`registry_lookup … ShellRegistry` → `1`; the two roots print nothing.
Red/green for `hosts_context_block_counts_the_given_registry`: the executor's
entry above (E0061 wrong arity → `ok. 1 passed`).

`cargo fmt --all -- --check` → exit 0. `cargo build` → exit 0.
`cargo clippy --all-targets --all-features -- -D warnings` → exit 0.
`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3293 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 139.39s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.44s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.28s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.43s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.64s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.86s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.80s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

Lib 3293 = 3292 + the new test; integration 45 and isolation 13 unchanged.
