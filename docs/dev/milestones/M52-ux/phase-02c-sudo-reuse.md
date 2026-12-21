# Phase 02c — sudo-reuse: ask for a password only when sudo is waiting for one

**Milestone:** M52 — UX and quality of life
**Status:** done
**Drafted:** 2026-12-20
**Depends on:** phase 02b (order only)
**Estimated diff:** about +450 / -50 lines, more than half of them tests.
**Tags:** language=rust, kind=bugfix, size=m

## Goal

After one correct password, later sudo commands in that shell run without asking, for as long as sudo's own authorization lasts. The user is asked only when sudo is really waiting, and an answer nobody is waiting for is thrown away, never typed.

## The problem (measured on a live 2.23.0 daemon)

DaemonEye sets `SUDO_PROMPT` to a per-command sentinel (`[de-sudo-prompt-5]`) and asks for the password when that text appears in the output. The typed line splits the sentinel with quotes, so its echo never matches. But the agent had run `set -x` in the shell, and the option stays on. Bash then traces the assignment with the quotes joined:

```
+ export 'SUDO_PROMPT=[de-sudo-prompt-5]'
+ SUDO_PROMPT='[de-sudo-prompt-5]'
+ sudo zpool status -x
```

`classify_prompt` (`src/daemon/utils/sudo.rs`) matches with `contains`. So every sudo command asked for the password, although sudo was authorized and never prompted. By the time the user answered, the command had ended, and the password went to the shell's own prompt, which ran it as a command.

Two more gaps in the reuse that M48 built (`live_sudo_shell_for_owner`, `src/shell/session.rs`):
- `run_in_shell_core` (`shell_exec.rs`) calls `set_sudo_ok` whenever a sudo command ends, even when sudo refused.
- A remote sudo edit (`run_remote_edit`, `file_ops/ops.rs`) takes the ordinary reuse rule and ignores the authorized shell.

## Statement of work

1. **A traced sentinel is not a prompt.** `classify_prompt` answers `SudoPassword` only for a sentinel that sudo printed: one on a line that does not have `SUDO_PROMPT=` before it. One real prompt anywhere in the text is enough. The other branches stay as they are.
2. **A late answer is dropped.** After the user answers a prompt, and before the answer is written, the read loop takes in the frames that arrived meanwhile. If the command's end marker is among them, the command's outcome is returned as usual and the answer is dropped, zeroized, and never written. Otherwise it is sent as today.
3. **Only a real authorization is recorded.** When a sudo command ends, the shell is asked once with the existing check (`sudo_ok_probe`). If sudo is authorized there, the record is set; if not, it is cleared. The command's result does not depend on the check, and a check that times out only clears the record.
4. **A sudo edit reuses too.** A remote sudo edit with no shell of its own goes to the authorized shell first, by the same rule as `pick_shell_for_run`, and falls back as today.

## You have 1200 turns (max_turns). Use them efficiently.

**Make the first edit by turn 10:** the first three tests in `sudo.rs`. Edit order: `classify_prompt` → `client_read.rs` → the record in `shell_exec.rs` and `session.rs` → the sudo edit. Run `cargo build --tests` after each. Start from the files named here. Read others only when you cannot finish without them, and say in the Update Log which and why.

## Facts (checked at drafting)

1. **What real prompts look like.** Classic sudo prints the sentinel alone: `[de-sudo-prompt-5]`. sudo-rs wraps it: `[sudo: [de-sudo-prompt-16]] Password: `. Neither line has `SUDO_PROMPT=`.
2. **The offer is a window.** `offer_chunk_to_prompt_handler` hands over only the last `OFFER_WINDOW` (4096) bytes since the last answer. When a traced line slides out of it, the window can begin between `SUDO_PROMPT=` and the sentinel, and the trace looks real. A cut first line must not count. Decide where that is handled (the offer or the classifier) and test it.
3. **The end marker** is searched in `read_to_marker` for each chunk before the offer. The callback can block for minutes while the user types; frames queue on the socket meanwhile. Taking them in must not wait for output that is not coming: sudo, waiting, prints nothing. A short bounded wait (50 ms) is enough.
4. **The wait for the user is not run time.** The offer adds it to `deadline`. Keep that.
5. **The check runs a command in the shell.** `sudo_ok_probe` runs `sudo -n true` under the marker protocol. If the user's command left `set -e` on, a failing check would end the shell. Its command must therefore never return a failure to the shell; read the answer another way.
6. **A pre-existing test pins the record.** Search `shell_exec_tests.rs` and `shell_exec_hosted_tests.rs` for `sudo_ok`. They use a fake sudo on `PATH`; it must also answer `sudo -n true`. Change the fake, not the assertions.
7. **Fake shells for tests.** `client_tests.rs` has `run_command_with_prompts_answers_a_prompt` and `…_offers_only_output_after_the_last_answer`, which drive the read loop against a scripted host. `session_tests.rs` has the `live_sudo_shell_*` tests. No test may call the real `sudo`.
8. **A failing named test is information.** Do not change what it expects to make it pass. Fix the code, or say in the Update Log why the expectation was wrong. (In phase 02b a test found a real bug, and its expected value was changed to match the bug.) **Secrets.** Never log or print an answer, in a test failure either. `PromptReply`'s `Debug` already hides it.
9. **Cap headroom** (800 production lines and 2000 test lines per file, 150 per function). `client_read.rs` 438 lines, `session.rs` 733, `shell_exec.rs` 762, `client_tests.rs` 1969 test lines and `session_tests.rs` 1814. Put new read-loop tests in a new file beside `client_grace_tests.rs`. Over a cap → a `tests/hygiene_allowlist.txt` line with its count and a one-line reason; do not squeeze blank lines or comments.
10. **Timing and lint.** `cargo build` takes about 40 s and the full suite about 4 minutes; give it a `timeout_secs` of at least 600. The post-write hook deletes imports only tests use, so import those inside the test module.

## Closed file list

`src/daemon/utils/sudo.rs`, `src/shell/client_read.rs`, `src/shell/client.rs` (constants and the test module line), one new test file in `src/shell/`, `src/shell/session.rs` and its tests, `src/daemon/executor/shell_exec.rs` and its test files, `src/daemon/executor/dispatch_foreground.rs` (only to share the pick), `src/daemon/executor/file_ops/ops.rs` and its tests, `tests/hygiene_allowlist.txt` (only per Fact 9), and this phase doc.

## Tests (named; none exists today)

- `a_traced_sentinel_is_not_a_prompt`. The three traced lines above, and `declare -x SUDO_PROMPT="[de-sudo-prompt-5]"`: no prompt.
- `a_real_prompt_after_a_traced_sentinel_is_a_prompt`. The traced lines, then each real form of Fact 1: `SudoPassword`.
- `a_long_traced_command_never_becomes_a_prompt`. A traced sentinel followed by more than two windows of output in small chunks, through `run_command_with_prompts` with the real classifier: no question is ever asked.
- `a_password_is_dropped_when_the_command_has_ended`. The prompt appears, the end marker arrives while the callback waits, then the callback answers: the outcome is returned and the host received no input after the command itself.
- `a_password_is_sent_when_sudo_is_still_waiting`. The same with no end marker: the host receives the answer once, and the command completes.
- `a_failed_sudo_leaves_no_record`. A fake sudo that refuses: the command's result is as before, and the shell has no record. A record from before is cleared.
- `an_authorized_sudo_leaves_a_record`. A fake sudo that accepts: the record is set.
- `the_sudo_check_does_not_end_a_shell_with_errexit`. A real bash on a PTY with `set -e` on and a fake sudo that refuses: after the check the shell still runs a command.
- `a_sudo_edit_uses_the_authorized_shell`. Two idle shells on one host, the higher-numbered one authorized: the sudo edit's pick is that one. A plain edit's pick is the lower one.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore from the copy, and confirm with `cmp`; the named, kept test must FAIL)

1. `classify_prompt` goes back to `contains` → `a_traced_sentinel_is_not_a_prompt` fails.
2. The cut first line counts again → `a_long_traced_command_never_becomes_a_prompt` fails.
3. The answer is written without taking in the waiting frames → `a_password_is_dropped_when_the_command_has_ended` fails.
4. The record is set without the check → `a_failed_sudo_leaves_no_record` fails.

**Do not report a mutation as failing unless the kept, named test is what failed. Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the four parts of the Statement of work and the nine named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the four mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry, with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1 and 2 fail today; run each from `bash -c '…'`, once)

1. `for t in a_traced_sentinel_is_not_a_prompt a_real_prompt_after_a_traced_sentinel_is_a_prompt a_long_traced_command_never_becomes_a_prompt a_password_is_dropped_when_the_command_has_ended a_password_is_sent_when_sudo_is_still_waiting a_failed_sudo_leaves_no_record an_authorized_sudo_leaves_a_record the_sudo_check_does_not_end_a_shell_with_errexit a_sudo_edit_uses_the_authorized_shell; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `cargo test --lib a_traced_sentinel 2>&1 | grep -c 'a_traced_sentinel_is_not_a_prompt \.\.\. ok'` prints `1`.
3. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

The reviewer drives a real chat in a throwaway HOME with a fake `sudo` on `PATH`: `set -x`, then two sudo commands in one shell.

## Authorizations

- The new test file and its module line. A hygiene allowlist line, only per Fact 9. No new dependency. No IPC or shell-host protocol change.

## Out of scope

- Resetting `set -x` or `set -e` between commands, and every other cause of a new shell: phase 02d.
- A sudo command with `wait: false`, which has nobody to answer its prompt: phase 02d.
- Old recordings and shell histories.

## Update Log

### Update — 2026-12-21 07:30 (started)

Work has begun. Task list, in edit order:

1. `classify_prompt` in `src/daemon/utils/sudo.rs` — a traced sentinel is not a prompt; tests `a_traced_sentinel_is_not_a_prompt`, `a_real_prompt_after_a_traced_sentinel_is_a_prompt`, and the cut-first-line handling with `a_long_traced_command_never_becomes_a_prompt`.
2. `src/shell/client_read.rs` — take in waiting frames after the answer, before writing it; tests `a_password_is_dropped_when_the_command_has_ended`, `a_password_is_sent_when_sudo_is_still_waiting`.
3. The record in `src/shell/session.rs` and `src/daemon/executor/shell_exec.rs` — record only a real authorization via `sudo_ok_probe`; tests `a_failed_sudo_leaves_no_record`, `an_authorized_sudo_leaves_a_record`, `the_sudo_check_does_not_end_a_shell_with_errexit`.
4. The sudo edit in `src/daemon/executor/file_ops/ops.rs` (pick shared via `dispatch_foreground.rs`) — test `a_sudo_edit_uses_the_authorized_shell`.
5. DoD commands and the four mutation checks; end-to-end evidence entry.

### Update — 2026-12-21 (session takeover: complete, awaiting review)

The executor run `4a0664f7` ended `hard_fail` (100 read-only turns in a row, no source edit). The architect session took the phase over.

**What changed**

1. `classify_prompt` counts the sentinel only on a line that does not name `SUDO_PROMPT=` before it. The read loop's offered window no longer starts inside a line.
2. An answer is held for 50 ms (`ANSWER_HOLD`) while the loop reads the frames that came in as the user typed. If the end marker is among them, the answer is dropped.
3. After a sudo command ends, `refresh_sudo_ok` asks sudo itself (`sudo -n -v`, answer read from the output) and sets or clears the record. It runs after the command's output is indexed. A cancelled password prompt clears the record too.
4. A sudo edit picks a shell where sudo is authorized on that host: the session's own first, then the edit tool's.

The check was `sudo -n true`. It is `sudo -n -v` now, which runs nothing as root and also works for a user who may run only some commands.

**Red first** (the nine tests on the old code): `a_traced_sentinel_is_not_a_prompt`, `a_long_traced_command_never_becomes_a_prompt` (asked 81 times), `a_password_is_dropped_when_the_command_has_ended`, `a_failed_sudo_leaves_no_record` and `the_sudo_check_does_not_end_a_shell_with_errexit` failed. `a_real_prompt_after_a_traced_sentinel_is_a_prompt`, `a_password_is_sent_when_sudo_is_still_waiting` and `an_authorized_sudo_leaves_a_record` passed: they pin what must stay. `a_sudo_edit_uses_the_authorized_shell` was written with the new function, so mutation 6 is its red.

**Mutations** (each: named test FAILED, file restored and `cmp`-confirmed)

| # | Mutation | Failed test |
|---|---|---|
| 1 | `classify_prompt` back to `contains` | `a_traced_sentinel_is_not_a_prompt` |
| 2 | the cut first line counts again | `a_long_traced_command_never_becomes_a_prompt` |
| 3 | the answer is not held | `a_password_is_dropped_when_the_command_has_ended` |
| 4 | the record is set without the check | `a_failed_sudo_leaves_no_record` |
| 5 | the check returns sudo's exit code | `the_sudo_check_does_not_end_a_shell_with_errexit` |
| 6 | only the edit tool's shells are considered | `a_sudo_edit_uses_the_authorized_shell` |

Each run: `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4863 filtered out`.

**Gates:** fmt, build, clippy and test all exit 0; lib `4854 passed; 0 failed; 10 ignored`, every `test result:` line `ok`.

**Live** (throwaway HOME, GLM, a fake `sudo` on `PATH` with one ticket per terminal): after `set -x`, `sudo id -u` asked for the password once; `sudo echo second-run` asked for nothing; then, with the ticket removed and sudo giving up after 6 s, a password typed 8 s in was dropped (0 occurrences in the shell's recorded output). All four commands ran in one shell, `s0`.

**Verification deviations:** the live check used a fake `sudo`, never the real one.

### Update — 2026-12-21 (independent review: bounced, fixed by the same takeover)

An independent review of `b4c24aec` found nine things. The gates and criteria passed. Fixed here:

| # | Severity | Finding | Fix | Test |
|---|---|---|---|---|
| 1 | major, regression | a second prompt that came while the user typed was swallowed (`sudo a \| sudo b`) | output that arrives during the hold is offered after the answer is typed | `a_second_prompt_is_asked_after_the_first_answer` |
| 2 | major, regression | a failed sudo edit ended a session shell with `set -e` on, and changed its positional parameters | the edit is one subshell that ends with success | `a_failed_root_edit_leaves_the_shell_as_it_was` |
| 3 | major, older | after a Ctrl-C from another client no end marker comes, and the password was typed at the prompt | a local shell that is editing a line is asked for no password (`PromptReply::Unwanted`) | `a_password_is_not_typed_after_the_command_was_interrupted` |
| 4 | minor | a backlog longer than 50 ms outlived the hold | the hold lasts until the output has been quiet for 50 ms, 2 s at most | `a_password_is_dropped_when_the_command_has_ended` (with a backlog) |
| 5 | minor | the check ran after commands with no sudo in them, and with `sudo_window = 0` | neither now; the check waits 3 s, not 5 s | `a_command_without_sudo_leaves_the_record_alone` |
| 6 | minor | a dumped environment (`'SUDO_PROMPT': '…'`) was taken for a prompt | any line that names `SUDO_PROMPT` before the sentinel is skipped | `a_traced_sentinel_is_not_a_prompt` |
| 7 | minor | a cancelled prompt cleared a good record | it leaves the record alone. At worst the record is stale, and sudo itself then asks | — |
| 8 | minor | a busy shell gave a sudo edit misleading advice | its own wording | `a_root_edit_error_keeps_each_branch_meaning` |
| 9 | nit | stale comments | corrected | — |

**Left as it is, and why**

- Finding 3 on a remote or sandbox shell: the local terminal always looks like a line editor there, so nothing here can tell. It takes a Ctrl-C from another client while the password panel is up.
- Two prompts in one chunk are still answered once, as before this phase.
- `printenv SUDO_PROMPT` in a sudo command still reads as a prompt. The hold drops the answer when that command has ended.
- "Permission denied" in a sudo command's output cancels the command. It is older, and moves to phase 02d.

**Mutations 7–13** (one per fix above, in the order 1, 4, 3, 2, 5, 8, 6): each failed its named test (`0 passed; 1 failed`), and each file was restored and `cmp`-confirmed.

**Changed tests:** `run_command_with_prompts_answers_a_prompt` and `…_offers_only_output_after_the_last_answer` printed the end marker 50 ms after the prompt, answered or not. They wait for the answer now; no assertion changed.

**Gates:** all four exit 0; lib `4858 passed; 0 failed; 10 ignored`, every `test result:` line `ok`.

**Live, run again:** same result as before: one shell, one password, no question for the second sudo, and the late password dropped (0 occurrences).

### Update — 2026-12-21 (escalation)

**Chosen lever:** session takeover
**Rationale:** the executor stalled on reading (100 turns, no edit) in a phase whose edits need the read loop, the prompt callback and the shell record in mind at once. The architect had already traced that code.

### Update — 2026-12-21 (second review: one more regression, fixed)

The same reviewer checked `564abf0e` and confirmed fixes 1 to 8. The new findings:

- **Major, regression, fixed:** in `x=$(sudo id)` sudo runs in the shell's own process group, and sudo-rs reads a password in raw mode, so the shell looked like it was at its prompt and a correct password was dropped. The shell must also have no living child now (`back_at_prompt`). Test: `a_password_reaches_a_sudo_inside_a_command_substitution`, with a `sudo` program that sets the terminal as sudo-rs does.
- **Major, older, partly fixed:** in `sudo a | sudo b` the first sudo turns the echo back on while the second still reads, and the password shows in the output. Typed answers are scrubbed from the result (`an_echoed_answer_is_scrubbed_from_the_output`). The shell's own recording still holds them.
- **Minor, fixed:** a cut of the middle of a 16 MB output could lose a prompt that was not offered yet (`a_cut_keeps_the_output_that_was_not_offered_yet`).
- **Minor, older, left:** in `sudo a; sudo b`, when `a` gives up while the user types, `b` gets that answer and is then asked about again.
- **Nit, left:** a session shell with `set -E` and an `ERR` trap that exits can still be ended by a failed sudo edit. `trap - ERR` would break `dash`.

**Mutations 14–16** (the child check, the cut, and the line-editor check again): each failed its named test and was restored, `cmp`-confirmed.

**Gates:** all four exit 0; lib `4861 passed; 0 failed; 10 ignored`, every `test result:` line `ok`.

**Live, third run:** unchanged: one shell, one password for two sudo commands, the late password dropped.

### Review verdict — 2026-12-21

- **Verdict:** escalated
- **Bounces:** none by the executor; the takeover was reviewed independently twice and fixed after each review. The fixes after the second review were not reviewed again.
- **Executor:** Claude (direct), after GLM-5.3-Flash stalled
- **Scope deviations:** the subshell for the sudo edit, the offset in `OutputCutter` and the scrubbed answer were not in the spec. Each came from a review finding.
- **Calibration:** a check that asks "is anyone still waiting?" needs a test for each way of waiting. Both regressions came from a rule that was right for the plain case only.
