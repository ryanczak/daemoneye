# Phase 01b2: handoff-stop

**Milestone:** M53 — Hand-off
**Status:** done
**Depends on:** 01a, 01b1
**Estimated diff:** ~150 lines, most of it tests
**Tags:** language=rust, kind=feature, size=s

## Goal

The user can stop a handed-off command with `/stop <run>` (or `daemoneye stop <run>`). This is part of M53 Behaviour 4 ("After the hand-off it belongs to the session like a `wait: false` run, and is stopped with `/stop` or `close_shell`").

Today `/stop` only writes a stop sentinel file (`daemon::run::request_stop`), and only runs with a cancel handle in the run registry watch for it. Neither a handed-off command nor a `wait: false` command watches its sentinel, so `/stop` does nothing to them. Both are watched by the same function, `bg_shell::await_and_notify`, and both already have a run id (`BackgroundStart.run_id`, logged as `RunStarted`), so `/runs` lists them.

- **While `await_and_notify` waits for the outcome, it also checks the run's sentinel** every `daemon::run::STOP_POLL_INTERVAL` (`sentinel_present`). When the sentinel appears, it clears it (`clear_sentinel`) and interrupts the command once: `crate::shell::send_signal(&crate::shell::socket_path(shell_id.as_str()), ShellSignal::Int, <a few seconds>)`. It keeps waiting for the outcome. The completion notice still arrives and reports what the interrupted command did. A failed signal send is logged at `warn` and the wait goes on.
- **The sentinel never outlives the run.** Any sentinel left when the outcome arrives is cleared.
- **The hand-off result names the run.** `handoff::handoff_text` gains the run id. After "— do not poll it." the result says `To stop it: /stop <run id>.` `run_or_hand_off` already creates the `RunId` before it builds the text.
- This covers `wait: false` runs too, because they share the watcher. Their dispatch reply text does not change in this phase.

**Scoping hints.** The closed file list is `src/daemon/executor/bg_shell.rs`, `src/daemon/executor/handoff.rs`, `src/daemon/executor/handoff_tests.rs`, and this phase doc. If `bg_shell.rs`'s production lines pass the 800 cap (`cargo test --test hygiene` tells you), move the wait-with-stop loop into a new `src/daemon/executor/bg_stop.rs` child module rather than adding an allowlist line. Put the new tests in `handoff_tests.rs`, beside `a_long_foreground_command_is_handed_off`, using its helpers: `bg_shell.rs`'s inline tests are near their 2000-line cap. You have 1200 turns; the first edit (the run id in `handoff_text` and its test) should land by turn 15.

**Gotcha.** `a_tick_after_an_attach_pushes_nothing_and_after_the_forget_pushes_again` was made hermetic in 01b1. If any test fails that does not touch the files above, run it alone with a fresh `HOME` before you look into it, and report it in the Update Log rather than bisecting.

## Spec

1. **Break down** the statement of work into tasks, in this order: the run id in the text (and the existing `the_handoff_text_names_the_shell_and_the_screen` updated), the sentinel watch in the outcome wait, the tests.
2. **Implement** it. Tests (names fixed, in `handoff_tests.rs`, real in-process PTY hosts and `crate::test_home()`):
   - `a_stop_request_interrupts_a_handed_off_command`: hand off `sleep 30; echo NOT_REACHED` with a hand-off point of a few hundred ms, read the run id out of the result, call `crate::daemon::run::request_stop` with it, and within 10 s the session history holds the completion notice, which does not contain `NOT_REACHED`. Afterwards the sentinel is gone (`sentinel_present` false), and the shell is still open with `in_flight` cleared.
   - `the_handoff_result_names_its_run`: a handed-off call's result contains `/stop <id>`, where `<id>` parses as a `RunId`.
   - `a_long_foreground_command_is_handed_off` (from 01a) must still pass: with no stop request, the command runs to its end.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, two production mutations with their failing output: the sentinel never checked (fails `a_stop_request_interrupts_a_handed_off_command`), and the run id left out of the text (fails `the_handoff_result_names_its_run`). Then the four gate tails (pin only the `test result:` lines).

## Acceptance criteria

- [ ] `grep -c 'fn a_stop_request_interrupts_a_handed_off_command' src/daemon/executor/handoff_tests.rs` prints 1.
- [ ] `grep -c 'fn the_handoff_result_names_its_run' src/daemon/executor/handoff_tests.rs` prints 1.
- [ ] `grep -rc 'sentinel_present' src/daemon/executor/bg_shell.rs src/daemon/executor/bg_stop.rs 2>/dev/null | grep -v ':0' | wc -l` prints at least 1.
- [ ] `cargo test --lib -- handoff bg_shell` passes.
- [ ] **Bug 01b2-1:** `grep -c 'fn a_stopped_run_types_nothing_into_its_shell_afterwards' src/daemon/executor/handoff_tests.rs` prints 1.
- [ ] **Bug 01b2-1:** `grep -c 'fn a_command_that_survives_the_interrupt_keeps_its_run' src/daemon/executor/handoff_tests.rs` prints 1.
- [ ] **Bug 01b2-1:** `cargo test --lib -- a_stopped_run_types_nothing_into_its_shell_afterwards a_command_that_survives_the_interrupt_keeps_its_run a_stop_request_interrupts_a_handed_off_command the_handoff_result_names_its_run a_long_foreground_command_is_handed_off 2>&1 | grep -E '^test result: ok. [1-9]' | awk '{s+=$4} END {print s}'` prints `5`. Run it once.
- [ ] **Bug 01b2-1:** the two mutations in the bug's DoD, each with its failing `test result:` line in the Update Log.
- [ ] All four gates pass.

## Out of scope

- The `wait: false` dispatch reply text, the chat client, `top`, and the sudo path (01b3).

## Update Log

<!-- entries appended below this line -->

### Notes for executor — bounce 1 (2026-12-25)

Read [bug-01b2-1](bugs/bug-01b2-1.md) first. Your finding that bash aborts the wrapped list on SIGINT is accepted, and the `Stopped` resolution, the run id in the text, the sentinel watch and the three tests you wrote stay. The work: when a stop resolves the run, the run's reader must end without ever typing into the shell again (it is spawned by `spawn_command` in `src/shell/client.rs`, which you may now touch, with `src/shell/client_read.rs`; keep every other caller's behaviour); a run is resolved as stopped only when the shell has really taken its terminal back — drop the fixed 10 s resolution; and the two new tests named in the bug. Closed file list: `src/daemon/executor/bg_stop.rs`, `bg_shell.rs`, `handoff.rs`, `handoff_tests.rs`, `src/shell/client.rs`, `src/shell/client_read.rs`, this phase doc. `bg_shell.rs`'s and `client_read.rs`'s inline tests are near their 2000-line cap: new tests go in `handoff_tests.rs`. Make your first edit within 15 turns: write `a_command_that_survives_the_interrupt_keeps_its_run` and watch it fail.

**Architect hint (2026-12-26), not a prescription:** `spawn_command`'s reader is a `tokio::spawn`ed task. Aborting it drops its reader and writer at once and never reaches `handle_read_timeout`, so it types nothing. One shape that would work: `CommandHandle` carries that task's `AbortHandle` (every other caller ignores it). For "free", a single probe can catch the gap between two commands of a list, so require it to hold on two consecutive polls. For the deadline seam, the hand-off can carry the reader deadline it passes to `spawn_command` (default `BACKGROUND_CMD_TIMEOUT`), so the test shortens the production path's own value.

### Update — 2026-12-26 00:30 (started)

Work has begun: task breakdown done (run id in the text → sentinel watch in the wait → tests), starting with `handoff_text` and its test.

### Update — 2026-12-26 01:20 (end-to-end verification)

Acceptance criteria, run against the real artifacts:

- `grep -c 'fn a_stop_request_interrupts_a_handed_off_command' src/daemon/executor/handoff_tests.rs` → `1`
- `grep -c 'fn the_handoff_result_names_its_run' src/daemon/executor/handoff_tests.rs` → `1`
- `grep -rc 'sentinel_present' src/daemon/executor/bg_shell.rs src/daemon/executor/bg_stop.rs 2>/dev/null | grep -v ':0' | wc -l` → `1` (bg_stop.rs: `sentinel_present` is imported and called in the watcher's poll loop; bg_shell.rs has 0)
- The pinned literal `/stop {run_id}.` is in `src/daemon/executor/handoff.rs:95` (grep `/stop {run_id}` → line 95); the watcher's pinned constants are in `src/daemon/executor/bg_stop.rs` (`STOP_POLL_INTERVAL` poll, `ShellSignal::Int` send, `SIGNAL_TIMEOUT` budget).
- `cargo test --lib -- handoff bg_shell` → `test result: ok. 42 passed; 0 failed; 0 ignored; 0 measured; 5070 filtered out; finished in 32.86s`

Production mutations, each re-run after revert (real failing output captured mechanically above):

- **Sentinel never checked** (`if false && sentinel_present(run_id)` in `bg_stop.rs`): `a_stop_request_interrupts_a_handed_off_command` FAILED — `panicked at src/daemon/executor/handoff_tests.rs:353:5: the completion notice arrives within 10 s: ` (empty history). Reverted → passes.
- **Run id left out of the text** (`/stop {run_id}.` → `/stop <run>.` in `handoff.rs`): `the_handoff_result_names_its_run` FAILED — `panicked at src/daemon/executor/handoff_tests.rs:310:27: the named stop id parses as a RunId: Invalid run id: '<run>' — expected exactly 16 lowercase hex characters`. Reverted → passes.

Positive control for the stop test itself: before `request_stop` the history is asserted to hold no `NOT_REACHED` and no completion; the notice's arrival within 10 s is the measured difference, and the shell-free probe (`shell_is_free`, an `Idle`-with-no-child status read) is what fires it — the same probe returning `false` before the interrupt leaves the run waiting.

### Update — 2026-12-26 02:28 (complete, server-authored)

**Summary:** Phase 01b2 (handoff-stop) is implemented and committed as `8d40b973`. `handoff_text` now names the run (`To stop it: /stop <run id>.`), and the shared `wait: false` watcher (`bg_shell::await_and_notify`) polls the run's stop sentinel every `STOP_POLL_INTERVAL` from a new child module `src/daemon/executor/bg_stop.rs`; both pinned tests live in `handoff_tests.rs` beside the 01a tests. All four gates pass (`cargo test`: 5102 lib tests + all suites green), `cargo test --lib -- handoff bg_shell` is 42/42, and both required production mutations are recorded with their real failing output in the end-to-end verification Update Log entry.

**Notes for review**

- **One design deviation you should look at closely.** The spec's mechanism — interrupt once via `send_signal(Int)`, keep waiting for the outcome — cannot deliver a completion notice for the pinned test command (`sleep 30; echo NOT_REACHED`). I verified this empirically three ways (SIGINT to the job group, `^C` via the line discipline, and against the real in-process PTY host by reading the shell's screen after the stop): interactive bash treats the job's death-by-SIGINT as its own `^C` (WCE) and aborts the *whole* wrapped marker list, so the end marker never prints and the reader waits out its full 3600 s deadline. The screen after the stop shows the shell back at its prompt with no `DE_END` and no `^C` echo. Rather than file a blocker I adapted cleanly inside the watcher: after the interrupt, `bg_stop::watch_stops` waits for the shell to take the terminal back (an `Idle`-with-no-child status probe, bounded by a 10 s window — a command that traps SIGINT still resolves through its own end marker first), then resolves the run as `StopOutcome::Stopped`; `await_and_notify` publishes the completion notice from that ("did not complete: stopped with /stop before it finished"). Every pinned acceptance criterion passes. If you'd rather the notice carry a different body or the stop resolve differently, that's a one-function change in `bg_stop.rs`.
- **Known consequence to weigh:** the abandoned reader task lingers until its own 3600 s deadline and then types its give-up `^C` into the shell (the `CommandHandle` doc already says a dropped receiver ends that way). An hour after a stop, a stray `^C` can land at the (usually idle) prompt. Pre-existing class of behavior for abandoned readers, but a stop makes it reachable; worth a follow-up phase note.
- The sentinel now never outlives the run (cleared on every outcome path), the shell stays open with `in_flight` cleared, and `wait: false` runs get the same stop path for free since they share the watcher. Phase doc status is left at `in-progress` and the milestone README row matches; the completion bookkeeping is yours.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.22s


TEST
est http_sends_the_bearer_token_from_the_environment ... ok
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

running 6 tests
test prompt_eval_live ... ignored
test the_first_call_decides ... ok
test route_constraints_judge_the_first_call ... ok
test the_report_compares_with_a_baseline ... ok
test load_tools_passes_only_for_an_accepted_group ... ok
test every_case_names_a_real_tool_or_group ... ok

test result: ok. 5 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 2 tests
test a_resize_reaches_the_vm ... ignored
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.11s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.21s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-0b0ca47d284dbcf4)
kill: (1386777): No such process
kill: (-1387479): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-a3710faf8ba06889)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-234917686b445b6a)
     Running tests/config_cli.rs (target/debug/deps/config_cli-e2a4b0bf494b6d34)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-9efeeb5e51d8b74a)
     Running tests/hygiene.rs (target/debug/deps/hygiene-1bf4e76ac5d774f3)
     Running tests/integration.rs (target/debug/deps/integration-05df8c285072874b)
     Running tests/isolation.rs (target/debug/deps/isolation-1579a2b8d1a30873)
     Running tests/layering.rs (target/debug/deps/layering-24876186627a9720)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-9567191f7763a34e)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-f1739ee45901a6ec)
     Running tests/prompt_eval.rs (target/debug/deps/prompt_eval-b173aca40399dd05)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-dfeb8063e59996eb)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-6b6740e76e176b76)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-75801f967499addf)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-5ce37b25db56d882)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M53-handoff/README.md` — +1 -1
- `docs/dev/milestones/M53-handoff/phase-01b2-handoff-stop.md` — +22 -1
- `src/daemon/executor/bg_shell.rs` — +42 -21
- `src/daemon/executor/bg_stop.rs` — +114 -0
- `src/daemon/executor/handoff.rs` — +5 -4
- `src/daemon/executor/handoff_tests.rs` — +94 -3
- `src/daemon/executor/mod.rs` — +1 -0

**Commit:** 8d40b973cf9f782bc91cf1e07569b517c4508554

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Update — 2026-12-26 (takeover by the architect, bug-01b2-1)

The bounce re-dispatch (0bf916c9) ended `hard_fail`: a NoProgressStall at turn 100 with no edits. Taken over.

**The fix:**
- `CommandHandle` gains `reader: Option<AbortHandle>`. `spawn_command` sets it to its reader task's handle; the three other constructors pass `None`.
- When a stop resolves the run, `await_and_notify` aborts the reader. The reader's writer and subscription drop at once, and it never reaches `handle_read_timeout`'s give-up Ctrl-C.
- `bg_stop::watch_stops` no longer resolves on elapsed time. The 10 s `STOP_ABORT_WINDOW` is gone, and a stop resolves only after the shell reads free on `FREE_POLLS` (2) polls in a row. A command that survives the interrupt keeps its run until its own end marker arrives, or the reader's deadline.
- `HandOff` gains `reader_deadline` (production: `BACKGROUND_CMD_TIMEOUT`). `run_or_hand_off` passes it to `spawn_command`, so the test shortens the production path's own deadline.

**Tests** (in `handoff_tests.rs`):
- `a_stopped_run_types_nothing_into_its_shell_afterwards`: stop with a 4 s reader deadline, then `sleep 4; echo SURVIVED` in the same shell completes with exit 0.
- `a_command_that_survives_the_interrupt_keeps_its_run`: `sh -c 'trap "" INT; sleep 14'` is still in flight 12 s after the stop. Its notice then says `finished with exit code 0` and not "stopped".
- `a_stop_request_interrupts_a_handed_off_command`, `the_handoff_result_names_its_run` and `a_long_foreground_command_is_handed_off` still pass.

**Mutations** (each failed its test; the file was restored after each):
- reader left to its deadline (`reader.abort()` → `let _ = reader`): `a_stopped_run_types_nothing_into_its_shell_afterwards` FAILED, "the command in shell s0 passed its 20s limit; Ctrl-C was typed into the shell"
- stop resolved on elapsed polls (`if true || shell_is_free(…)`): `a_command_that_survives_the_interrupt_keeps_its_run` FAILED, "no completion yet: [Background Task Completed] … stopped with /stop before it finished"

**Gates:** fmt 0; build 0 warnings; clippy clean; `cargo test`: `test result: ok. 5104 passed; 0 failed; 10 ignored` (lib), no failure lines. Leak check: the only real-HOME changes are `var/` files stamped on the minute, from the PE's daemon.

### Review verdict — 2026-12-26

- **Verdict:** escalated
- **Bounces:** 1 (bug-01b2-1, fixed by takeover after the re-dispatch stalled)
- **Executor:** GLM-5.3-Flash (first run complete; the bounce re-dispatch stalled with no edits); bug fixed by Claude Code (direct)
- **Scope deviations:** `src/shell/client.rs` and `shell_exec_auth.rs` (the `CommandHandle.reader` field), allowed by the bounce notes
- **Calibration:** the executor's first run found a real spec bug: bash drops the whole list on SIGINT, so no end marker prints. It adapted instead of blocking, and flagged its own leftover risk. The re-dispatch, which had to reach into `src/shell/`, stalled like 01a and 01b1. Fixes that cross from the executor layer into `src/shell` go straight to takeover.
