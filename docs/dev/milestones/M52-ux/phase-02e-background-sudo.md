# Phase 02e: background-sudo

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** phase-02d (done)
**Estimated diff:** ~250 lines with tests
**Tags:** language=rust, kind=bugfix, size=s

## Goal

A `wait: false` command that needs sudo gets its password when it starts, and one that asks later ends with a clear message.

## The problem

A background command runs in its own new shell. sudo keeps an authorization per terminal, so the one from the session's shell does not count there. The reader of a background command (`spawn_command`) never answers a prompt. `sudo apt upgrade` with `wait: false` therefore sits at sudo's prompt until sudo gives up, and the user never sees a question.

## Design

The background run keeps the whole existing password path, `run_sudo_command`, inside its spawned task. It talks to the user through a small relay client whose other end is held by the tool call. The tool call serves the relay for a short time after the start, then returns. A prompt after that reads EOF from the relay, which `credential_round_trip` already turns into a give-up.

## Statement of work

1. **A relay client** in `src/daemon/executor/client.rs`: `relay_client()` returns a pair. One half implements `ToolClient` and is owned (`Send + 'static`): `send` passes the frame to the other half, `read_reply` waits for a line from it, and both report a closed peer as the live client does (`send` an error, `read_reply` `Ok(0)`). The other half has `serve(&mut self, client, quiet)`: it forwards frames to the real client and reply lines back, and returns when no frame came for `quiet` and no reply is owed, or when the first half is dropped. A failed or EOF read from the real client closes the relay.
2. **The start.** In `src/daemon/executor/bg_shell.rs`, `finish_start` takes an optional relay client and the prompt id. With one, the task runs `run_sudo_command` and delivers its result on the same `CommandHandle`. Without one, nothing changes.
3. **The arm.** In `dispatch_background.rs`, `start_approved`: when the chat is **not** sandboxed and `command_has_sudo(cmd)`, start with a relay and serve it for 2 s of quiet (a named constant) before the `ToolResult` is sent. A relay that ends because the command ended is fine; the reply text stays as it is.
4. **The late prompt.** In `await_and_notify`, an error whose chain holds `PromptGivenUp` is a known end: the shell is closed, and the completion message says that the command stopped at a password prompt and did not go on. It does not say that the command may still be running. The message tells the model what to do: put the sudo command first, or run it with `wait: true`.
5. **The texts.** `run_terminal_command`'s description and the `wait=false` part of `assets/prompts/sre.toml`: a background sudo asks for its password right after the start, so sudo must come first in the command.

You have 1200 turns (max_turns). Use them efficiently. Make your first edit within your first 20 turns: the relay client and its test in `client.rs`, which need nothing else. Edit order: 1, 2, 3, 4, 5.

## Facts

1. `ToolClient`, `NoClient` and `StreamClient` are in `client.rs`. Two `tokio::sync::mpsc` channels are enough for the relay.
2. `run_sudo_command` and `SudoPromptArgs { id, client }` are in `shell_exec_auth.rs` / `shell_exec.rs`, `pub(super)` there. `client` is a borrow, so the task owns the relay client and borrows it. It strips sudo's prompts from the output and scrubs a typed password. Pass `"local"` and `true` for the host and the local shell.
3. The typed command goes through `in_subshell` first, as `finish_start` does today.
4. `CommandHandle { outcome, nonce }` is in `src/shell/client.rs`. Nothing outside a log needs its `nonce`: the index uses the outcome's own.
5. `spawn_command` reports a socket it cannot reach at once, and `finish_start` then removes the shell. With a relay the connect happens in the task. Check the socket first (`crate::shell::status`), and roll back the same way.
6. A password read waits up to `USER_PROMPT_TIMEOUT`. The quiet time must not end while a question is with the user.
7. Fake sudos, as shell functions in a real bash, are `PROMPTING` and `SILENT` in `shell_exec_tests.rs`; an in-process host is `spawn_in_process_host` in `bg_shell.rs`'s tests. A test can put the function definition in front of the command, in the same line.
8. Production lines, of 800: `client.rs` 96, `bg_shell.rs` 585, `dispatch_background.rs` 220. `shell_exec_tests.rs` is at its limit; put no test there.
9. Never change a test's expectation to make it pass. No test may run the real `sudo`.

**Closed file list:** `src/daemon/executor/client.rs`, `src/daemon/executor/bg_shell.rs`, `src/daemon/executor/dispatch_background.rs`, `src/daemon/executor/shell_exec.rs` and `shell_exec_auth.rs` (visibility only), `src/ai/tools/defs.rs`, `assets/prompts/sre.toml`, `README.md` and `CLAUDE.md` (the `run_terminal_command` rows), `tests/hygiene_allowlist.txt`, this phase doc.

## Tests (names are fixed)

- `a_relay_carries_a_question_and_its_answer` — both directions, then the quiet time ends `serve`.
- `a_relay_waits_for_an_owed_reply` — with a paused clock, a reply that comes after 60 s still arrives.
- `a_dropped_relay_reads_eof`
- `a_background_sudo_asks_for_its_password` — through the start with a relay: one question, the answer reaches the fake sudo, the outcome holds its output and exit code 0, and the output holds no sentinel.
- `a_late_background_sudo_is_stopped_and_says_so` — `sleep 1` and then a prompting sudo, with a served time shorter than that: the notice says it stopped at a password prompt, does not say "may still be running", and the shell is closed.
- `a_background_command_without_sudo_starts_as_before` — no relay, no added wait.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore from the copy, and confirm with `cmp`; the named test must FAIL)

1. `serve` ignores the owed reply → `a_relay_waits_for_an_owed_reply`.
2. The task gets `NoClient` in place of the relay → `a_background_sudo_asks_for_its_password`.
3. `PromptGivenUp` handled as any error → `a_late_background_sudo_is_stopped_and_says_so`.

**Do not report a mutation as failing unless the named test is what failed. Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the five parts of the Statement of work and the six named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the three mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry, with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1 and 2 fail today; run each from `bash -c '…'`, once)

1. `for t in a_relay_carries_a_question_and_its_answer a_relay_waits_for_an_owed_reply a_dropped_relay_reads_eof a_background_sudo_asks_for_its_password a_late_background_sudo_is_stopped_and_says_so a_background_command_without_sudo_starts_as_before; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `cargo test --lib a_background_sudo_asks 2>&1 | grep -c 'a_background_sudo_asks_for_its_password \.\.\. ok'` prints `1`.
3. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

The reviewer drives a real chat in a throwaway HOME: a background sudo that asks at once, and one that asks late.

## Authorizations

- A hygiene allowlist line, only if a file passes its cap, with a reason. No new dependency. No IPC or shell-host protocol change.

## Out of scope

- Sandboxed background commands, ghosts, and remote hosts.
- Asking the user after the tool call has returned.
- A command that finds its own sudo later, such as a script that calls sudo inside: `command_has_sudo` does not see it.

## Update Log

<!-- entries appended below this line -->

### Escalation — 2026-12-21 (hard_fail, session takeover)

The executor stopped at 100 read-only turns (`NoProgressStall`) with no edit. The architect took the phase over.

### Update — 2026-12-21 (Claude, direct)

**Built as designed**, with these differences:

- `RelayServer::serve` also ends when the task stops waiting for an answer, so a user who never answers does not hold the tool call. Extra test: `a_relay_ends_when_the_task_gives_up_on_the_answer`.
- `start_approved` starts the completion watcher before it reports a failed `ToolResult` send. The call now waits longer, so a client can be gone by then, and the shell and its outcome would have been lost.
- `CommandHandle.nonce` is gone; nothing read it.
- Password bytes in the relay are `Zeroizing`.

**Mutations**, each run once, restored and `cmp`-confirmed, each `FAILED. 0 passed; 1 failed`:

1. `serve` stops waiting for an owed reply: `a_relay_waits_for_an_owed_reply ... FAILED`
2. nobody serves the relay: `a_background_sudo_asks_for_its_password ... FAILED`
3. `PromptGivenUp` as any error: `a_late_background_sudo_is_stopped_and_says_so ... FAILED`

**Gates:** all four exit 0; lib `4885 passed; 0 failed; 10 ignored`, every `test result:` line `ok`.

**Live chat** (throwaway HOME, a stand-in `sudo`): `sudo id -u && sleep 3 && echo early-done` with `wait: false` asked for the password at once, returned after the answer, and its completion came with exit code 0. `sleep 6; sudo echo late-done` stopped at the prompt; the model reported that and offered `wait: true`.

**Known limit:** the output that came before a late prompt is not kept, as in the foreground when a prompt is given up. The message says that this part of the command has run.

### Update — 2026-12-21 (independent review: bounce; fixed)

The reviewer checked `041a7b2f` with fake sudos. All findings are about the new code unless said otherwise.

- **Major, fixed:** one wrong password ended the command, because PAM waits about two seconds before sudo asks again. The wait after an answer is now 4 s.
- **Major, fixed:** `PromptGivenUp` does not mean that nothing runs. The original sudo exits on the Ctrl-C and the shell goes on with the line; only sudo-rs ends it. The shell is now closed only when it is back at its prompt. Otherwise it stays open, and the message says that the rest may still be running. The message no longer says "did not go on".
- **Major, fixed:** the 2 s ran while a new shell still read its startup files. They now run from the command's begin marker, with 30 s for the shell to get there.
- **Minor, older, fixed:** the output of a timed-out sudo command was neither stripped of prompts nor scrubbed of a typed password.
- **Minor, regression, fixed:** a background command is now asked about for sudo's own prompt only. Text like `x's password:` no longer stops it, and a fingerprint reader can still be touched.
- **Minor, fixed:** three behaviours had no test that could fail; two have one now.
- **Left:** no test covers that the completion watcher starts when the `ToolResult` cannot be sent, because `start_approved` starts a real shell host. A start waits up to 2 s more for any command `command_has_sudo` matches, and 4 s after a password. `su` and `doas` are not asked about, as before.

New tests: `a_relay_waits_longer_for_the_first_frame`, `a_wrong_password_is_asked_for_again`, `a_line_that_goes_on_without_its_sudo_is_not_cut_off`, `a_background_sudo_ignores_text_like_a_prompt`, `a_background_sudo_without_a_password_starts_at_once`, `a_timed_out_background_sudo_shows_no_password`, `a_dead_host_fails_the_start_of_a_background_sudo`.

### Update — 2026-12-21 (end-to-end verification)

**Acceptance criteria:** 1 prints nothing; 2 prints `1`; 3 prints `0`.

**Mutations 4–10**, each run once, restored and `cmp`-confirmed. Each result line reads `test result: FAILED. 0 passed; 1 failed`.

```text
4  2 s after an answer           a_wrong_password_is_asked_for_again ... FAILED
5  the begin is not told         a_background_sudo_without_a_password_starts_at_once ... FAILED
6  300 ms for the first frame    a_background_sudo_asks_for_its_password ... FAILED
7  every give-up is the end      a_line_that_goes_on_without_its_sudo_is_not_cut_off ... FAILED
8  every kind of prompt counts   a_background_sudo_ignores_text_like_a_prompt ... FAILED
9  a relay for every command     a_background_command_without_sudo_starts_as_before ... FAILED
10 timed-out output left as is   a_timed_out_background_sudo_shows_no_password ... FAILED
```

**Gates:** all four exit 0.

```text
test result: ok. 4892 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 207.33s
```

**Live chat**, throwaway HOME, a stand-in `sudo`, and a `.bashrc` that sleeps 3 s. The two completions as the model got them:

```text
Background command `sudo id -u && sleep 3 && echo early-done` (run e846bd7e558b4343, shell s0) finished with exit code 0.
1000
early-done
Background command `sleep 6; sudo echo late-done` (run d1ea2ae2ffc34f2a, shell s1) got no password at a prompt, so its sudo did not run: credential prompt could not be sent: it was asked for too long after the start. Put the sudo command first, or run it with wait: true.
The other parts of the command line may have run.
```

The first asked for its password once, right after the start.

### Update — 2026-12-21 (second check: approve; leftovers fixed)

The same reviewer approved `b5b5a66b`. Fixed from its new findings:

- The "may still be running" message named `read_shell`, which has no index for such a run; it now names `read_shell_screen`.
- A command that prints a lot at once can push the begin marker out of what the prompt handler sees, and the call then waited 30 s. A lot of output now counts as begun (`has_begun`, with a test).
- "Got no password" was wrong after three wrong ones; the message says "no valid password".

**Left:** a command line with a syntax error never begins, so its start waits 30 s and the run ends at the one-hour limit; the second half is older.

**Gates:** all four exit 0; lib `4893 passed; 0 failed; 10 ignored`. These last fixes were not reviewed again.

### Review verdict — 2026-12-21

- **Verdict:** escalated
- **Bounces:** none by the executor; the takeover bounced once on its own review
- **Executor:** GLM-5.3-Flash made no edit, then Claude (direct)
- **Scope deviations:** the output of a timed-out sudo command is cleaned for foreground runs too
- **Calibration:** a design with a fixed wait needs its slow cases named in the spec: a new shell's startup files and PAM's delay after a wrong password. The spec named neither.
