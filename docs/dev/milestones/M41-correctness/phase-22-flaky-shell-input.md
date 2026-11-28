# Phase 22 — flaky shell input test

**Milestone:** M41 — Correctness & reliability
**Status:** review
**Drafted:** 2026-11-28
**Depends on:** 21
**Estimated diff:** ~15 lines
**Tags:** language=rust, kind=bugfix, size=xs

## Goal

M41's exit criterion requires 20 `cargo test` runs in a row with no
failure. The close's 20-run check on 2026-11-28 came in at **18 of 20**;
the PE chose to add this phase rather than close with the criterion unmet.

This phase fixes the one failure whose cause is known:
`daemon::server::shells::tests::shell_input_reaches_the_shell`
(`src/daemon/server/shells_tests.rs`), which failed in run 9.

**The race, in the test.** The test types `printf in-ok > <probe>` into a
fresh shell. It then polls until `probe.exists()` and reads the file
**once**. But the shell creates the file when it opens the `>` redirect,
before `printf` writes anything. Under load the read can land between the
two, so the test reads `""`.
- An earlier failure in this session had exactly that signature:
  `left: "" right: "in-ok"`.
- **Probed by the architect on 2026-11-28** (reverted, confirmed with
  `cmp`): the typed command was changed to
  `{ : > <probe>; sleep 0.3; printf in-ok >> <probe>; }`, so the file
  exists 300 ms before its content arrives. One run gave:

  ```
  panicked at src/daemon/server/shells_tests.rs:483:5:
  assertion `left == right` failed: the typed command's output landed in the file
    left: ""
   right: "in-ok"
  test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3365 filtered out; finished in 0.03s
  ```

No other test in `src/` or `tests/` polls on a file's existence and then
reads it once (`grep -rn 'while !.*\.exists()'` finds this test and a
socket wait in `tests/integration.rs` that never reads the socket).

## Required behaviour

The test waits for the **content**, not for the file. It polls, with its
existing 5 s deadline and 50 ms step, until the file reads exactly
`in-ok`. After the loop it still asserts that the file exists, and that
its content equals `in-ok`, with today's messages. Only the wait changes.
The command the test types stays `printf in-ok > {probe_str}\n`.

## Statement of work

**Closed file list:**
- `src/daemon/server/shells_tests.rs`;
- this doc.

**Edit order:**
1. **Your first tool call is the edit** to the wait loop in
   `shell_input_reaches_the_shell`. Do this by turn 5. Nothing needs
   reading first beyond that one test function.
2. **Mutation run, once.** In the same test, temporarily change the
   typed command to the probe's delayed form:
   `{{ : > {probe_str}; sleep 0.3; printf in-ok >> {probe_str}; }}\n`
   (the doubled braces are `format!` escapes). Run
   `cargo test --lib -- --exact daemon::server::shells::tests::shell_input_reaches_the_shell 2>&1 | grep -E 'test result|panicked' -A4`
   **once**. It must report `1 passed`, where the architect's probe of the
   old wait reported `1 failed`. Paste the output into the Update Log.
   Then restore the command to `printf in-ok > {probe_str}\n`, and run
   `git diff` on the file to show only the wait loop changed.
3. **The gates**, as in the acceptance criteria.

**Budget:** you have **1200 turns**; this phase needs fewer than 20.

## Acceptance criteria

- [x] **The wait polls the content.** `shell_input_reaches_the_shell`'s
      loop condition reads the file, and the `probe.exists()`-only
      condition is gone:
      `grep -c 'while !probe.exists()' src/daemon/server/shells_tests.rs`
      prints `0`. Today it prints `1`.
- [x] **The typed command is unchanged.**
      `grep -c 'printf in-ok > {probe_str}' src/daemon/server/shells_tests.rs`
      prints `1`, and `grep -c 'sleep 0.3' src/daemon/server/shells_tests.rs`
      prints `0`.
- [x] **Mutation run pasted as output** (edit-order step 2): `1 passed`
      with the delayed command. **Paste only runs you made**; a run
      described but not in the session log is treated as fabricated.
- [x] **Counts:** the lib suite reports exactly **3356 passed**. This
      phase adds no test and removes none.
- [x] **Closed file list:**
      `git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-22-flaky-shell-input.md)`
      names only the files listed above, plus the milestone README and
      `docs/dev/NEXT.md` status mirrors.
- [x] **All four gates pass,** each run once, in four separate tool
      calls, exactly as:
      - `cargo fmt --all -- --check` (the check form; never `cargo fmt --all`, which rewrites);
      - `cargo build`;
      - `cargo clippy --all-targets --all-features -- -D warnings`;
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`.

      Paste **every** line that last command prints, copied, not summed.
      Never chain a gate into another command. If the only failure is
      `ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
      or `daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`,
      paste it as it came out, then run `cargo test --bins --tests` once
      for the remaining targets and paste that too.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
   Done when that entry is written.
2. **Implement.** Edit-order steps 1 and 2. Done when the mutation run is
   pasted and the command is restored.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls and paste each `test result:` line into a new Update Log entry.
   Done when the entry is written and the tree is committed.

## Authorizations

- The wait-loop edit in `shell_input_reaches_the_shell`, and the
  temporary, reverted mutation.

## Out of scope

- **`a_root_edit_on_a_host_answers_the_password_prompt`**, which failed in
  run 19. Its cause is unknown. It passed 40 of 40 alone under two
  concurrent full suites, 40 of 40 pinned to a contended CPU, and 30 of 30
  full-suite runs. The close's 20-run check output was discarded, so no
  panic message survives. That check is re-run after this phase **keeping
  every failing run's full output**. If the test fails again, its
  assertion messages (`{s:?}`, `{got:?}`) name the cause, and it gets its
  own phase.
- **The 20-run check itself.** The architect runs it at the close.
- **Any production code.**

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-28 11:50 (started)

Numbered task list:

1. **Break down** — write this numbered task list (this entry).
2. **Implement** — edit the wait loop in `shell_input_reaches_the_shell`
   (`src/daemon/server/shells_tests.rs`) to poll the file's content
   (`in-ok`) rather than its existence, with the existing 5 s deadline and
   50 ms step; the `probe.exists()` assert after the loop stays. Then the
   mutation run: temporarily type the delayed command
   `{{ : > {probe_str}; sleep 0.3; printf in-ok >> {probe_str}; }}\n`,
   run the single test once (must be `1 passed`), restore the original
   `printf in-ok > {probe_str}\n` command, and `git diff` the file to
   show only the wait loop changed.
3. **Meet the acceptance criteria** — run each acceptance-criterion
   command once and check off every item.
4. **Capture the evidence** — run the four gates in four separate tool
   calls, paste the output into a new Update Log entry, commit, stop.

Status flipped to `in-progress` here and in the milestone README and
`docs/dev/NEXT.md`. Closed file list: `src/daemon/server/shells_tests.rs`
and this doc.

### Update — 2026-11-28 11:55 (end-to-end verification)

**The mutation run** (edit-order step 2): with the typed command
temporarily changed to the probe's delayed form
`{{ : > {probe_str}; sleep 0.3; printf in-ok >> {probe_str}; }}\n` —
so the file exists ~300 ms before its content arrives, the exact window
where the old wait read `""` under load:

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 3365 filtered out; finished in 1.89s
```

The architect's probe of the old wait against the same delayed command
reported `1 failed` with `left: "" right: "in-ok"`; the new wait passes it.
The command was then restored to `printf in-ok > {probe_str}\n`;
`git diff` on the file shows only the wait loop changed.

**Acceptance-criterion greps, run once:**

```
--- AC1:
0
--- AC2a:
1
--- AC2b:
0
```

(`while !probe.exists()` gone; `printf in-ok > {probe_str}` present once;
`sleep 0.3` gone.)

**Closed-file-list check:**
`git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-22-flaky-shell-input.md)`:

```
 docs/dev/NEXT.md                                   |  2 +-
 docs/dev/milestones/M41-correctness/README.md      |  2 +-
 .../M41-correctness/phase-22-flaky-shell-input.md  | 25 +++++++++++++++++++++-
 src/daemon/server/shells_tests.rs                  | 10 ++++++---
 4 files changed, 33 insertions(+), 6 deletions(-)
```

**The four gates**, each in its own tool call, run once:

`cargo fmt --all -- --check` — no output, exit 0.

`cargo build`:

```
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s
```

`cargo clippy --all-targets --all-features -- -D warnings`:

```
    Checking daemoneye v2.12.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 14.21s
```

`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`
— every line printed, copied:

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3356 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 133.16s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.45s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.24s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.39s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.87s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.77s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

The lib suite reports exactly **3356 passed** as required. No
`failures:` block appeared, and neither
`ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
nor
`daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`
failed, so no re-run of `cargo test --bins --tests` was needed.

### Update — 2026-11-28 19:59 (complete, server-authored)

**Summary:** `shell_input_reaches_the_shell` now polls the probe file's *content* (until it reads `in-ok`) instead of its existence, on the same 5 s deadline and 50 ms step — eliminating the race where the shell creates the file at redirect-open but before `printf` writes. The typed command is unchanged (`printf in-ok > {probe_str}\n`). The mutation run (delayed `sleep 0.3` command, the exact failing window) passed `1 passed` where the old wait failed `1 failed` with `left: "" right: "in-ok"`; the command was restored and the diff shows only the wait loop changed. All four gates passed in separate tool calls: fmt check clean, build clean, clippy clean, and the full `cargo test` reported the required **3356 passed** in the lib suite with zero failures (no re-run of `--bins --tests` needed — neither known-flaky test failed).

**Notes for review:** Status left at `in-progress` per the contract; no `(complete)` entry written. The commit `cb534d59` contains only the four permitted files (`shells_tests.rs`, phase doc, milestone README, `NEXT.md`). The `a_root_edit_on_a_host_answers_the_password_prompt` out-of-scope item passed in this session's full run, but the architect's 20-run check with retained failure output is still the arbiter for that one.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s


TEST
_entry_format ... ok
test g4_briefing_injects_on_next_run ... ok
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
test webhook_alert_unknown_severity_publishes_debug ... ok
test webhook_alert_to_event_log ... ok
test webhook_alert_unrankable_severity_is_below_threshold ... ok
test webhook_alert_without_sinks_reaches_no_history ... ok

test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.24s


running 14 tests
test webhook_ghost_e2e_http ... ignored
test held_port_cannot_be_rebound ... ok
test webhook_ports_differ_between_environments ... ok
test stub_returns_canned_response_via_make_client ... ok
test webhook_ghost_records_its_ssh_target_resolution ... ok
test webhook_ghost_e2e_deterministic ... ok
test an_empty_session_starts_no_tmux_server ... ok
test config_contains_webhook_and_stub_url ... ok
test daemon_boots_in_throwaway_root ... ok
test daemon_installs_no_tmux_hooks ... ok
test daemon_webhook_returns_200 ... ok
test default_server_unchanged ... ok
test notices_follow_streams_a_webhook_alert ... ok
test daemon_start_replays_active_alerts ... ok

test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.41s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test the_gate_ignores_plain_comment_lines ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.87s


running 8 tests
test gate_catches_a_multi_line_write ... ok
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.78s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.17s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-f34254dcb21e1c54)
kill: (3750760): No such process
kill: (-3751439): No such process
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

- `docs/dev/NEXT.md` — +1 -1
- `docs/dev/milestones/M41-correctness/README.md` — +1 -1
- `docs/dev/milestones/M41-correctness/phase-22-flaky-shell-input.md` — +107 -1
- `src/daemon/server/shells_tests.rs` — +7 -3

**Commit:** cb534d59bef0f6712c890036f7b5b118df9b925e

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-11-28

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash (39 turns; first edit at turn 3)
- **Scope deviations:** none. The commit `cb534d59` touches only the
  closed file list and the status mirrors.
- **Evidence checked against the session log.** The mutation went in at
  turn 9 and the pasted run (`1 passed … 3365 filtered out; finished in
  1.89s`) is turn 10's tool result. Turn 11 restored the command, and
  `grep -c 'sleep 0.3'` on the test file prints `0`. The architect's
  probe of the old wait with the same mutation failed `left: "" right:
  "in-ok"`, so the new wait is what makes it pass.
- **Gates, re-run by the reviewer, each once:** fmt check clean, build
  clean, clippy clean, `cargo test` lib `3356 passed; 0 failed; 10
  ignored`, every other target 0 failed.
- **Calibration:** none. A closed one-file list, a turn-5 first-edit
  deadline and a probe the architect had already run gave a clean first
  pass.

