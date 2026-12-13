# M48 follow-up issues (drafts)

Found at the M48 close (phase 12 live checks and the phase 11 review). None of them is an M48 regression. Each section is one issue: its heading is the title and its body is the issue text.

---

## Background host shells hold the per-owner shell cap: a completed `wait: false` run never closes its shell, and `close_shell` frees no slot until the hourly sweep

**What happens**

1. **The dedicated shell stays open.** A chat's `run_terminal_command` with `wait: false` on the host opens a dedicated PTY shell. The shell stays open after the `[Background Task Completed]` notice. Only a sandboxed run closes its shell after the notice (`src/daemon/executor/dispatch_background.rs`, the `if sandboxed` branch: `await_notify_and_close` there, `await_and_notify` otherwise).
2. **Closing it does not free the slot.** `check_owner_cap` (`src/shell/registry.rs`) counts every record with the owner's key, exited ones included. An exited record leaves the registry only when `reap_exited` runs in the hourly cleanup sweep, after `[shells] exited_retention` (300 s). So `close_shell` frees no slot for up to an hour.

**Why it matters now**

Since 2.20.0, auto-turns make a chain of background commands the normal way to follow long work. With the default `[shells] max_per_owner = 5`, a chat holding two shells can run three chained background steps before every launch is refused: `owner 'chat:…' already holds 5 shells (cap 5)`. Closing the idle dedicated shells does not help, so the chain is stuck until the sweep or a config change.

**Reproduce**
1. In a chat that already has two shells, have the model run `sleep 15; echo step` with `wait: false`.
2. Have it start one more on each completion. The fourth launch is refused.
3. Have it `close_shell` the three dedicated shells and launch again: still refused.

**Expected**
- A host background run's dedicated shell closes after its completion is delivered, as a sandboxed run's does. (Or: it is reused by the next background run of the same session.)
- A closed shell stops counting against the cap.

---

## `daemoneye schedule cancel` / `delete` are lost when a daemon is running

**What happens**

`run_sched_cancel` (`src/cli/local_cmds.rs`, and likewise delete) loads `schedules.json`, changes it and writes it back directly. A running daemon keeps its own in-memory `ScheduleStore` and overwrites the file at its next save. The CLI prints `Cancelled job <id> (<name>)`, but the job is back to `pending` and keeps firing.

**Reproduce**
1. With the daemon running and an interval job present, run `daemoneye schedule cancel <id>`.
2. Wait for the job's next run. `daemoneye schedule list` shows it `pending`, and it runs.

**Expected**

Like `schedule set` (which uses `Request::ScheduleSetSandbox`): with a daemon running, cancel and delete go through IPC to the daemon's store, and edit the file only when the daemon is stopped.

---

## A scheduled job refused because the sandbox is unavailable is recorded as a failed run, not `not_started`

**What happens**

A script job that runs in the sandbox (`sandbox = "inherit"` with `[sandbox] enabled`) is refused fail-closed when sbx is unavailable, for example with `sandbox unavailable: the sbx daemon is not running`. Nothing ran, but it is recorded as `scheduled_job_finished … outcome: failed`, a script failure. Since 2.20.0, a job that could not start (busy shell, shell cap, spawn failure) is recorded `not_started`, a `Warning`. The sandbox-open refusal is still outside that classification.

**Expected**

A job that never started because its sandbox could not be had is recorded `not_started`, with the sandbox reason in its notice.

---

## Chat escape parser: three text-residue gaps (ESC inside an unfinished CSI, ESC ESC, 8-bit CSI)

None of these lets an escape reach the terminal. They only leave visible text or lose colour. In `parse_ansi_to_spans` (`src/cli/render_ratatui.rs`):

- **An ESC inside an unfinished CSI is taken as its final byte.** `\x1b[1\x1b[31mred` shows `[31mred`, uncoloured. Expected: the unfinished CSI is dropped, and the following SGR applies.
- **ESC ESC drops both characters.** `\x1b\x1b[31mred` shows `[31mred`. Expected: the first ESC is dropped, and the second starts the SGR.
- **The 8-bit CSI (`\u{9b}`) is not parsed.** `\u{9b}5m` shows `5m`. Expected: it is treated as `ESC [`, or dropped whole as a non-SGR sequence.

---

## `daemoneye restart` into a binary that cannot load the config leaves no daemon

**What happens**
1. `daemoneye restart` checks the config with the **running** daemon's checker, spawns the successor from the installed binary, and the old daemon exits.
2. If the installed binary is older and cannot load the config (for example a 2.19.0 binary and a config with 2.20 keys), the successor exits at start. In the observed case it fell back to the default provider and stopped with `No API key found for provider 'anthropic'`.
3. No daemon is left running.

The failure is recorded in `var/run/restart-failed`, and the chat reports it once a daemon is started again.

**Reproduce**
1. Install an older binary over the running daemon's path.
2. Run `daemoneye restart` with a config that uses a newer key.

**Expected**

The restart refuses before the old daemon exits when the successor binary cannot load the config. For example, run `<successor> config check` (or a version check) as part of the preflight. The old daemon cannot wait for the successor to come up, because the successor needs the instance flock.

---

## `update_schedule` approval panel says "schedule" and shows an empty `⚙` line

Cosmetic. The `update_schedule` prompt reuses `ScheduleWritePrompt`, so the panel reads:

```
  ⚙ AI wants to schedule: m48-host-job (every 1m)
  Action: script: whereami.sh; sandbox: host → inherit

  ⚙
  Approve? [y/N] ›
```

**Expected**
- A heading that names the change, for example `⚙ AI wants to change job <name>: sandbox host → inherit`.
- No empty `⚙` label line above `Approve?`. It comes from `prompt_yes_no_ratatui` being called with an empty label in `prompt_schedule_write_ratatui`.
