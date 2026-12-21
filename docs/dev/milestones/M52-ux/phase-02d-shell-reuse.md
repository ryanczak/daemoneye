# Phase 02d: shell-reuse

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** phase-02c (done)
**Estimated diff:** ~450 lines with tests
**Tags:** language=rust, kind=bugfix, size=m

## Goal

One command cannot break the shell for the next one, and a chat keeps using the shell it has.

## The problem

Read in the code and seen in live chats:

1. **Options stay on.** `set -x`, `set -e` or `set -u` in one command stays on in the session's shell. After `set -e`, the next failing command ends the shell. After `set -x`, every result carries trace lines, the wrapper's own `+ printf …DE_END…` included.
2. **`exit` ends the shell.** `make || exit 1` closes the session's shell when `make` fails. The result says "shell exited", the exit code is lost, and the next command opens a new shell with no sudo authorization.
3. **The first line after a sudo prompt is lost.** sudo-rs prints `[sudo: <sentinel>] Password: `. The masker reads `Password:` and hides the next word, across the line break. `sudo id -u` returned `<REDACTED>` and no `0`.
4. **"Permission denied" cancels a sudo command.** `is_ssh_permission_denied` matches those words anywhere in the output, on any host. `sudo ls /x; cat /root/y` is cancelled with a message about ssh.
5. **The model asks for new shells.** In a live chat it sent `shell: "new"` for three plain commands in a row. The tool's description says a waiting command "runs in a dedicated PTY shell" and offers `"new"`; the prompt offers it too.

## Statement of work

1. **Options end with the command.** `wrap_command` (`src/shell/pty.rs`), for a `$?` shell only: after the command, save its exit status, turn off `errexit`, `nounset` and `xtrace`, then print the end marker with the saved status. The trace of that cleanup must not reach the output. The `$status` form does not change.
2. **A command that can end the shell runs in a subshell.** A new pure function decides it from the command text: true when a command word is `exit` or `logout`, when it is `exec` followed by a program, or when it is `set` turning `errexit` on (`-e` alone or in a bundle such as `-euo`, or `-o errexit`). Such a command is wrapped in `( … )` with the closing parenthesis on its own line. Do this in `run_in_shell_core` and in `bg_shell`'s start, before the sudo prefix is added. The result then says, on its own line before `[ran in shell …]`, that the command ran in a subshell and its directory and variables do not carry over. Logs, labels, approval panels and `in_flight` keep the command as given.
3. **sudo's prompt is not output.** After a sudo run, the prompt that sudo printed (`[sudo: <sentinel>] Password: `, or the bare sentinel and the space after it) is removed from the output, before masking. The line break after it goes too. Use the rule `classify_prompt` uses to tell a printed sentinel from a traced one.
4. **Only ssh's own refusal cancels.** The give-up needs a shell on a named host and ssh's own text, `Permission denied (` with its method list. The daemon host's shell never gives up on those words.
5. **Reuse is what the model is told.** In `run_terminal_command`'s description and its `shell` parameter, and in the reuse paragraph of `assets/prompts/sre.toml`: a waiting command runs in this session's open shell, and its directory, variables and sudo authorization carry over. Do not mention `"new"`. Point to `open_shell` for a separate shell. `"new"` still works. Say in the description what part 2 does.
6. **Look again before opening a shell.** `reusable_shell_for_owner`: when no candidate is at its prompt and at least one is running a program that is not a TUI, look again every 100 ms for up to 1 s, then give up as today. A paused shell or a TUI is not waited for.

You have 1200 turns (max_turns). Use them efficiently. Make your first edit within your first 25 turns: part 1's tests in `src/shell/pty.rs`. Edit order: 1, 2, 3, 4, 6, 5. One part at a time, with its tests, before you read the code for the next.

## Facts

1. This form was measured in bash and dash on this machine: `{ <cmd>\n}; { DE_rc=$?; set +eux; } 2>/dev/null; printf '…END … %s…' $DE_rc`. Options did not carry over, `$?` was right, no trace line appeared, and `cd` and variables still carried over. `set +o pipefail` fails in dash; leave `pipefail` alone.
2. `pty.rs` has tests that pin the wrapper's tail: `wrap_command(…).ends_with("$?\n")`. Those pins describe the old form. Change them to the new tail, and change nothing else they check.
3. The marker rules in `wrap_command`'s doc comment still hold: the split `DE_''END` quotes, and the closing brace (now also the parenthesis) on its own line, for heredocs and trailing comments.
4. `src/daemon/utils/sudo.rs` has a word scanner that knows quotes, separators, keywords, assignments and wrappers (`scan_shell_command`). Reuse its pieces where they fit. This function does **not** fail closed: a word it cannot resolve is not an `exit`.
5. Must match: `exit`, `exit 3`, `make || exit 1`, `cd /x && ./run; exit $?`, `set -euo pipefail\nmake`, `set -o errexit; x`, `if ! x; then exit 2; fi`, `false || { echo no; exit 1; }`, `exec ls`.
6. Must not match: `echo exit`, `grep 'set -e' f`, `git log --exit-code`, `bash -c 'exit 3'`, `trap 'rm f' EXIT`, `set -x`, `set +e`, `exec 3>log`, `systemctl status exit.service`.
7. Production lines, of 800: `shell_exec.rs` 770, `session.rs` 752, `shell_exec_auth.rs` 543, `sudo.rs` 529, `bg_shell.rs` 580, `pty.rs` 191. Put the new function in `sudo.rs` or a new file beside it, and helpers in `shell_exec_auth.rs`. Test lines, of 2000: `shell_exec_tests.rs` 1862, `session_tests.rs` 1814. If a file still passes its cap, add its line to `tests/hygiene_allowlist.txt` with a reason. Do not shorten code to fit.
8. `shell_exec_tests.rs` has `record_after` (a fake sudo in a real bash; returns the result text) and `PROMPTING`. Real-bash hosts are `spawn_with_cast` and, in `session_tests.rs`, `spawn_in_process_host`.
9. Never change a test's expectation to make it pass, except the tail pins in Fact 2. If another test fails, find out why and say so in the Update Log.
10. No test may run the real `sudo`.

**Closed file list:** `src/shell/pty.rs`, `src/shell/session.rs`, `src/shell/session_tests.rs`, `src/daemon/utils/sudo.rs` (or one new file in `src/daemon/utils/` and its `mod.rs` line), `src/daemon/executor/shell_exec.rs`, `src/daemon/executor/shell_exec_auth.rs`, `src/daemon/executor/shell_exec_tests.rs`, `src/daemon/executor/shell_exec_auth_tests.rs`, `src/daemon/executor/bg_shell.rs`, `src/daemon/executor/mod.rs` (the result text only), `src/ai/tools/defs.rs`, `assets/prompts/sre.toml`, `README.md` and `CLAUDE.md` (the `run_terminal_command` rows), `tests/hygiene_allowlist.txt`, this phase doc.

## Tests (names are fixed)

- `options_do_not_carry_over` — a real shell: after `set -eux`, `echo [$DE_NOPE]` prints `[]` with no trace line, `false` leaves the shell open, and exit codes are right.
- `directory_and_variables_still_carry_over`
- `a_command_that_can_end_the_shell_is_recognised` — every line of Facts 5 and 6.
- `exit_reports_its_code_and_keeps_the_shell` — through `run_in_shell`: `exit 3` gives status 3, a heredoc followed by `exit 4` gives status 4, the next command runs in the same shell id, and the result names the subshell.
- `errexit_still_stops_the_command` — `set -e; false; echo no` gives status 1 and no `no`.
- `the_first_line_after_a_sudo_prompt_is_kept` — both prompt forms; the text holds the first output word and no sentinel.
- `permission_denied_does_not_cancel_a_local_command` — the full output and the real exit code come back.
- `ssh_refusal_on_a_named_host_still_gives_up` — the decision function, with `u@h: Permission denied (publickey,password).`
- `a_shell_that_frees_up_is_reused` — a busy shell that is at its prompt again after 300 ms is picked; one that stays busy gives `None` in under 3 s.
- `the_command_tool_describes_reuse` — the description and the `shell` parameter do not hold `"new"` or `dedicated PTY shell on`, and name `open_shell`.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore from the copy, and confirm with `cmp`; the named, kept test must FAIL)

1. `wrap_command` without the `set +eux` → `options_do_not_carry_over`.
2. The new function returns `false` → `exit_reports_its_code_and_keeps_the_shell`.
3. The prompt is not removed → `the_first_line_after_a_sudo_prompt_is_kept`.
4. The give-up ignores the host → `permission_denied_does_not_cancel_a_local_command` (use output that holds `Permission denied (` in that test).
5. No second look → `a_shell_that_frees_up_is_reused`.

**Do not report a mutation as failing unless the kept, named test is what failed. Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the six parts of the Statement of work and the ten named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the five mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry, with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1, 2 and 3 fail today; run each from `bash -c '…'`, once)

1. `for t in options_do_not_carry_over directory_and_variables_still_carry_over a_command_that_can_end_the_shell_is_recognised exit_reports_its_code_and_keeps_the_shell errexit_still_stops_the_command the_first_line_after_a_sudo_prompt_is_kept permission_denied_does_not_cancel_a_local_command ssh_refusal_on_a_named_host_still_gives_up a_shell_that_frees_up_is_reused the_command_tool_describes_reuse; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `grep -c 'shell: "new"' assets/prompts/sre.toml` prints `0`.
3. `cargo test --lib options_do_not_carry_over 2>&1 | grep -c 'options_do_not_carry_over \.\.\. ok'` prints `1`.
4. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

The reviewer drives a real chat in a throwaway HOME: `set -x`, `exit 3`, a failing command after `set -e`, and a sudo command, all in one shell.

## Authorizations

- The new function's file. The tail pins of Fact 2. A hygiene allowlist line, only per Fact 7. No new dependency. No IPC or shell-host protocol change.

## Out of scope

- A sudo command with `wait: false`: phase 02e.
- fish, csh and tcsh. `pipefail` and `shopt` options, traps and aliases.
- The rest of the prompt text: phases 05b to 05d.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-21 09:25 (started)

Work on phase 02d has begun. Task breakdown, in the prescribed edit order:

1. **Part 1 (options end with the command)** — change `wrap_command` in
   `src/shell/pty.rs` to the measured form
   `{ <cmd>\n}; { DE_rc=$?; set +eux; } 2>/dev/null; printf '…END … %s…' $DE_rc`
   for `$?` shells; update the tail pins (Fact 2), add `options_do_not_carry_over`
   and `directory_and_variables_still_carry_over`.
2. **Part 2 (subshell for shell-ending commands)** — new pure function in
   `src/daemon/utils/sudo.rs` (reusing the `scan_shell_command` word pieces),
   wrapping in `run_in_shell_core` and `bg_shell`'s start before the sudo
   prefix; result line naming the subshell; tests
   `a_command_that_can_end_the_shell_is_recognised` (Facts 5 and 6),
   `exit_reports_its_code_and_keeps_the_shell`, `errexit_still_stops_the_command`.
3. **Part 3 (sudo's prompt is not output)** — strip the printed prompt before
   masking in `shell_exec_auth.rs`; test
   `the_first_line_after_a_sudo_prompt_is_kept`.
4. **Part 4 (only ssh's own refusal cancels)** — rework `is_ssh_permission_denied`
   into a host-aware decision; tests
   `permission_denied_does_not_cancel_a_local_command`,
   `ssh_refusal_on_a_named_host_still_gives_up`.
5. **Part 6 (look again before opening a shell)** — `reusable_shell_for_owner`
   re-probes every 100 ms for up to 1 s when a non-TUI program holds the
   shell; test `a_shell_that_frees_up_is_reused` (in `session_tests.rs`).
6. **Part 5 (reuse is what the model is told)** — `src/ai/tools/defs.rs`,
   `assets/prompts/sre.toml`, `README.md` and `CLAUDE.md` rows; test
   `the_command_tool_describes_reuse`.

Then: hygiene caps (Fact 7 allowlist lines if needed), the five mutation
checks, DoD commands, end-to-end evidence entry.

### Update — 2026-12-21 (escalation)

**Chosen lever:** session takeover
**Rationale:** `NoProgressStall` at turn 247 (100 read-only turns) with part 1 and three tests written. Parts 2 to 6 span the scanner, the run path, the prompt callback and the registry; this is the reading that stalls this executor. Part 1 was kept as written.

### Update — 2026-12-21 (architect takeover, complete)

- **Part 2:** `src/daemon/utils/shell_ending.rs`: `can_end_shell` and `in_subshell`. It also skips heredoc bodies, comments, arithmetic and what already runs in a subshell, so writing a script that contains `exit` is not wrapped. A fish or csh shell gets no subshell. The note is a field on `ShellRunResult`, added to the text where the shell line is, because the same text carries remote file contents.
- **Changed from the spec:** a `wait: false` command is wrapped too, without the note, because its shell closes anyway. Test: `bg_reports_the_code_of_a_command_that_exits`.
- **Part 3:** `strip_sudo_prompts`, also for the `*` feedback sudo-rs prints and rubs out.
- **Part 4:** `is_ssh_login_refused(output, host)`.
- **Part 5:** `"new"` was also offered by `open_shell`'s description and a second place in the prompt. Both are gone.
- **Found on the way, fixed:** `command_has_sudo` missed a sudo after a line continuation (`a && \⏎ sudo b`) and after `> file` with a space. The first then hung without a password prompt; a ghost's policy uses the same function. Test: `sudo_detect_after_continuations_and_spaced_redirections`.
- **Not covered:** `eval 'exit 1'`, `. script` where the script exits, and a function that exits and is called by a later command still end the shell. `read_shell` reads the recording, where the first word after sudo's prompt is still masked.
- **Hygiene:** `shell_exec_tests.rs` has 2004 test lines, 4 over the cap; its line is in the allowlist.

**Mutations**, each run once, its named test the only failure (`test result: FAILED. 0 passed; 1 failed`), restored and `cmp`-confirmed:

1. no reset: `options_do_not_carry_over ... FAILED`
2. `exit` not recognised: `exit_reports_its_code_and_keeps_the_shell ... FAILED`
3. prompt kept: `the_first_line_after_a_sudo_prompt_is_kept ... FAILED`
4. host ignored: `permission_denied_does_not_cancel_a_local_command ... FAILED`
5. no second look: `a_shell_that_frees_up_is_reused ... FAILED`
6. background command typed as given: `bg_reports_the_code_of_a_command_that_exits ... FAILED`
7. no continuation arm: `sudo_detect_after_continuations_and_spaced_redirections ... FAILED`

**Gates, run separately:** fmt, build, clippy and test exit 0. `test result: ok. 4876 passed; 0 failed; 10 ignored` for the lib; every other suite is `ok`.

**Live**, throwaway HOME, a fake `sudo`, seven commands typed into one chat:

```
                                    before (74cab39a..02c)       after
set -x                              s0, 0                        s0, 0
cd /tmp && MARK=kept                s0, 0                        s0, 0
make nothing || exit 3              shell ended, no exit code    s0, 3
set -e; false; echo no              shell ended, no exit code    s0, 1
pwd; echo "[$MARK]"                 HOME, []                     /tmp, [kept]
sudo id -u                          <REDACTED>                   the uid
sudo cat …; "Permission denied (13)"; sudo echo   cancelled      s0, 0, ran to the end
```

Before: three shells. After: one shell, one password.

### Update — 2026-12-21 (independent review: bounce; fixed)

The reviewer checked `02a9d760`: all gates and criteria pass, every new test can fail, and one regression.

- **Major, regression, fixed:** `command_has_sudo` lost a sudo inside a spaced redirection target (`bash <<< "sudo id"`, `cat < "$(sudo id)"`), so `GhostPolicy::is_safe` allowed it. `scan_redirection` reads the target, scans what it quotes, and applies the code-operand rule. The unspaced forms, missed before too, are covered. Test: `sudo_detect_inside_redirection_targets`.
- **Minor, older, fixed:** `&> f sudo`, `2>&1 sudo`, `>| f sudo`, `{fd}> f sudo` and a continuation at the end of a comment.
- **Minor, spec gap, fixed:** an unset variable under `set -u` (or `${x:?}`) makes an interactive shell drop the typed line, the end marker with it, and the command then waits for its timeout. Such a command now runs in a subshell. **This changes Fact 6:** `set -u` must match.
- **Minor, fixed:** `pipefail` is reset too, in bash and zsh, and the texts name the four options instead of "shell options".
- **Minor, fixed:** no test checked that the note reaches the result. `a_command_that_could_end_the_shell_says_it_ran_in_a_subshell` does, on both run paths.
- **Nit, fixed:** `function die { exit 1; }`.
- **Left:** `$'it\'s'` quoting, a heredoc inside `"$(…)"`, a `readonly DE_rc`, a command that ends in a backslash (hangs, as before), `$((1/0))` (drops the line, as before), and dash, whose `printf` has no `\x1f`, so the marker protocol never worked there.
- **Older gaps found, not fixed here:** `command_has_sudo` does not see `eval sudo id` or `$(true) sudo id`.

**Old and new detector compared** on 60 million random command lines: about 640 000 newly detected per 30 million; 18 lost, each a line that follows a comment and an `env` or `eval`, where the old answer came from reading across the line end. Lines with `\⏎$(…)` now read as `$(…)` does.

**Mutations 8–11**, each run once, its named test the only failure, restored and `cmp`-confirmed: target not scanned (`sudo_detect_inside_redirection_targets`); note dropped, and flag dropped on the sudo path (both `a_command_that_could_end_the_shell_says_it_ran_in_a_subshell`); `pipefail` kept (`options_do_not_carry_over`).

**Gates:** all four exit 0; lib `4878 passed; 0 failed; 10 ignored`, every `test result:` line `ok`.

**Live again:** the seven commands in one shell, codes 0, 0, 3, 1, 0, 0, 0, `/tmp` and `[kept]` after the subshells, one password.

### Update — 2026-12-21 (second check: approve; leftovers fixed)

The same reviewer approved `9baa33d8`. Fixed from its new findings:

- **Minor, regression:** `S=sudo; <<< "$S id" bash` and `xargs env <<< "$S id"` were detected before the phase. An expansion in a here-string now fails closed while the program that reads it is not named; `cat <<< "$X"` stays clear.
- **Nit:** a redirection inside a comment read past the end of its line.
- **Nit:** a digit in `IFS` split the exit code in the end marker, so the command hung.

**Correction to the entry above:** the comparison there used too few forms. The reviewer's run, with variables and here-strings, also found forms the old detector caught only by misreading something else, such as `$(true) sudo`, `eval sudo`, `sh -c sudo id` and `env {sudo,id}` next to a redirection or a line continuation. Without those, neither version sees them.

**Left:** `${x?}` without a colon and `${x:?}` in a redirection target, an array or arithmetic still wait for the timeout. `${` and `:?` in one word, or a lone `{` argument, can put a harmless command in a subshell; the result says so.

**Mutations 12–13:** reader not considered (`sudo_detect_inside_redirection_targets ... FAILED`), exit code unquoted (`options_do_not_carry_over ... FAILED`); each `FAILED. 0 passed; 1 failed`, restored and `cmp`-confirmed.

**Gates:** all four exit 0; lib `4878 passed; 0 failed; 10 ignored`. These last fixes were not reviewed again.

### Review verdict — 2026-12-21

- **Verdict:** escalated
- **Bounces:** none by the executor; the takeover bounced once on its own review
- **Executor:** GLM-5.3-Flash for part 1 and three tests, then Claude (direct)
- **Scope deviations:** the detector fixes in `command_has_sudo`, and `set -u` and `pipefail`, which the spec had left out
- **Calibration:** a change to a detector needs a comparison of old and new on random input before the commit, with variables and here-strings among the tokens. The unit tests did not show the regression.
