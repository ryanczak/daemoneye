---
tags: [daemoneye, filesystem, layout, directories, runtime, var, log, agents, sessions, schedules]
summary: Full ~/.daemoneye/ directory layout — paths, purposes, and access notes for every subdirectory and key file
relates_to: [ghost-shell-guide, scheduling-guide, scripts-and-sudoers, runbook-format]
---

# Agent Runtime Layout

`~/.daemoneye/` is the daemon and agent runtime root. All persistent knowledge,
automation, configuration, and logs live under it.

## Directory Tree

```
~/.daemoneye/
  etc/
    config.toml              ← daemon configuration (models, prompt, webhook, ghost, limits)
    prompts/
      daemoneye.md           ← built-in conductor role (overwritten on --overwrite-all)
      sre.md                 ← built-in SRE role (overwritten on --overwrite-all)
      <name>.md              ← additional prompt roles

  agents/
    <name>/
      config.toml            ← named agent profile (prompt, model, tool policy, memory namespace)
      briefing.md            ← rolling post-session briefing (auto-generated on clean exit)
      memory/
        session/
        knowledge/
        incidents/
      mailbox/
        <job_id>.json        ← mailbox result written by child ghost on exit

  bin/                       ← place symlinks / wrappers here (on PATH for systemd service)

  scripts/                   ← executable automation (.sh / .py, chmod 700)
  runbooks/                  ← procedure runbooks (markdown + YAML frontmatter)
  kits/                      ← sbx kits a sandbox profile can name, one directory each
    daemoneye/
      kit.yaml               ← the daemon's own mixin; restored at every start

  skills/                    ← installed Agent Skills, one directory each
    .lock.json               ← the skills lock: origin + content hash per skill

  memory/
    session/                 ← user prefs, always injected at session start
    knowledge/               ← technical facts, loaded on-demand via tags
    incidents/               ← post-mortems, never auto-loaded

  var/
    run/
      daemoneye.sock         ← Unix domain socket (IPC)
      schedules.json         ← scheduled job store (atomic JSON)
      shells/                ← per-shell runtime state (survives daemon restart)
      ssh/                   ← SSH ControlMaster control sockets, clear at startup

    log/
      daemon.log             ← daemon process log (structured JSON lines)
      events/
        events-<date>.jsonl  ← structured event log (dated segments, searchable via search_repository)
      panes/                 ← archived background-window scrollback (.log files)
      shells/                ← asciicast shell recordings (*.cast)
      pipe/                  ← legacy tmux capture dir, swept at startup
      sessions/
        <id>.jsonl           ← per-session JSONL conversation history (ephemeral)
      runs/                  ← per-run turn logs (<run-id>.jsonl, M24)

    index/
      memory.db              ← SQLite FTS5 memory index (derived; rebuildable)

    sessions/                ← named session persistent store
      index.json             ← session index (name → metadata)
      <name>/
        meta.toml            ← session metadata (saved_name, artifacts_created, …)
        messages.jsonl       ← full conversation history

    factory/                 ← factory runs and projects.json
      <run>/ledger.jsonl     ← what a factory run did, and its results

    skills-quarantine/       ← transient install holding area, emptied after each install
```

## Access Notes

### Blocked files (read_file blocked — contain API credentials)
- `etc/config.toml`
- `etc/prompts/sre.toml` (a legacy prompt file from before the roles; kept, never read)

### edit_file blocked from entire `~/.daemoneye/` tree
Use dedicated CRUD tools for all daemoneye-managed artifacts:
- Scripts → `write_script` / `read_script` / `list_scripts` / `delete_script`
- Runbooks → `write_runbook` / `read_runbook` / `list_runbooks` / `delete_runbook`
- Memory → `add_memory` / `read_memory` / `update_memory` / `delete_memory` / `list_memories`

### Log and data files (readable via read_file)
- `var/log/panes/<name>.log` — archived background-window output; path shown in
  `[Background Task Completed]` when output is truncated. Page with `read_file(path)`.
- `var/log/events/events-<date>.jsonl` — prefer `search_repository(kind:"events")` for keyword search;
  use `read_file` for raw tail or line-range reads.
- `var/log/daemon.log` — daemon internals; useful for debugging stuck commands or
  missed hooks.
- `var/log/sessions/<id>.jsonl` — ephemeral per-session history. Importable with
  `daemoneye session import <id> --name <name>`.
- `var/run/schedules.json` — raw schedule store; prefer `list_schedules` tool.

### Agent mailbox
When a coordinator spawns a specialist with `spawn_ghost_shell(agent: "name", …)`,
the specialist writes its result to `agents/<name>/mailbox/<job_id>.json` on exit.
A ghost without an agent does so under the name `default`; no agent of that name is
needed. The coordinator reads the result with `await_agent_result(job_id, agent_name)`, with
the name that the spawn reported. Mailbox files are kept after they are read, until the
daemon's cleanup removes old ones.

### Named session store vs. ephemeral session log
- `var/sessions/<name>/` — persistent named sessions (saved via `/session save`).
- `var/log/sessions/<id>.jsonl` — ephemeral; one file per daemon session ID.
  These are NOT the same. The index at `var/sessions/index.json` maps names to metadata.
