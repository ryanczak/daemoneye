# Phase 12 — interrupt-drain: after the grace reads `Idle`, a short drain waits for the end marker

**Milestone:** M42 — Performance & concurrency
**Status:** todo
**Drafted:** 2026-11-29
**Depends on:** phase 11b (done)
**Estimated diff:** about +80 lines (≈15 production)
**Tags:** language=rust, kind=correctness, size=xs

## Goal

This is an M41 phase-17 carry-forward. When a command passes its
timeout, `handle_read_timeout` (`src/shell/client_read.rs:~122`) types
Ctrl-C and opens the 5 s `INTERRUPT_GRACE`.

Inside the grace, every timed-out read slice probes the host. A status
of `Idle` ends the read **at once** with
`CommandTimedOut { interrupted: None }` (`client_read.rs:~190–206`).

That misses one case. A command that traps SIGINT, prints its end
marker and exits within a few ms of that probe reads `Idle` before its
end marker has crossed the socket. It loses its real exit code, though
the shell is still freed.

After this phase, `Idle` inside the grace does not end the read at once.
It shortens the deadline to `now + INTERRUPT_IDLE_DRAIN` (500 ms), so
that window can still catch an end marker on its way. If no marker
arrives, the read ends at that deadline with the same bare
`CommandTimedOut`.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **The timing.**
  - The read loop (`client_read.rs:~313`) reads in slices of
    `slice_end = deadline.min(now + EXIT_POLL_INTERVAL)`, where
    `EXIT_POLL_INTERVAL` is 500 ms (`client.rs:44`).
  - When the deadline passes, the `None` arm types Ctrl-C and sets
    `deadline = interrupted_until = now + INTERRUPT_GRACE`.
  - The next slice times out about 500 ms later, and the `Idle` probe
    runs then.
  - Once a deadline inside the grace passes, the `Some(_)` arm returns
    `CommandTimedOut { interrupted: None }`.
  - An end marker that arrives during the grace is turned into
    `CommandTimedOut { interrupted: Some(outcome) }` by the existing read
    path. `client_tests.rs`'s
    `timeout_types_ctrl_c_and_returns_the_interrupted_outcome` proves it.
- **The grace test harness** is `src/shell/client_grace_tests.rs`
  (162 lines; module `grace_tests`, a child of `client`).
  - `GraceBackend` reports `Running` until a `0x03` is written, then
    `after_interrupt`.
  - Its `subscribe()` returns a fresh, empty broadcast channel, so it
    never sends output.
  - `grace_ends_when_the_shell_is_back_at_its_prompt` asserts that the
    read ends in under 2500 ms. With the drain it ends at about 1.0 s +
    0.5 s + 0.5 s = 2.0 s, still under that bound.
- **Marker helpers:**
  - `super::tests::nonce_of(&wrapped) -> Nonce` is `pub(super)` in
    `client_tests.rs`, so the child module `grace_tests` can reach it.
  - `test_begin_marker(&nonce)` / `test_end_marker(&nonce, code)` are
    `#[cfg(test)] pub(crate)` in `src/shell/pty.rs:193–200`. Import them
    the way `client_tests.rs` does.
  - The client's first write to the host is the wrapped command.
- **`client_tests.rs` is 1969 lines,** against the 2000-line test cap.
  Do **not** add to it. The new test goes in `client_grace_tests.rs`.

## Required behaviour

1. **The constant.** Add `const INTERRUPT_IDLE_DRAIN: Duration =
   Duration::from_millis(500);` in `client.rs`, beside `INTERRUPT_GRACE`,
   with a doc comment: after the grace reads `Idle`, how long the read
   still waits for an end marker already on its way.
   - Import it in `client_read.rs` alongside `INTERRUPT_GRACE`.
   - Update `INTERRUPT_GRACE`'s and `CommandTimedOut`'s doc comments:
     the grace now ends `INTERRUPT_IDLE_DRAIN` after `Idle`, not at
     once.
2. **The `Idle` branch.** Inside the grace, on `Idle`, set
   `*deadline = (*deadline).min(tokio::time::Instant::now() + INTERRUPT_IDLE_DRAIN)`
   and return `Ok(())`. Do not return `CommandTimedOut` there. The
   existing `Some(_)` arm ends the read once that deadline passes.
3. **Everything else is unchanged:** the `None` arm, the exit drain, the
   pause extension, and the `Running` path that waits out the full grace.

## Statement of work

**Closed file list.** If the compiler or a test names another file,
write down why in the Update Log before you edit it.
- `src/shell/client.rs` (the constant and the doc comments) and
  `src/shell/client_read.rs` (the branch).
- `src/shell/client_grace_tests.rs`: `GraceBackend` gains a stored
  broadcast sender, and the new test.
- This doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

**New test** in `client_grace_tests.rs`:
`an_end_marker_just_after_idle_keeps_its_exit_code`. This is the red
test.
- **Harness change.** `GraceBackend` keeps a
  `tx: tokio::sync::broadcast::Sender<Vec<u8>>` built in `new`, capacity
  64. `subscribe()` returns `self.tx.subscribe()`. The two existing tests
  never send on it, so their behaviour is unchanged.
- **The test:**
  1. `spawn_grace_host(ShellState::Idle)`.
  2. Spawn `run_command(&path, "trap 'exit 7' INT; sleep 30", "bash",
     Duration::from_secs(1))` as a task.
  3. Wait for the first write with `super::tests::await_input_with(||
     host.backend.writes())`, and take the nonce from it.
  4. Poll `host.backend.writes()` every 10 ms until a `[0x03]` write
     appears, which is the Ctrl-C.
  5. Sleep **750 ms**. That is past the first `Idle` probe at about
     500 ms, and inside the 500 ms drain that the probe opens.
  6. Send `test_begin_marker(&nonce)`, sleep 20 ms, then send
     `test_end_marker(&nonce, 7)` on `host.backend.tx`.
  7. Join the task. Assert that the error is a `CommandTimedOut` whose
     `interrupted` is `Some`, with `exit_code == 7`.

  On today's code the read already returned at the first `Idle` probe,
  so `interrupted` is `None`. That is the red result.

**How to work:**
1. **First edit by turn 5:** add the harness change and the test. Run
   `cargo test --lib an_end_marker_just_after_idle` once. Record in the
   Update Log the assertion that fails on `interrupted` being `None`. A
   panic in a helper, or a hang, is a test bug: fix it first.
2. Apply rules 1–2. Run `cargo test --lib grace_tests` and
   `cargo test --lib shell::client`.
3. Make a file edit at least every 10 turns.

**Running commands** (lessons from phases 02–11b):
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy`.
- **Never** background a command (`nohup … &`) and then poll it.
- **A test killed by a timeout is a hang, not a slow test.** Fix the
  test, and never raise the timeout.
- **Check why a red test fails, not only that it fails.** Never re-run
  an unchanged test hoping for a different result.
- **Paste a red result only from a run you made**, at the step that
  makes it.
- The post-write lint hook can delete an import that only tests use. Put
  a test-only `use` inside the `#[cfg(test)]` item.
- **Run every acceptance command on the final tree**, after your last
  edit.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 100.

## Acceptance criteria

- [ ] The Update Log records the red result (`interrupted` is `None`)
      from the step 1 run.
- [ ] The new test passes. The two existing grace tests pass with their
      bodies unchanged; only the `GraceBackend` harness gains `tx`.
      Every `shell::client` test passes too.
- [ ] `grep -n 'INTERRUPT_IDLE_DRAIN' src/shell/client.rs src/shell/client_read.rs`
      prints the constant, the import and the use.
- [ ] `wc -l src/shell/client_tests.rs` still prints `1969`.
- [ ] **Behaviour preserved.** The lib count is the baseline plus 1. The
      baseline is phase 11b's final lib count, as recorded in its doc.
      Paste it.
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
   result at step 1. Done when the step 2 commands pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**, on the final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- `INTERRUPT_IDLE_DRAIN`, the `Idle`-branch change, and the
  `GraceBackend` sender.

## Out of scope

- `INTERRUPT_GRACE`'s length, `EXIT_POLL_INTERVAL`, and the exit drain.
- Splitting `client_tests.rs`.

## Update Log

<!-- entries appended below this line -->
