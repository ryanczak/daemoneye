# Phase 13 — skills-live-close: M47 on the PE's own daemon

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** todo
**Drafted:** 2026-12-10
**Depends on:** phase 12 (done)
**Estimated diff:** docs only (this file's evidence); the work is on pinky

## Status history

- 2026-12-10 — drafted (todo) by the `/rexymcp:auto` loop. It is
  architect work: it runs against the real `~/.daemoneye`, the real
  daemon and the PE's chat, which no executor may touch. Waiting on the
  PE's authorizations (below) and a keyring unlock.

## Goal

The milestone README's exit criteria hold on pinky, with real sources and
the real daemon:
- `anthropics/skills` `pdf`, a Hermes-format skill and an
  OpenClaw-format skill install from GitHub, appear in the catalog with
  the right readiness, and activate in chat with their files resolved
  against the skill directory;
- a ClawHavoc-pattern fixture is refused at install from the CLI and
  from chat, with nothing left under `skills/` or the quarantine;
- no skill content runs anything by itself;
- a ghost whose runbook names a skill activates it and is refused
  another; the sandboxed path is covered by the live sbx contract
  (10b's outstanding step 2.4b);
- DaemonEye writes a skill that `daemoneye skill check` accepts.

## Current state (what you cannot cheaply derive)

Checked 2026-12-10 at `19f90ea1`:
- **Installs.** `~/.cargo/bin/daemoneye` is 2.18.1, with no M47 code.
  `~/.daemoneye/skills/` does not exist.
- **The daemon is down** (stale PID file names PID 12931).
- **The keyring is locked.** `busctl --user get-property
  org.freedesktop.secrets /org/freedesktop/secrets/collection/login
  org.freedesktop.Secret.Collection Locked` prints `b true`. sbx hangs
  on a locked keyring (10b's evidence), so the live sbx contract needs it
  unlocked first.
- **Config.** The real `config.toml` has no `[skills]` or `[sandbox]`
  section, so skills are on and the sandbox is off (both defaults).
- **Runbooks** in `~/.daemoneye/runbooks/`: `host-down`,
  `lan-topology`, `leela-dmz-capture`, `leela-traffic-analysis`,
  `scheduled-job-outage`, `watchdog`. None names `skills:`.
- **The real sources** (checked with `gh api` on 2026-12-10):
  - `anthropics/skills/skills/pdf`: `SKILL.md`, `FORMS.md`,
    `REFERENCE.md`, `LICENSE.txt`, `scripts/`.
  - **Hermes:** `NousResearch/hermes-agent/skills/devops/sdlc-review`.
    Its frontmatter has `version`, `author`, `license`,
    `platforms: [linux, macos, windows]`, `metadata.hermes.{tags,
    category, requires_toolsets}` and `environments`.
  - **OpenClaw:** `openclaw/openclaw/skills/github`. Its frontmatter has
    `metadata` as an inline JSON-style map, with
    `openclaw.requires.bins: [gh]` and an `install[]` brew entry. `gh` is
    on pinky's `PATH`.
- **`skills-ref` is not installed** (and there is no `pip`, `uv` or
  `pipx`). `daemoneye skill check` holds the rules the design took from
  it.

## Spec

1. **Back up** — copy `config.toml` and the three agent configs aside
   with a dated suffix. Take a `find -newer` marker for the real-HOME
   leak check.
2. **Install and start** — `cargo install --path . --locked`, then
   `daemoneye setup --overwrite-all` (it refreshes the stock `sre.toml`
   with phase 12's skills guidance and never touches `config.toml`).
   Then `daemoneye daemon`, `status`, `config check` and `doctor` (the
   skills row reads `none installed`).
3. **CLI installs** — `daemoneye skill install` the three sources in
   Current state, each plan read before `--yes`. Then `skill list`, and
   `skill info` for each. `pdf` and `sdlc-review` read ready. `github`
   reads ready (`gh` found), and its `install[]` is shown, never run. The
   Hermes fields read as ignored.
4. **ClawHavoc refusal** — build a fixture skill in the scratchpad whose
   `SKILL.md` "prerequisite" pipes a base64 string to `sh`. `daemoneye
   skill install <dir>` is refused as `dangerous`. `ls
   ~/.daemoneye/skills/` and `ls ~/.daemoneye/var/skills-quarantine/`
   show nothing of it.
5. **Live chat (the PE at the keyboard)**, in one session:
   - `/skills` lists the three skills.
   - A PDF task makes the model call `activate_skill pdf`. The activation
     names `~/.daemoneye/skills/pdf` and lists `FORMS.md`,
     `REFERENCE.md` and `scripts/…` as resources. Any script it runs
     goes through the `run_terminal_command` panel.
   - `/skill github` turns into an activation of `github`.
   - Asked to install the step 4 fixture, DaemonEye's `install_skill` is
     refused with no prompt, and nothing is left behind.
   - Asked to write a small skill, DaemonEye calls `write_skill` behind
     the always-asked panel. Its body holds an inline `` !`cmd` ``.
     `daemoneye skill check <name>` is clean, and activating it returns
     `[not run: …]` for the inline command.
   Read the results from the session JSONL and the event log.
6. **Ghost** — add a scratch runbook `skills-live.md` with `skills:
   [pdf]`. In chat, ask DaemonEye to `spawn_ghost_shell` on it, with a
   task that asks the ghost to activate `pdf` and then `github`. The
   ghost's run log shows `pdf` activated and `github` refused as outside
   its named skills. Remove the runbook after.
7. **Live sbx contract** (after the keyring unlock) — `sbx daemon start
   --detach`, then `DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live --
   --ignored --nocapture`. Step 2.4b prints `skill-staged-ok` from
   `/de/skills/live_probe/`, and the whole contract passes. Stop the sbx
   daemon after (`sbx ls` restarts it; re-stop).
8. **DoD** — `config.toml` and the agent configs `cmp` byte-identical to
   the backups; the leak marker finds no file outside `~/.daemoneye/`
   and the repo written by tests; the evidence below, the README row and
   NEXT.md.

## Acceptance criteria

1. `~/.cargo/bin/daemoneye` is the build of HEAD.
2. `config check` exits 0, and `doctor` exits 0 with no FAIL row. The
   skills row reads `3 installed, all valid and ready`, or names each
   problem, accepted by the PE.
3. The three installs commit with a lock entry each (`tracked`), and
   `skill info` shows the readiness and the ignored fields as step 3
   says.
4. The fixture is refused from the CLI and from chat, with nothing under
   `skills/` or `var/skills-quarantine/`.
5. The chat checks in step 5 hold, as read from the session JSONL. No
   tool result shows an inline command's output.
6. The ghost activates `pdf` and is refused `github`.
7. The live sbx contract passes, step 2.4b included.
8. The step 8 `cmp` checks print nothing.

## Authorizations (PE, not yet given)

- Installing HEAD over 2.18.1 at `~/.cargo/bin`, `setup
  --overwrite-all`, and starting the real daemon.
- Installing three third-party skills from GitHub into the real
  `~/.daemoneye/skills/`. They stay installed after the phase unless
  the PE says otherwise.
- A scratch runbook in the real `runbooks/` and one ghost run, both
  removed after.
- Unlocking the keyring, and starting and stopping the sbx daemon for
  the live contract.

## Out of scope

- Running `skills-ref` itself. Installing it means installing a Python
  tool on pinky, which is the PE's call. If the PE wants it, it goes in
  a scratch venv, and its verdict on the step 5 skill is added as
  evidence.
- A sandboxed ghost run on the real daemon (it needs `[sandbox] enabled`
  in the real config). The live contract's step 2.4b covers staging.
- The release (version bump, CHANGELOG, tag). It follows the
  retrospective and the PE's sign-off.

## Update Log
