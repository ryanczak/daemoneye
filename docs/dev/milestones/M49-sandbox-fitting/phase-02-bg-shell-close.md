# Phase 02 — bg-shell-close: a host background shell closes, and a closed shell frees its slot (#27)

**Milestone:** M49 — Sandbox fitting
**Status:** in-progress
**Drafted:** 2026-12-13
**Depends on:** phase 01
**Estimated diff:** about +150 / −10 lines (mostly tests)
**Tags:** language=rust, kind=bugfix, size=s

## Status history

- 2026-12-13 — drafted (todo).

## Goal

This phase fixes issue #27, which has two halves.

**First half: a host shell is never closed.** A chat's `run_terminal_command` with `wait: false` opens a dedicated PTY shell. A host run never closes that shell; only a sandboxed run does. In `src/daemon/executor/dispatch_background.rs`:
- the `if sandboxed` branch spawns `bg_shell::await_notify_and_close`;
- the host branch spawns `bg_shell::await_and_notify`, which never closes the shell.

**Second half: a closed shell still holds a slot.** `check_owner_cap` (`src/shell/registry.rs`) counts every record with the owner's key, including records that `close_shell` already stamped exited. An exited record leaves the registry only when `reap_exited` runs in the hourly sweep. Until then, closing a shell frees no slot.

**The effect.** With the default `[shells] max_per_owner = 5`, a chat that chains background steps (auto-turns) is refused after a few runs: `owner 'chat:…' already holds 5 shells (cap 5)`.

## Architecture references

- CLAUDE.md § Request/Response lifecycle, step 4, and § Sandbox (the chat `wait: false` bullet).
- `src/daemon/executor/bg_shell.rs`:
  - `await_and_notify`, `await_notify_and_close` and `completion_message`;
  - the analogue test `bg_notify_and_close_closes_after_the_message_lands`, which injects the close step and records when it ran.
- `src/daemon/executor/knowledge/shell_life.rs`: `close_shell_with`, and `closed_by_observed_end`, which stamps `exited_unix` on a close it saw finish.
- `src/shell/registry.rs`: `check_owner_cap`, `spawn_for`, `reap_exited`. Their tests are in `src/shell/registry_tests.rs`.

## Required behaviour

1. **A host background run closes its shell once its outcome is known.**
   - When the run completed, or was interrupted at its timeout and exited, the dedicated shell is closed through the same close step the sandboxed branch uses (`close_shell_with`, owner = the chat).
   - The close runs **after** the `[Background Task Completed]` notice is published, as in the sandboxed branch.
2. **A host run that did not complete keeps its shell.** Its completion message says "The command may still be running in shell …", and that must stay true, so nothing closes the shell. Examples: the reader ended with no outcome, or the timeout's Ctrl-C did not end the command.
3. **An exited record does not count against the cap.** `check_owner_cap` counts only the owner's records whose `exited_unix` is `None`.
   - The record itself stays in the registry until the reaper removes it, so `read_shell` on the id keeps working.
   - Reservations and live records count as today.
4. **The sandboxed branch is unchanged.**
5. **The docs say it.**
   - `assets/prompts/sre.toml`, in the `wait=false` bullets: the dedicated shell closes after the completion message lands, and `read_shell` on its id still reads its record for a while after.
   - CLAUDE.md, lifecycle step 4: the same fact, in one clause.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any other file.
- `src/daemon/executor/dispatch_background.rs`, `src/daemon/executor/bg_shell.rs` (and its `mod tests`).
- `src/shell/registry.rs`, `src/shell/registry_tests.rs`.
- `assets/prompts/sre.toml`, `CLAUDE.md`: the clauses above only.
- This phase doc, and its row in the milestone README.

**Edit order. Your first file edit is step 1, by turn 10.**
1. Write `check_owner_cap_ignores_exited_records` in `registry_tests.rs` and run it. It must fail; paste its `test result:` line.
2. Make it pass in `check_owner_cap`.
3. The two `bg_shell` tests, then the close in the host branch.
4. The docs.

**Gotchas.**
- **Test the keep-the-shell case without closing the shell yourself.** Do not cause the failed outcome by closing the shell (`close_shell_in_process`): that makes "the shell is still open" unobservable. Instead, assert that the injected close step was **never called**, the way the analogue test records its calls.
- **Each test owns its own state.** Use `crate::test_home()` once per test; it is not re-entrant. Do not share statics between tests.
- **A test that hangs is a bug, not a slow test.** If one runs past 60 s, find what it waits on (an outcome that never lands, a lock held across an await). Do not raise timeouts.
- **The `clippy --fix` hook** deletes imports only tests use, so put test-only imports inside the test module.
- No new `#[allow]`, and no `unwrap`/`expect` outside tests. Do not use `sed -i`.

## Acceptance criteria

1. **The new tests exist.** `cargo test` passes, and this loop prints nothing:
   `for t in check_owner_cap_ignores_exited_records spawn_for_takes_the_slot_a_closed_shell_freed bg_host_run_closes_its_shell_after_the_message_lands bg_host_run_that_did_not_complete_keeps_its_shell; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - `check_owner_cap_ignores_exited_records`: an owner at the cap with one exited record may take one more shell. The same owner with every record live is refused (`OwnerCapExceeded`).
   - `spawn_for_takes_the_slot_a_closed_shell_freed`: the same through `spawn_for` with a stub spawn.
2. **The host branch closes.** `grep -c 'bg_shell::await_and_notify(' src/daemon/executor/dispatch_background.rs` prints `0`.
3. **The docs.**
   - `grep -c 'dedicated shell closes' assets/prompts/sre.toml` prints at least `1`.
   - `grep '^4\. An approved' CLAUDE.md | grep -c closes` prints `1`.
4. **Mutation check.** Remove the `exited_unix` filter from `check_owner_cap`. `check_owner_cap_ignores_exited_records` fails. Restore it. Paste both `test result:` lines as your tool output printed them.
5. **Preservation.**
   - `bg_notify_and_close_closes_after_the_message_lands` passes, unchanged.
   - `cargo test --test hygiene --test layering --test doc_truth` passes.
   - `git diff --stat 96f00e51 -- Cargo.toml Cargo.lock` prints nothing.
6. **Evidence.** Paste into the Update Log:
   - the line from edit step 1;
   - the lines from criterion 4;
   - the green lines for criteria 1 and 5.

## Test plan

- Four unit tests, as named above.
- **At review (the architect):** confirm in the diff that the host branch's close step is handed the chat owner, and that the record is not removed on close.

## Authorizations

- The close in the host branch, the cap filter, the tests, and the two doc clauses.

## Out of scope

- Ghost `wait: false` runs (`ghost_exec::run_background`).
- Reusing a dedicated shell across runs.
- The reaper's interval and `[shells] exited_retention`.
- Sandboxed-branch behaviour.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–5, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance criteria 1–5 hold.
4. **Evidence** — criterion 6: paste the outputs into the Update Log, then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-13 23:10 (started)

Work on phase 02 has begun: status flipped to `in-progress`, README row updated.

**Task breakdown:**
1. `check_owner_cap_ignores_exited_records` in `registry_tests.rs` (fails first), then the `exited_unix` filter in `check_owner_cap`.
2. `spawn_for_takes_the_slot_a_closed_shell_freed` through `spawn_for` with a stub spawn.
3. `bg_host_run_closes_its_shell_after_the_message_lands` and `bg_host_run_that_did_not_complete_keeps_its_shell` in `bg_shell`'s tests, then the host-branch close in `dispatch_background.rs` (close step handed the chat owner, after the notice, only when the outcome is known).
4. Doc clauses: `assets/prompts/sre.toml` (wait=false bullets) and CLAUDE.md lifecycle step 4.
5. Gates, mutation check, evidence.

### Update — 2026-12-13 (escalation)

**Chosen lever:** resume
**Rationale:** Run 1 (146 turns) finished the registry half, which the architect ran green: the `check_owner_cap` filter and both registry tests. It then stalled on reads (NoProgressStall at 100) before its first `bg_shell` edit. The remaining work is small and the spec was right, so the resume carries the missing design facts rather than re-dispatching.

### Update — 2026-12-13 (evidence)

Criterion 1, edit step 1 loop (prints nothing = all four tests exist):

```
$ for t in check_owner_cap_ignores_exited_records spawn_for_takes_the_slot_a_closed_shell_freed bg_host_run_closes_its_shell_after_the_message_lands bg_host_run_that_did_not_complete_keeps_its_shell; do grep -rqE "fn $t\b" src || echo "missing: $t"; done
(no output)
```

Criterion 2 and 3 greps:

```
$ grep -c 'bg_shell::await_and_notify(' src/daemon/executor/dispatch_background.rs
0
$ grep -c 'dedicated shell closes' assets/prompts/sre.toml
1
$ grep '^4\. An approved' CLAUDE.md | grep -c closes
1
```

Criterion 4, mutation check — `exited_unix` filter removed from `check_owner_cap`:

```
test shell::registry::tests::check_owner_cap_ignores_exited_records ... FAILED

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4367 filtered out; finished in 0.00s
```

Filter restored:

```
test shell::registry::tests::check_owner_cap_ignores_exited_records ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4367 filtered out; finished in 0.00s
```

Criterion 1 and 5, green lines:

```
$ cargo test --lib bg_host_run
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 4366 filtered out; finished in 0.07s

$ cargo test --lib spawn_for_takes_the_slot_a_closed_shell_freed
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4367 filtered out; finished in 0.01s

$ cargo test --lib bg_shell::tests   (includes bg_notify_and_close_closes_after_the_message_lands, unchanged)
test result: ok. 23 passed; 0 failed; 0 ignored; 0 measured; 4345 filtered out; finished in 2.99s

$ cargo test --test hygiene --test layering --test doc_truth
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.18s

$ cargo test  (full)
test result: ok. 4358 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 167.86s

$ git diff --stat 96f00e51 -- Cargo.toml Cargo.lock
(no output)
```
