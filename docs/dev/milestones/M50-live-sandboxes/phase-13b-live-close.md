# Phase 13b — live-close: the live session on sbx v0.57.0, the findings, and the close

**Milestone:** M50 — Live sandboxes
**Status:** done
**Drafted:** 2026-12-17 (at `53e2eb99`)
**Depends on:** 13a (done)
**Tags:** language=markdown, kind=live+close, size=m
**Run by:** the architect, with the PE's go-ahead ("draft phase 13 and run the live close", 2026-12-17). This is not an executor phase.

## Status history

- 2026-12-17 — drafted. The live session ran the same day; this doc waits on the PE's decisions below.

## Goal

1. Prove M50's live exit criteria on pinky, on sbx v0.57.0.
2. Run both live contracts.
3. The docs pass.
4. Close M50: the retrospective, the `CHANGELOG.md` entry and the 2.22.0 release.

## Harness (as run)

- **The root.** `R=/tmp/de50-live`, with a private tmux at `/tmp/de50-emu.sock` and a headless `script` client at 180×50.
- **The binary.** A `cargo build --release` of `53e2eb99`, copied to `$R/bin/daemoneye`.
- **The sbx wrapper.** `$R/bin/sbx` runs `HOME=/home/matt exec /usr/bin/sbx "$@"`.
- **The config.** A new minimal one, not a copy of the real config:
  - `[models.default]` is GLM-5.3-Flash at brain;
  - `[webhook] enabled = false`;
  - `[approvals] commands = false`;
  - `[sandbox] enabled = true`;
  - profile `live`: `network = "proxy"`, `env = { LIVE_MARK = "de50" }`;
  - profile `livekeep`: `network = "none"`, `keep = true`.
- **The API key.** The daemon ran with a placeholder `OPENAI_API_KEY`. brain needs none, but the openai provider refuses to start without one.
- **Gotchas met:**
  - `daemoneye` in the tmux pane resolved to the installed 2.21.0 in `~/.cargo/bin` (the shell rc puts it first), and that client failed on the new `SandboxShellPrompt` frame.
  - The fix: `tmux respawn-pane -k … '/tmp/de50-live/bin/daemoneye chat'`.
  - Two of the driver's lines went to the old chat as turns. The model ran one of them, `clear; type daemoneye`, on the daemon host, in shell `s0` of that first session. It was harmless.
- **The real daemon was not running throughout**, so nothing else could sweep or reap a harness sandbox.
- **Teardown.**
  - `daemoneye stop`, then `tmux kill-server`. A `/proc` `HOME=$R` scan then found nothing.
  - `sbx rm --force de-shell-keep-livekeep` and `sbx template rm --force de50-live:v1`.
  - Afterwards `sbx ls`, `sbx --cloud ls` and the matching `template ls` entries read `[]`, and `sbx secret ls` read empty.
  - `find ~/.daemoneye -newer <marker>` (minus `var/log`, `var/run`, `var/index`) printed nothing.

## 1. The live session (2026-12-17, read from the screen and the event log)

**Exit criterion 1: the agent drives an agent TUI in a sandbox shell.**

| Step | Result |
|---|---|
| `open_shell(sandbox: "live", agent: "claude")` | The panel reads: `AI wants to open a shell in a new sandbox`, profile `live`, workload `claude (an sbx built-in agent)`, network `through the sbx proxy`, and that the sandbox is removed when the shell closes. **y**: `s1` in `de-shell-a0761dd1e1c7`, ✓ 13.7 s. The status bar showed `🐚 1 shell 📦 1 sandbox` |
| `run_terminal_command(interactive: true, shell: "s1") claude`, then `read_shell_screen` | `Program claude-code (idle)`. The screen showed Claude Code v2.1.351, its empty `❯` prompt and `Not logged in · run /login` |
| `send_input` `/help` plus Enter, then `read_shell_screen settle_ms=1500` | The help dialog opened (`Help  General   Commands   Custom commands`), as the agent reported it |
| `/attach s1` (the user) | The full-screen view at 48×180. **Escape** dismissed the help (`⎿ Help dialog dismissed`). Typing showed live. **Ctrl-]** detached |
| `load_tools sandboxes`, `inspect_sandbox s1` | Running, agent claude, 2 CPUs, 1 GiB, the claude kit plus the `daemoneye` mixin, no ports |
| `publish_port s1 8080` | Panel: `AI wants to publish port 8080 … reachable from this machine only (127.0.0.1)`. **y**: `127.0.0.1:32768 -> 8080/tcp4`, matching `sbx port ls` |
| `/sandbox`, `/shells` | `s1  host:local  sandbox:live  owner:this session  live`, and `profiles: live, livekeep` |
| `close_shell s1` | `Closed shell s1: its host is gone`. The sandbox was gone from `sbx ls` within about 20 s, with `shell_sandbox_teardown` and `sandbox_egress` events |

**Exit criterion 3: `run_sandbox` (#37).** `run_sandbox(profile "live", "echo mark=$LIVE_MARK; uname -m; curl … https://example.org")` gave the panel (`AI wants to run a command in a new sandbox`), then a report in 8.7 s:
- `sandbox: de-run-b2686c0cafb6`;
- `result: exit 0`;
- `blocked hosts: example.org:443 (1)`;
- `teardown: removed`;
- stdout `mark=de50`, `x86_64`, `403`.

**Exit criterion 4 (live part): keep, reuse, template save.**
- **Open, write, close.** `open_shell(sandbox: "livekeep")` opened `s2` in `de-shell-keep-livekeep`. It wrote `~/workspace/kept.txt` and was closed; the sandbox then went to `stopped`.
- **Reuse.** A second `open_shell(sandbox: "livekeep")` opened `s3` with `Reused the kept sandbox de-shell-keep-livekeep: it keeps its files…`, and `cat` printed `kept-by-de50`.
- **Save.** `save_template s3 de50-live:v1` reported `saved sandbox de-shell-keep-livekeep (shell s3) as template de50-live:v1, 233.5 MB`, with the sandbox stopped. `sbx template ls` listed it.

**Exit criterion 2: the user's view.**
- `/sandbox` and `/shells` name the profile.
- The status bar counts sandboxes (`📦 1 sandbox`).
- `top`'s Shells panel shows `s3 chat:0f10beeb sandbox:livekeep …`.

**Exit criterion 5: the cursor.**
- An empty input box shows the drawn `_`.
- With `abc 漢字 dé` typed and three **Left** presses, the bold `_` sits on column 9, the space after `漢字`. tmux's hardware cursor is `9,45`, the same cell.

## 2. Live contracts on sbx v0.57.0

- **Local:** `test result: ok. 2 passed; 0 failed`. The architect measured it at drafting (15 s) and the 13a reviewer re-ran it (19.86 s).
- **Cloud (billed):** `FAILED` at step 7. Steps 1–6 pass, including the `--type micro` create. Step 7 fails on `Could not resolve host: example.com` for the allowed host.
  - Three billed probes (13a's verdict) show the same failure with `--type` and with `--cpus/--memory`, and after v0.57.0's new post-create `sbx --cloud policy allow network --sandbox`.
  - The account policy is `mode: deny-all`.
  - It passed at the M49 close on v0.56.0.
  - **PE decision D1.**

## 3. Findings

| # | Finding | Severity | Proposal |
|---|---|---|---|
| F1 | The cloud egress failure (§ 2) | blocks the cloud contract | D1 |
| F2 | **Kept-profile wording is wrong.** For `keep = true`, the `open_shell` approval panel still says "the sandbox is removed when the shell closes". The `open_shell` result says "its sandbox is removed within a minute" before saying it is kept | minor, user-facing | fix in M50 (D2) |
| F3 | **A shell whose host exits on its own stays `live`.** `save_template` stops the sandbox and reports `its shells ended (s3)`, but `/shells`, `top` and the status bar counts (`🐚 1 shell 📦 1 sandbox`) still show `s3` live more than 90 s later. A record is only stamped exited by `close_shell` or by the hourly `reap_and_sweep` | minor, user-facing | fix in M50: `save_template` stamps the shells it ended (D2) |
| F4 | **False workspace warning.** `config check` warns that a profile used only through `open_shell(sandbox)`, `run_sandbox` or `/sandbox` is "named by no agent … so nothing uses it" | cosmetic | fix in M50 or follow-up (D2) |
| F5 | **`<remote>` foreground.** For a sandbox shell, the `send_input` panel and `read_shell_screen` say `running <remote> (TUI)` | cosmetic | follow-up |
| F6 | **Interactive launches are not the shell's `last`.** `/shells` shows `last:—` for `s1` after `claude` was launched with `interactive: true` | cosmetic | follow-up |
| O1 | The first `/attach` after the resize (40×120 → 48×180) showed a blank view after **Escape**. It did not reproduce in two later tries | observation | none |

## 4. Docs pass (to do after D2's fixes)

The four docs still lack parts of what shipped:
- `docs/architecture.md` § 2.6 has no sandbox shells (`de-shell-*`, `de-run-*`), no sandbox tool group, and none of the profile keys added in phases 09–12.
- The CLAUDE.md Sandbox section lacks sandbox shells, keep, template and clone, and the cloud `platform`, `volumes` and `--type`.

§ 2.6 is a contract doc, so its diff goes to the PE (D3).

## 5. The close (PE gates)

- The retrospective (README Notes), the `CHANGELOG.md` 2.22.0 entry, the version bump, the gates, the commit and the tag `v2.22.0`.
- **Issues to close, with comments:** #30, #32, #35, #36, #37.
- **Follow-ups to file:**
  - `sbx --cloud ttl` extension;
  - F1 (unless resolved);
  - F5 and F6.
- Push only on the PE's go-ahead (D4).

## Update Log

### Update — 2026-12-17 (the PE's decisions and the close)

- **D1, cloud egress.**
  - Probe 1 (PE-approved, billed): account policy `balanced`, then restored exactly (`reset --force`, then `init deny-all`; the JSON compared equal). A host on the balanced list resolves and returns 200. A post-create per-sandbox allow is refused under Docker governance.
  - Probe 2 (PE-approved, billed): create-time `--allow-network example.com:443` and `… example.com` both give no DNS and HTTP 000, so the port is not the cause.
  - The PE shipped with it as a known limit. Filed as #38.
- **D2, findings F2–F4.** Fixed in phase 13c (done, escalated, `3ad6cbed`).
- **D3, architecture.md § 2.6.** Approved by the PE. The docs pass landed in CLAUDE.md, the README, `sre.toml` and § 2.6.
- **The close.** The retrospective is in the README. CHANGELOG `[2.22.0]`, the Cargo bump, the release commit and the tag `v2.22.0` follow. The push waits on the PE (D4).
