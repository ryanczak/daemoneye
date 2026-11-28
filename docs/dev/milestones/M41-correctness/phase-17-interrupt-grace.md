# Phase 17 — interrupt-grace

**Milestone:** M41 — Correctness & reliability
**Status:** todo
**Drafted:** 2026-11-28
**Depends on:** 16b
**Estimated diff:** ~150 lines
**Tags:** language=rust, kind=bugfix, size=s

## Goal

Fix the M39 live-check finding. A `run_terminal_command` with
`timeout_secs: 5` returned after about 10 s.

When a command's own deadline passes, `read_to_marker`
(`src/shell/client_read.rs`, `handle_read_timeout`) types Ctrl-C into
the PTY. It then keeps reading for `INTERRUPT_GRACE` (5 s,
`src/shell/client.rs`) in case the command handles SIGINT and prints
its end marker.
- **The usual bash case.** Ctrl-C aborts the whole wrapped list, so no
  end marker ever prints, and the shell is back at its prompt within
  milliseconds.
- **The read never notices.** It waits out the full 5 s before
  returning `CommandTimedOut`.

The read already asks the host for the shell's state on every quiet
500 ms slice (`status(sock, EXIT_STATUS_TIMEOUT)`, for the exit and
pause checks). The answer `ShellState::Idle` means the shell owns its
terminal again: it is at its prompt, and nothing is left that could
print the marker.

## Required behaviour

1. **During the interrupt grace** (after the Ctrl-C, while
   `interrupted_until` is set), a quiet slice whose status probe reports
   `ShellState::Idle` ends the read at once. It returns the same
   `CommandTimedOut { timeout, cmd, interrupted: None }` that waiting
   out the grace returns today.
2. **Unchanged:**
   - a status of `Running` or `Paused`, or no answer, during the grace
     keeps waiting, up to the full `INTERRUPT_GRACE`;
   - an end marker that arrives during the grace is still captured as
     `interrupted: Some(outcome)`;
   - `Idle` **before** the deadline changes nothing, because the command
     may simply be producing no output;
   - the `Exited` drain window and the pause extension.
3. **The doc comments** on `INTERRUPT_GRACE` and `CommandTimedOut` say
   that the grace ends early once the shell is back at its prompt.

## Statement of work

**Closed file list:**
- `src/shell/client_read.rs`;
- `src/shell/client.rs`, for the doc comments and the new test module's
  `#[cfg(test)] #[path = "client_grace_tests.rs"] mod grace_tests;`
  line next to the existing `client_tests.rs` one;
- `src/shell/client_grace_tests.rs` (new);
- this doc.

**Facts you need:**
- **Where the tests go.** `src/shell/client_tests.rs` is at 1882 lines,
  against a test cap of 2000. Do not add to it. Put this phase's tests
  in the new `client_grace_tests.rs`.
- **The fake host.** The new tests need a fake shell host whose
  `status()` answer changes once Ctrl-C (`0x03`) is written. The harness
  in `client_tests.rs` (`mod scripted`: `ScriptedBackend`, `bind`,
  `serve`) is private to that file. Build a small backend of your own in
  the new file on the same pattern, implementing the
  `crate::shell::host::ShellBackend` trait:
  - its `input` records writes and flips a flag when one equals `[0x03]`;
  - its `status` returns `ShellResponse::Status { state: … }`, `Running`
    before the flag and, in the first test, `Idle` after it. Fill the
    other fields as `client_tests.rs`'s Paused backends do.
- **What a test calls.** `run_command(&path, "sleep 30", "bash", Duration::from_secs(1))`,
  as `timeout_reports_still_running_when_ctrl_c_is_ignored` does. Its
  error downcasts to `CommandTimedOut`.
- **Each test owns its backend and fixtures.** No `static` is shared
  between tests, because tests run in parallel.
- **Do not leave an import that only tests use.** The executor's
  `lint_fix` hook (`cargo clippy --fix`, lib target) deletes it after
  every edit. Put test-only imports inside the test module.

**Edit order:**
1. **Your first tool call is an edit** that creates
   `client_grace_tests.rs` with the two tests below, plus the `mod` line
   in `client.rs`. Do this by turn 10.
2. **Run them once, together:**
   `cargo test --lib -- grace_ends_when grace_runs_on_while`
   - It must report **1 failed; 1 passed**:
     `grace_ends_when_the_shell_is_back_at_its_prompt` fails, and the
     preservation test passes.
   - Paste that run's failure list and its `test result:` line
     verbatim, **into the breakdown entry, in the same edit**.
3. **The fix** in `handle_read_timeout`, then the doc comments. Run the
   same command again: **2 passed**. Then run
   `cargo test --lib shell::client` once; it must report 0 failed.

**Budget:** you have **1200 turns**; use them efficiently.

## Tests

| Test | Asserts | Today |
|---|---|---|
| `grace_ends_when_the_shell_is_back_at_its_prompt` | status is `Running` until `0x03` is written, then `Idle`. The 1 s timeout returns `CommandTimedOut` with `interrupted: None` and `timeout` of 1 s, in **under 2.5 s** (1 s, plus one 500 ms poll, plus slack). Ctrl-C was written. | red: about 6 s |
| `grace_runs_on_while_the_command_still_holds_the_terminal` | status stays `Running` after `0x03`. The read returns `CommandTimedOut` with `interrupted: None` in **at least 5.5 s** and under 8 s. | passes (preservation) |

Each assertion message names the elapsed time.

## Acceptance criteria

- [ ] **Both tests pass, and the one red run is pasted.** The step-2 run,
      `1 failed; 1 passed`, is pasted **as output** copied from its tool
      result and comes before the first production edit. **Paste only
      runs you made**: a run described but not in the session log is
      treated as fabricated.
- [ ] **Mutation run, pasted as output.** Using an edit, **delete** the
      branch you added that ends the read on `Idle` during the grace, and
      add nothing in its place. Run
      `cargo test --lib -- grace_ends_when 2>&1 | grep -E 'test result|panicked' -A4`
      once; it must fail. Undo it,
      then run `git diff --stat`. A run that does not fail is pasted as
      it came out; do not describe it as a failure.
- [ ] **The existing grace tests still pass.**
      `cargo test --lib -- timeout_types_ctrl_c_and_returns_the_interrupted_outcome timeout_reports_still_running_when_ctrl_c_is_ignored continuous_output_answered_ctrl_c_returns_the_outcome`
      reports `3 passed; 0 failed`.
- [ ] **No test was removed.** This prints nothing:
      `B=$(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-17-interrupt-grace.md); for f in src/shell/client_tests.rs src/shell/client_read.rs; do LC_ALL=C comm -23 <(git show $B:$f | grep -A2 '#\[\(tokio::\)\?test' | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u) <(grep -A2 '#\[\(tokio::\)\?test' $f | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u); done`
- [ ] **Counts:** the lib suite reports exactly **3339 passed**
      (3337 + 2).
- [ ] **Closed file list:**
      `git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-17-interrupt-grace.md)`
      names only the files listed above, plus the milestone README and
      `docs/dev/NEXT.md` status mirrors.
- [ ] **All four gates pass,** each run once, in four separate tool
      calls. Paste **each** `test result:` line, copied, not summed. A
      gate that fails and is re-run after a fix is pasted with both runs.

## Spec

1. **Break down.** Write the two tests and run them (edit-order steps 1
   and 2). Then write a numbered task list and the pasted run into one
   Update Log entry, in one edit. Done when that entry is written.
2. **Implement.** Done when the step-3 commands pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls. Paste into a new Update Log entry:
   - each `test result:` line;
   - the mutation run, **as output copied from its tool result**;
   - the comm output.

   Done when the entry is written and the tree is committed.

## Authorizations

- The edits in the closed file list, including the new test file.

## Out of scope

- **Remote (`[hosts.*]`) shells.** Their host reports the local ssh
  process, so a remote shell never reads `Idle` during a command, and
  the full grace stays.
- **The prompt give-up path** (`GIVE_UP_SETTLE_CAP`).
- **The 500 ms poll interval.**

## Update Log

<!-- entries below this line -->
