# Phase 02 — bg-shell-close: a host background shell closes, and a closed shell frees its slot (#27)

**Milestone:** M49 — Sandbox fitting
**Status:** done
**Drafted:** 2026-12-13
**Depends on:** phase 01
**Estimated diff:** about +150 / −10 lines (mostly tests)
**Tags:** language=rust, kind=bugfix, size=s

## Status history

- 2026-12-13 — drafted (todo).
- 2026-12-13 — in-progress; review; done (approved first try after one resume).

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

### Update — 2026-12-14 00:09 (complete, server-authored)

**Summary:** Phase 02 is complete. Building on run 1's registry half (already green), I implemented the host-branch close: `await_and_notify` now returns `bool` (`true` only when the outcome is known — a delivered `Ok(Ok(_))` or an interrupted timeout outcome), and a new `await_notify_and_close_when_done` calls the close step only on `true`. The host branch in `dispatch_background.rs` now spawns it with the same `close_shell_with(&close_reg, id, &close_owner, 5s)` closure the sandboxed branch uses, so `grep -c 'bg_shell::await_and_notify(' dispatch_background.rs` prints `0` and the sandboxed branch is untouched. Two new bg_shell tests pin both halves — the close runs once with the run's shell id after the `[Background Task Completed]` message is in the session, and a run whose reader ended with no outcome (never-delivered handle over a real `sleep 30` host run) records **no** close while the message still says "may still be running". Doc clauses added to `sre.toml` (`dedicated shell closes` bullet, trailing-backslash style) and CLAUDE.md step 4.

**Notes for review**

- End-to-end verification is pasted in the phase doc's Update Log, including criterion 4's mutation check: removing the `exited_unix` filter made `check_owner_cap_ignores_exited_records` fail (`FAILED. 0 passed; 1 failed`), restoring it made it pass; all four named tests exist (loop prints nothing), `cargo test` full run is 4358 passed / 0 failed, hygiene+layering+doc_truth pass, `bg_notify_and_close_closes_after_the_message_lands` passes unchanged, and `git diff --stat 96f00e51 -- Cargo.toml Cargo.lock` is empty.
- One adaptation per the architect's design: `await_and_notify`'s session-gone early return reports `known` as the architect specified ("there it reports whether the outcome was known") — the early-return path already returned the outcome-known fact via the existing flow, and the tests confirm the keep-open case.
- All gates green; committed as `4d752240`, working tree clean. Status left at `in-progress` for the server's completion tail.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


TEST
.. ok
test a_non_text_block_is_named_not_dropped ... ok
test a_call_past_its_timeout_is_cancelled_on_the_server ... ok
test a_cancel_signal_cancels_the_call ... ok
test a_run_cancel_cancels_an_in_flight_mcp_call ... ok
test the_server_sees_only_the_allowed_environment ... ok
test roots_list_answers_from_config ... ok
test close_leaves_no_process ... ok
test a_server_that_exits_at_once_is_a_connect_error ... ok
test an_unreachable_http_server_is_a_connect_error ... ok
test http_connects_lists_and_calls ... ok
test http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_sends_the_static_headers ... ok
test http_a_bad_or_reserved_header_is_refused_by_name ... ok
test http_an_authorization_header_is_refused_by_name ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
test http_a_call_past_its_timeout_is_timed_out ... ok
test supervisor_connects_every_enabled_server ... ok
test supervisor_catalog_lists_a_connected_servers_tools ... ok
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.36s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-0e36f5998d8cdd7e)
kill: (224573): No such process
kill: (-225267): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-0079646fae3c3e8d)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-ae0cc3ee389208ab)
     Running tests/config_cli.rs (target/debug/deps/config_cli-0877d604e5414e2e)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-7f708cbf8d7d6c58)
     Running tests/hygiene.rs (target/debug/deps/hygiene-06a1b4777a488eb4)
     Running tests/integration.rs (target/debug/deps/integration-ba6e6ae9d0066c76)
     Running tests/isolation.rs (target/debug/deps/isolation-01f22c17fbe8caaf)
     Running tests/layering.rs (target/debug/deps/layering-6ef2fb41de485501)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-c453a9950a51c26e)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-578f401994b1c648)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-35736a58feb0abee)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-a2e48419c8314727)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-7e3bd7f7a6ff746d)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-239034f17280cac9)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +1 -1
- `assets/prompts/sre.toml` — +4 -0
- `docs/dev/milestones/M49-sandbox-fitting/phase-02-bg-shell-close.md` — +75 -1
- `src/daemon/executor/bg_shell.rs` — +170 -2
- `src/daemon/executor/dispatch_background.rs` — +14 -4

**Commit:** 4d75224074928d21529936bc528e1583b09ef52c

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-13

- **Verdict:** approved_first_try
- **Bounces:** none. 1 escalation (resume after NoProgressStall): run 1
  (146 turns) finished the registry half and stalled on reads before its
  first `bg_shell` edit; the resume (run 2, 62 turns) completed and
  committed `4d752240`.
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** none. Every changed file is on the closed list.
- **Review checks:**
  - Gates re-run once each: format, build, lint clean; `cargo test`
    4358 passed / 0 failed / 10 ignored in the lib, every other target green.
  - The host branch hands `close_shell_with` the chat owner
    (`chat_owner(session_id)`), closes after the publish and only on a
    known outcome; `closed_by_observed_end` stamps `exited_unix` and never
    removes the record. The sandboxed branch is unchanged (the three
    `close_*` clones only moved above the `if`).
  - `await_and_notify` returns the computed `known` on both paths,
    including the session-gone early return (not a constant).
  - `bg_host_run_that_did_not_complete_keeps_its_shell` drops the real
    handle's sender instead of closing the shell, asserts the close log is
    empty and the "may still be running" notice landed, then hangs up the
    `sleep 30` host. Run alone, the four new tests print no `kill: … No
    such process` line; that pid / `-pgid` pair comes from `pty.rs`'s
    signal path and appears in phase-01 and phase-01a logs, so it predates
    this phase.
  - Mutation evidence fits the mutation (the cap test fails at
    `registry_tests.rs:467` with the filter removed, run-2 log); edit
    step 1's red line is in the run-1 log (`0 passed; 1 failed`, 4364
    filtered out), not in the Update Log.
  - No real-HOME leak (`find ~/.daemoneye -newer` the pre-dispatch marker
    prints nothing outside `var/`).
- **Calibration:** the doc comment on `await_and_notify` says "`false`
  includes the session-gone early return". The code returns `known` there,
  which can be `true`. Nit: fix the wording when a later phase next
  touches `bg_shell.rs`.
