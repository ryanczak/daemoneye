---
tags: [daemoneye, config, configuration, config.toml, keys, defaults, reload, restart]
summary: Every ~/.daemoneye/etc/config.toml key — type, range, default, and whether a change lands on reload or waits for a restart
relates_to: [agent-runtime-layout, webhook-setup, scripts-and-sudoers]
---

# Config Reference

Every key `~/.daemoneye/etc/config.toml` can hold, with its type, range,
default, and when a change takes effect. The seeded template
(`assets/etc/config.toml`) shows the same keys as commented examples; where a
commented example and the default differ, the default here wins.

**How a change lands.** Asked to edit the config, the model uses `edit_file`
with `operation="edit"` on `~/.daemoneye/etc/config.toml`: the replacement is
parsed as the daemon's `Config` before anything is prompted — a result that
does not parse is refused and the file is unchanged — the prompt is always
asked (never session-approved) with secrets masked, and after the approval the
daemon reloads the config, reporting the keys that changed and the keys that
wait for a restart. A hand edit of the file lands at `daemoneye reload` (or a
restart). Secrets — `models.<name>.api_key`, `webhook.secret` — show masked in
every read; they are never echoed back.

A key under a restart-only section (`daemon`, `webhook`, `sandbox`,
`execution`) keeps its running value across a reload and needs a daemon
restart to land. Everything else swaps into the running config on reload.

## `[ai]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `ai.prompt` | string | any | `sre` | reload |
| `ai.first_token_timeout_secs` | integer | ≥ 0 | 600 | reload |
| `ai.stream_idle_timeout_secs` | integer | ≥ 0 | 240 | reload |
| `ai.connect_timeout_secs` | integer | ≥ 0 | 30 | reload |

## `[models.<name>]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `models.<name>.provider` | string | `anthropic` / `openai` / `gemini` / `ollama` / `lmstudio` | `anthropic` | reload |
| `models.<name>.api_key` | string | any (masked) | none | reload |
| `models.<name>.model` | string | any | `claude-sonnet-4-6` | reload |
| `models.<name>.base_url` | string | URL | none | reload |
| `models.<name>.context_window_tokens` | integer | ≥ 0 | none (auto-lookup) | reload |
| `models.<name>.max_tokens` | integer | ≥ 0 | none (8192 in effect) | reload |
| `models.<name>.input_cost_per_mtok` | number | ≥ 0 | none (warns) | reload |
| `models.<name>.output_cost_per_mtok` | number | ≥ 0 | none (warns) | reload |
| `models.<name>.cache_read_cost_per_mtok` | number | ≥ 0 | none | reload |
| `models.<name>.cache_write_cost_per_mtok` | number | ≥ 0 | none | reload |

## `[hosts.<name>]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `hosts.<name>.ssh` | string | any `ssh(1)` destination | required — empty is a config error | reload |
| `hosts.<name>.tags` | array of strings | any | `[]` | reload |
| `hosts.<name>.sudo_scripts` | array of strings | any | `[]` (restricts nothing) | reload |
| `hosts.<name>.sandbox_profile` | string | any (`"none"` or a profile name) | none | reload |

## `[mcp.servers.<name>]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `mcp.servers.<name>.transport` | string | `stdio` / `http` | required | reload |
| `mcp.servers.<name>.command` | string | any | none | reload |
| `mcp.servers.<name>.args` | array of strings | any | `[]` | reload |
| `mcp.servers.<name>.env` | inline table of strings | any | `{}` | reload |
| `mcp.servers.<name>.env_passthrough` | array of strings | any | `[]` | reload |
| `mcp.servers.<name>.cwd` | string (path) | absolute path | none | reload |
| `mcp.servers.<name>.roots` | array of strings (paths) | absolute paths | `[]` | reload |
| `mcp.servers.<name>.url` | string (URL) | `http://` / `https://` | none | reload |
| `mcp.servers.<name>.headers` | inline table of strings | any | `{}` | reload |
| `mcp.servers.<name>.bearer_token_env` | string | any | none | reload |
| `mcp.servers.<name>.enabled` | boolean | true/false | true | reload |
| `mcp.servers.<name>.always_load` | boolean | true/false | false | reload |
| `mcp.servers.<name>.auto_approve` | array of strings | any | `[]` | reload |
| `mcp.servers.<name>.timeout_secs` | integer | 1–3600 | 120 | reload |

One `[mcp.servers.<name>]` table per MCP tool server. The name becomes part of
the tool name `mcp__<name>__<tool>`: 1–32 characters, ASCII letters, digits,
`-` and `_`, with no `__`. A `stdio` server needs `command` (with optional
`args`, `env`, `env_passthrough`, `cwd`) and must not set `url`, `headers` or
`bearer_token_env`; an `http` server needs `url` and must not set `command`,
`args`, `env`, `env_passthrough` or `cwd`. `roots` are the directories the
server is told it may work in (`roots/list`). A bad entry is logged at daemon
startup and skipped — it never stops the daemon. rexyMCP (`rexymcp serve
--config <repo>/rexymcp.toml`) checks a `repo_path` against
`CLAUDE_PROJECT_DIR`, not `roots/list`: set it in `env`.

## `[masking]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `masking.extra_patterns` | array of strings (regex) | any | `[]` | reload |

## `[context]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `context.environment` | string | `personal` / `development` / `staging` / `production` | `personal` | reload |

## `[notifications]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `notifications.default_routes` | boolean | true/false | true | reload |
| `notifications.route` | list of route tables (written as repeated `[[notifications.route]]`) | each: `sink` (`history`, `chat_notice`, `command` or `analyze`) + filter keys | `[]` | reload |

Each route table has a `sink` and filter keys:
- `min_severity`: one of `debug`, `info`, `warning`, `error` or `critical`, from lowest to highest.
- `sources`: any of `webhook`, `scheduler`, `watchdog`, `ghost`, `background`, `shell` and `daemon`.
- `names`.
- `statuses`: any of `firing`, `resolved` and `event`.

An empty list matches anything. A `command` route also needs a `command` key, and only a `command` route may have one. Configured routes add to the default routes:

| Sink | Default routes (a notice matching any one is routed) |
|---|---|
| `history` | webhook at `warning` or above; any ghost notice; any background notice |
| `chat_notice` | webhook at `warning` or above; any ghost, scheduler or watchdog notice |
| `analyze` | webhook alerts, firing or resolved, at `warning` or above |
| `command` | none: command routes exist only when configured |

With `default_routes = false` only the configured routes apply, so ghost triggering stops unless an `analyze` route is configured. The alert registry is not routed: it records every webhook alert at every severity.

**Removed in 2.10.0 — never write these keys:** `[notifications] on_alert` and `[webhook] severity_threshold`. A config that sets either fails to load, at start and on `reload`, and the error shows the equivalent routes. The old alert command is now a `command` route:

```toml
[[notifications.route]]
sink = "command"
command = "notify-send '$DAEMONEYE_JOB' '$DAEMONEYE_MSG'"
sources = ["webhook"]
min_severity = "warning"
```

## `[webhook]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `webhook.enabled` | boolean | true/false | false | restart |
| `webhook.port` | integer | 0–65535 | 9393 | restart |
| `webhook.secret` | string | any (masked) | none | restart |
| `webhook.auto_analyze` | boolean | true/false | true | restart |
| `webhook.dedup_window_secs` | integer | ≥ 0 | 300 | restart |
| `webhook.bind_addr` | string (IP) | any | `127.0.0.1` | restart |

## `[ghost]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `ghost.max_ghost_turns` | integer | ≥ 0 | 20 | reload |
| `ghost.max_concurrent_ghosts` | integer | ≥ 0 (0 = unlimited) | 3 | reload |

## `[daemon]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `daemon.tmux_session` | string | any | unset — **ignored** (deprecated in 2.14: the daemon no longer observes tmux; a set value logs a warning) | restart |

## `[digest]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `digest.narrative_enabled` | boolean | true/false | true | reload |

## `[approvals]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `approvals.commands` | boolean | true/false | true | reload |
| `approvals.sudo` | boolean | true/false | false | reload |
| `approvals.scripts` | boolean | true/false | false | reload |
| `approvals.runbooks` | boolean | true/false | false | reload |
| `approvals.file_edits` | boolean | true/false | false | reload |
| `approvals.ghost_commands` | boolean | true/false | false | reload |

## `[limits]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `limits.per_tool_batch` | integer | ≥ 0 (0 = unlimited) | 100 | reload |
| `limits.total_tool_calls_per_turn` | integer | ≥ 0 (0 = unlimited) | 0 | reload |
| `limits.tool_result_chars` | integer | ≥ 0 (0 = unlimited) | 16000 | reload |
| `limits.max_turns` | integer | ≥ 0 (0 = unlimited) | 0 | reload |
| `limits.max_tool_calls_per_session` | integer | ≥ 0 (0 = unlimited) | 0 | reload |
| `limits.per_tool.<tool>` | integer | ≥ 0 (0 = unlimited) | none (per_tool_batch applies) | reload |
| `limits.turn_timeout_secs` | integer | ≥ 0 (0 = no deadline) | 0 | reload |

## `[compaction]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `compaction.elide_at_pct` | integer (% of context window) | ≥ 0 | 50 | reload |
| `compaction.compact_at_pct` | integer | ≥ 0 | 60 | reload |
| `compaction.target_pct` | integer | ≥ 0 | 40 | reload |
| `compaction.emergency_pct` | integer | ≥ 0 | 85 | reload |
| `compaction.rollup_after` | integer | ≥ 0 | 10 | reload |
| `compaction.extract_memories` | boolean | true/false | false | reload |

## `[sessions]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `sessions.auto_name_turn_threshold` | integer | ≥ 0 (0 = never) | 10 | reload |
| `sessions.auto_name_enabled` | boolean | true/false | true | reload |
| `sessions.load_recent_turns` | integer | ≥ 0 (0 = all) | 10 | reload |
| `sessions.archive_retention_days` | integer | ≥ 0 (0 = keep forever) | 0 | reload |
| `sessions.log_retention_days` | integer | ≥ 0 (0 = keep forever) | 0 | reload |

## `[events]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `events.retention_days` | integer | ≥ 0 (0 = keep forever) | 90 | reload |

## `[logging]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `logging.log_max_bytes` | integer (bytes) | ≥ 0 | 5242880 | reload |
| `logging.log_keep_count` | integer | ≥ 0 | 5 | reload |

## `[retention]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `retention.pane_log_retention_days` | integer | ≥ 0 (0 = keep forever) | 7 | reload |
| `retention.mailbox_retention_days` | integer | ≥ 0 (0 = keep forever) | 7 | reload |

## `[sandbox]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `sandbox.enabled` | boolean | true/false | false | restart |
| `sandbox.runtime` | string | `sbx` (only) | `sbx` | restart |
| `sandbox.image` | string | any | `daemoneye-agent-base` | restart |
| `sandbox.proxy_image` | string | any | `daemoneye-egress-proxy` | restart |
| `sandbox.workdir` | string (path) | any | `/de/work` | restart |
| `sandbox.run_as` | string (`uid:gid`) | any | `1000:1000` | restart |
| `sandbox.docker_host` | string (endpoint) | any | `unix:///run/user/1000/docker.sock` | restart |
| `sandbox.limits.memory` | string (Docker `--memory`) | any | `1g` | restart |
| `sandbox.limits.pids` | integer | ≥ 0 | 256 | restart |
| `sandbox.limits.cpus` | number | ≥ 0 | 2.0 | restart |
| `sandbox.limits.scratch` | string (size) | any | `2g` | restart |
| `sandbox.profile.<name>.network` | string | `none` / `proxy` | `none` | restart |
| `sandbox.profile.<name>.proxy_allow` | array of strings | any | `[]` | restart |
| `sandbox.profile.<name>.proxy_deny` | array of strings | any | `[]` | restart |
| `sandbox.profile.<name>.kit` | string | an agent name, or a kit (a name under `~/.daemoneye/kits/`, a path, git or OCI reference) | `shell` | restart |
| `sandbox.profile.<name>.mixins` | array of strings | kit references, added after the daemon's `daemoneye` mixin | `[]` | restart |
| `sandbox.profile.<name>.kit_args` | table of tables | `kit_args.<kit>.<arg> = "<value>"`, passed as `--kit-arg <kit>.<arg>=<value>`; a kit outside the profile's composition warns | `{}` | restart |
| `sandbox.profile.<name>.secrets` | array of tables | each `[[sandbox.profile.<name>.secrets]]` is a `service` secret, or a custom secret (`host` list + `env`, optional `header` list), with exactly one source: `from_env` (a daemon env var, sent on stdin), `command` (an absolute path; sbx runs it) or `ref` (`op://…` or an AWS ARN). Set with `--sandbox <name>` before create; a missing env var or a refused set refuses the sandbox | `[]` | restart |
| `sandbox.profile.<name>.location` | string | `local` / `cloud` | `local` | restart |
| `sandbox.profile.<name>.ttl` | string | one or more digits-unit groups, `h`/`m`/`s` units case-insensitive: `30m`, `2h`, `1h30m` | `1h` | restart |
| `sandbox.profile.<name>.cloud_size` | string | `micro` / `small` / `medium` / `large` / `xl` (1/2g, 2/4g, 4/8g, 8/16g, 16/32g) | `small` | restart |
| `sandbox.script_profile` | string | a `[sandbox.profile.<name>]` name; scheduled script jobs' sandbox profile (a `location = "cloud"` one runs them in cloud) | unset (default local profile) | restart |
| `sandbox.ghost_defaults.destroy_on_exit` | boolean | true/false | true | restart |
| `sandbox.ghost_defaults.mount_scripts` | string | `ro` (docker-only: no effect) | `ro` | restart |

## `[execution]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `execution.backend` | string | `pty` (only) | `pty` | restart |

## `[shells]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `shells.max_per_owner` | integer | ≥ 0 (0 = unlimited) | 5 | reload |
| `shells.exited_retention_secs` | integer | ≥ 0 | 300 | reload |
| `shells.detach_close_secs` | integer | ≥ 0 (0 = never close) | 60 | reload |
| `shells.idle_reap_secs` | integer | ≥ 0 (0 = never reap) | 3600 | reload |
| `shells.log_retention_days` | integer | ≥ 0 (0 = keep forever) | 7 | reload |
| `shells.scrollback_lines` | integer | ≥ 0 | 5000 | reload |
| `shells.rows` | integer | 10–200 (clamped) | 40 | reload |
| `shells.cols` | integer | 40–500 (clamped) | 120 | reload |

## `[chat]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `chat.glyphs` | string | `emoji` / `symbols` / `ascii`; any other value is a load error (warned at load, behaves as `emoji`) | `emoji` | reload |

The status bar's glyph dialect. When the locale (`LANG`, `LC_ALL`, `LC_CTYPE`)
is not UTF-8 the bar speaks `ascii` whatever this says.

## `[budget]`

| Key | Type | Range | Default | Takes effect |
|---|---|---|---|---|
| `budget.max_cost_per_day` | number (USD) | ≥ 0 (0 = no cap; negative treated as 0) | 0.0 | reload |
