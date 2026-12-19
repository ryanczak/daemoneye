# Phase 09 — live-close: the one gate in a throwaway-HOME session

**Milestone:** M51 — One approval gate
**Status:** in-progress
**Drafted:** 2026-12-19
**Depends on:** 01–08b (done)
**Tags:** language=markdown, kind=live, size=m
**Run by:** the architect, with the PE's go-ahead ("approved, apply the wording and continue to phase 09", 2026-12-19). This is not an executor phase.

## Status history

- 2026-12-19 — drafted and started (in-progress, architect).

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
