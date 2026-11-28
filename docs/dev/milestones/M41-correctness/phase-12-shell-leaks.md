# Phase 12 — shell-leaks

**Milestone:** M41 — Correctness & reliability
**Status:** todo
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
