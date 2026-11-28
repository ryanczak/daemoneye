# Phase 12 — shell-leaks

**Milestone:** M41 — Correctness & reliability
**Status:** review
**Drafted:** 2026-11-27
**Depends on:** 11
**Estimated diff:** ~150 lines
**Tags:** language=rust, kind=bugfix, size=s

## Goal

Close audit row **C20**: a shell the daemon spawns for a command is left
in the registry when the command cannot start on it.

1. **`shell: "new"` keeps a record whose host never came up.**
   - `resolve_target_shell`, in `src/daemon/executor/shell_exec.rs`,
     handles `ShellTarget::New` with `spawn_for_on_host` followed by
     `await_ready`. When `await_ready` fails, its `?` returns the error.
   - The record is left in the registry, so it is listed and counted
     against `[shells] max_per_owner` as a live shell.
   - The two other spawn-then-ready paths roll the record back already:
     `spawn_dedicated_for` (`src/shell/session.rs`) and
     `start_background_in_sandbox_with` (`src/daemon/executor/bg_shell.rs`).
     `shell_for_owner`'s create step does too.
2. **A background start whose command cannot be sent keeps its
   dedicated shell.**
   - `finish_start` (`bg_shell.rs`) is the tail shared by the plain and
     the sandboxed `wait: false` starts. It runs on a dedicated shell
     that is already ready.
   - When `spawn_command` fails, its `?` returns the error. No completion
     watcher is ever started, so nothing will close that shell. Its host
     stays up, its record stays `dedicated`, and on the sandboxed path a
     live record keeps the chat sandbox from being reaped.

## Required behaviour

1. **`ShellTarget::New`, readiness failure:**
   - the record the spawn created is removed before the error is
     returned;
   - the error says the shell never became ready, the same way the other
     rollbacks do.
2. **`finish_start`, `spawn_command` failure:**
   - a best-effort close is sent to the shell's host
     (`crate::shell::close_or_term`; its own failure is ignored);
   - the record is removed;
   - the `spawn_command` error is returned with context naming the
     shell.
3. **`resolve_target_shell` takes the readiness timeout as a
   parameter.** The production caller passes `SHELL_READY_TIMEOUT`, so a
   test can use a short one.
4. **Unchanged:**
   - `ShellTarget::Reuse` and `ShellTarget::Existing`;
   - the three existing rollbacks;
   - every success path.

## Statement of work

**Closed file list:**
- `src/daemon/executor/shell_exec.rs`;
- `src/daemon/executor/shell_exec_tests.rs`, the `#[path]` test module
  of `shell_exec.rs`;
- `src/daemon/executor/bg_shell.rs`, whose tests are inline;
- this doc.

**Facts you need:**
- **A host that never becomes ready.** Use a spawn closure that returns
  `Ok(())` without binding a socket.
  `session_spawn_dedicated_for_removes_the_record_when_readiness_never_arrives`
  in `src/shell/session_tests.rs` does exactly this. Copy its shape: a
  `crate::test_home()`, taken once, and a 50 ms timeout.
- **A host that is ready but cannot take a command.** `spawn_command`
  fails only when its connect fails. Build it like this:
  - In the spawn closure, create the parent directory of
    `crate::shell::socket_path(id.as_str())` and bind a
    `tokio::net::UnixListener` there.
  - Spawn a task that accepts **one** connection, reads one line, and
    writes one JSON line of `ShellResponse::Status { .. }`. The test in
    `src/shell/proto.rs` builds the full set of fields. Then the task
    drops the listener and removes the socket file.
  - `await_ready` then succeeds, and the `spawn_command` that follows
    cannot connect.
- **bg_shell's tests drive `start_background_with`** with an injected
  spawn closure; see `bg_start_refuses_an_interactive_command`. A
  `ShellRegistry::default()` is a private registry, so assert on it
  directly.
- **Do not hold `with_shells` across an `.await`.** It is a
  `std::sync::Mutex`.

**Edit order:**
1. **Your first tool call is an edit** that adds the two red tests below.
   - `new_shell_target_removes_the_record_when_readiness_never_arrives`
     goes in `shell_exec_tests.rs`. For now it calls
     `resolve_target_shell` with today's arguments. It will wait the
     whole `SHELL_READY_TIMEOUT` (15 s), which is acceptable for the one
     red run.
   - `bg_start_removes_the_dedicated_shell_when_the_command_cannot_be_sent`
     goes in `bg_shell.rs`.
2. **Run them once, together:**
   `cargo test --lib -- new_shell_target_removes_the_record bg_start_removes_the_dedicated_shell`
   - It must report **2 failed**. Paste that run's failure list and its
     `test result:` line verbatim, **into the breakdown entry, in the
     same edit**.
3. **The fix.** Add the timeout parameter and switch the test to 50 ms.
   Run the step-2 command again: **2 passed**.

**Budget:** you have **1200 turns**; use them efficiently.

## Tests

| Test | File | Asserts | Today |
|---|---|---|---|
| `new_shell_target_removes_the_record_when_readiness_never_arrives` | `shell_exec_tests.rs` | `ShellTarget::New` with a host that never binds: `Err` that names the readiness failure, and the registry holds no record | red: the record stays |
| `bg_start_removes_the_dedicated_shell_when_the_command_cannot_be_sent` | `bg_shell.rs` | a ready-then-gone host: `start_background_with` returns `Err`, and the registry holds no record | red: the dedicated record stays |

## Acceptance criteria

- [ ] **Both tests pass, and the one red run is pasted.** The step-2 run
      is pasted **as output** copied from its tool result. It reports
      `2 failed` and comes before the first production edit. **Paste
      only runs you made**: a run described but not in the session log
      is treated as fabricated.
- [ ] **One mutation run, pasted as output.** Using an edit, delete the
      record removal from the `finish_start` failure path. Run
      `cargo test --lib bg_start_removes_the_dedicated_shell` once; it
      must fail. Undo the mutation with an edit, then run
      `git diff --stat`.
- [ ] **No test was removed.** This prints nothing:
      `for f in src/daemon/executor/shell_exec_tests.rs src/daemon/executor/bg_shell.rs; do LC_ALL=C comm -23 <(git show $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-12-shell-leaks.md):$f | grep -A2 '#\[\(tokio::\)\?test' | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u) <(grep -A2 '#\[\(tokio::\)\?test' $f | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u); done`
- [ ] **Counts:** the lib suite reports exactly **3300 passed**
      (3298 + 2).
- [ ] **Closed file list:**
      `git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-12-shell-leaks.md)`
      names only the files listed above, plus the milestone README and
      `docs/dev/NEXT.md` status mirrors.
- [ ] **All four gates pass,** each run once, in four separate tool calls.

## Spec

1. **Break down.** Write the two tests and run them red (edit-order
   steps 1 and 2). Then write a numbered task list and the pasted red run
   into one Update Log entry, in one edit. Done when that entry is
   written.
2. **Implement.** Done when the step-3 command reports 2 passed.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls. Paste into a new Update Log entry:
   - each `test result:` line;
   - the mutation run, **as output copied from its tool result**;
   - the comm output.

   Done when the entry is written and the tree is committed.

## Authorizations

- The edits in the closed file list, including the new parameter on
  `resolve_target_shell`.

## Out of scope

- A host that becomes ready **after** its rollback. That is the existing
  behaviour of every rollback.
- The chat sandbox reaper (C19), which is phase 12b.
- Changing `spawn_command` or `close_or_term`.

## Update Log

<!-- entries below this line -->

### Update — 2026-11-28 05:20 (started)

Beginning phase 12 (shell-leaks). Plan:

1. Write the two red tests
   (`new_shell_target_removes_the_record_when_readiness_never_arrives` in
   `shell_exec_tests.rs`, `bg_start_removes_the_dedicated_shell_when_the_command_cannot_be_sent`
   in `bg_shell.rs`), run them together, confirm **2 failed**.
2. Fix: `resolve_target_shell` takes the readiness timeout as a parameter
   (production caller passes `SHELL_READY_TIMEOUT`); its `ShellTarget::New`
   branch removes the record before returning the readiness error; the
   bg fix adds the `finish_start` `spawn_command`-failure rollback (close
   best-effort, record removed, error returned with the shell named).
3. Re-run the step-2 command: **2 passed**. Then the acceptance-criteria
   commands and the four gates, one Update Log entry each where the spec
   says so.

### Update — 2026-11-28 05:22 (breakdown)

Numbered task list:

1. **Write the two red tests and run them together** — done (below).
   `new_shell_target_removes_the_record_when_readiness_never_arrives`
   lives in `shell_exec_tests.rs` and calls `resolve_target_shell` with
   today's arguments (so it waited the full 15 s `SHELL_READY_TIMEOUT`
   for this one red run, as the edit order allows);
   `bg_start_removes_the_dedicated_shell_when_the_command_cannot_be_sent`
   lives in `bg_shell.rs` and drives `start_background_with` with an
   injected spawn closure that serves exactly one `Status` round-trip
   then drops the listener and removes the socket, so `await_ready`
   succeeds and the following `spawn_command` connect fails.
2. **The fix** — `resolve_target_shell` gains a `ready_timeout: Duration`
   parameter (the production caller in `run_in_shell_core` passes
   `SHELL_READY_TIMEOUT`), its `ShellTarget::New` branch removes the
   spawned record and returns the readiness error with the
   "never became ready" context the other rollbacks use, and the test
   switches to a 50 ms timeout. The bg fix: on `spawn_command` failure
   in `finish_start`, best-effort `close_or_term` to the shell's host
   (failure ignored), remove the record, and return the error with
   context naming the shell.
3. **Re-run the step-2 command** — must report 2 passed.
4. **Acceptance criteria** — the mutation run on the `finish_start`
   failure path, the no-test-removed `comm` check, the count check
   (exactly 3300 lib tests), the closed-file-list diff check.
5. **Capture the evidence** — the four gates, four separate tool calls,
   pasted into a new Update Log entry; commit.

The red run, verbatim (`cargo test --lib -- new_shell_target_removes_the_record bg_start_removes_the_dedicated_shell`, before any production edit):

```text
running 2 tests
test daemon::executor::bg_shell::tests::bg_start_removes_the_dedicated_shell_when_the_command_cannot_be_sent ... FAILED
test daemon::executor::shell_exec::tests::new_shell_target_removes_the_record_when_readiness_never_arrives ... FAILED

failures:

---- daemon::executor::bg_shell::tests::bg_start_removes_the_dedicated_shell_when_the_command_cannot_be_sent stdout ----

thread 'daemon::executor::bg_shell::tests::bg_start_removes_the_dedicated_shell_when_the_command_cannot_be_sent' (1920868) panicked at src/daemon/executor/bg_shell.rs:928:9:
the dedicated shell's record must be removed when the command cannot be sent, not left as a live shell holding the cap and, on the sandboxed path, pinning the sandbox
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

---- daemon::executor::shell_exec::tests::new_shell_target_removes_the_record_when_readiness_never_arrives stdout ----

thread 'daemon::executor::shell_exec::tests::new_shell_target_removes_the_record_when_readiness_never_arrives' (1920869) panicked at src/daemon/executor/shell_exec_tests.rs:1533:5:
the error must say the shell never became ready, the way the other rollbacks word it: shell host at /tmp/.tmpvXgKP1/.daemoneye/var/run/shells/s0.sock did not become ready before Instant { tv_sec: 988499, tv_nsec: 396092841 }
 (x2)
failures:
    daemon::executor::bg_shell::tests::bg_start_removes_the_dedicated_shell_when_the_command_cannot_be_sent
    daemon::executor::shell_exec::tests::new_shell_target_removes_the_record_when_readiness_never_arrives

test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 3308 filtered out; finished in 15.02s
```

Both tests failed for the intended reasons: the shell_exec test got
today's readiness error with no rollback (record stayed — the registry
assert would also have fired had the wording matched), and the bg test
left the dedicated record in the registry.

### Update — 2026-11-28 05:40 (end-to-end verification)

Mutation run — with an edit, the record removal was deleted from the
`finish_start` failure path (`src/daemon/executor/bg_shell.rs`), and the
targeted test was run once. Verbatim output of
`cargo test --lib bg_start_removes_the_dedicated_shell`:

```text
the dedicated shell's record must be removed when the command cannot be sent, not left as a live shell holding the cap and, on the sandboxed path, pinning the sandbox
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
 (x2)
failures:
    daemon::executor::bg_shell::tests::bg_start_removes_the_dedicated_shell_when_the_command_cannot_be_sent

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3309 filtered out; finished in 0.00s
```

The mutation was then undone with an edit (the removal is back), and
`git diff --stat` confirms only the closed file list plus the milestone
README and this doc changed:

```text
 docs/dev/milestones/M41-correctness/README.md      |  2 +-
 .../M41-correctness/phase-12-shell-leaks.md        | 81 ++++++++++++++++++-
 src/daemon/executor/bg_shell.rs                    | 94 +++++++++++++++++++++-
 src/daemon/executor/shell_exec.rs                  | 37 +++++++--
 src/daemon/executor/shell_exec_tests.rs            | 36 +++++++++
 5 files changed, 242 insertions(+), 8 deletions(-)
```

No test was removed — the `comm` check prints nothing:

```text
$ for f in src/daemon/executor/shell_exec_tests.rs src/daemon/executor/bg_shell.rs; do LC_ALL=C comm -23 <(git show 7c1171fb:$f | grep -A2 '#\[\(tokio::\)\?test' | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u) <(grep -A2 '#\[\(tokio::\)\?test' $f | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u); done; echo comm_done
comm_done
```

Step-3 re-run of the red pair, now green (`cargo test --lib -- new_shell_target_removes_the_record bg_start_removes_the_dedicated_shell`):

```text
running 2 tests
test daemon::executor::bg_shell::tests::bg_start_removes_the_dedicated_shell_when_the_command_cannot_be_sent ... ok
test daemon::executor::shell_exec::tests::new_shell_target_removes_the_record_when_readiness_never_arrives ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 3308 filtered out; finished in 0.07s
```

Count check — the lib suite reports exactly 3300 passed (3298 + 2):

```text
test result: ok. 3300 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 151.37s
```

The four gates, each run once in its own tool call, after `cargo fmt --all`:

- `cargo fmt --all` → exit 0 (no output).
- `cargo build` → `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 12.56s` (no warnings).
- `cargo clippy --all-targets --all-features -- -D warnings` → `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 16.13s` (no warnings).
- `cargo test` → all ten `test result:` lines green; the lib suite is
  `test result: ok. 3300 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 150.82s`, and the remaining targets total 117 passed, 0 failed.

### Update — 2026-11-28 05:41 (complete, server-authored)

**Summary:** Closed audit row C20. `resolve_target_shell` now takes the readiness timeout as a parameter (the production caller passes `SHELL_READY_TIMEOUT`), and its `ShellTarget::New` branch removes the spawned record and returns the readiness error with the same "shell … never became ready … within {timeout}" context the other three rollbacks use. `finish_start`'s `spawn_command` failure path now sends a best-effort `close_or_term` to the shell's host (failure ignored), removes the record, and returns the error with context naming the shell and socket. Both spec tests were written red first, pasted (`2 failed`), then fixed and re-run green (`2 passed`); one mutation run (record-removal deleted from the failure path) failed the bg test as required and was reverted; the lib suite reports exactly 3300 passed; all four gates pass clean; the closed-file-list diff and the no-test-removed `comm` check are in the phase doc's end-to-end verification entry. Committed as `726ffb19`, working tree clean.

**Notes for review:** No deviations from the spec. Two incidental fixes on the way: the new error context needed `use anyhow::Context as _` in `shell_exec.rs` (it had no other `with_context` user), and the bg test's in-process host follows the file's existing `InstanceLock::acquire(&lock_path(...))` signature rather than the spec sketch's `socket_path(id.as_str())` path-argument form. Status left `in-progress` per the contract; the completion flip and `(complete)` entry are yours.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s


TEST
ng_injects_on_next_run ... ok
test event_log_entry_format ... ok
test g4_briefing_read_and_clear ... ok
test g6_agent_config_roundtrip ... ok
test g6_agent_namespace_field_persisted ... ok
test presence_attach_sends_alert_state_when_alerts_are_active ... ok
test window_switch_does_not_corrupt_chat ... ignored
test presence_attach_sends_ok_before_alert_state ... ok
test session_index_persistence ... ok
test session_jsonl_round_trip ... ok
test g5_mailbox_write_and_read ... ok
test webhook_alert_at_threshold_is_injected ... ok
test webhook_alert_below_threshold_discarded ... ok
test webhook_alert_below_threshold_is_not_injected ... ok
test webhook_alert_below_threshold_is_recorded_active ... ok
test webhook_alert_error_severity_passes_warning_gate ... ok
test webhook_alert_no_severity_is_below_threshold ... ok
test webhook_alert_publishes_one_notice ... ok
test webhook_alert_to_event_log ... ok
test webhook_alert_unknown_severity_publishes_debug ... ok
test webhook_alert_unrankable_severity_is_below_threshold ... ok
test webhook_alert_without_sinks_reaches_no_history ... ok

test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.24s


running 14 tests
test webhook_ghost_e2e_http ... ignored
test held_port_cannot_be_rebound ... ok
test webhook_ports_differ_between_environments ... ok
test stub_returns_canned_response_via_make_client ... ok
test webhook_ghost_records_its_ssh_target_resolution ... ok
test config_contains_webhook_and_stub_url ... ok
test daemon_installs_no_tmux_hooks ... ok
test an_empty_session_starts_no_tmux_server ... ok
test daemon_boots_in_throwaway_root ... ok
test webhook_ghost_e2e_deterministic ... ok
test daemon_webhook_returns_200 ... ok
test default_server_unchanged ... ok
test notices_follow_streams_a_webhook_alert ... ok
test daemon_start_replays_active_alerts ... ok

test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.38s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_ignores_plain_comment_lines ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.85s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test gate_catches_a_multi_line_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.74s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.17s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-f34254dcb21e1c54)
kill: (1945185): No such process
kill: (-1946004): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-18632a18c48b6476)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-7023510f6c414ae4)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-3a7d1850da7c457f)
     Running tests/hygiene.rs (target/debug/deps/hygiene-d00332980a1d6212)
     Running tests/integration.rs (target/debug/deps/integration-114787e2edef5d8c)
     Running tests/isolation.rs (target/debug/deps/isolation-2bb0078e3761e48e)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-179868563267a086)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-b594b1ed5baf1904)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M41-correctness/README.md` — +1 -1
- `docs/dev/milestones/M41-correctness/phase-12-shell-leaks.md` — +141 -1
- `src/daemon/executor/bg_shell.rs` — +93 -1
- `src/daemon/executor/shell_exec.rs` — +32 -5
- `src/daemon/executor/shell_exec_tests.rs` — +36 -0

**Commit:** 726ffb19ba56e9d7680ae3a5673c1ef01bfecaed

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).
