# Phase 02: handoff-tui

**Milestone:** M53 — Hand-off
**Status:** done
**Depends on:** 01a, 01b1–01b3
**Estimated diff:** ~200 lines, about half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

M53 Behaviour 2: a full-screen program is recognised by the screen. In a chat with a hand-off (`handoff::HandOff`), a foreground command whose shell switches to the **alternate screen** before the hand-off point does not wait for the point. The call returns once the screen settles (up to 5 s), and its result is the screen, as an interactive launch's result is. This needs no list of program names. Codex, vim, top and claude all draw on the alternate screen.

- **The run is handed off at that moment.** It goes through the same `handoff::hand_off` as a timed hand-off: the `bg:` line, `/stop`, and a `[Background Task Completed]` notice when the program exits. Only the result text differs: it says the program took the full screen in `sN` and that the model can read it with `read_shell_screen` and type into it with `send_input`, that its result arrives as a `[Background Task Completed]` message when it exits, and `To stop it: /stop <run id>.`. It is followed by the settled screen, masked, as the interactive launch shows it.
- **Both hand-off races get it**: `handoff::run_or_hand_off` (plain) and `handoff::run_sudo_or_hand_off` (sudo; the open-prompt rule still holds the hand-off).
- **Unchanged:** a command that never uses the alternate screen behaves exactly as after 01b3. A call with no hand-off (ghost, `ask`, `handoff_secs = 0`) behaves exactly as today. `interactive: true` still takes its own launch path.

## Where things are

- The shell host's status reply carries the screen model's alternate-screen bit: `crate::shell::status(socket, timeout)` returns `ShellResponse::Status { alt_screen: Option<bool>, .. }`. `None` comes from an old host; treat it as false.
- The interactive launch's settle-and-read is `knowledge::read_shell_screen_in(reg, id, None, None, None, false, None, Some(500), Some(5), knowledge::SCREEN_TIMEOUT)` (see `shell_exec::launch_interactive`). It returns the masked screen with its header and records the shell's `last_foreground`.
- Both races already exist in `handoff.rs`. Each waits on `tokio::time::sleep(handoff.after)`. The natural change is one "due" future that resolves either on that timer or on the first status poll that shows `alt_screen: Some(true)` (poll every few hundred ms), and tells the race which. The tail `hand_off` takes the result text.

**Scoping hints.** The closed file list is `src/daemon/executor/handoff.rs`, `src/daemon/executor/handoff_tests.rs` and this phase doc. Do not touch `shell_exec.rs`, `shell_exec_auth.rs` or `bg_shell.rs`. You have 1200 turns. Your first edit, by turn 15: write `a_full_screen_program_returns_its_screen_at_once` and watch it fail. Edit order: the test, the due future, the plain race, the text, the sudo race, the remaining tests.

**Gotcha.** If a test fails that does not touch these files, run it alone with a fresh `HOME` (keep `CARGO_HOME`/`RUSTUP_HOME` pointing at `/home/matt`). Report it in the Update Log rather than bisecting.

## Spec

1. **Break down** the work in the edit order above.
2. **Implement** it. Tests (names fixed, in `handoff_tests.rs`, with its existing in-process host helpers and `crate::test_home()`; use a hand-off point of several seconds so a timed hand-off cannot be what returns):
   - `a_full_screen_program_returns_its_screen_at_once`: a command that switches to the alternate screen and draws a marker, then waits:
     ```
     printf '\033[?1049h'; printf 'TUI_DRAWN'; sleep 30; printf '\033[?1049l'
     ```
     The call returns well before the hand-off point. The result names the shell and the full screen, and contains `TUI_DRAWN` and `/stop `. The run is in flight and handed off (`counters_for_session` lists it).
   - `a_full_screen_program_that_exits_sends_its_notice`: the same with a short sleep (about 2 s). After the call returns, the completion notice arrives with the exit code.
   - `a_command_without_the_full_screen_waits_for_the_point` (preservation): `sleep 2; echo PLAIN` with a 600 ms hand-off point returns the still-running text from 01a, not the full-screen text.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, two production mutations with their failing output: the alternate-screen poll removed (fails `a_full_screen_program_returns_its_screen_at_once`), and the full-screen hand-off not going through `hand_off` (fails `a_full_screen_program_that_exits_sends_its_notice`). Then the four gate tails (pin only the `test result:` lines).

## Acceptance criteria

- [ ] `grep -c 'fn a_full_screen_program_returns_its_screen_at_once\|fn a_full_screen_program_that_exits_sends_its_notice\|fn a_command_without_the_full_screen_waits_for_the_point' src/daemon/executor/handoff_tests.rs` prints 3.
- [ ] `grep -c 'alt_screen' src/daemon/executor/handoff.rs` prints at least 1.
- [ ] `cargo test --lib -- handoff` passes.
- [ ] All four gates pass.

## Out of scope

- Ctrl-B (03), the prompt and docs (04), `is_interactive_command` and the `interactive` flag.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-26 04:35 (started)

Work has begun. Plan (edit order from the spec): (1) the red test
`a_full_screen_program_returns_its_screen_at_once` in `handoff_tests.rs`; (2) the
"due" future in `handoff.rs` — a poll of `shell::status`'s `alt_screen` bit on the
shell's socket racing the hand-off timer; (3) the plain race (`run_or_hand_off`);
(4) the full-screen result text via `hand_off`; (5) the sudo race
(`run_sudo_or_hand_off`); (6) the remaining tests.

### Update — 2026-12-26 05:20 (end-to-end verification)

Evidence, all captured mechanically from single runs.

**Grep gates (acceptance criteria):**

```
$ grep -c 'fn a_full_screen_program_returns_its_screen_at_once\|fn a_full_screen_program_that_exits_sends_its_notice\|fn a_command_without_the_full_screen_waits_for_the_point' src/daemon/executor/handoff_tests.rs
3
$ grep -c 'alt_screen' src/daemon/executor/handoff.rs
3
```

**Mutation 1 — the alternate-screen poll removed** (`due` returns `Timer` without
probing `status`; `Due::Screen` never constructed, build warns "variant `Screen`
is never constructed"):

```
running 1 test
test daemon::executor::handoff::tests::a_full_screen_program_returns_its_screen_at_once ... FAILED

thread '...' panicked at src/daemon/executor/handoff_tests.rs:676:5:
the call returned before the hand-off point: 6.061537208s

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5120 filtered out; finished in 6.07s
```

**Mutation 2 — the full-screen hand-off not going through `hand_off`** (the
plain race's `Due::Screen` arm returns the screen itself, without spawning the
`wait: false` watcher):

```
running 1 test
test daemon::executor::handoff::tests::a_full_screen_program_that_exits_sends_its_notice ... FAILED

thread '...' panicked at src/daemon/executor/handoff_tests.rs:734:5:
the run is in flight and handed off: []

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5120 filtered out; finished in 0.85s
```

Both mutations were reverted; the production tree is back to the passing state.

**Gate tails:**

```
cargo fmt --all:        (clean, no output)
cargo build:            Finished `dev` profile [unoptimized + debuginfo] target(s)
cargo clippy --all-targets --all-features -- -D warnings:
                        Finished `dev` profile [unoptimized + debuginfo] target(s) in 24.77s
cargo test (lib):       test result: ok. 5111 passed; 0 failed; 10 ignored
cargo test --lib -- handoff:
                        test result: ok. 18 passed; 0 failed; 0 ignored; 0 measured; 5103 filtered out; finished in 46.14s
```

**Behaviour observed live** (from an instrumented run during development, the
call's result text against the in-process host):

```
the command took the full screen in s0; its result will arrive as a [Background
Task Completed] message when it exits. Read it with read_shell_screen(shell:
"s0") and type into it with send_input(shell: "s0"). To stop it: /stop
26f4927a395048fd.
[waited 0.5 s: the screen settled]
Shell s0 — running sleep (TUI) — 24x80, cursor 0,9, alt screen:
TUI_DRAWN
```

### Update — 2026-12-26 05:53 (complete, server-authored)

**Summary:** Phase 02 (handoff-tui) is implemented in `src/daemon/executor/handoff.rs` and committed (dc382411). The hand-off race now waits on one "due" future that resolves either on the hand-off timer or on the first status poll (every 300 ms) whose `ShellResponse::Status` reports `alt_screen: Some(true)`; both the plain race (`run_or_hand_off`) and the sudo race (`run_sudo_or_hand_off`, keeping the open-prompt rule) use it. A screen due hands the run to the same `hand_off` the timed path uses — the watcher, `/stop`, and the `[Background Task Completed]` notice are unchanged — and only the result text differs: it names the shell and the full screen, points at `read_shell_screen`/`send_input`, and carries the settled, masked screen from `read_shell_screen_in` (the same call the interactive launch makes).

**Notes for review**

- The sudo race's `Raced` enum now carries a `screen` bool alongside the outcome receiver so the hand-off knows which arm fired; `hand_off` takes a `ScreenHandOff` kind (`Full`/`Timed`) and is `#[allow(clippy::too_many_arguments)]`, matching the existing style there.
- Three spec tests added and passing: `a_full_screen_program_returns_its_screen_at_once` (returns in <1 s against a 6 s point, text carries `TUI_DRAWN`, `/stop `, and the counters list the run), `a_full_screen_program_that_exits_sends_its_notice` (notice with `exit code 0`, no stop sentinel left), and `a_command_without_the_full_screen_waits_for_the_point` (preservation — still-running text from 01a).
- Both required production mutations were run and failed the expected tests with their output quoted in the end-to-end Update Log entry; mutations were then reverted. All four gates pass (`cargo test` lib: 5111 passed, 0 failed) and the working tree is clean.
- One mid-run hiccup worth knowing: an early edit pass briefly duplicated the two new test bodies and left a dangling `hand_off_full_screen` call — both were fixed by consolidation into the shared `hand_off` before any commit.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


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
test every_case_names_a_real_tool_or_group ... ok
test load_tools_passes_only_for_an_accepted_group ... ok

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
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.05s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.21s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-0b0ca47d284dbcf4)
kill: (1535548): No such process
kill: (-1536243): No such process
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
- `docs/dev/milestones/M53-handoff/phase-02-handoff-tui.md` — +78 -1
- `src/daemon/executor/handoff.rs` — +159 -24
- `src/daemon/executor/handoff_tests.rs` — +120 -0

**Commit:** dc382411f44c3d7d1872a260d1fa744b2c5b1d9a

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-26

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** none (only `handoff.rs`, `handoff_tests.rs` and the phase doc; `shell_exec.rs`, `shell_exec_auth.rs` and `bg_shell.rs` untouched)
- **Calibration:** the first M53 executor phase to land without a stall, after four takeovers, because it had a closed two-file list, a fixed first red test and an edit order. Checked from the diff: one `due` future (the timer, or a 300 ms `shell::status` poll reading `alt_screen == Some(true)`, where `None` reads as false) drives both races. A screen due goes through the same `hand_off` (watcher, `bg:` mark, `/stop` run id, completion notice) with `ScreenHandOff::Full`, and only the text and the settled `read_shell_screen_in` read differ. The sudo race still hands off only once `open` is false, for the screen arm as well as the timer arm. With no hand-off (`None`), both races take their unchanged pre-phase paths. Two notes, neither blocking: the sudo race's full-screen arm has no test of its own (the spec fixed three test names, all on the plain race), and `hand_off` gained an `#[allow(clippy::too_many_arguments)]`, which follows the file's and crate's precedent (78 sites). Mutation evidence for both required mutations is in the Update Log with failing output. Independent re-run: `cargo fmt --all -- --check` 0, build clean, clippy clean, `cargo test` lib `5111 passed; 0 failed; 10 ignored` with every other suite ok, `cargo test --lib -- handoff` `18 passed`. The leak-marker find listed ten `~/.daemoneye/memory/` files; the event log shows all of them as `memory_write` by pid 1138634, the user's own running daemon (session e2ed9725…), not a test.
