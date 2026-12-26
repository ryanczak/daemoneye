# M53 — Hand-off: long commands stop blocking the chat

**Goal:** A chat is never held hostage by a command. Quick commands still answer inline. A command that is still running after a short wait is handed off: it keeps running in its shell, the chat is free at once, and its result comes back on its own. A full-screen program (codex, vim, top, an agent harness) is recognised by its screen and returns as soon as it has drawn. The user can hand off a running command with one key.

**Status:** closed 2026-12-26, released as 2.25.0. Behaviour approved by the PE 2026-12-25. Scoped 2026-12-25 against `d61e2217` (2.24.0).

**Release:** 2.25.0

**Depends on:** M52 (released as 2.24.0). Builds on the M48 auto-turns, the `wait: false` completion watcher (`executor/bg_shell.rs`), the M52 running line and `bg:` lines, and the chat sandbox.

**Sources:**
- The PE (2026-12-25), while testing codex in a chat sandbox: `run_terminal_command` defaults to the foreground, so a TUI or a long script blocks the chat until it returns. The same applies to local PTY and ssh shells. The PE asked whether background should be the default.
- The architect's answer, which the PE accepted ("draft the hand-off milestone"): keep foreground as the default for quick commands, and hand off long ones instead of killing them.

## What happens today (checked 2026-12-25)

- A foreground command waits up to `timeout_secs` (default 45 s, cap 3600). Past that, `shell_exec::map_run_command_error` reports that Ctrl-C was typed into the shell. A long command either holds the turn for its whole wait or is killed.
- `interactive: true` launches a program and returns once the screen settles (up to 5 s), but `is_interactive_command` (`daemon/utils/shell.rs`) turns it on by itself only for `ssh` (with no remote command), `mosh`, `telnet`, `rlogin`, `rsh` and `screen`. For codex, vim or claude the model must set the flag.
- `wait: false` runs in a dedicated shell (or the chat sandbox). `bg_shell::await_and_notify` publishes a `[Background Task Completed]` notice addressed to the session, and the `wake` sink starts an auto-turn when the chat is idle (`[chat] max_auto_turns`, default 5).
- The shell reuse rule waits up to 1 s for a busy shell, then opens another.

## Why not background by default

Most commands finish in under a second, and the model needs their output before its next step. As `wait: false`, each one would run in a dedicated shell (losing `cd` and `export`), cost an extra model call and an auto-turn, and count against the auto-turn cap. The hand-off keeps the quick case inline and frees the chat only when a command is actually long.

## Behaviour (approved by the PE, 2026-12-25)

1. **Hand-off after a short wait.** In an interactive chat, a foreground `run_terminal_command` still running at the hand-off point is not interrupted.
   - The call returns at once: `still running in sN after 15s; its result will arrive as a [Background Task Completed] message`, with the output so far (masked, tail-capped).
   - The command keeps running in the same shell. The completion watcher publishes the usual notice to the session, and an idle chat is woken as for `wait: false`.
   - While it runs, it shows as a `bg:` line and in `top` / `status`.
   - The hand-off point is `[shells] handoff_secs` (default 15, live on reload). An explicit `timeout_secs` above it means "wait this long, then hand off". Nothing is killed for running long.
2. **Full-screen programs are recognised by the screen.** If the shell's screen switches to the alternate screen during a foreground wait, the call returns as an interactive launch does: once the screen settles (up to 5 s), with the screen named in the result. This needs no list of program names, and `interactive` still works when set.
3. **A key for the user.** While a foreground command runs, **Ctrl-B** hands it off at once. The running line shows the hint (`ctrl+b background`). This is a new additive `Request`, sent on a fresh connection like `Cancel`, so there is no `PROTOCOL_VERSION` bump.
4. **Where it does not apply.** Ghost runs and `daemoneye ask` have no chat to wake, so they keep today's wait-then-Ctrl-C. A turn cancelled before the hand-off still interrupts the command, as today. After the hand-off it belongs to the session like a `wait: false` run, and is stopped with `/stop` or `close_shell`.
5. **The prompt and descriptions say so.** `base.md` and the `run_terminal_command` description name the hand-off and the completion message, and say not to poll a handed-off command. `wait: false` stays for a command the model knows will be long.

## Phases

| Phase | Scope | Status |
|---|---|---|
| 01a | handoff-core ([phase-01a-handoff-core.md](phase-01a-handoff-core.md)): the hand-off point, the result text, the completion watcher on the same shell, `[shells] handoff_secs` | done (takeover after two stalls; escalated) |
| 01b1 | handoff-bg-line ([phase-01b1-handoff-bg-line.md](phase-01b1-handoff-bg-line.md)): a handed-off command as a `bg:` line (`InFlight.handed_off`, counted by `counters_for_session`) | done (takeover after a stall on an unrelated old test; escalated) |
| 01b2 | handoff-stop ([phase-01b2-handoff-stop.md](phase-01b2-handoff-stop.md)): `/stop` on a handed-off command (its run id in the result, a stop watcher that sends Ctrl-C) | done (one bounce, fixed by takeover; escalated) |
| 01b3 | handoff-sudo ([phase-01b3-handoff-sudo.md](phase-01b3-handoff-sudo.md)): the sudo and credential-prompt paths hand off after the prompt exchange | done (takeover after a stall; escalated) |
| 02 | handoff-tui ([phase-02-handoff-tui.md](phase-02-handoff-tui.md)): alternate-screen detection during a foreground wait, returning as an interactive launch | done |
| 03a | handoff-request ([phase-03a-handoff-request.md](phase-03a-handoff-request.md)): `Request::HandOffNow`, the per-session wake-up the hand-off races listen to | done |
| 03b | handoff-key ([phase-03b-handoff-key.md](phase-03b-handoff-key.md)): Ctrl-B in the chat sends `HandOffNow`; the running line's `ctrl+b background` hint | done (takeover after a stall on the /tmp quota; escalated) |
| 04 | prompt-and-docs ([phase-04-prompt-and-docs.md](phase-04-prompt-and-docs.md)): `base.md`, the tool description, README / CLAUDE.md / `docs/architecture.md`, and a prompt eval against `m52-11i-glm.json` | done (taken directly; eval 46/54 and 51/54 against 48/54) |
| 05a | live-close-fixes ([phase-05a-live-close-fixes.md](phase-05a-live-close-fixes.md)): the seven findings of the live session | done (taken directly; escalated) |
| 05b | background-lines ([phase-05b-background-lines.md](phase-05b-background-lines.md)): `⛭ user@host:sN <command> <elapsed>` under the spinner | done (taken directly; escalated) |
| 05 | live-close ([phase-05-live-close.md](phase-05-live-close.md)): a throwaway-HOME chat driving a long script, a TUI and Ctrl-B, then the 2.25.0 release | done |

## Exit criteria

- In an interactive chat, a foreground command running past `[shells] handoff_secs` returns with the shell id and keeps running. Its result arrives as a completion notice that wakes an idle chat. Nothing is interrupted for running long.
- A foreground command that switches to the alternate screen returns once its screen settles, without `interactive` set.
- Ctrl-B during a running foreground command hands it off at once. The chat is usable straight away.
- Ghosts and `daemoneye ask` behave as in 2.24.0. A quick command's result is unchanged.
- A handed-off command shows as a `bg:` line and in `top`, and `/stop` stops it.
- All four gates are green. The live close drives each case in a throwaway HOME, and the prompt eval does not fall below `m52-11i-glm.json` (48/54) on GLM-5.3-Flash.

## Notes

- Out of scope: changing the `wait: false` contract, ghost run rules (they fold into the software-factory milestone), and a per-command hand-off override in `[approvals]`.
- The software-factory milestone (PE, 2026-12-24) follows M53. It will run long agent sessions in shells and relies on the hand-off. DaemonEye as an MCP server is after it, unless the PE orders it differently.

## Retrospective (2026-12-26)

**Outcome.** Every exit criterion was met.
- The live close (phase 05) drove a quick command, a timed hand-off, a full-screen `less`, Ctrl-B, `/stop`, `ask` and a ghost in a throwaway HOME. Ghosts and `ask` behave as in 2.24.0.
- The PE checked the rest live: the double Ctrl-B inside tmux, and the hand-off in the chat sandbox and an ssh shell.
- The prompt eval on GLM-5.3-Flash scored 46/54 and 51/54 (phase 04), against the 48/54 of `m52-11i-glm.json`.

**Phases.** There were 11, counting the live close.
- Two were approved first try: 02 and 03a.
- Eight were escalated:
  - 01a, 01b1, 01b3 and 03b were taken over after stalls. 01b3 and 03b stalled on unrelated causes (an old test, the `/tmp` quota).
  - 01b2 was fixed by a takeover after one bounce.
  - 04, 05a and 05b were taken directly.
- The live session found seven issues in M53's own changes, all fixed in 05a. After the live checks the PE asked for a new background-line display, done in 05b.

**What went well.**
- Reusing the `wait: false` completion watcher kept the hand-off small. A handed-off command gets the notice, the auto-turn, `top` and `/stop` without new delivery paths.
- Detecting the alternate screen recognises full-screen programs without a list of names. In the live session `less` returned in 0.5 s.
- Phase 02 landed first try with a closed two-file list, a fixed first red test and an edit order.

**What did not.**
- Four of the first five phases stalled. The causes were the familiar ones: fact-heavy multi-file phases, plus two stalls outside the phase's own work.
- The live session found what the unit tests had not:
  - the raw PTY screen in the hand-off result;
  - the wrong elapsed time after Ctrl-B;
  - an `exit 0` logged before the exit;
  - `top`'s doubled `chat:` prefix and its `stale` mark.
  Each had a test asserting the parts in isolation, not the text a person reads.
- Ctrl-B collides with tmux's default prefix. This was found only in the live session.

**Calibration to carry.**
- A user-facing result text needs one test built from a real captured screen. 05a's `the_handoff_output_starts_after_the_begin_marker` is the model.
- Check a new chat key against tmux's and the terminal's own bindings at drafting.
- Put a mock-up of a chat line in front of the PE before building it (as M52 said). The background-line change came after the live checks.

**Carried forward.**
- #43: `daemoneye ask` has no PTY shell, so it refuses every command.
- #44: `await_agent_result` waits out its timeout on a ghost with no agent. Ghost rules fold into the software-factory milestone.
- A command with an arithmetic expansion is read as elevation (`echo $((6*7))`), and a compaction notice can report removing nothing (P3, P4 in phase 05).
