# Phase 09c — memory-tools: the read-only memory and recall tools run on the blocking pool

**Milestone:** M42 — Performance & concurrency
**Status:** todo
**Drafted:** 2026-11-29
**Depends on:** phase 09b (done)
**Estimated diff:** about +90 lines (≈35 production)
**Tags:** language=rust, kind=performance, size=xs

## Goal

This phase covers the last part of ledger row P9: the memory tools.

`dispatch_memory::dispatch` (`src/daemon/executor/dispatch_memory.rs`)
runs three read-only tools inline, on a tokio worker:
- `ReadMemory` calls `knowledge::read_memory`, which reads a file;
- `SearchRepository` calls `knowledge::search_repository`, a grep over
  runbooks, scripts, memory and events, and the heaviest of the three;
- `RecallContext` calls `recall_context`, which runs an FTS5 query and
  reads the archive.

After this phase, those three run through `tokio::task::spawn_blocking`.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **Signatures:**
  - `knowledge::read_memory(key: &str, category: &str, namespaces: &[&str]) -> String`
    is at `src/daemon/executor/knowledge/memory.rs:181`.
  - `knowledge::search_repository(query: &str, kind: &str, namespaces: &[&str]) -> String`
    is at `memory.rs:264`.
  - `recall_context(session_id: Option<&str>, args: &RecallArgs) -> String`
    is at `dispatch_memory.rs:108`.
  - `RecallArgs { query: Option<String>, turn_start: Option<u32>,
    turn_end: Option<u32>, scope: Option<String> }` is owned, and is
    built in the `RecallContext` arm.
- **`dispatch`'s borrowed namespaces.** Its `memory_namespaces` is
  `&[&str]`, and `artifact_ctx.namespaces` is `&[&str]` too.
  `SearchRepository` passes `artifact_ctx.namespaces`; `ReadMemory`
  passes `memory_namespaces`. To move them into a closure, collect them
  into a `Vec<String>`, then rebuild a `Vec<&str>` inside the closure.
- **None of these three logs an event**, so the test-HOME-lock rule in
  phase 09b's Facts does not apply. The writes (`AddMemory`,
  `UpdateMemory`, `DeleteMemory`) do log events. They are out of scope.
- **Use `spawn_blocking`, not `process::off_runtime`.** The latter has a
  tmux timeout and tmux wording.

## Required behaviour

1. **A helper.** Add
   `async fn on_blocking_pool(what: &'static str, f: impl FnOnce() -> String + Send + 'static) -> String`
   to `dispatch_memory.rs`. It runs `f` in `spawn_blocking`. A
   `JoinError` becomes `format!("Error: {what} failed: {e}")`, the same
   `Error:` form the tools already return.
2. **The three arms** call it with owned arguments:
   - **`ReadMemory`:** `key.clone()`, `category.clone()` and the
     namespaces as a `Vec<String>`.
   - **`SearchRepository`:** `query.clone()`, `kind.clone()` and
     `artifact_ctx.namespaces` as a `Vec<String>`.
   - **`RecallContext`:** `session_id.map(str::to_string)` and the
     `RecallArgs`.

   Each result text is unchanged.
3. Every other arm is unchanged.

## Statement of work

**Closed file list.** If the compiler or a test names another file,
write down why in the Update Log before you edit it.
- `src/daemon/executor/dispatch_memory.rs`: the helper, the three arms
  and the tests, in its existing test module.
- This doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

**New tests** in `dispatch_memory.rs`'s test module:
- **`on_blocking_pool_runs_off_the_calling_thread`** is the red test.
  1. Make it a plain `#[test]`.
  2. Build a `tokio::runtime::Builder::new_current_thread().enable_all()`
     runtime. Record the test thread's `std::thread::current().id()`.
  3. `block_on(on_blocking_pool("t", move || format!("{:?}", std::thread::current().id())))`.
  4. Assert that the returned id differs from the test thread's id.

  On a current-thread runtime, an inline `f()` runs on the test thread,
  so the ids match. That is the red result.
- **`on_blocking_pool_reports_a_panic_as_an_error`.** Use a closure that
  panics. Assert that the result starts with `"Error: t failed:"`.

**How to work:**
1. **First edit by turn 5.** Add `on_blocking_pool` with an inline body,
   `f()` (prefix the unused `what` with `_`, or use it in a
   `let _ = what;`), and add the red test.
2. Run `cargo test --lib on_blocking_pool_runs_off` once. Record in the
   Update Log the inequality assertion's failure. Any other failure is a
   test bug: fix it first.
3. Write the real body (rule 1), and add the panic test. Point the three
   arms at the helper (rule 2). Run `cargo test --lib dispatch_memory`
   and `cargo test --lib daemon::executor`.
4. Make a file edit at least every 10 turns.

**Running commands** (lessons from phases 02–09b):
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy`.
- **Never** background a command (`nohup … &`) and then poll it.
- **Check why a red test fails, not only that it fails.** Never re-run
  an unchanged test hoping for a different result.
- **Paste a red result only from a run you made**, at the step that
  makes it.
- The post-write lint hook can delete an import that only tests use. Put
  a test-only `use` inside the `#[cfg(test)]` item.
- **Run every acceptance command on the final tree**, after your last
  edit.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 80.

## Acceptance criteria

- [ ] The Update Log records the red result from the step 2 run.
- [ ] Both new tests pass, and so does every existing test in
      `daemon::executor`, unchanged.
- [ ] `grep -c 'on_blocking_pool(' src/daemon/executor/dispatch_memory.rs`
      prints at least `6`. That is the definition, three arm calls, and
      the two tests' calls.
- [ ] **Behaviour preserved.** The lib count is the baseline plus 2. The
      baseline is phase 09b's final lib count, as recorded in its doc.
      Paste it.
- [ ] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]`** in
      production code. The panic test's `panic!` is test code.
- [ ] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints. A line containing
      `panicked` that ends in `... ok` is a test name, not a failure. A
      `thread '…' panicked at src/daemon/executor/dispatch_memory.rs`
      line comes from the panic test's own closure, on a blocking-pool
      thread whose output the harness does not capture. It is expected
      while every `test result:` line says `0 failed`. If
      the only failure is `ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
      or `daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run that one test by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.** Every pasted output must match a real
      tool result in the session log.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
   Done when that entry is written.
2. **Implement.** Work in the "How to work" order, recording the red
   result at step 2. Done when the step 3 commands pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**, on the final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- `on_blocking_pool`, and the owned-argument clones in the three arms.

## Out of scope

- The write tools (`AddMemory`, `UpdateMemory`, `DeleteMemory`) and
  `ListMemories`.
- `AwaitAgentResult`, which already awaits.

## Update Log

<!-- entries appended below this line -->
