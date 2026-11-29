# Phase 09b — handler-reads: status and shell-list read off the workers, each index once; fewer history clones

**Milestone:** M42 — Performance & concurrency
**Status:** todo
**Drafted:** 2026-11-29
**Depends on:** phase 09 (done)
**Estimated diff:** about +120 lines (≈40 production)
**Tags:** language=rust, kind=performance, size=s

## Goal

This phase covers ledger row P9's server-handler half and row P10.
Phase 09c covers the memory tools.

1. **`handle_status` reads disk on an async worker.**
   `handle_status` (`src/daemon/server/handlers.rs:226`) builds
   `Response::DaemonStatus` inline. That calls `list_runbooks()`,
   `list_scripts()`, `compute_cost_today()` (an event-segment scan on a
   5 s cache miss) and `collect_global_memory_breakdown()`, all on a
   tokio worker.
2. **`handle_shell_list` loads each shell's index twice, on a worker.**
   It does this for each shell (`src/daemon/server/shells.rs:59–66`):
   - `last_command(id, started)` (`shells.rs:319`) runs
     `MetaIndex::load` on the shell's `.meta.json`;
   - `last_line(id, started)` (`shells.rs:348`) loads the same file
     again, then calls `read_command_output`.

   Both run on the worker.
3. **An unused epoch read.** In `ask_helpers.rs:~165`,
   `let _chain = …read_epochs(id);` reads the epoch file, and nothing
   uses the result. Two lines later
   `let chain = …read_epochs(id);` reads it again, after `maybe_rollup`.
4. **`persist_final_turn_history`** (`src/daemon/stream/conversation_helpers.rs:176`)
   clones the turn's history three times on every turn:
   - `merged_messages = ctx.messages.clone()`;
   - `entry.finish_turn(ctx.messages.clone())`;
   - `merged_messages = entry.history.messages.clone()`.

   Only the compacting branch (`ctx.needs_compaction`) reads
   `merged_messages`.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **`shells.rs` is at the 800-line production cap.** It has 793
  production lines, and its tests live in `shells_tests.rs`, pulled in by
  `#[path]` at line 794. Merging the two helpers into one must leave the
  production line count no higher than it is today. Run `cargo test
  --test hygiene` after each edit to `shells.rs`. Never add an
  allowlist line.
- **`handle_status(tx, sessions: &SessionStore, schedule_store:
  &ScheduleStore, config: &Config)`** is called at
  `server/mod.rs:213`.
  - It uses `schedule_store` only for `schedule_store.list().len()`.
    Compute that count before the offload, and pass it in.
  - `SessionStore` and `Config` are `Clone`. `SessionStore` is an
    `Arc`.
- **`ShellInfo`** is an owned struct
  (`id, host, owner, started_unix, dedicated, exited_unix, last_command,
  foreground, last_line, programs`), so the `infos` vector moves into a
  closure.
- **`SessionEntry::finish_turn(Vec<Message>)`** takes ownership, so
  `ctx.messages.clone()` stays. `ctx` is `&ConversationLoopCtx`.
- **Test helpers in `shells_tests.rs`:**
  - `write_recording(id, Option<meta json>)` writes
    `<id>.cast` and `<id>.meta.json` under `crate::config::shell_logs_dir()`;
  - `shell_list_reports_every_shell_with_its_last_command` pins the
    shell list's rows.
- **A `spawn_blocking` thread does not hold the test HOME lock.** Under
  test, `log_event` panics with "from a test that does not hold the HOME
  lock" when its thread has not set the thread-local
  `crate::HOLDS_HOME_GUARD`, and a blocking-pool thread never has. Phase
  09 hit this. If a test drives a handler whose closure logs an event:
  1. keep the test's `crate::test_home()` guard;
  2. make the test a plain `#[test]`;
  3. build a current-thread runtime with
     `.on_thread_start(|| crate::HOLDS_HOME_GUARD.with(|c| c.set(true)))`
     and `block_on` the handler. See
     `assemble_off_runtime_matches_the_inline_assembly` in
     `ask_helpers.rs`.

  Production is unaffected: the check is `#[cfg(test)]`. A test that
  panics there is a test-setup problem, not a fault in your change.
- **Use `tokio::task::spawn_blocking`, not `process::off_runtime`.** The
  latter has a tmux timeout and tmux wording.

## Required behaviour

1. **`handle_status`.**
   - Move the body that builds `Response::DaemonStatus` into a
     synchronous `fn build_daemon_status(sessions: &SessionStore,
     schedule_count: usize, config: &Config) -> Response`.
   - `handle_status` computes `schedule_count`, runs
     `build_daemon_status` in `spawn_blocking` on owned clones, and
     sends the result.
   - On a `JoinError` it sends `Response::Error(format!("status
     failed: {e}"))`.
   - The fields are unchanged.
2. **`handle_shell_list`.**
   - Replace `last_command` and `last_line` with one
     `fn last_command_and_line(id: &str, started_unix: u64) ->
     (Option<String>, Option<String>)`. It loads the meta index once,
     and gives the same two values the old pair gave.
   - Run the per-shell map (the `infos.into_iter().map(…)` block) in
     `spawn_blocking`. On a `JoinError`, keep the rows without their
     `last_command` / `last_line`: log a warning, and send the
     `infos` as they were collected. A panic must not fail the list.
3. **Delete the unused `_chain` read** in `ask_helpers.rs`. Nothing else
   in that function changes.
4. **`persist_final_turn_history`.**
   - Only the compacting branch clones `entry.history.messages`. Use an
     `Option<Vec<Message>>`, filled inside `with_sessions` only when
     `ctx.needs_compaction`.
   - The initial `ctx.messages.clone()` goes. When compacting and the
     entry is missing, the file write falls back to `&ctx.messages`,
     which is what the old initial value gave.
   - `finish_turn(ctx.messages.clone())` stays.

## Statement of work

**Closed file list.** If the compiler or a test names another file,
write down why in the Update Log before you edit it.
- `src/daemon/server/handlers.rs`, `src/daemon/server/shells.rs` and
  `src/daemon/server/shells_tests.rs`.
- `src/daemon/server/ask_helpers.rs`.
- `src/daemon/stream/conversation_helpers.rs`.
- This doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

**New test** in `shells_tests.rs`:
`last_command_and_line_loads_the_index_once`. This is the red test.
- **The counter.** In `shells.rs`, add a `#[cfg(test)]`
  `thread_local! { static META_LOADS: Cell<usize> }`. A
  `#[cfg(test)]` statement bumps it at each `MetaIndex::load` call in
  the helper(s). Being thread-local, it is the test's own, so parallel
  tests do not share it.
- **The test.**
  1. Under `crate::test_home()`, write a recording with
     `write_recording` that has one command and output.
  2. Reset `META_LOADS`, then call `last_command_and_line`.
  3. Assert that the pair holds that command and its last line, and that
     `META_LOADS` reads `1`.

**How to work:**
1. **First edit by turn 5.** Add the counter, bumped in the existing
   `last_command` and `last_line`. Add `last_command_and_line` as
   `(last_command(id, s), last_line(id, s))`, and add the test.
2. Run `cargo test --lib last_command_and_line` once. Record in the
   Update Log the counter assertion's `left: 2` / `right: 1`. Any other
   failure is a test bug: fix it first.
3. Write `last_command_and_line` with a single load, and delete the old
   two helpers. Point `handle_shell_list` at it, then run
   `cargo test --lib shell_list` and `cargo test --test hygiene`.
4. Add the `spawn_blocking` for the shell-list map, then rules 1, 3 and
   4. Run `cargo test --lib daemon::server`,
   `cargo test --lib daemon::stream` and `cargo test --test hygiene`.
5. Make a file edit at least every 10 turns.

**Running commands** (lessons from phases 02–09):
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
under 200.

## Acceptance criteria

- [ ] The Update Log records the red result (`left: 2` / `right: 1`) from
      the step 2 run.
- [ ] `last_command_and_line_loads_the_index_once` passes, and so does
      every existing test in `daemon::server` and `daemon::stream`,
      unchanged.
- [ ] `grep -n 'fn last_command\b\|fn last_line\b' src/daemon/server/shells.rs`
      prints nothing.
- [ ] `grep -n '_chain' src/daemon/server/ask_helpers.rs` prints nothing.
- [ ] `grep -n 'merged_messages: Vec<Message> = ctx.messages.clone()' src/daemon/stream/conversation_helpers.rs`
      prints nothing.
- [ ] `grep -c 'spawn_blocking' src/daemon/server/handlers.rs` prints
      `2`. Phase 09's `handle_refresh` one counts as one of the two.
- [ ] `grep -c 'spawn_blocking' src/daemon/server/shells.rs` prints `2`.
      `read_shell_log`'s existing one at `shells.rs:~478` counts as one
      of the two.
- [ ] **Behaviour preserved.** The lib count is the baseline plus 1. The
      baseline is phase 09's final lib count, as recorded in its doc.
      Paste it. `cargo test --test hygiene` passes, and
      `tests/hygiene_allowlist.txt` is unchanged.
- [ ] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]`** in
      production code.
- [ ] **All four gates pass.** Run each once, in four separate tool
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
- [ ] **Paste only runs you made.** Every pasted output must match a real
      tool result in the session log.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
   Done when that entry is written.
2. **Implement.** Work in the "How to work" order, recording the red
   result at step 2. Done when the step 4 commands pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**, on the final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- `build_daemon_status`, `last_command_and_line`, the two
  `spawn_blocking` call sites, and the `#[cfg(test)]` counter.

## Out of scope

- The memory tools (phase 09c), and `memory::tags`.
- `compute_cost_today`'s scan itself, and its 5 s cache.
- `finish_turn`'s own clone.

## Update Log

<!-- entries appended below this line -->
