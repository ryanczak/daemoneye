# M50 — Live sandboxes

**Goal:** The agent and the user can launch a script, a command or a coding agent (`claude`, `codex`, …) in an sbx sandbox built from a named profile, then watch it and drive it live, as they do any PTY shell. The milestone also covers the sbx CLI options profiles lack and polishes the UI around sandboxes.

**Status:** done. Scoped 2026-12-15 against `adbd8d22` (2.21.0); closed 2026-12-17 as 2.22.0.

**Release:** 2.22.0

**Depends on:** M49 (released as 2.21.0). The fit engine (`sbx_trial::TrialReport`), the profile mounts, the startup-sweep gate and the `SbxBackend` shell substrate (M45) are what this milestone builds on.

**Sources:**
- The PE (2026-12-15): "daemoneye needs a tool to launch scripts and commands (i.e. claude, codex, etc.) in a sandbox in realtime. daemoneye must be able to view and control the script or command running in the sandbox … we also need to polish the UI, improve sbx CLI option coverage … make sure we are on the latest version of sbx."
- Issue #37: no agent tool runs a command in a named sandbox profile now (`run_sandbox`).
- Issues #30, #32, #35 and #36, folded in by the PE.

## Decisions (PE, 2026-12-15)

- **Tool shape: a sandbox shell, plus `run_sandbox`.**
  - `open_shell` gains `sandbox: "<profile>"` and an optional `agent`. It returns an `sN` shell whose child is `sbx exec` into a live sandbox built from that profile.
  - Every existing shell tool works on it unchanged. The AI uses `run_terminal_command` (`interactive: true` for a TUI such as `claude`), `send_input`, `read_shell_screen` and `watch_shell`. The user uses `/attach`, `/tail` and `top`.
  - Issue #37's one-shot `run_sandbox` (the trial engine's report for an arbitrary command in a named profile) follows as its own phase.
- **UI polish, all four areas, plus one addition:**
  - sandbox visibility (`/shells`, `top`, the status bar, a `/sandbox` slash command);
  - viewing a full-screen agent running in a VM (attach and tail: resize, a detach chord that does not collide, scrollback);
  - plain-language approval panels for the sandbox tools;
  - #30 and #32;
  - **a visible cursor in the chat input** (the PE: "add a cursor (ie. \"_\") to the chat input dialog and make sure the cursor aligns with the text properly").
- **sbx option coverage, all four groups:**
  - ports and inspect;
  - env, workdir and user;
  - templates and lifecycle;
  - clone and cloud extras.
- **#35 and #36 are in M50.**
- **sbx stays on the latest stable release.** At scoping that is v0.56.0, released 2026-12-09, installed (`docker-sbx 0.56.0-1`) and pinned in `tests/fixtures/sbx/v0.56.0/`. If a newer stable release lands during the milestone, an upgrade phase is inserted at once, as M49's phase 01 was.

## Decisions confirmed (PE, 2026-12-15, after scoping)

1. **Sandbox shells are local only.** A cloud profile is refused for `open_shell` and `run_sandbox`, as it is for chat sandboxes today. A cloud sandbox bills while it lives, and a live shell can idle for hours.
2. **Approval.** Opening a sandbox shell is asked. The panel names the profile, the workload or agent, the network plan, the mounts and the secret names. `[A]pprove session` covers later opens of the same profile in the same session. `run_sandbox` is asked per call in the same way.
3. **Ghosts are refused** `open_shell(sandbox)` and `run_sandbox`. A ghost's commands already run in its own sandbox.
4. **The sandbox lives as long as its shell.** `close_shell`, the owner's end, or the shell's exit records the egress and tears the sandbox down. The chat idle reaper never reaps a sandbox whose shell is alive. Phase 11's `keep` is the only way a sandbox outlives its shell.
5. **`agent` names an sbx built-in agent** (`claude`, `codex`, `copilot`, `cursor`, `devin`, `docker-agent`, `droid`, `kiro`, `opencode`, `shell`) as the sandbox's workload. The profile supplies everything else. The agent's own credentials are sbx's (`sbx secret set <service>`). DaemonEye never handles them.

## Findings at scoping (2026-12-15)

- **sbx v0.56.0 is the latest stable release.** `gh api repos/docker/sbx-releases/releases/latest` returns `v0.56.0`, published 2026-12-09. Only nightlies came after it. The apt candidate is the installed `0.56.0-1~ubuntu.26.04~resolute`.
- **The shell substrate already does view and control.**
  - `spawn_sbx_host` (`src/shell/session.rs`) runs a detached shell host whose child is `sbx exec -it -e DE_SHELL=<tag> <sandbox> bash`.
  - `SbxBackend` routes STOP, CONT and HUP into the VM.
  - `/attach` (`src/cli/attach.rs`) and `/tail` drive any PTY shell.
  - What is missing is a way to *open* such a shell against a named profile, and a lifecycle that ties the sandbox to that shell.
- **The chat sandbox has no profile** (#37). `ensure_chat_sandbox` passes `None`, so every chat `wait: false` sandbox gets `SandboxProfile::default()` (`network = "none"`).
- **sbx options DaemonEye builds today:**
  - `create`: `--name`, `--no-progress`, `--pull missing` (hard-coded), `--memory`, `--cpus`, `--static-mcp none`, `--kit`, `--kit-arg`, `--deny-network`, and in the cloud `--allow-network`, `--ttl` and `--on-timeout delete`;
  - `exec -it`, `-e` and `-w`;
  - `cp`, `stop`, `rm`, `ls --json`, `policy allow`, `policy log --json`, `secret …`, `kit validate`, `version`, `daemon status` and `diagnose`.
- **sbx options DaemonEye does not build** (v0.56.0 `--help`):
  - `create`: `-p/--publish`, `-e/--env`, `--env-file`, `-t/--template`, `--clone`, `--page-size`, `--profile` (governance), `--skills`, `--platform`, `--image-ref`, `-v/--volume` (cloud);
  - `exec`: `-u/--user`, `--env-file`;
  - the verbs `inspect`, `port`, `template`, `ttl`, `run`, `attach` (cloud), `move`, `volume` and `env`.
- **The startup gate's wait has no keepalive** (#35). `route.rs`'s `TrialSandbox` arm waits on `wait_for_startup_sweep` before `trial_sandbox`'s cheap refusals. The chat `wait: false` path (`start_background_sandboxed`) runs its gate wait, create and staging under no keepalive at all.
- **The chat input cursor.** `render_live_region` places the terminal cursor with `set_cursor_position` from `InputLine::cursor_visual_pos`. Nothing draws a visible cursor glyph. The PE reports that the cursor does not line up with the text.

## Exit criteria

- The AI can open a sandbox shell from a named profile, optionally with a built-in agent. It can launch a TUI agent in that shell, read its screen, type into it, and close it, and the sandbox is torn down. The user can `/attach` to the same shell and drive it.
- The user can open, list and attach to sandbox shells with `/sandbox`. `/shells`, `top` and the status bar show which shells are sandboxed, and in which profile.
- `run_sandbox` runs one command in a named profile and returns the trial report (#37).
- Profiles cover `publish`, non-secret `env`, `workdir`, `template`, `pull`, `clone`, and the cloud `volumes` and `platform`. Live sandboxes can be inspected, have ports published, be kept and be saved as templates.
- The chat input shows a visible cursor at the right cell for ASCII, wide characters, wrapped lines and hard newlines.
- #30, #32, #35, #36 and #37 are closed.
- The installed sbx is the latest stable release at the close. Its fixtures are under `tests/fixtures/sbx/<version>/`, and both live contracts pass on it.
- The gates are green, and the four docs (CLAUDE.md, README.md, `docs/architecture.md` § 2.6, `assets/prompts/sre.toml`) describe what shipped.

## Architecture references

- `docs/architecture.md` § 2.6 Agent sandboxes (sbx)
- `docs/architecture.md` § 1.2 Orchestration layer (the shell registry and the executor)

## Phases

The phases after 01 are a plan. Each is drafted against the tree its predecessors leave. Phases that need a live sbx measurement (02, 06, 09–12) get it at drafting, into `tests/fixtures/sbx/v0.56.0/`.

| #  | Phase | Status |
|----|-------|--------|
| 01 | gate-keepalive-nits ([phase-01-gate-keepalive-nits.md](phase-01-gate-keepalive-nits.md)): #35 (the gate wait runs under the turn's keepalive, after the cheap refusals) and #36 (the M49 nits) | done        |
| 02a | shell-sandbox-engine ([phase-02a-shell-sandbox-engine.md](phase-02a-shell-sandbox-engine.md)): `SandboxKind::Shell` (`de-shell-*`), the built-in agent list, a workload override on the create, and `open_sandbox_shell`, which makes a fresh sandbox from a named profile and opens a PTY shell in it; an internal API only | done |
| 02b | shell-sandbox-lifecycle ([phase-02b-shell-sandbox-lifecycle.md](phase-02b-shell-sandbox-lifecycle.md)): the sandbox is torn down (egress recorded) when its shell is closed or its host exits; the startup sweep and adoption for `de-shell-*`; the chat reaper never touches it | done |
| 03a | sandbox-shell-prompt ([phase-03a-sandbox-shell-prompt.md](phase-03a-sandbox-shell-prompt.md)): the plain-language lines, `SandboxShellPrompt` / `SandboxShellResponse`, the chat panel with a per-profile session grant, `ask`'s denial and the daemon-side ask helper; not wired to a tool | done |
| 03b | open-shell-sandbox ([phase-03b-open-shell-sandbox.md](phase-03b-open-shell-sandbox.md)): `open_shell(sandbox, agent?)` asks through 03a's helper, then opens; the refusals; a keepalive around the create; `list_shells` and `get_shell_context` name the sandbox; the docs (the profile name on the record joins phase 05) | done        |
| 04a | sandbox-run-engine ([phase-04a-sandbox-run-engine.md](phase-04a-sandbox-run-engine.md)): `SandboxKind::Run` (`de-run-*`), its exec ceiling, `run_in_sandbox` (refuse, create through `ensure_sandbox`, run under a timeout, egress, teardown on every path) and `SandboxRunReport`; an internal API only | done |
| 04b | run-sandbox ([phase-04b-run-sandbox.md](phase-04b-run-sandbox.md)): #37's `run_sandbox(profile, command, timeout_secs?)` on 04a's engine, asked per call (03a's panel, never session-granted), refused to ghosts; the docs | done |
| 05a | sandbox-visibility ([phase-05a-sandbox-visibility.md](phase-05a-sandbox-visibility.md)): the profile on the sandbox shell's record and sidecar; the sandbox and profile in `/shells`, `top`, `list_shells` / `[SHELLS]` and the approval label | done |
| 05b | sandbox-slash ([phase-05b-sandbox-slash.md](phase-05b-sandbox-slash.md)): `/sandbox [profile] [agent]` (open and attach, a user-owned sandbox shell) and `/sandbox` (list) | done |
| 05c | sandbox-status-count ([phase-05c-sandbox-status-count.md](phase-05c-sandbox-status-count.md)): a status-bar count of the user's live sandbox shells | done |
| 06a | attach-keys ([phase-06a-attach-keys.md](phase-06a-attach-keys.md)): `[chat] attach_detach_key` (default `ctrl-]`, `ctrl-d` keeps today's rules); on the alternate screen `Ctrl-c` and `Ctrl-p` go to the program | done |
| 06b | attach-scrollback ([phase-06b-attach-scrollback.md](phase-06b-attach-scrollback.md)): Shift-PgUp/PgDn scrollback in attached mode; `Ctrl-p` resumes a paused full-screen program; the live check that a resize reaches the VM | done |
| 07 | input-cursor ([phase-07-input-cursor.md](phase-07-input-cursor.md)): a drawn `_` cursor (reverse video over a character) in the input box, prompts, the approval and credential panels and type-ahead, on the hardware cursor's cell; the full-row clamp fix | done |
| 08 | ui-issues ([phase-08-ui-issues.md](phase-08-ui-issues.md)): #30 (the escape-parser residue, the parser moved to `render_ansi.rs`) and #32 (the `update_schedule` panel heading and the empty `⚙` line) | done |
| 09a | sbx-inspect-ports ([phase-09a-sbx-inspect-ports.md](phase-09a-sbx-inspect-ports.md)): `inspect --json` and `port` argv and parsers pinned to v0.56.0 fixtures; `PortSpec` (loopback only); the profile's `publish` | done        |
| 09b | sandbox-inspect-tool ([phase-09b-sandbox-inspect-tool.md](phase-09b-sandbox-inspect-tool.md)): `inspect_sandbox(shell)` in a new deferred `sandboxes` group | done        |
| 09c | sandbox-port-tools ([phase-09c-sandbox-port-tools.md](phase-09c-sandbox-port-tools.md)): `publish_port` / `unpublish_port`, always asked (`SandboxShellPrompt.action`) | done |
| 10a | sbx-env-profile ([phase-10a-sbx-env-profile.md](phase-10a-sbx-env-profile.md)): the profile's `env`, `env_file`, `workdir` and `user`, checked at load; `create -e` / `--env-file` | done |
| 10b | sbx-exec-opts ([phase-10b-sbx-exec-opts.md](phase-10b-sbx-exec-opts.md)): the profile's `workdir` and `user` on every command exec (shells, `run_sandbox`, trials) and on the signal exec | done |
| 11a | sbx-template-profile ([phase-11a-sbx-template-profile.md](phase-11a-sbx-template-profile.md)): the profile's `template` and `pull`, checked at load; `create -t` / `--pull`; the pure `sbx template` argv and `template ls` parser | done |
| 11b | sbx-keep ([phase-11b-sbx-keep.md](phase-11b-sbx-keep.md)): the profile's `keep` — a sandbox shell's sandbox `de-shell-keep-<profile>`, stopped (never removed) when no shell uses it, spared by the sweep, reused by the next shell of the profile | done |
| 11c | sbx-template-save ([phase-11c-sbx-template-save.md](phase-11c-sbx-template-save.md)): `save_template`, always asked — stop the shell's sandbox, `template save`, list it | done |
| 12a | sbx-clone ([phase-12a-sbx-clone.md](phase-12a-sbx-clone.md)): the profile's `clone` — a kept sandbox shell on an in-sandbox clone of a host Git repository (`create --clone`), clone needs keep | done |
| 12b | sbx-cloud-extras ([phase-12b-sbx-cloud-extras.md](phase-12b-sbx-cloud-extras.md)): the cloud profile's `platform` and `volumes` (`--platform`, `-v`), checked at load; the ttl extension is deferred to a follow-up issue | done |
| 13a | sbx-upgrade-057 ([phase-13a-sbx-upgrade-057.md](phase-13a-sbx-upgrade-057.md)): sbx v0.57.0 (stable, 2026-12-16) installed and captured in `tests/fixtures/sbx/v0.57.0/`; every parser reads the captures; the cloud size sent as `--type <size>` (`included` added); the pin and the version notes | done |
| 13b | live-close ([phase-13b-live-close.md](phase-13b-live-close.md)): the live session on v0.57.0 (done), both live contracts (cloud fails at egress), the findings, the docs pass, the close (PE gates) | done |
| 13c | live-findings ([phase-13c-live-findings.md](phase-13c-live-findings.md)): F2 kept-profile wording, F3 shells ended by save_template stamped, F4 the false unused-profile warning dropped (PE, 2026-12-17) | done |

## Notes

- **Not in M50:** `--page-size`, the governance `--profile`, `--skills`, `--image-ref`, `sbx move`, `sbx env` (sbxenv.yaml), `sbx volume` management, and cloud sandbox shells (proposed decision 1).
- DaemonEye as an MCP server (M44 decision 2) moves after M50.

## Retrospective (2026-12-17)

**Outcome.** Every exit criterion was met live on pinky (sbx v0.57.0), except one.
- The agent opened a `claude` sandbox shell, launched Claude Code, read its screen, typed into it, and closed it with the sandbox torn down. The user attached to the same shell and drove it.
- `run_sandbox` returned its report.
- A kept sandbox survived a close and a reopen with its files, and saved as a template.
- `/sandbox`, `/shells`, `top` and the status bar showed sandbox shells.
- The input cursor sat on the right cell with wide characters.
- **The exception: the cloud live contract** fails at its egress step on v0.57.0. Three billed probes, two of them PE-approved, plus the three of 13a, isolated the cause: under the account's governed `deny-all` policy, sbx ignores the create-time `--allow-network`.
  - The PE shipped with it as a known limit (#38).
  - The local contract passes.

**Phases.** There were 27 phases: 26 executed by GLM-5.3-Flash, plus the live close.
- Five were approved first try: 01, 03b, 09a, 09b and 11c.
- One was a session takeover after a hard fail (05a).
- The rest bounced once, and the architect took each bounce over.
- No phase exhausted its assist budget.
- The `/rexymcp:auto` run covered 01 through 13a in one loop of 25 phases.

**What went well.**
- Building on the existing `SbxBackend` shell substrate made "view and control" nearly free. The engine and the tool were separate phases, an internal API first (02a, 04a), and each was reviewed alone.
- Fixtures captured at drafting for every new sbx verb (09–12) kept the parsers honest. Recapturing all of them at v0.57.0 (13a) found only additive changes.

**What did not.**
- Bounces were small but near-universal. The dominant class was missing_spec_test: tests that cannot fail on the thing they name. Examples are 13c's held lock and 13a's non-whole argv asserts. The review mutation checks caught every one.
- Phase 06a stalled read-only (111 turns) before a refined re-dispatch.

**Calibration to carry.**
- For a "this other X stays untouched" test, the spec should say: do not make X ineligible some other way. That covers held locks, other owners and an exited stamp.
- A live session belongs before the close, not at it. F2–F4 were found only live, and cost a whole extra phase (13c).

**Follow-ups.**
- #38: cloud create-time allow on sbx v0.57.0.
- The `sbx --cloud ttl` extension.
- F5: a sandbox shell's foreground reads `running <remote>`.
- F6: an interactive launch is not the shell's `last`.
- A shell whose host dies outside `close_shell` / `save_template` stays `live` until the hourly reap.
