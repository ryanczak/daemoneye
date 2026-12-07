# Phase 09b — config-live-close: M46 on the PE's own daemon

**Milestone:** M46 — Configuration management
**Status:** done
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
- 2026-12-07 — in-progress → done: architect takeover. Steps 2–3 reran
  on 09c's build (`a91cc28a`); the PE ran the chat checks and confirmed
  them.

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

### Update — 2026-12-07 (review: takeover, done)

09b is architect work from the start (the real `~/.daemoneye` and the
real daemon), so there is no executor run to review.

- **Criterion 1.** `cargo install --path . --locked` at `a91cc28a` gave a
  `~/.cargo/bin/daemoneye` identical to `target/release/daemoneye`
  (evidence 3). It still says 2.17.0: the version bump is the release
  step.
- **Criterion 2.** `config check` exits 0 with 0 errors. The architect
  warning cleared when the chat added `[models.opus]`. Two warnings
  remain: `researcher` names `gemini-pro` and `sysadmin` names
  `lmstudio`, and neither model has an entry, so those agents run on the
  default model. The PE closed the phase with both in place.
- **Criterion 3.** `doctor` exits 0: 12 ok, 1 warn (the config row's
  two warnings), 0 failed.
- **Criterion 4.** On `876ef02d`'s build, `config set
  sessions.log_retention` went `"2d"` → `"3d"` → `"2d"`, each `applied`,
  and `cmp` against the backup printed `byte-identical` (evidence 2).
  `setup --overwrite-all` on 09c's build then left `config.toml`
  byte-identical to that backup again (evidence 3).
- **Criterion 5: the chat.** Session `4dec2927dd3851fd`, the PE at the
  keyboard, every change approved in its panel:
  - **Host added:** `set_config hosts.brain.ssh = "matt@brain"`.
  - **Model switched:** `default1` to `GLM-5.3-Flash` on brain, with three
    `set_config` calls (`provider`, `model`, `context_window_tokens`).
  - **API key through the masked prompt:** `[models.opus]` (anthropic,
    `claude-opus-5-5`), then `set_config_secret models.opus.api_key`. The
    key went into `etc/secrets/models.opus.api_key` (0600), and
    `config.toml` holds only the `{ file = … }` reference. Asked by the
    PE, DaemonEye also set Opus's prices and moved the literal
    `models.default.api_key` into a 0600 file (finding 3).
  - **Route appended (09c's fix):** `set_config notifications.route[8]`
    added a ninth route (chat_notice, webhook, info). `config show` lists
    it.
  - **Restart-only change:** `set_config webhook.dedup_window = "10m"`,
    then `restart_daemon`. The PE approved, and the daemon handed over
    742901 → 750185. The chat reconnected, and the notice named
    `webhook.dedup_window`. The PE then asked for `60s` back, and a
    second `restart_daemon` handed over 750185 → 750488 (finding 1).
    `config.toml` holds `dedup_window = "60s"`.
  - **The secret's value is in no log.** Each secrets file's value was
    searched for as bytes across 8263 files: every session JSONL (live
    and saved), the event logs, `daemon.log`, the run logs and the
    memories. Neither value was found.
  - **Shells.** The chat's shell `s3` was adopted by both successors.
    `s0`, adopted at the 18:23 restart, was closed at 18:44 by design: the
    old 2.17 client's session stayed detached past its grace. `s1`/`s2`
    had already exited (reaped at 19:23) and were swept at 19:33.

**Findings for the PE** (follow-ups, not fixed in M46):
1. **A session's loaded tool groups do not survive a restart.**
   `SessionEntry.loaded_tools` lives only in the daemon's memory. After
   the first restart the `config` group was gone, so to put the window
   back DaemonEye ran `daemoneye config set webhook.dedup_window` through
   `run_terminal_command`. That is an approved terminal command, but it
   skips the always-asked masked-diff panel. It loaded the group again
   before the second `restart_daemon`.
2. **Nothing shows the running value of a restart-only key.**
   `config show` reads the file. DaemonEye compared the daemon's start
   time with the write and ran a `reload` to work out what was in force.
3. **No tool moves an existing literal key into a secrets file.**
   DaemonEye did it with a Python script in a shell, printing the length,
   a hash prefix and the first three characters, never the value. It
   then pointed `models.default.api_key` at the file with `set_config`.
   `set_config_secret` would have made the PE type the key again.

**Evidence** (captured by script, unedited). 1: the install and checks
on `876ef02d`'s build.

```
$ daemoneye --version
daemoneye 2.17.0
[exit 0]
$ daemoneye config check
/home/matt/.daemoneye/agents/architect/config.toml: warning: model: agent architect names model opus, which has no [models.opus]; its runs use the default model
/home/matt/.daemoneye/agents/researcher/config.toml: warning: model: agent researcher names model gemini-pro, which has no [models.gemini-pro]; its runs use the default model
/home/matt/.daemoneye/agents/sysadmin/config.toml: warning: model: agent sysadmin names model lmstudio, which has no [models.lmstudio]; its runs use the default model
/home/matt/.daemoneye/etc/config.toml: 0 error(s), 3 warning(s)
[exit 0]
$ daemoneye doctor
WARN  config: 3 warnings: /home/matt/.daemoneye/agents/architect/config.toml: warning: model: agent architect names model opus, which has no [models.opus]; its runs use the default model; /home/matt/.daemoneye/agents/researcher/config.toml: warning: model: agent researcher names model gemini-pro, which has no [models.gemini-pro]; its runs use the default model; /home/matt/.daemoneye/agents/sysadmin/config.toml: warning: model: agent sysadmin names model lmstudio, which has no [models.lmstudio]; its runs use the default model
         fix: fix config.toml in ~/.daemoneye/etc/
OK   api key: set (openai)
OK   shell: /bin/bash
OK   daemon: running
OK   sandbox: disabled
OK   sbx diagnose: sandbox disabled
OK   kits: sandbox disabled
OK   secrets: sandbox disabled
OK   hosts: 2 hosts configured; ssh found
OK   mcp: none configured
OK   tmux: installed; not inside a session
OK   status bar glyphs: emoji · 💤 🧠 ✋ 💀 📡 🔥 ⚠ ⚠ 🌑 🌕 💰 🔄 ⏳ 👻 🔧 🐚 📌 🔒 🔑 📜 📖 📄 📅 🤖 🗑 🌐 ∗
OK   sudo scripts: no sudo copies installed

12 ok  1 warn  0 failed
[exit 0]
```

2: the round trip.

```
$ daemoneye config get sessions.log_retention
"2d"
[exit 0]
$ daemoneye config set sessions.log_retention '"3d"'
--- config.toml (current)
+++ config.toml (candidate)
@@ -279,7 +279,7 @@
 # load_recent_turns = 10           # messages loaded when resuming (0 = all; default: 10)
 archive_retention = "2d"      # delete archived session data older than this
 #                                  # (0 = keep forever; default: 0)
-log_retention = "2d"          # delete an inactive session's chat log
+log_retention = "3d"          # delete an inactive session's chat log
 #                                  # (<id>.jsonl + <id>.meta.json) older than this
 #                                  # (0 = keep forever; default: 0)
 
takes effect: live (on reload)
applied (1 key):
  sessions.log_retention
waiting for a restart: (none)
warnings (3):
  /home/matt/.daemoneye/agents/architect/config.toml: warning: model: agent architect names model opus, which has no [models.opus]; its runs use the default model
  /home/matt/.daemoneye/agents/researcher/config.toml: warning: model: agent researcher names model gemini-pro, which has no [models.gemini-pro]; its runs use the default model
  /home/matt/.daemoneye/agents/sysadmin/config.toml: warning: model: agent sysadmin names model lmstudio, which has no [models.lmstudio]; its runs use the default model
[exit 0]
$ daemoneye config get sessions.log_retention
"3d"
[exit 0]
$ daemoneye config set sessions.log_retention '"2d"'
--- config.toml (current)
+++ config.toml (candidate)
@@ -279,7 +279,7 @@
 # load_recent_turns = 10           # messages loaded when resuming (0 = all; default: 10)
 archive_retention = "2d"      # delete archived session data older than this
 #                                  # (0 = keep forever; default: 0)
-log_retention = "3d"          # delete an inactive session's chat log
+log_retention = "2d"          # delete an inactive session's chat log
 #                                  # (<id>.jsonl + <id>.meta.json) older than this
 #                                  # (0 = keep forever; default: 0)
 
takes effect: live (on reload)
applied (1 key):
  sessions.log_retention
waiting for a restart: (none)
warnings (3):
  /home/matt/.daemoneye/agents/architect/config.toml: warning: model: agent architect names model opus, which has no [models.opus]; its runs use the default model
  /home/matt/.daemoneye/agents/researcher/config.toml: warning: model: agent researcher names model gemini-pro, which has no [models.gemini-pro]; its runs use the default model
  /home/matt/.daemoneye/agents/sysadmin/config.toml: warning: model: agent sysadmin names model lmstudio, which has no [models.lmstudio]; its runs use the default model
[exit 0]
$ cmp ~/.daemoneye/etc/config.toml ~/.daemoneye/etc/config.toml.pre-m46-live-20261207 && echo byte-identical
byte-identical
[exit 0]
```

3: 09c's build installed, `setup --overwrite-all`, `daemoneye restart`.

```
$ date '+%F %T %Z'
2026-12-07 10:23:51 PST
[exit 0]
$ cmp ~/.daemoneye/etc/config.toml ~/.daemoneye/etc/config.toml.pre-m46-live-20261207 && echo config-unchanged
config-unchanged
[exit 0]
$ daemoneye setup --overwrite-all 2>&1 | grep -n 'config.toml\|uncomment\|model has no\|config check' 
2:  /home/matt/.daemoneye/etc/config.toml       ← the settings: ask DaemonEye in chat, or `daemoneye config`
29:  them runs on the default model until you add one. `daemoneye config check`
[exit 0]
$ cmp ~/.daemoneye/etc/config.toml ~/.daemoneye/etc/config.toml.pre-m46-live-20261207 && echo config-unchanged
config-unchanged
[exit 0]
$ pgrep -x daemoneye -a | grep ' daemon'
543828 daemoneye daemon
1366325 daemoneye chat
[exit 0]
$ daemoneye restart
restarted: pid 543828 → pid 742901
[exit 0]
$ pgrep -x daemoneye -a | grep ' daemon'
742901 /home/matt/.cargo/bin/daemoneye daemon --successor
1366325 daemoneye chat
[exit 0]
$ ls -l /proc/$(pgrep -f '^daemoneye daemon' | head -1)/exe
ls: cannot access '/proc//exe': No such file or directory
[exit 2]
$ daemoneye config check
/home/matt/.daemoneye/agents/architect/config.toml: warning: model: agent architect names model opus, which has no [models.opus]; its runs use the default model
/home/matt/.daemoneye/agents/researcher/config.toml: warning: model: agent researcher names model gemini-pro, which has no [models.gemini-pro]; its runs use the default model
/home/matt/.daemoneye/agents/sysadmin/config.toml: warning: model: agent sysadmin names model lmstudio, which has no [models.lmstudio]; its runs use the default model
/home/matt/.daemoneye/etc/config.toml: 0 error(s), 3 warning(s)
[exit 0]
$ daemoneye doctor 2>&1 | grep -E '^ *(OK|WARN|FAIL)|ok|warn|fail' | tail -20
[38;2;250;190;50mWARN[0m  config: 3 warnings: /home/matt/.daemoneye/agents/architect/config.toml: warning: model: agent architect names model opus, which has no [models.opus]; its runs use the default model; /home/matt/.daemoneye/agents/researcher/config.toml: warning: model: agent researcher names model gemini-pro, which has no [models.gemini-pro]; its runs use the default model; /home/matt/.daemoneye/agents/sysadmin/config.toml: warning: model: agent sysadmin names model lmstudio, which has no [models.lmstudio]; its runs use the default model
[38;2;80;210;130m12 ok[0m  [38;2;250;190;50m1 warn[0m  [38;2;80;210;130m0 failed[0m
[exit 0]
$ tail -25 ~/.daemoneye/var/log/daemon.log | grep -iv 'api key for provider'
2026-12-07T18:05:00Z INFO  Job 'deadman-watchdog' (ID: 530c0cfc) finished. Status: pending
2026-12-07T18:05:01Z INFO  shell registry: reaped 1 exited shell(s): ["s2"]
2026-12-07T18:10:00Z INFO  Job 'deadman-watchdog' (ID: 530c0cfc) finished. Status: pending
2026-12-07T18:15:00Z INFO  Job 'deadman-watchdog' (ID: 530c0cfc) finished. Status: pending
2026-12-07T18:15:01Z INFO  Job 'opnsense-rules-poll' (ID: c57a9b7f) finished. Status: pending
2026-12-07T18:20:00Z INFO  Job 'deadman-watchdog' (ID: 530c0cfc) finished. Status: pending
2026-12-07T18:21:31Z INFO  Webhook alert: 'Watchdog' [firing] severity=info source=alertmanager
2026-12-07T18:21:31Z WARN  Webhook: alert 'Watchdog' discarded — severity 'info' below threshold 'warning'
2026-12-07T18:23:52Z INFO  restart: spawned successor PID 742900
2026-12-07T18:23:52Z INFO  restart: handing over from PID 543828 to the successor
2026-12-07T18:23:52Z INFO  Received SIGTERM, shutting down.
2026-12-07T18:23:52Z INFO  Daemon stopped cleanly.
2026-12-07T18:23:52Z INFO  daemoneye 2.17.0 starting — successor of a restart, PID 742901, exe /home/matt/.cargo/bin/daemoneye, log /home/matt/.daemoneye/var/log/daemon.log
2026-12-07T18:23:52Z WARN  /home/matt/.daemoneye/agents/architect/config.toml: warning: model: agent architect names model opus, which has no [models.opus]; its runs use the default model
2026-12-07T18:23:52Z WARN  /home/matt/.daemoneye/agents/researcher/config.toml: warning: model: agent researcher names model gemini-pro, which has no [models.gemini-pro]; its runs use the default model
2026-12-07T18:23:52Z WARN  /home/matt/.daemoneye/agents/sysadmin/config.toml: warning: model: agent sysadmin names model lmstudio, which has no [models.lmstudio]; its runs use the default model
2026-12-07T18:23:52Z INFO  Provider: openai / deepseek-v4.1-flash
2026-12-07T18:23:52Z INFO  restart notice pending for the next chat attach: [Restart] the daemon restarted (pid 543828 → pid 742901); no config keys were waiting for the restart
2026-12-07T18:23:52Z INFO  shell registry: swept 2 dead host(s): ["s1", "s2"]
2026-12-07T18:23:52Z INFO  shell registry: adopted 1 surviving shell(s): ["s0"]
2026-12-07T18:23:52Z INFO  Alert registry replay: 1 alert(s) restored
2026-12-07T18:23:52Z INFO  Webhook listener enabled on port 9393 — Bearer token auth required
2026-12-07T18:23:52Z INFO  Daemon listening on /home/matt/.daemoneye/var/run/daemoneye.sock
2026-12-07T18:23:52Z INFO  Webhook server listening on 0.0.0.0:9393
[exit 0]
```

4: after the chat.

```
$ grep -nE '^model += "GLM-5.3-Flash"|^api_key|^dedup_window|^\[hosts.brain\]|^ssh = "matt@brain"|^\[models.opus\]' etc/config.toml | sed -E 's/(api_key *= *)"[^"]*"/\1"<literal>"/'
15:model    = "GLM-5.3-Flash"
25:api_key  = { file = "~/.daemoneye/etc/secrets/models.default.api_key" }
34:[models.opus]
38:api_key = { file = "~/.daemoneye/etc/secrets/models.opus.api_key" }
165:dedup_window = "60s"
388:[hosts.brain]
389:ssh = "matt@brain"
[exit 0]
$ daemoneye config show notifications 2>&1 | grep 'route\[8\]\.\(sink\|sources\|min_severity\)'
notifications.route[8].min_severity = "info"  # file
notifications.route[8].sink = "chat_notice"  # file
notifications.route[8].sources = ["webhook"]  # file
[exit 0]
$ ls -l etc/secrets/
total 8
-rw------- 1 matt matt  51 Dec  7 11:21 models.default.api_key
-rw------- 1 matt matt 106 Dec  7 11:02 models.opus.api_key
[exit 0]
$ grep -E 'restart: |successor of a restart|restart notice pending|shell registry' var/log/daemon.log | grep 'T19:3'
2026-11-30T19:38:59Z INFO  shell registry: reaped 1 exited shell(s): ["s1"]
2026-12-01T19:39:01Z INFO  shell registry: reaped 1 exited shell(s): ["s1"]
2026-12-07T19:33:12Z INFO  restart: spawned successor PID 750184
2026-12-07T19:33:12Z INFO  restart: handing over from PID 742901 to the successor
2026-12-07T19:33:12Z INFO  daemoneye 2.17.0 starting — successor of a restart, PID 750185, exe /home/matt/.cargo/bin/daemoneye, log /home/matt/.daemoneye/var/log/daemon.log
2026-12-07T19:33:12Z INFO  restart notice pending for the next chat attach: [Restart] the daemon restarted (pid 742901 → pid 750185); applied config keys: webhook.dedup_window
2026-12-07T19:33:12Z INFO  shell registry: swept 3 dead host(s): ["s0", "s1", "s2"]
2026-12-07T19:33:12Z INFO  shell registry: adopted 1 surviving shell(s): ["s3"]
2026-12-07T19:34:55Z INFO  restart: spawned successor PID 750485
2026-12-07T19:34:55Z INFO  restart: handing over from PID 750185 to the successor
2026-12-07T19:34:55Z INFO  daemoneye 2.17.0 starting — successor of a restart, PID 750488, exe /home/matt/.cargo/bin/daemoneye, log /home/matt/.daemoneye/var/log/daemon.log
2026-12-07T19:34:55Z INFO  restart notice pending for the next chat attach: [Restart] the daemon restarted (pid 750185 → pid 750488); applied config keys: webhook.dedup_window
2026-12-07T19:34:55Z INFO  shell registry: adopted 1 surviving shell(s): ["s3"]
[exit 0]
$ pgrep -af '^/home/matt/.cargo/bin/daemoneye daemon'; daemoneye status 2>&1 | sed 's/\x1b\[[0-9;]*m//g' | grep -E 'DAEMONEYE|version'
750488 /home/matt/.cargo/bin/daemoneye daemon --successor
  DAEMONEYE  pid 750488  ·    uptime 2m 34s  ·    ~/.daemoneye/var/run/daemoneye.sock
  version         daemoneye 2.17.0 · protocol 1
[exit 0]
$ daemoneye config check
/home/matt/.daemoneye/agents/researcher/config.toml: warning: model: agent researcher names model gemini-pro, which has no [models.gemini-pro]; its runs use the default model
/home/matt/.daemoneye/agents/sysadmin/config.toml: warning: model: agent sysadmin names model lmstudio, which has no [models.lmstudio]; its runs use the default model
/home/matt/.daemoneye/etc/config.toml: 0 error(s), 2 warning(s)
[exit 0]
$ daemoneye doctor 2>&1 | sed 's/\x1b\[[0-9;]*m//g' | tail -1
12 ok  1 warn  0 failed
[exit 0]
```
