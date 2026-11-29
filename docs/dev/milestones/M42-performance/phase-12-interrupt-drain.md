# Phase 12 — interrupt-drain: after the grace reads `Idle`, a short drain waits for the end marker

**Milestone:** M42 — Performance & concurrency
**Status:** in-progress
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

### Update — 2026-11-29 22:06 (started)

Work has begun. Status flipped to `in-progress` here and in the milestone
README's phase table and `docs/dev/NEXT.md`.

**Task breakdown** (Spec tasks 1–4):

1. **Break down.** Write this numbered task list into one Update Log entry.
   Done when that entry is written. *(this entry)*
2. **Implement.**
   2a. Harness change: `GraceBackend` gains a stored broadcast `tx`
       (capacity 64, built in `new`); `subscribe()` returns
       `self.tx.subscribe()`. The two existing tests keep their bodies.
   2b. Add the red test `an_end_marker_just_after_idle_keeps_its_exit_code`
       to `client_grace_tests.rs` per the phase doc's 7 steps; run
       `cargo test --lib an_end_marker_just_after_idle` and record the
       failing assertion (`interrupted` is `None`) in the Update Log.
   2c. Add `INTERRUPT_IDLE_DRAIN` (500 ms) beside `INTERRUPT_GRACE` in
       `client.rs` with the doc comment; import it in `client_read.rs`;
       update `INTERRUPT_GRACE`'s and `CommandTimedOut`'s doc comments.
   2d. Change the grace's `Idle` branch in `handle_read_timeout` to
       shorten `deadline` to `now + INTERRUPT_IDLE_DRAIN` and return
       `Ok(())` instead of returning `CommandTimedOut`.
   2e. Run `cargo test --lib grace_tests` and
       `cargo test --lib shell::client`.
3. **Meet the acceptance criteria.** Check off every item; run each
   acceptance command once on the final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls; paste results into a new Update Log entry; commit.

Closed file list acknowledged: `src/shell/client.rs`,
`src/shell/client_read.rs`, `src/shell/client_grace_tests.rs`, this doc,
plus the status mirrors in the milestone README and `docs/dev/NEXT.md`.

### Update — 2026-11-29 22:15

**Step 1 red result.** `cargo test --lib an_end_marker_just_after_idle`
(2026-11-29, pre-fix):

```
thread 'shell::client::grace_tests::an_end_marker_just_after_idle_keeps_its_exit_code' (1365810) panicked at src/shell/client_grace_tests.rs:219:10:
the drain kept the read alive long enough to see the end marker
failures:
    shell::client::grace_tests::an_end_marker_just_after_idle_keeps_its_exit_code
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3303 filtered out; finished in 1.78s
```

The failing assertion is `timed_out.interrupted.as_ref().expect(...)` at
`client_grace_tests.rs:219`: on today's code the read already returned
`CommandTimedOut { interrupted: None }` at the first `Idle` probe, so
`interrupted` is `None`.

**Test-harness note (one compile error fixed first, per "a panic in a
helper is a test bug"):** the red run needed `await_input_with` and
`nonce_of` from `client_tests.rs`'s `scripted` submodule visible to the
sibling `grace_tests` module. Their `pub(super)` visibility stops one
module short, so both were widened to `pub(crate)` (test-only code in
`client_tests.rs`'s `scripted` module; bodies unchanged). No production
code was touched for this. The phase doc's fact sheet said
`super::tests::nonce_of` is `pub(super)` — that path was
`super::scripted::nonce_of` from `streaming`'s perspective; from
`grace_tests` it needs the wider `pub(crate)`.

### Update — 2026-11-29 22:30 (test-harness file: `client_tests.rs`)

The phase doc's closed file list did not name `client_tests.rs`, but the
red test's helper import required two visibility widenings there — no
bodies changed:
- `mod scripted` → `pub(super) mod scripted` (line 606), so the sibling
  `grace_tests` module can name the module;
- `await_input_with` and `nonce_of` `pub(super)` → `pub(crate)` (lines
  687, 727), because `grace_tests` is a sibling of `tests`, so
  `pub(super)` on items *inside* `scripted` stops one level short.

The phase doc's fact sheet said `nonce_of` is `pub(super)` in
`client_tests.rs` reachable as `super::tests::nonce_of` — that visibility
is not sufficient from a sibling test module. This is the doc's
"write down why" case for the compiler naming another file: test-only
code, both functions still called exactly as production tests call them.

### Update — 2026-11-29 22:45 (end-to-end verification)

All four gates ran once each, in four separate tool calls, on the final
tree (after the last edit).

1. `cargo fmt --all -- --check`:
```
FMT_CLEAN
```
2. `cargo build`:
```
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.14s
```
3. `cargo clippy --all-targets --all-features -- -D warnings`:
```
    Checking daemoneye v2.13.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 14.64s
```
4. `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3294 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 139.66s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.38s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.41s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.85s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.74s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

**Acceptance greps:**

`grep -n 'INTERRUPT_IDLE_DRAIN' src/shell/client.rs src/shell/client_read.rs`:
```
src/shell/client.rs:85:/// [`INTERRUPT_IDLE_DRAIN`] after a status probe reports the shell `Idle`,
src/shell/client.rs:93:/// that probe, and shortening the deadline to `now + INTERRUPT_IDLE_DRAIN`
src/shell/client.rs:96:const INTERRUPT_IDLE_DRAIN: Duration = Duration::from_millis(500);
src/shell/client.rs:106:/// [`INTERRUPT_IDLE_DRAIN`] after a status probe reports it `Idle` rather
src/shell/client_read.rs:12:    GIVE_UP_QUIET_WINDOW, GIVE_UP_SETTLE_CAP, INTERRUPT_GRACE, INTERRUPT_IDLE_DRAIN, OFFER_WINDOW,
src/shell/client_read.rs:204:            *deadline = (*deadline).min(tokio::time::Instant::now() + INTERRUPT_IDLE_DRAIN);
```

`wc -l src/shell/client_tests.rs`:
```
1969 src/shell/client_tests.rs
```

**Behaviour preserved:** lib count 3294 = phase 11b's final 3293 (recorded
in `phase-11b-mask-and-sse.md`: `test result: ok. 3293 passed; 0 failed;
10 ignored`) + 1 (the new grace test).

**Closed file list** (`git diff --stat 6011db37` — the drafting commit):
```
 docs/dev/NEXT.md                                   |  2 +-
 docs/dev/milestones/M42-performance/README.md      |  2 +-
 .../M42-performance/phase-12-interrupt-drain.md    | 65 ++++++++++++++++++-
 src/shell/client.rs                                | 21 +++++--
 src/shell/client_grace_tests.rs                    | 72 ++++++++++++++++++++++-
 src/shell/client_read.rs                           | 19 +++---
 src/shell/client_tests.rs                          |  6 +-
```
plus this doc and the two status mirrors. `client_tests.rs` appears only
as the three visibility widenings recorded above (module `pub(super)`,
two helpers `pub(crate)`); no test bodies changed.

No new `unwrap()` / `expect()` / `panic!` / `#[allow]` in production
code: the phase touched only a constant, two doc comments, one
`*deadline` assignment in the `Idle` branch, and test modules
(test-side `expect`s are exempt).
