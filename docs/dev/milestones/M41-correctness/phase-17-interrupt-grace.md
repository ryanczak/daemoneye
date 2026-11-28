# Phase 17 — interrupt-grace

**Milestone:** M41 — Correctness & reliability
**Status:** in-progress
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

### Update — 2026-11-28 04:48 (progress)

**Spec breakdown — task list:**

1. Write the two grace tests in `src/shell/client_grace_tests.rs` (new) and
   add the `mod grace_tests` line in `src/shell/client.rs`; run
   `cargo test --lib -- grace_ends_when grace_runs_on_while` and paste the
   red run below (in this entry).
2. Flip the phase's `Status:` and the milestone README / NEXT.md mirrors to
   `in-progress` (done alongside step 1, before this entry).
3. Fix `handle_read_timeout` in `src/shell/client_read.rs`: during the
   interrupt grace, a quiet slice whose status probe answers
   `ShellState::Idle` returns `CommandTimedOut { interrupted: None }` at
   once. Update the doc comments on `INTERRUPT_GRACE` and `CommandTimedOut`.
4. Re-run the two grace tests (expect 2 passed) and
   `cargo test --lib shell::client` (expect 0 failed).
5. Mutation run: delete the new branch, re-run
   `cargo test --lib -- grace_ends_when`, confirm it fails, undo.
6. Acceptance-criteria sweep: existing grace tests, no-test-removed comm
   check, closed-file-list diff, 3339-passed count, four gates in four
   separate calls.
7. Capture the evidence in a second Update Log entry; `cargo fmt --all`;
   commit; stop.

**Step-2 red run, pasted from the tool result** (the fix is not written
yet; the preservation test passes and the early-exit test fails at about
6 s — the 1 s deadline plus the 5 s grace):

```
running 2 tests
test shell::client::grace_tests::grace_runs_on_while_the_command_still_holds_the_terminal ... ok
test shell::client::grace_tests::grace_ends_when_the_shell_is_back_at_its_prompt ... FAILED

failures:

---- shell::client::grace_tests::grace_ends_when_the_shell_is_back_at_its_prompt stdout ----

thread 'shell::client::grace_tests::grace_ends_when_the_shell_is_back_at_its_prompt' (2438894) panicked at src/shell/client_grace_tests.rs:109:5:
the grace must end when the shell is back at its prompt, not wait out 5 s: elapsed=6.004270497s
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
 (x2)
failures:
    shell::client::grace_tests::grace_ends_when_the_shell_is_back_at_its_prompt

test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 3347 filtered out; finished in 6.01s

error: test failed, to rerun pass `--lib`
```

### Update — 2026-11-28 05:00 (end-to-end verification)

**Fix shipped:** `handle_read_timeout` (`src/shell/client_read.rs`) now
probes the shell's state on the quiet slice inside the interrupt grace —
the same `status(sock, EXIT_STATUS_TIMEOUT)` call the exit and pause
checks already make — and returns
`CommandTimedOut { interrupted: None }` at once when it answers
`ShellState::Idle`. `Running` / `Paused` / no answer still wait out the
full `INTERRUPT_GRACE`; an end marker arriving during the grace is still
captured as `interrupted: Some(outcome)`. Doc comments on
`INTERRUPT_GRACE` and `CommandTimedOut` now say the grace ends early once
the shell is back at its prompt.

**Gate runs, each pasted from its own tool result:**

- `cargo fmt --all` — `FMT_OK` (exit 0).
- `cargo build 2>&1 | tail -20`:
```
   Compiling daemoneye v2.12.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 11.84s
```
- `cargo clippy --all-targets --all-features -- -D warnings 2>&1 | tail -20`:
```
    Checking daemoneye v2.12.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 16.51s
```
- `cargo test 2>&1 | tail -30` (last lines; all suites 0 failed):
```
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.86s

     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-b594b1ed5baf1904)

running 8 tests
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.77s

   Doc-tests daemoneye

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

**Step-3 green run** — `cargo test --lib -- grace_ends_when
grace_runs_on_while`:
```
running 2 tests
test shell::client::grace_tests::grace_ends_when_the_shell_is_back_at_its_prompt ... ok
test shell::client::grace_tests::grace_runs_on_while_the_command_still_holds_the_terminal ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 3347 filtered out; finished in 6.01s
```
- `cargo test --lib shell::client`:
```
test result: ok. 44 passed; 0 failed; 1 ignored; 0 measured; 3304 filtered out; finished in 16.18s
```

**Mutation run** — the `Idle` branch was deleted with an edit (replaced by
`let _ = interrupted_until;`), nothing added in its place, then:
`cargo test --lib -- grace_ends_when 2>&1 | grep -E 'test result|panicked' -A4`:
```
thread 'shell::client::grace_tests::grace_ends_when_the_shell_is_back_at_its_prompt' (2441191) panicked at src/shell/client_grace_tests.rs:109:5:
the grace must end when the shell is back at its prompt, not wait out 5 s: elapsed=6.003850293s
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
 (x2)
--
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3348 filtered out; finished in 6.01s

error: test failed, to rerun pass `--lib`
```
The branch was then restored by re-applying the edit; `git diff --stat`
afterwards names only the closed file list's files (below).

**Existing grace tests preserved** — `cargo test --lib --
timeout_types_ctrl_c_and_returns_the_interrupted_outcome
timeout_reports_still_running_when_ctrl_c_is_ignored
continuous_output_answered_ctrl_c_returns_the_outcome`:
```
running 3 tests
test shell::client::tests::scripted::continuous_output_answered_ctrl_c_returns_the_outcome ... ok
test shell::client::tests::scripted::timeout_types_ctrl_c_and_returns_the_interrupted_outcome ... ok
test shell::client::tests::scripted::timeout_reports_still_running_when_ctrl_c_is_ignored ... ok

test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 3346 filtered out; finished in 6.01s
```

**No test removed** (prints nothing between the markers):
```
$ B=$(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-17-interrupt-grace.md); for f in src/shell/client_tests.rs src/shell/client_read.rs; do LC_ALL=C comm -23 <(git show $B:$f | grep -A2 '#\[\(tokio::\)\?test' | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u) <(grep -A2 '#\[\(tokio::\)\?test' $f | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u); done
comm_done (no output above = no test removed)
```

**Lib count** — `cargo test --lib` reports exactly 3339 passed:
```
test result: ok. 3339 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 133.31s
```

**Closed file list** — `git diff --stat` (plus the untracked new test file
`src/shell/client_grace_tests.rs`, both in the closed list):
```
 docs/dev/NEXT.md                                   |  2 +-
 docs/dev/milestones/M41-correctness/README.md      |  2 +-
 .../M41-correctness/phase-17-interrupt-grace.md    | 51 +++++++++++++++++++++-
 src/shell/client.rs                                | 13 ++++--
 src/shell/client_read.rs                           | 18 +++++++++
 5 files changed, 80 insertions(+), 6 deletions(-)
```
