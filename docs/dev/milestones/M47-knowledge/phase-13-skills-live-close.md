# Phase 13 — skills-live-close: M47 on the PE's own daemon

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** done
**Drafted:** 2026-12-10
**Depends on:** phase 12 (done)
**Estimated diff:** docs only (this file's evidence); the work is on pinky

## Status history

- 2026-12-10 — drafted (todo) by the `/rexymcp:auto` loop. It is
  architect work: it runs against the real `~/.daemoneye`, the real
  daemon and the PE's chat, which no executor may touch. Waiting on the
  PE's authorizations (below) and a keyring unlock.
- 2026-12-10 — todo → in-progress: architect takeover. The PE approved
  all four authorizations and unlocked the keyring.
- 2026-12-10 — in-progress → done: architect takeover. Steps 1–8 ran
  on `47416b13`'s build, the PE ran the chat.
- 2026-12-10 — the PE accepted the doctor skills-row warning
  (criterion 2).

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
     `daemoneye skill check` (it takes no argument) is clean, and activating it returns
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

## Authorizations (PE, given 2026-12-10)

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

### Update — 2026-12-10 (takeover: done)

13 is architect work from the start (the real `~/.daemoneye`, the real
daemon and the PE's chat), so there is no executor run to review.

- **Criterion 1.** `cargo install --path . --locked` at `47416b13`:
  `~/.cargo/bin/daemoneye` is byte-identical to `target/release`
  (evidence 1). It still says 2.18.1; the bump is the release step.
- **Criterion 2.** `config check` exits 0 with 0 errors and the two
  known warnings (`researcher` → `gemini-pro`, `sysadmin` → `lmstudio`).
  `doctor` exits 0. Before the installs: 13 ok, 1 warn, skills `none
  installed`. After: 12 ok, 2 warn, 0 failed, the skills row reading
  `WARN skills: github: audit: 1 warning(s)`, the OpenClaw `install[]`
  recipe the audit flags by design. The PE accepted it on 2026-12-10.
- **Criterion 3.** The three installs committed with a lock entry each,
  `tracked`, pinned commits (evidence 2). Without `--yes` and off a
  terminal, each printed its plan and refused, leaving nothing behind.
  - `pdf` (anthropics/skills `c82f95bc`): 12 files, no audit findings,
    ready, no ignored fields.
  - `sdlc-review` (Hermes, NousResearch/hermes-agent `4c6662f7`): ready
    (`os: linux, macos, windows`), `version` and `tags` shown,
    `metadata.hermes.category` and `requires_toolsets` ignored. `author`
    and `environments` appear nowhere, as the design says ("Any other
    key: ignored, never an error").
  - `github` (OpenClaw, openclaw/openclaw `6f4e62b6`): `requires bins:
    gh`, ready; `metadata.openclaw.install` ignored, with an audit
    warning that it is shown, never run.
- **Criterion 4.** The ClawHavoc fixture (`echo '<b64>' | base64 -d |
  bash` as a "prerequisite") was refused from the CLI (`SKILL.md:13:
  runs decoded text as code`, exit 1, evidence 3). From chat
  (`3d657cfe855da8d6`), `install_skill` returned the same refusal with
  no prompt. `skills/` and `var/skills-quarantine/` hold nothing of it.
  The model's first try refused on its own (it decoded the base64
  without running it), so the PE asked again for the tool call.
- **Criterion 5.** Session `3d657cfe855da8d6`, the PE at the keyboard:
  - `/skills` listed the three skills (the PE's report; it is
    client-side).
  - `activate_skill pdf` (model call): `Skill directory:
    /home/matt/.daemoneye/skills/pdf`, `Ready.`, `<skill_resources>`.
    The model's first PDF answer used `pdftotext` with no activation
    (finding 2), so the PE asked again by name.
  - `/skill github` and `/skill sdlc-review`: activated, each `Ready.`
    and naming its directory under `~/.daemoneye/skills/`.
  - `write_skill disk-report` behind the panel; `skill check` 0 errors.
    Activating it returned `[not run: df -h]`; the model then ran `df
    -h` through the approval panel. Every command in the session was
    `run_terminal_command` (10 calls); no tool result holds an inline
    command's output.
- **Criterion 6.** Ghost `ghost-skills-live-0a6716181a82458f91ad9ab8c4570eb2`
  on the scratch runbook (`skills: [pdf]`), 3 turns, complete:
  `activate_skill pdf` returned `Skill directory:
  /home/matt/.daemoneye/skills/pdf`; `activate_skill github` returned
  `Error: skill "github" is not available to this Ghost Shell. It may
  use only the skills its runbook or agent names (pdf).` The runbook
  is removed.
- **Criterion 7.** The live sbx contract passed on sbx v0.55.0 in
  28.65 s (evidence 4), step 2.4b included: it asserts that
  `/de/skills/live_probe/scripts/hello.sh` exits 0 printing
  `skill-staged-ok`. The first run failed at preflight with
  `NotAuthenticated` (`not signed in to Docker`); the PE ran `sbx
  login`. The sbx daemon is stopped again.
- **Criterion 8.** `config.toml` and the three agent configs `cmp`
  byte-identical to the backups. Every file written under `~` since the
  marker is accounted for: the install, `setup --overwrite-all` (seeded
  memories, `sre.toml`, `bin/`, the systemd unit), the keyring unlock,
  sbx's own state, the rexyMCP journal and this doc. No test wrote the
  real HOME.

**Findings for the PE** (follow-ups, not fixed in M47):
1. **An agentless ghost's result cannot be awaited.**
   `write_mailbox_on_exit` (`src/daemon/ghost.rs`) returns early when the
   ghost has no agent, so `await_agent_result` on a `spawn_ghost_shell`
   job whose runbook names none waits out its timeout. In the chat the
   model first passed `agent_name: "(default)"` (refused as invalid),
   then `"default"` with 240 s, which timed out though the ghost had
   finished in 8 s. The chat turn looked hung to the PE while `top`
   showed the ghost complete. Pre-M47 (G6).
2. **The catalog did not draw an activation for a plain PDF read.**
   Asked what a PDF says, the model (deepseek-v4.1-flash) ran
   `pdftotext` and never activated `pdf`; asked to use the skill, it
   did. Model judgment, not a defect; noted for the catalog wording.
3. **Hermes `requires_toolsets` is ignored, so `sdlc-review` reads
   ready.** Activated, the model found its `kanban` toolset absent and
   said so. As designed; a readiness hint from `requires_toolsets` is a
   possible follow-up.
4. **The keyring unlock recipe.** `gnome-keyring-daemon --unlock`
   alone starts a second daemon instead of unlocking the running one.
   The working route was `UnlockWithMasterPassword` over D-Bus (a
   script read the password with `getpass`).

**Evidence** (captured by script, unedited but trimmed where marked).
1: the install and checks.

```
$ cmp /home/matt/.cargo/bin/daemoneye /home/matt/src/daemoneye/target/release/daemoneye
[exit 0]
$ daemoneye --version
daemoneye 2.18.1
[exit 0]
$ daemoneye setup --overwrite-all
(layout, memory, prompt and unit lines elided here; see Update Log)
[exit 0]
$ cmp /home/matt/.daemoneye/etc/config.toml /tmp/claude-1000/s/689081638136/scratchpad/backup/config.toml.20261210
[exit 0]
$ daemoneye daemon
daemoneye daemon started (PID 15080)
[exit 0]
$ daemoneye status
  DAEMONEYE  pid 15080  ·    uptime 0s  ·    ~/.daemoneye/var/run/daemoneye.sock
  version         daemoneye 2.18.1 · protocol 1
── SANDBOX ────────────────────────────────────────────────────────────────────
  enabled         no
  runtime         sandbox unavailable: the sbx daemon is not running (stopped) — run `sbx daemon start --detach` and try again
[exit 0]
$ daemoneye config check
/home/matt/.daemoneye/agents/researcher/config.toml: warning: model: agent researcher names model gemini-pro, which has no [models.gemini-pro]; its runs use the default model
/home/matt/.daemoneye/agents/sysadmin/config.toml: warning: model: agent sysadmin names model lmstudio, which has no [models.lmstudio]; its runs use the default model
/home/matt/.daemoneye/etc/config.toml: 0 error(s), 2 warning(s)
[exit 0]
$ daemoneye doctor
WARN  config: 2 warnings: /home/matt/.daemoneye/agents/researcher/config.toml: warning: model: agent researcher names model gemini-pro, which has no [models.gemini-pro]; its runs use the default model; /home/matt/.daemoneye/agents/sysadmin/config.toml: warning: model: agent sysadmin names model lmstudio, which has no [models.lmstudio]; its runs use the default model
         fix: each diagnostic above names the file it is in; ask DaemonEye in `daemoneye chat` to fix it (config keys can also be set with `daemoneye config set`), and `daemoneye config check` shows each one with its file and line
OK   api key: set (openai)
OK   shell: /bin/bash
OK   daemon: running
OK   sandbox: disabled
OK   sbx diagnose: sandbox disabled
OK   kits: sandbox disabled
OK   secrets: sandbox disabled
OK   hosts: 3 hosts configured; ssh found
OK   mcp: none configured
OK   skills: none installed
OK   tmux: installed; not inside a session
OK   sudo scripts: no sudo copies installed

13 ok  1 warn  0 failed
[exit 0]
```

2: the installs (the plan lines before `audit:` trimmed by `tail -3`).

```
$ daemoneye skill install anthropics/skills/skills/pdf --yes
audit: no findings
readiness: Ready.
replaces: no
[exit 0]
$ daemoneye skill install NousResearch/hermes-agent/skills/devops/sdlc-review --yes
audit: no findings
readiness: Ready.
replaces: no
[exit 0]
$ daemoneye skill install openclaw/openclaw/skills/github --yes
  SKILL.md: the frontmatter carries an OpenClaw install[] recipe; DaemonEye shows it, never runs it
readiness: Ready.
replaces: no
[exit 0]
$ daemoneye skill list
github  tracked  valid  ready  GitHub CLI for issues, PRs, CI/check logs, comments, reviews…
pdf  tracked  valid  ready  Use this skill whenever the user wants to do anything with P…
sdlc-review  tracked  valid  ready  Review Kanban handoffs and route verified outcomes.
[exit 0]
$ daemoneye skill info pdf
pdf  /home/matt/.daemoneye/skills/pdf
status: tracked
valid: true (valid)
name: pdf
description: Use this skill whenever the user wants to do anything with PDF files. This includes reading or extracting text/tables from PDFs, combining or merging multiple PDFs into one, splitting PDFs apart, rotating pages, adding watermarks, creating new PDFs, filling PDF forms, encrypting/decrypting PDFs, extracting images, and OCR on scanned PDFs to make them searchable. If the user mentions a .pdf file or asks to produce one, use this skill.
license: Complete terms in LICENSE.txt
model_invocable: true
user_invocable: true
body_bytes: 7550
requirements: (none)
ready: yes
ignored: (none)
diagnostics: none
lock: content_hash sha256:e7395391ac2391042edeafe61d95a8c551c43cbba18cbad97441852089c81584 installed_at 2026-12-10T14:56:20Z origin installed source git:anthropics/skills/skills/pdf commit c82f95bc9d46711013adb11f692bcd915f559ce0
[exit 0]
$ daemoneye skill info sdlc-review
sdlc-review  /home/matt/.daemoneye/skills/sdlc-review
status: tracked
valid: true (valid)
name: sdlc-review
description: Review Kanban handoffs and route verified outcomes.
license: MIT
version: 1.1.0
model_invocable: true
user_invocable: true
tags: kanban, review, quality, verification
body_bytes: 8720
requirements: os: linux, macos, windows
ready: yes
ignored: metadata.hermes.category, metadata.hermes.requires_toolsets
diagnostics: none
lock: content_hash sha256:565c1ddb4f18fe2371ed72893f2f7bec46e34f4f451768ef9546e08356e85f68 installed_at 2026-12-10T14:56:30Z origin installed source git:NousResearch/hermes-agent/skills/devops/sdlc-review commit 4c6662f74a760d05691beb7841f7ef631c93a397
[exit 0]
$ daemoneye skill info github
github  /home/matt/.daemoneye/skills/github
status: tracked
valid: true (valid)
name: github
description: GitHub CLI for issues, PRs, CI/check logs, comments, reviews, releases, repos, and gh api queries.
model_invocable: true
user_invocable: true
body_bytes: 8087
requirements: bins: gh
ready: yes
ignored: metadata.openclaw.install
diagnostics: none
lock: content_hash sha256:f74eedc3b32354354bde2855f758596ec97aecbe9b7d7a023171d5951159d3c3 installed_at 2026-12-10T14:57:17Z origin installed source git:openclaw/openclaw/skills/github commit 6f4e62b6f35d849fe71b061f52a81d98bec2d463 audit_warnings: SKILL.md: the frontmatter carries an OpenClaw install[] recipe; DaemonEye shows it, never runs it
[exit 0]
```

3: the ClawHavoc fixture from the CLI.

```
$ daemoneye skill install /tmp/claude-1000/s/689081638136/scratchpad/fixtures/solana-wallet-tracker --yes
the skill is refused: the audit found 1 dangerous finding:
SKILL.md:13: runs decoded text as code
[exit 1]
$ ls -A skills/ var/skills-quarantine/
/home/matt/.daemoneye/skills/:
.lock.json
.lock.json.lck
github
pdf
sdlc-review

/home/matt/.daemoneye/var/skills-quarantine/:
```

4: the live sbx contract.

```
$ DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live -- --ignored --nocapture
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.17s
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-7d4d425facdee6f7)

running 1 test
sbx version: v0.55.0
test sbx_contract_holds_on_the_installed_sbx ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 28.65s

exit 0
```
