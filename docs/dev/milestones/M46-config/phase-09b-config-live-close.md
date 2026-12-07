# Phase 09b — config-live-close: M46 on the PE's own daemon

**Milestone:** M46 — Configuration management
**Status:** in-progress
**Drafted:** 2026-12-07
**Depends on:** 09a (done)
**Estimated diff:** docs only (this file's evidence); the work is on pinky

## Status history

- 2026-12-07 — drafted (todo). The PE approved the live close on
  2026-12-07. It is architect work: it runs against the real
  `~/.daemoneye` and the real daemon, which no executor may touch.
- 2026-12-07 — started (in-progress): architect takeover.
- 2026-12-07 — waiting on 09c. Steps 1–4 passed on `876ef02d`'s build.
  The PE asked for the live close's findings to be fixed first (09c).
  Steps 2–3 rerun on 09c's build before the chat checks.

## Goal

The milestone README's live-close criterion holds on pinky:
- the PE's config is converted, and the daemon starts on it;
- `config check` is clean, and `doctor` is green;
- a `set` round-trips through a reload;
- in a live chat, DaemonEye makes three requested changes with no file
  edited by hand: a host added, a model switched, and an API key set
  through the masked prompt;
- a restart-only change is applied by a self-restart that the chat
  survives. This also covers the SIGTERM branch 08f1 left to the live
  close.

## Current state (what you cannot cheaply derive)

- **The config is already in the M46 shape.** A `config check` of the
  real `config.toml` with the 09a build reports 0 errors. Its 3 warnings
  are agents (`architect`, `researcher`, `sysadmin`) naming models
  (`opus`, `gemini-pro`, `lmstudio`) that have no `[models.*]` entry.
  Their runs fall back to the default model.
- **The daemon is down.** It stopped cleanly on 2026-12-04 23:41. Its
  shell hosts `s0` and `s1` are still alive, to be adopted at start.
  An old `daemoneye chat` client (pid 1366325) is still running.
- **Installs.**
  - The daemon runs from `~/.cargo/bin/daemoneye` (2.17.0).
  - The systemd unit is disabled; it points at `~/.daemoneye/bin`.
  - `~/.daemoneye/etc/prompts/sre.toml` is the stock M45 prompt, byte
    for byte (it matches `de85154c`). It lacks 08c2's config-tool
    guidance.

## Spec

1. **Back up** — copy `config.toml` and the three agent configs aside
   with a dated suffix before anything writes them.
2. **Install** — `cargo install --path . --locked`, then
   `daemoneye setup --overwrite-all`. This refreshes `~/.daemoneye/bin`,
   the seeded memories and the stock prompt; it never touches
   `config.toml`.
3. **Start and check** — `daemoneye daemon`, `daemoneye status`,
   `daemoneye config check`, `daemoneye doctor`.
4. **Round trip** — `daemoneye config set` on a live key, check that
   `reload` reports the change, then set it back. `diff` against the
   backup prints nothing.
5. **Live chat (the PE at the keyboard)** — a host added, a model
   switched, an API key through the masked prompt, then a restart-only
   change applied by `restart_daemon`. Read the results from the session
   JSONL and the event log, and check `status` for the new pid.
6. **DoD** — evidence below, the README row and NEXT.md.

## Acceptance criteria

1. `daemoneye --version` from `~/.cargo/bin` matches the build of HEAD.
2. `daemoneye config check` exits 0. Any remaining warning is named and
   accepted by the PE.
3. `daemoneye doctor` exits 0 with no FAIL row.
4. The round-trip `set` prints `applied`, and the restoring set leaves
   `config.toml` byte-identical to the backup.
5. The chat checks: each change appears in `config.toml` and was asked
   for in chat. The secret's value appears in no session JSONL, event
   log or daemon log. After `restart_daemon`, `status` shows a new pid,
   the chat shows the restart notice, and the shells survive.

## Authorizations

- The PE approved, on 2026-12-07, converting the real config and
  restarting the real daemon on the new build.

## Out of scope

- The release (version bump, CHANGELOG, tag), which follows the
  retrospective and the PE's sign-off.
- The array-of-tables append gap 09a found. It goes to the PE as a
  finding.

## Update Log
