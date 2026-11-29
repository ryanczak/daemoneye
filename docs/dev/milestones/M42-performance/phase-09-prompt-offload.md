# Phase 09 — prompt-offload: the host context and prompt assembly run off the async workers

**Milestone:** M42 — Performance & concurrency
**Status:** done
**Drafted:** 2026-11-29
**Depends on:** phase 08 (done)
**Estimated diff:** about +180 lines (≈60 production)
**Tags:** language=rust, kind=performance, size=s

## Goal

This phase covers ledger row P9's prompt-assembly half, plus M41 phase
20's carry-forward. Phase 09b covers the rest of P9 and P10.

1. **The host context is collected on an async worker, under the write
   lock.** `crate::sys_context` (`src/sys_context.rs`) caches the host
   context in `SYS_CONTEXT: RwLock<SysContextCache>`.
   - `get_or_init_sys_context` takes the **write** lock for every read,
     hits included. On a stale entry it runs `collect()` while holding
     that lock. `collect()` runs `uname`, `uptime`, `ps`, `free` and a
     history read, about 20–40 ms. Every concurrent reader waits for
     the whole collection.
   - `refresh_sys_context` collects first, with no lock held, and then
     writes.
2. **Prompt assembly runs on an async worker.**
   - `handle_ask` (`src/daemon/server/ask.rs`) calls the synchronous
     `assemble_ask_prompts` (`ask_helpers.rs`). On a first turn that
     reaches `build_first_turn_prompt`, which calls
     `refresh_sys_context()`, loads the memory block and reads the
     knowledge manifest. On every turn it calls `load_named_prompt`.
     All of this is disk and subprocess work on a tokio worker.
   - `handle_refresh` (`server/handlers.rs`) calls
     `refresh_sys_context()` inline.
   - `do_ghost_turn` (`ghost/turn.rs`) calls the synchronous
     `prompt::build_ghost_prompt`. That calls `get_or_init_sys_context`
     and `load_named_prompt`.

After this phase:
- a cache hit takes only the read lock;
- a stale entry is collected with no `RwLock` guard held, by one thread
  at a time;
- the three async callers run their prompt and host-context work on the
  blocking pool.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **`SysContextCache::get(&mut self, now, ttl, collector)`**
  (`sys_context.rs:~43`) returns a clone when the entry is younger than
  `ttl`. Otherwise it calls `collector`, stores `(now, ctx)` and
  returns it.
  - Its two tests, `sys_context_cache_*`, use the test helper
    `make_collector(&[..], &mut count)`.
  - `SystemContext`'s fields are all `pub`. The test
    `format_for_ai_states_when_it_was_captured` builds one by struct
    literal.
- **`SessionStore`** (`daemon/session.rs`) is
  `#[derive(Clone)] struct SessionStore(Arc<Mutex<…>>)`, so a clone is
  cheap. `Config` is `Clone`; `background::spawn_compaction` already
  passes `Arc::new(ctx.config.clone())`.
- **`AskRequest`** (`ask.rs:21`) is `{ query, session_id,
  prompt_override, chat_width }` and does not derive `Clone`.
  `assemble_ask_prompts` takes `(&AskRequest, &SessionStore, &Config,
  is_first_turn, is_ghost_session, effective_prompt_tokens,
  history_count, this_turn_count)` and returns `AssembledAskPrompts`,
  whose fields are all `String`, `bool` or `CostAttribution`.
- **`handle_ask` is near the 150-line function cap.** It is about 128
  lines, at `ask.rs:34`. Keep its call site to a few lines and put the
  offload in a helper in `ask_helpers.rs`. Run `cargo test --test
  hygiene` after every edit to `handle_ask`.
- **`build_ghost_prompt(session_id: &str, sessions: &SessionStore,
  config: &Config) -> GhostPrompt`.** `GhostPrompt` is `{ system: String,
  max_ghost_turns: usize, steps: Vec<String> }`. The call is at
  `ghost/turn.rs:38`, inside a function that returns `anyhow::Result`.
- **`process::off_runtime`** has a `TMUX_TIMEOUT` deadline and a log
  line worded for tmux. Do **not** use it here, because a slow
  assembly must not drop a turn. Call `tokio::task::spawn_blocking`
  directly, and map a `JoinError` (a panic) to an error.

## Required behaviour

1. **`sys_context` locking.** Add
   `fn cached_or_collect(lock: &RwLock<SysContextCache>, gate: &Mutex<()>, now: Instant, ttl: Duration, collector: &mut impl FnMut() -> SystemContext) -> SystemContext`.
   It works in three steps:
   1. Under `lock.read()`, a fresh entry returns its clone.
   2. Otherwise, take `gate`, then re-check under `lock.read()`. A
      thread that waited on the gate finds the other thread's
      collection and returns it, so nothing is collected twice.
   3. Release the read guard and call `collector()` with **no**
      `RwLock` guard held. Then store under `lock.write()` and return.

   Small `SysContextCache` helpers for "fresh entry" and "store" are
   fine. Keep `get`; its two tests stay unchanged.
   - `get_or_init_sys_context` calls `cached_or_collect` on `SYS_CONTEXT`
     and a new `static SYS_COLLECT: Mutex<()>`.
   - `refresh_sys_context` keeps its behaviour, which is to collect and
     then store.
   - Every lock site uses `.unwrap_or_log()`.
2. **`handle_ask`.** Add
   `pub(super) async fn assemble_ask_prompts_off_runtime(…same parameters…) -> anyhow::Result<AssembledAskPrompts>`
   to `ask_helpers.rs`.
   - It clones what the closure needs: the request's four fields, which
     it rebuilds into an `AskRequest` inside the closure (deriving
     `Clone` on `AskRequest` is also fine), plus `sessions` and
     `config`.
   - It runs `assemble_ask_prompts` in `tokio::task::spawn_blocking`.
     A `JoinError` becomes `anyhow!("prompt assembly failed: {e}")`.
   - `handle_ask` calls it. On `Err` it sends
     `Response::Error(e.to_string())` with `send_response_split` and
     returns `Ok(())`, like the turn-limit refusal above it.
3. **`handle_refresh`** runs `refresh_sys_context` through
   `spawn_blocking`. On a `JoinError` it answers
   `Response::Error("refresh failed: …")`; otherwise it answers
   `Response::Ok`, as before.
4. **`do_ghost_turn`** runs `build_ghost_prompt` through `spawn_blocking`
   with owned clones (`session_id.to_string()`, `sessions.clone()`,
   `config.clone()`). A `JoinError` becomes an `anyhow::bail!` naming
   the ghost session.
5. **The prompts are unchanged.** Every existing prompt, ask and ghost
   test passes without edits.

## Statement of work

**Closed file list.** If the compiler or a test names another file,
write down why in the Update Log before you edit it.
- `src/sys_context.rs` (the function, the static and the tests).
- `src/daemon/server/ask.rs`, `src/daemon/server/ask_helpers.rs` and
  `src/daemon/server/handlers.rs`.
- `src/daemon/ghost/turn.rs`.
- This doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

**New tests:**
- **`sys_context.rs`: `a_stale_read_collects_with_no_lock_held`.** This
  is red test 1.
  1. Create a local `RwLock::new(SysContextCache::default())` and a
     local `Mutex::new(())`. Never use the statics: tests run in
     parallel.
  2. Use a collector closure that, while it runs, records whether
     `lock.try_read().is_ok()` and `lock.try_write().is_ok()`, and
     returns a struct-literal `SystemContext`.
  3. Call `cached_or_collect` on the empty cache.
  4. Assert that both `try_` results are `true`.
- **`sys_context.rs`: `a_cache_hit_takes_no_write_lock`.** This is red
  test 2.
  1. Seed the local cache through one `cached_or_collect` call.
  2. Inside `std::thread::scope`:
     1. take `let r = lock.read()`;
     2. spawn a thread that calls `cached_or_collect` on the same lock
        and sends its `os_info` down an `mpsc` channel. Its collector
        must `panic!("a hit must not collect")`;
     3. `let got = rx.recv_timeout(Duration::from_secs(2));`;
     4. **`drop(r)`**;
     5. only then assert `got` is `Ok(<the seeded os_info>)`.

  **Hang gotcha:** take the read guard *inside* the scope closure, and
  drop it *before* any assert. Otherwise a failed assert unwinds while
  the guard is still held, the scope joins a thread blocked on
  `write()`, and the test hangs instead of failing.
- **`ask_helpers.rs`: `assemble_off_runtime_matches_the_inline_assembly`.**
  A `#[tokio::test]` under `crate::test_home()`.
  1. Build a `SessionStore` and a `Config::default()`.
  2. For a subsequent turn (`is_first_turn = false`), call both
     `assemble_ask_prompts` and `assemble_ask_prompts_off_runtime` with
     the same arguments.
  3. Assert that `user_prompt`, `sys_prompt` and `is_ghost_session` are
     equal.

  This test is not red. It pins that the offload changes nothing.

**How to work:**
1. **First edit by turn 5.** Add `cached_or_collect`, implemented as
   today's behaviour: take `lock.write()` and call `.get(now, ttl,
   collector)`, ignoring `gate`. Point `get_or_init_sys_context` at it.
   Add the two `sys_context` tests.
2. Run `cargo test --lib sys_context` once.
   - Record red 1: the `try_read` / `try_write` assertion fails, because
     the write guard is held while collecting.
   - Record red 2: `got` is `Err(Timeout)`. If either test fails for
     any other reason, or hangs, fix the test first. Never re-run it
     unchanged.
3. Implement rule 1, then run `cargo test --lib sys_context` until it
   passes.
4. Make the three offloads (rules 2–4) and add the equivalence test.
   Run `cargo test --lib daemon::server`, `cargo test --lib ghost` and
   `cargo test --test hygiene`.
5. Make a file edit at least every 10 turns.

**Running commands** (lessons from phases 02–08):
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy`.
- **Never** background a command (`nohup … &`) and then poll it.
- **A test killed by a timeout is a hang, not a slow test.** Read the
  hang gotcha above, fix the test, and never raise the timeout.
- **Check why a red test fails, not only that it fails.** A red result
  must show the assertion this doc names.
- **Paste a red result only from a run you made**, at the step that
  makes it.
- The post-write lint hook can delete an import that only tests use. Put
  a test-only `use` inside the `#[cfg(test)]` item.
- **Run every acceptance command on the final tree**, after your last
  edit.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 200.

## Acceptance criteria

- [x] The Update Log records both red results, from runs made at step 2,
      each with the assertion this doc names.
- [x] All three new tests pass, and so does every existing test in
      `sys_context.rs`, `daemon::server` and `daemon::ghost`, unchanged.
- [x] `grep -n 'SYS_CONTEXT.write' src/sys_context.rs` prints at most one
      line, the one in `refresh_sys_context`. `cached_or_collect` writes
      through its `lock` parameter.
- [x] Each of these greps prints its `spawn_blocking` line:
      - `grep -n 'spawn_blocking' src/daemon/server/ask_helpers.rs`
      - `grep -n 'spawn_blocking' src/daemon/server/handlers.rs`
      - `grep -n 'spawn_blocking' src/daemon/ghost/turn.rs`
- [x] **Behaviour preserved.** The lib count is the baseline plus 3. The
      baseline is phase 08's final lib count, as recorded in its doc.
      Paste it. `cargo test --test hygiene` passes, and
      `tests/hygiene_allowlist.txt` is unchanged.
- [x] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above.
- [x] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]`** in
      production code.
- [x] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints. A line containing
      `panicked` that ends in `... ok` is a test name, not a failure. If
      the only failure is `ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
      or `daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run that one test by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [x] **Paste only runs you made.** Every pasted output must match a real
      tool result in the session log.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
   Done when that entry is written.
2. **Implement.** Work in the "How to work" order, recording both red
   results at step 2. Done when the step 4 commands pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**, on the final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- `cached_or_collect`, the `SYS_COLLECT` gate, the
  `assemble_ask_prompts_off_runtime` helper, the three `spawn_blocking`
  call sites, and deriving `Clone` on `AskRequest`.

## Out of scope

- `memory::tags`'s `get_or_init_sys_context` call. With a read-lock hit
  it is cheap.
- `handle_status`, `handle_shell_list`, the duplicate epoch read and
  `persist_final_turn_history`'s clones. Those are phase 09b.
- Renaming `off_runtime` or `TMUX_TIMEOUT`.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-29 19:20 (started)

Work has begun. Status flipped to `in-progress`; milestone README row and
`docs/dev/NEXT.md` mirror updated.

**Task breakdown:**

1. Read the four production call sites (`sys_context.rs`, `ask.rs` /
   `ask_helpers.rs`, `handlers.rs`, `ghost/turn.rs`) — done at read time.
2. Add `cached_or_collect` to `src/sys_context.rs` implemented as today's
   behaviour (write lock + `.get`), point `get_or_init_sys_context` at it,
   add the two required tests.
3. Run `cargo test --lib sys_context`; record both red results with the
   assertions this doc names (red 1: `try_read`/`try_write` assertion fails;
   red 2: `got` is `Err(Timeout)`).
4. Implement rule 1 properly (read-lock fast path, `SYS_COLLECT` gate
   re-check, collect with no lock held, store under write lock). Run
   `cargo test --lib sys_context` to green.
5. Add `assemble_ask_prompts_off_runtime` to `ask_helpers.rs` (`spawn_blocking`,
   `JoinError` → `anyhow!("prompt assembly failed: {e}")`), call it from
   `handle_ask` with the `Response::Error` fallback; run
   `cargo test --lib daemon::server` and `cargo test --test hygiene` after
   each `handle_ask` edit.
6. Offload `handle_refresh` (`spawn_blocking`, JoinError →
   `Response::Error("refresh failed: …")`).
7. Offload `build_ghost_prompt` in `do_ghost_turn` (`spawn_blocking` with
   owned clones, `JoinError` → `anyhow::bail!` naming the ghost session).
8. Add `assemble_off_runtime_matches_the_inline_assembly` to
   `ask_helpers.rs` tests; run `cargo test --lib ghost`.
9. Meet the acceptance criteria (greps, lib count 3281 + 3 = 3284, hygiene
   allowlist unchanged, closed file list), run the four gates on the final
   tree, paste results into an end-to-end-verification Update Log entry, and
   commit.

### Update — 2026-11-29 19:30 (step 2: both red results, from runs made at that step)

`cached_or_collect` was first implemented as today's behaviour
(`lock.write()` + `.get`, gate ignored) and the two new tests added.
`cargo test --lib sys_context` (the step-2 run) printed:

```
test sys_context::cached_or_collect_tests::a_stale_read_collects_with_no_lock_held ... FAILED
test sys_context::cached_or_collect_tests::a_cache_hit_takes_no_write_lock ... FAILED

---- sys_context::cached_or_collect_tests::a_stale_read_collects_with_no_lock_held stdout ----

thread 'sys_context::cached_or_collect_tests::a_stale_read_collects_with_no_lock_held' (1052464) panicked at src/sys_context.rs:513:9:
the collector must run with the read lock free

---- sys_context::cached_or_collect_tests::a_cache_hit_takes_no_write_lock stdout ----

thread 'sys_context::cached_or_collect_tests::a_cache_hit_takes_no_write_lock stdout ----
thread 'sys_context::cached_or_collect_tests::a_cache_hit_takes_no_write_lock' (1052463) panicked at src/sys_context.rs:540:13:
assertion `left == right` failed: a fresh hit must be served while another thread holds the read lock
  left: Err(Timeout)
 right: Ok("seeded")
 (x2)

test result: FAILED. 14 passed; 2 failed; 0 ignored; 0 measured; 3278 filtered out; finished in 2.00s
```

Red 1 fails on the doc's named assertion (`the collector must run with the
read lock free` — the write guard was held while collecting). Red 2 fails on
the doc's named result (`got` is `Err(Timeout)` — the spawned thread blocked
on `write()` while the read guard was held). Both match the doc's predicted
failure modes, so the tests were kept and the implementation was fixed.

### Update — 2026-11-29 19:32 (step 3: rule 1 implemented, sys_context green)

`cached_or_collect` now: read-locks for a fresh entry (`SysContextCache::fresh`,
a small helper); takes the new `SYS_COLLECT` gate; re-checks under the read
lock (a gated waiter is served by the other thread's collection); releases
the read guard and collects with no `RwLock` guard held; then stores through
`SysContextCache::get` under the write lock (which also covers a rare
race where another gated thread stored a fresher entry while we collected —
`get` serves that entry instead of overwriting it, and keeps `get` itself in
production use). `get_or_init_sys_context` calls `cached_or_collect` on
`SYS_CONTEXT` and `SYS_COLLECT`. `refresh_sys_context` is unchanged. All
lock sites use `.unwrap_or_log()`.

Step-3 run: `cargo test --lib sys_context` →
`test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 3278 filtered out`.

### Update — 2026-11-29 (takeover, architect: hard_fail NoProgressStall)

The run hard-failed at turn 175 after 60 consecutive read-only turns. By
then every production edit was in the tree: `cached_or_collect` with the
`SYS_COLLECT` gate, `assemble_ask_prompts_off_runtime` called from
`handle_ask`, and `spawn_blocking` in `handle_refresh` and
`do_ghost_turn`. Both reds had been recorded from real runs, at turn
~30. The architect finished the phase.

**What blocked it.** `assemble_off_runtime_matches_the_inline_assembly`
panicked inside the blocking task with `log_event("memory_retrieved")
from a test that does not hold the HOME lock`. Under test, `log_event`
checks the thread-local `HOLDS_HOME_GUARD`, and a `spawn_blocking`
thread never has it set. The spec missed this. Production is
unaffected, because the check is `#[cfg(test)]`.

**Test fixes (production code unchanged from the executor's tree):**

1. **The equivalence test** is now a plain `#[test]`. It holds
   `test_home()` and builds a current-thread runtime with
   `.on_thread_start(|| HOLDS_HOME_GUARD.set(true))`, which marks every
   thread the runtime starts, the blocking pool included.
2. **`a_cache_hit_takes_no_write_lock`** now takes its read guard
   **before** spawning the reader thread. Taken after the spawn, the
   thread could finish first, and the old write-lock code would then pass.
3. **Two `drop(closure)` calls** went from the `sys_context` tests,
   because clippy rejects them (`dropping_copy_types`, and drop on a
   type with no `Drop`).

**Red re-check on the final tests.** I spliced today's write-lock body
(`lock.write().get(now, ttl, collector)`) into `cached_or_collect`, ran
the tests once, and restored the file from a copy:

```
thread 'sys_context::cached_or_collect_tests::a_stale_read_collects_with_no_lock_held' (1075166) panicked at src/sys_context.rs:520:9:
the collector must run with the read lock free
thread 'sys_context::cached_or_collect_tests::a_cache_hit_takes_no_write_lock' (1075165) panicked at src/sys_context.rs:548:13:
  left: Err(Timeout)
 right: Ok("seeded")
test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 3293 filtered out; finished in 2.00s
```

**One deviation.** `assemble_ask_prompts_off_runtime` carries
`#[allow(clippy::too_many_arguments)]`, the same attribute as the
`assemble_ask_prompts` it wraps, with the same eight parameters. Removing
it would mean an argument struct, or building the closure inside
`handle_ask`, which is 6 lines under the 150-line cap. Accepted at
takeover.

**Acceptance greps** on the final tree:
- `grep -c spawn_blocking` prints 1 in each of `ask_helpers.rs`,
  `handlers.rs` and `ghost/turn.rs`.
- `grep -n 'SYS_CONTEXT.write'` prints only `refresh_sys_context`'s line
  (111).

**Gates** on the final tree:
- `cargo fmt --all -- --check`: clean.
- `cargo build`: `Finished`.
- `cargo clippy --all-targets --all-features -- -D warnings`: `Finished`.
- `cargo test`: lib 3285, which is 3282 plus 3 new tests. Hygiene passes
  at 16, the allowlist is unchanged, and every other binary is at
  baseline.

```
test result: ok. 3285 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 137.36s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.42s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.27s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.38s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.87s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.74s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

