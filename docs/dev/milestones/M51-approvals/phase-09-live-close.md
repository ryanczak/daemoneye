# Phase 09 — live-close: the one gate in a throwaway-HOME session

**Milestone:** M51 — One approval gate
**Status:** done
**Drafted:** 2026-12-19
**Depends on:** 01–08b (done)
**Tags:** language=markdown, kind=live, size=m
**Run by:** the architect, with the PE's go-ahead ("approved, apply the wording and continue to phase 09", 2026-12-19). This is not an executor phase.

## Status history

- 2026-12-19 — drafted and started (in-progress, architect).
- 2026-12-19 — live session run; every check passes; four findings wait on the PE.
- 2026-12-19 — F1–F4 fixed in phase 10 (approved_first_try); closed (done).

## Goal

Prove M51's live exit criterion: a release build in a throwaway HOME, driven through a private tmux, shows each panel shape, `safe`, YOLO with its floor, `deny`, a reload that changes a gate, and the no-human refusal. Findings go in this doc; a finding the PE wants fixed in M51 becomes its own phase.

## Harness

- **Root** `R=/tmp/de51-live`, private tmux `/tmp/de51-emu.sock`, a headless `script` client at 180×50. Every CLI call carries `HOME=$R`; the client runs from `$R/bin/daemoneye`, never the installed one.
- **Binary:** `cargo build --release` at the phase's start, copied to `$R/bin/daemoneye`.
- **Config:** a new minimal one — `[models.default]` GLM-5.3-Flash at brain:8000 (placeholder `OPENAI_API_KEY`), `[webhook] enabled = false`, `[sandbox] enabled = false`, and no `[approvals]` table, so every gate starts at its default.
- **Evidence** comes from the session JSONL, the `approval` events in `var/log/events/` and `capture-pane`, never from the model's prose. Prompts name paths under `$R` only.
- **Teardown:** `daemoneye stop`, `tmux kill-server` on the private socket, a `/proc` `HOME=$R` scan, and the `find ~/.daemoneye -newer <marker>` leak check.

## Checks

| # | What | Pass when |
|---|---|---|
| 1 | **`safe` default.** Ask for `uname -a` and `ls $R` | No panel; an `approval` event with decision allow, source `safe` |
| 2 | **Command panel, not-safe.** Ask for `touch $R/work/a.txt` | One panel titled for `commands`, with `user@host:sN`, the not-safe line and `[Y]es / [A]pprove for … / [N]o`; **y** runs it |
| 3 | **`[A]` session grant.** A second not-safe command, answered **a**; then a third | The third runs with no panel (source `session`); `/approvals` shows `commands` from session |
| 4 | **Diff panel.** `edit_file` create then edit of `$R/work/b.txt` | The `file_edits` panel shows the styled unified diff and `+A -R` summary; Ctrl+O opens the whole diff |
| 5 | **Redirect.** A not-safe command answered with a typed message | The call is not run; the message lands as a user turn |
| 6 | **`deny`.** `daemoneye config set approvals.deletes deny` (HOME=$R), reload; ask to delete `$R/work/b.txt`; then `/approvals deletes on` | The delete is refused with the `[approvals] deletes = "deny"` text and no panel; the `/approvals` override is refused naming the config deny |
| 7 | **Reload changes a gate.** `config set approvals.commands ask`, reload; ask for `uname -a` | A panel now (no `safe`); `/approvals` shows `commands ask` from config |
| 8 | **YOLO and its floor.** `/approvals yolo on` | The warning prints; the status bar shows the red `YOLO` badge; a not-safe command runs with no panel (source `yolo`); `set_config approvals.file_edits allow` is still asked (floor line in the panel); `restart_daemon` is still asked; the denied `deletes` stays refused |
| 9 | **No human.** `daemoneye ask "run touch $R/work/c.txt"` with `commands = ask` | Refused naming the gate and how to allow it; no file; an `approval` event with outcome refused (`no_human`) |
| 10 | **doctor.** `config set approvals.yolo true`, `daemoneye doctor` | The approvals row WARNs on yolo |

## Out of scope

The executor; the sbx live contracts (M51 touches no sbx code path; the sandbox gates are covered by unit tests). Remote-host gates need a configured host and are exercised only if a check needs one.

## Update Log

### Update — 2026-12-19 (architect): the live session

Release build of `33fd35b6` in `/tmp/de51-live`, GLM-5.3-Flash at brain. Evidence was read from `capture-pane`, the `approval` events and the session JSONL.

| # | Result |
|---|---|
| 1 | **Pass.** `uname -a` and `ls` ran with no panel; two `approval` events: `allow`, source `safe` |
| 2 | **Pass.** `touch` gave the panel `matt@pinky:s0` / `run a command` / `not auto-approved: not listed as safe: touch`, answer line `[Y]es  [A]pprove for this session  [N]o  or type to redirect` under a `commands` header; **y** ran it |
| 3 | **Pass.** **a** on the next `touch`; the third ran unasked (event source `session`); `/approvals` read `commands allow (session) — granted: *`. `/approvals revoke commands` restored the panel |
| 4 | **Pass.** `edit_file` create and edit: the `file_edits` panel titled by the path, `changes: +3 -0` (bold), `@@` cyan, `+` green, `-` red, `[A]pprove for <path>`; Ctrl+O opened the transcript viewer on the whole diff, Esc returned to the panel |
| 5 | **Pass.** A typed redirect at a `touch` panel: `↩ redirecting agent with your message…`, the file was not created, the message ran as the next turn |
| 6 | **Pass** (as corrected: an `edit_file` delete is `file_edits` by the gate table; `deletes` covers `delete_script` / `delete_runbook` / `delete_agent`). `config set approvals.deletes deny`; `delete_script live51.sh` refused with no panel, `Error: delete_script is refused because [approvals] deletes = "deny".`, event `deny` / `config`; `/approvals deletes on` → `Error: deletes is set to "deny" in the config: it cannot be overridden to allow` |
| 7 | **Pass.** `config set approvals.commands ask` (live reload); `uname -a` then asked, with no not-safe line; `/approvals` read `commands ask (config)` |
| 8 | **Pass.** `/approvals yolo on` printed the warning and every grantable gate as `allow (yolo)` (`deletes` stayed `deny`), the status bar showed the red badge; a not-safe `touch` ran unasked (source `yolo`); `set_config approvals.file_edits` asked with `⚠ this gate is always asked …` and no `[A]`; `restart_daemon` asked the same way; `delete_script` still refused by config; `run_terminal_command(host: "nosuchhost")` asked under `new_hosts` with `nosuchhost is not a configured host` and the floor line. `chat --yolo` in a second window started with the badge |
| 9 | **Pass.** `ask --raw` asking for an `edit_file` create: no file, event `refused` / `no_human` on `file_edits`. (A `run_terminal_command` from `ask` is refused earlier, for having no PTY shell, as in 2.22.0) |
| 10 | **Pass.** With `yolo = true`: `WARN  approvals: yolo = true — every chat session starts in YOLO (the floor still asks)` plus a fix line; with it off: `OK  approvals: commands ask; allow: none; deny: deletes` |

Teardown: `daemoneye stop`, `tmux kill-server`; the `/proc` scan found the harness `shell-host` and its bash (shell hosts outlive the daemon, as in M33), stopped; a re-scan found nothing. `find ~/.daemoneye -newer <marker> -type f -not -path '*/var/*'` printed nothing.

### Findings

| # | Finding | Severity | Proposal |
|---|---|---|---|
| F1 | **The grants segment keeps 2.22.0's command semantics.** `GrantSummary::from_state` maps `commands` `allow` *and* `safe` to the hidden `CmdGrant::Auto`, so a session `[A]` on `commands` (every command auto-approved) shows nothing, while `commands = "ask"` shows as `🔒 grants 1` with nothing granted | user-facing: the widest command grant is invisible | fix in M51: `safe` (and `ask`) hidden, `allow` from any source shown as a red cmds grant |
| F2 | **The YOLO badge renders twice and drags an empty core.** The status bar reads `YOLO YOLO 🔒 grants 0` (the badge's glyph and word are both `YOLO`; `is_default` is false under YOLO, so the grants core shows with 0) | cosmetic | fix in M51: one `YOLO`, no `grants 0` |
| F3 | **The one-line YOLO notice is cut** at 180 columns (`… and every gate s…`), losing the `deny` clause | cosmetic | fix in M51: a shorter notice line, the full text stays in `/approvals` |
| F4 | **The no-human refusal names `/approvals <gate> on` in a chat** for every caller; that helps an unwatched auto-turn in that chat, never a one-shot `ask` (no session) | minor wording | fix in M51: name the chat override only when the call has a session |

Observations (not M51 regressions, no proposal): an `edit_file` edit's diff is of `old_string` → `new_string`, so its hunk numbers are relative (`@@ -1 +1 @@` for line 2), as in 2.22.0; at a 32k context the chat prints a no-op `Session history compacted (N → N messages)` notice on most turns; under YOLO an `ssh` typed into a local shell is a `commands` call, as in 2.22.0 — the `new_hosts` floor covers the tools' `host` argument.

### Update — 2026-12-19 (PE decision)

The PE approved fixing F1–F4 in M51: phase 10
([phase-10-live-findings.md](phase-10-live-findings.md)). This phase closes
after phase 10's review.

### Review verdict — 2026-12-19

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** Claude Code (direct), the live session; the four findings fixed by phase 10 (GLM-5.3-Flash)
- **Scope deviations:** check 6 first named the wrong gate (`edit_file` delete is `file_edits`); corrected in this doc and re-run against `deletes`
- **Calibration:** none. F1–F4 are verified by phase 10's unit tests (the bar is rendered through `status_bar_line`), not by a second live session.
