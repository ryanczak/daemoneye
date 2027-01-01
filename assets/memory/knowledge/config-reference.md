---
tags: [daemoneye, config, configuration, config.toml, keys, defaults, reload, restart]
summary: Every ~/.daemoneye/etc/config.toml key — type, range, default, and whether a change lands on reload or waits for a restart
relates_to: [agent-runtime-layout, webhook-setup, scripts-and-sudoers]
---

# Config Reference

Every key `~/.daemoneye/etc/config.toml` can hold, with its type, range,
default, and when a change takes effect. An editor with a TOML schema
extension (Taplo) completes and validates those keys live: the seeded
starter's first line points at the copy seeded beside it,
`~/.daemoneye/etc/config.schema.json`, which is the same schema this
reference is generated from.

This file is generated from the config schema by `config_reference()` in
`src/config/reference.rs` — do not edit it by hand. Edit the schema's source
(the doc comments on the `Config` structs) and the test regenerates it.

**How a change lands.** Config changes go through the `set_config` /
`unset_config` tools (always available): the change is planned and validated
first — an invalid one is refused with the reason and the file is unchanged —
then always asked (never session-approved) with secrets masked, and after the
approval the value is written atomically and the daemon reloads the config,
reporting the keys that changed and the keys that wait for a restart. From the
command line, `daemoneye config set` / `daemoneye config unset` do the same
without the prompt. A hand edit of the file lands at `daemoneye reload` (or a
restart). Secrets — `models.<name>.api_key`, `webhook.secret` — show masked in
every read; they are never echoed back.

The `Takes effect` column is generated from the schema's reload classes
(`x-reload` in `src/config/schema.rs`): a key marked live swaps into the
running config on reload; everything else keeps its running value until a
daemon restart.

## `[ai]`

Global AI settings from the `[ai]` section of `config.toml`.
Provider and model configuration has moved to `[models.<name>]` entries.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `ai.connect_timeout` | `ConfigDuration` | `30s` | reload | TCP/TLS connect budget. Defaults to `"30s"`. |
| `ai.first_token_timeout` | `ConfigDuration` | `10m` | reload | Max wait for the first real token of a response. Covers slow prefill on long prompts. Defaults to `"10m"`. |
| `ai.role` | string | `daemoneye` | reload | Name of a role in `etc/prompts/` (without `.md`) or a built-in (`daemoneye`, `sre`): the role's text, then the built-in base, make the system prompt. A role with no text falls back to `daemoneye`. Defaults to `"daemoneye"`. |
| `ai.stream_idle_timeout` | `ConfigDuration` | `4m` | reload | Max gap between chunks once the stream has produced a token. Defaults to `"4m"`. |

## `[approvals]`

Default approval mode for every action DaemonEye can ask about, one key
per gate.

Each gate takes `"allow"` (skip the prompt for that class from the moment
a new session opens), `"ask"` (the default: the user decides every call)
or `"deny"` (refuse without asking). `commands` and `remote_commands`
also take `"safe"`, which auto-approves only what the read-only command
classifier calls safe, adjusted by `safe_commands`. The legacy boolean
form still loads — `true` meaning `"allow"`, `false` meaning `"ask"` —
with a warning naming the string to write. `allow` on a floor gate
(`new_hosts`, `sandbox_escape`, `restart`) is a load error: a floor gate
takes only `"ask"` or `"deny"`.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `approvals.agents` | `GateSetting` | `ask` | reload | `create_agent`. |
| `approvals.commands` | `GateSetting` | `safe` | reload | `run_terminal_command` on the daemon host, non-sudo (foreground and `wait: false`). |
| `approvals.config` | `GateSetting` | `ask` | reload | `set_config`, `unset_config`, `set_config_secret`'s file plan, config edits. |
| `approvals.deletes` | `GateSetting` | `ask` | reload | `delete_script`, `delete_runbook`, `delete_agent`. |
| `approvals.factory` | `GateSetting` | `ask` | reload | `factory_setup`, `factory_start`. Never grantable: each start spends money on model calls. |
| `approvals.file_edits` | `GateSetting` | `ask` | reload | `edit_file` (every operation, local or `host`), not sudo, not config. |
| `approvals.fit` | `GateSetting` | `ask` | reload | `trial_sandbox` (first trial of a target), `apply_sandbox_fit`. |
| `approvals.ghost_commands` | boolean | `false` | reload | Ghost shells: allow non-sudo commands without requiring the script to be listed in `auto_approve_scripts`.  Can also be set per-runbook via the `auto_approve_commands: true` frontmatter field.  Default: `false`. |
| `approvals.ghost_spawn` | `GateSetting` | `ask` | reload | `spawn_ghost_shell` from chat. |
| `approvals.kits` | `GateSetting` | `ask` | reload | `write_kit`, `delete_kit`. |
| `approvals.mcp` | `GateSetting` | `ask` | reload | MCP tool calls (`[mcp.servers.<n>] auto_approve` stays as a per-tool `allow`). |
| `approvals.new_hosts` | `GateSetting` | `ask` | reload | A command to an unconfigured destination. |
| `approvals.prompts` | `GateSetting` | `ask` | reload | `write_role`, `delete_role` (the role prompts under `etc/prompts/`). Never grantable: the `[A]` offer is never shown and no session grant covers a role write. |
| `approvals.remote_commands` | `GateSetting` | `ask` | reload | Non-sudo commands on a configured `[hosts.*]` host. |
| `approvals.remote_sudo` | `GateSetting` | `ask` | reload | Sudo commands on a configured host. |
| `approvals.restart` | `GateSetting` | `ask` | reload | `restart_daemon`. |
| `approvals.runbooks` | `GateSetting` | `ask` | reload | `write_runbook`. |
| `approvals.safe_commands.add` | array of string | `[]` | reload | Commands (one or more words each) that are safe with any arguments, on top of the built-in table. Default: none. |
| `approvals.safe_commands.remove` | array of string | `[]` | reload | Commands or `command subcommand` prefixes taken out of the safe set; `remove` wins over `add` and over the built-in table. Default: none. |
| `approvals.sandbox_changes` | `GateSetting` | `ask` | reload | `publish_port`, `unpublish_port`, `save_template`. |
| `approvals.sandbox_escape` | `GateSetting` | `ask` | reload | A ghost reaching outside its sandbox, or a chat command in a host shell while chat sandboxing is on. |
| `approvals.sandbox_runs` | `GateSetting` | `ask` | reload | `run_sandbox`. |
| `approvals.sandbox_shells` | `GateSetting` | `ask` | reload | `open_shell` with `sandbox`. |
| `approvals.schedules` | `GateSetting` | `ask` | reload | `schedule_command`, `update_schedule`, `cancel_schedule`, `delete_schedule`. |
| `approvals.scripts` | `GateSetting` | `ask` | reload | `write_script`. |
| `approvals.skills` | `GateSetting` | `ask` | reload | `install_skill`, `update_skill`, `remove_skill`, `write_skill`. |
| `approvals.sudo` | `GateSetting` | `ask` | reload | Sudo commands on the daemon host. |
| `approvals.sudo_file_edits` | `GateSetting` | `ask` | reload | `edit_file` with `sudo: true`. |
| `approvals.user_shell` | `GateSetting` | `ask` | reload | A command or `send_input` into the user's own `/shell` shell. |
| `approvals.yolo` | boolean | `false` | reload | Approve every call that would otherwise be asked, without prompting, in every chat session (the floor gates and credential prompts stay asked, and `deny` still refuses). One session turns it on with `daemoneye chat --yolo` or `/approvals yolo on`. Default: `false`. |

## `[budget]`

Daily spend budget (`[budget]` in config.toml).

The cap is compared against the ledger's *local*-day total
([`crate::daemon::spend::SpendLedger::spent_today`]), not the UTC day the
`status` cost breakdowns use.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `budget.max_cost_per_day` | number | `0.0` | reload | Maximum USD spend per local calendar day. `0` (the default) means off — nothing is ever refused. A negative value is warned about at load and treated as `0`. |

## `[chat]`

Chat-surface configuration (`[chat]` in config.toml).

The status bar's glyph dialect. When the locale (`LANG`, `LC_ALL`,
`LC_CTYPE`) is not UTF-8 the bar speaks `ascii` whatever `glyphs` says.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `chat.attach_detach_key` | `DetachKey` | `ctrl-]` | reload | The key that detaches from an attached shell (`/attach`, `/shell`, `/sandbox`): `ctrl-]`, `ctrl-\`, `ctrl-^`, `ctrl-_` or `ctrl-d`. Default: `ctrl-]`. With `ctrl-d` a lone press detaches and two presses send EOF; any other key detaches at once and `Ctrl-d` is an ordinary byte. |
| `chat.glyphs` | `GlyphDialect` | `emoji` | reload | The status bar's glyph dialect: `emoji`, `symbols` or `ascii`. Any other value is a load error naming the three. Default: `emoji`. When the locale is not UTF-8 the bar speaks ASCII whatever this says. |
| `chat.max_auto_turns` | integer ≥ 0 | `5` | reload | How many consecutive automatic turns (woken by a background task's completion notice) run without a typed turn: `5` by default, `0` turns auto-turns off entirely. When the cap stops a wake the chat gets one pause notice; typing any message resets the count. |

## `[compaction]`

Compaction budget and threshold configuration.

Controls token-pressure-driven compaction: when to elide, when to compact,
and what the post-compaction target should be.  The `emergency_pct` field
is parsed now but consumed in phase 08 (async emergency compaction).

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `compaction.compact_at_pct` | integer ≥ 0 | `60` | reload | Build a digest and cut the working set at this %. |
| `compaction.elide_at_pct` | integer ≥ 0 | `50` | reload | Elide oversized old tool_results at this % of the context window. |
| `compaction.emergency_pct` | integer ≥ 0 | `85` | reload | Synchronous emergency compaction threshold (consumed in phase 08; parsed now so configs written today keep working). |
| `compaction.extract_memories` | boolean | `false` | reload | When true, each (interactive, async) epoch build asks the digest model to propose 0–3 durable facts, written to persistent memory (category "knowledge", source "compaction"). Off by default — one small-model call per epoch, and it writes to shared memory. |
| `compaction.rollup_after` | integer ≥ 0 | `10` | reload | Number of uncovered epochs that triggers a chapter rollup. When the count of uncovered epochs exceeds this value, the oldest ROLLUP_FOLD (5) uncovered epochs are folded into one chapter record. Default: 10. |
| `compaction.target_pct` | integer ≥ 0 | `40` | reload | Post-compaction working-set target as % of the context window. It must not be below `compact_at_pct`; a pair that is gets both reset. |

## `[context]`

Runtime environment declaration — tells the AI how to calibrate caution,
blast-radius assessment, and security posture.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `context.environment` | `Environment` | `personal` | reload | One of: `personal`, `development`, `staging`, `production`. Any other value is a load error naming the four. Defaults to `personal`. |

## `[daemon]`

Daemon startup configuration.

No keys. Daemon behaviour is configured in the other sections.


## `[digest]`

Session-compaction digest configuration.

The structured digest (event tallies + artifact scans) always runs when
token pressure crosses the digest threshold.  The optional *narrative*
step calls a cheap AI model to turn the about-to-be-dropped turns into a
short natural-language summary.  With async compaction (phase 08), the
narrative cost is per-epoch and off the interactive path, so it defaults
to `true`.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `digest.narrative_enabled` | boolean | `true` | reload | When true, each digest pass calls the `[models.digest]` entry (falling back to `[models.default]`) to generate a narrative summary of the compacted turns; the narrative is prepended to the structured tally. Default: true (cost is per-epoch and off the interactive path as of phase 08). |

## `[events]`

Event log rotation and retention configuration (`[events]` in config.toml).

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `events.retention` | `ConfigDuration` | `90d` | reload | Delete dated event segments whose day is older than the date of `now − retention`. `"0s"` = keep forever. The legacy single-file event log is never deleted. Default: `"90d"`. |

## `[factory]`

Factory settings (`[factory]`). Daemon-wide: one factory per daemon, its
runs across all configured repos.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `factory.cost_cap_usd` | number | `5.0` | reload | The spend cap per run, in USD: a run that reaches it parks for a person. 0 means no cap. Default: 5. |
| `factory.executor.allow_host` | boolean | `false` | reload | Whether the executor, and an architect who takes a phase over, may work without a sandbox: on the daemon's host, as its user, with nobody asked before a command. Only read while `[sandbox] enabled` is off, when no run starts without it. Default: false. |
| `factory.executor.max_turns` | integer ≥ 0 | `1200` | reload | Model turns DaemonEye's executor may take for a phase before the architect looks at it. Default: 1200. |
| `factory.executor.native` | boolean | `false` | reload | Whether DaemonEye itself is the executor, as the agent that `factory.roles.executor` names. Off, rexyMCP is. Not finished yet, so leave it off. Default: false. |
| `factory.executor.stall_replies` | integer ≥ 0 | `100` | reload | Replies in a row that change no file but the phase doc, until the step ends and the architect looks at it. The executor is told at half of them. Replies that only run the checks do not count: 45 of those end it too. 0 turns both off. Default: 100. |
| `factory.max_assists` | integer ≥ 0 | `3` | reload | Escalation round trips a phase may take before the run parks. Default: 3. |
| `factory.max_concurrent_runs` | integer ≥ 0 | `1` | reload | How many factory runs may execute at once; further starts wait. Default: 1. |
| `factory.max_step_turns` | integer ≥ 0 | `200` | reload | Model turns one step of the architect or the reviewer may take before the run parks. Default: 200. |
| `factory.roles.architect` | string | `factory-architect` | reload | The agent name the architect role runs as. Default: `"factory-architect"`. |
| `factory.roles.executor` | string | `factory-executor` | reload | The agent name the executor role runs as. Default: `"factory-executor"`. Used while `factory.executor.native` is on. |
| `factory.roles.executor_model` | string | none | reload | The `[models.<name>]` entry the rexyMCP executor runs on. Unset: the repository's own `rexymcp.toml` names the model. Must name an OpenAI-compatible provider (`openai`, `ollama` or `lmstudio`). |
| `factory.roles.reviewer` | string | `factory-reviewer` | reload | The agent name the reviewer role runs as. Default: `"factory-reviewer"`. |
| `factory.sandboxes.cache_max` | `ByteSize` | `40GiB` | reload | The most disk space of each of a repository's three build caches, such as `"40GiB"`. A local sandbox of a factory run has its cache at `/cache`, so that a build is not from the beginning each time. It is `.cache/<repository>-<hash>/checks` or `…/executor` or `…/architect` under `workspace_root`, and is emptied before a sandbox opens when it holds more. `"0B"` means no cache. Default: `"40GiB"`. |
| `factory.sandboxes.cloud` | integer ≥ 0 | `0` | reload | How many cloud sandboxes factory runs may hold at once. Default: 0. |
| `factory.sandboxes.cloud_profile` | string | none | reload | The `[sandbox.profile.<name>]` a factory run's cloud sandbox is created from. A cloud profile is a profile with a `cloud` table. Required when `cloud` is above zero. |
| `factory.sandboxes.local` | integer ≥ 0 | `2` | reload | How many local sandboxes factory runs may hold at once. Default: 2. |
| `factory.sandboxes.local_profile` | string | `factory` | reload | The `[sandbox.profile.<name>]` a factory run's local sandbox is created from. Default: `"factory"`, which needs no definition: the built-in one has Rust, the package registries and 8 GiB. Used only while `[sandbox] enabled` is on and `local` is above zero. |
| `factory.workspace_root` | string | `~/src/daemoneye-factory` | reload | Where run worktrees go: `<workspace_root>/<repo>/<run>`. A leading `~/` is the user's home. Default: `"~/src/daemoneye-factory"`. |

## `[ghost]`

Daemon-wide limits for autonomous Ghost Shells.
These are hard ceilings that individual runbooks cannot exceed.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `ghost.max_concurrent_ghosts` | integer ≥ 0 | `3` | reload | Maximum number of ghost shells that may run concurrently. New ghost shells are dropped (with a warning) when this limit is reached. Set to 0 to disable the cap. Default: 3. |
| `ghost.max_ghost_turns` | integer ≥ 0 | `20` | reload | Hard upper limit on AI turns per ghost shell. Individual runbooks may set a lower value with `max_ghost_turns` but can never exceed this ceiling. Default: 20. |

## `[hosts]`

Named remote execution targets, keyed by host name.  Empty by default —
no `[hosts]` section is required.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `hosts.<name>.sandbox_profile` | string | none | reload | M18 container profile to run this host's commands under, or `"none"`. Parsed here; **not enforced** — the container work meets the host model in a later milestone. |
| `hosts.<name>.ssh` | string | `""` | reload | Any `ssh(1)` destination; `~/.ssh/config` is honoured, so a bare `Host` alias is valid.  Required — an entry without it is a config error. |
| `hosts.<name>.sudo_scripts` | array of string | `[]` | reload | Scripts that may be run under `sudo` on this host, the 1.x remote-sudoers model. Enforced for ghost runbooks whose `ssh_target` resolves to this host: a script not named here is refused before it runs. An **empty list restricts nothing** — every entry written before this field existed keeps its behaviour. |
| `hosts.<name>.tags` | array of string | `[]` | reload | Free-form labels for grouping.  Not interpreted by the daemon. |

## `[limits]`

Daemon-wide caps on tool call frequency and result size.
All limits default to the values previously baked into the source.
Set any field to `0` to remove that cap entirely.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `limits.max_tool_calls_per_session` | integer ≥ 0 | `0` | reload | Maximum cumulative tool calls across all turns in a single session. Default: 0 (no cap). |
| `limits.max_turns` | integer ≥ 0 | `0` | reload | Maximum AI turns allowed per interactive chat session. Ghost shells use `[ghost] max_ghost_turns` instead — this field has no effect on ghost sessions. Default: 0 (no cap). |
| `limits.per_tool.<name>` | integer ≥ 0 | `{}` | reload | Per-tool overrides for `per_tool_batch`.  Named entries win over the global value for that tool only.  Approval-gated tools are always exempt; any entry for them emits a warning at config load. Example: `read_file = 200` raises the cap for that tool only. |
| `limits.per_tool_batch` | integer ≥ 0 | `100` | reload | Maximum times any single no-approval tool (e.g. `read_file`, `search_repository`) may be called within one assistant turn. Approval-gated tools (`run_terminal_command`, `edit_file`, etc.) are always exempt — the user's per-call approval prompt is their gate. Default: 100.  Set to 0 for no cap. |
| `limits.tool_result_chars` | integer ≥ 0 | `16000` | reload | Maximum characters stored for each tool result in the conversation history.  The full result is still streamed live to the AI; only the copy kept in message history is capped to limit context bloat. Default: 16000.  Set to 0 for no cap. |
| `limits.total_tool_calls_per_turn` | integer ≥ 0 | `0` | reload | Maximum total tool calls (across all non-approval-gated tools) the AI may make in a single assistant turn. Approval-gated tools are always exempt, same as for `per_tool_batch`. Default: 0 (no cap). |
| `limits.turn_timeout` | `ConfigDuration` | `0s` | reload | Maximum wall-clock duration for a single interactive assistant turn, including tool execution. On expiry the turn ends with a visible error. Ghost shells have their own fixed 300 s per-turn budget. Default: `0s` (no limit). Recommended when enabled: `"1h"`. |

## `[logging]`

Daemon log rotation configuration (`[logging]` in config.toml).

The live `var/log/daemon.log` reached 25.8 MB in ~12 weeks (May–Aug 2025).
A 5 MB bound with 5 kept rotations caps total disk usage at ~25 MB while
preserving enough history for debugging.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `logging.log_keep_count` | integer ≥ 0 | `5` | reload | Number of rotated files to keep (`daemon.log.1` … `daemon.log.N`). Default: 5. |
| `logging.log_max_size` | `ByteSize` | `5MiB` | reload | Rotate `daemon.log` when it exceeds this size. Default: `"5MiB"`. |

## `[masking]`

User-defined additions to the sensitive-data masking filter.
Built-in patterns always run; these are appended to the set.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `masking.extra_patterns` | array of string | `[]` | reload | Additional regex patterns to redact before sending context to the AI. Each matching substring is replaced with `<REDACTED>`. Example: `["MYCO-[A-Z0-9]{32}", "sk_live_[A-Za-z0-9]{32}"]` |

## `[mcp]`

The `[mcp]` section: MCP servers keyed by name.

One `[mcp.servers.<name>]` table per MCP tool server. The name becomes
part of the tool name `mcp__<name>__<tool>`: 1–32 characters, ASCII
letters, digits, `-` and `_`, with no `__`. An entry sets exactly one
transport table: a `stdio` table (`command` required, with optional
`args`, `env`, `env_passthrough`, `cwd`) or an `http` table (`url`
required, with optional `headers`, `bearer_token`; prefer
`{ env = … }` or `{ file = … }` to a literal token). `roots` are the
directories the server is told it may work in (`roots/list`). A bad
entry is logged at daemon startup and skipped — it never stops the
daemon. rexyMCP (`rexymcp serve --config <repo>/rexymcp.toml`) checks a
`repo_path` against `CLAUDE_PROJECT_DIR`, not `roots/list`: set it in
`env`.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `mcp.servers.<name>.always_load` | boolean | `false` | reload |  |
| `mcp.servers.<name>.auto_approve` | array of string | `[]` | reload |  |
| `mcp.servers.<name>.enabled` | boolean | `true` | reload |  |
| `mcp.servers.<name>.http.bearer_token` | `Secret` | none | reload |  |
| `mcp.servers.<name>.http.headers.<name>` | string or table | `{}` | reload | A secret value: the value itself, an environment variable name read when used, or a file read at load |
| `mcp.servers.<name>.http.url` | string | none | reload |  |
| `mcp.servers.<name>.roots` | array of string | `[]` | reload |  |
| `mcp.servers.<name>.stdio.args` | array of string | `[]` | reload |  |
| `mcp.servers.<name>.stdio.command` | string | none | reload |  |
| `mcp.servers.<name>.stdio.cwd` | string | none | reload |  |
| `mcp.servers.<name>.stdio.env.<name>` | string | `{}` | reload |  |
| `mcp.servers.<name>.stdio.env_passthrough` | array of string | `[]` | reload |  |
| `mcp.servers.<name>.timeout` | `ConfigDuration` | `2m` | reload |  |

## `[models]`

Named model configurations.  At minimum a `[models.default]` entry should
be present; it is used when no session-level override is active.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `models.<name>.api_key` | `Secret` | none | reload | API key: a literal, `{ env = "NAME" }` or `{ file = "PATH" }`. Absent (or `""`) → resolved from the provider's environment variable (`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY`). |
| `models.<name>.cache_read_cost_per_mtok` | number | none | reload | Cache-read rate (Anthropic ephemeral cache; Gemini implicit cache). Typically ~10% of input rate for Anthropic. |
| `models.<name>.cache_write_cost_per_mtok` | number | none | reload | Cache-write rate (Anthropic cache creation; ~125% of input rate). |
| `models.<name>.context_window_tokens` | integer ≥ 0 | none | reload | Override the model's context-window size in tokens. Set this for local models where the automatic lookup is wrong. |
| `models.<name>.input_cost_per_mtok` | number | none | reload | Per-1M-token input cost in USD. None = unknown (will log warning). Local providers (lmstudio, ollama) are free by default; set a rate here to price a self-hosted model. |
| `models.<name>.max_tokens` | integer ≥ 0 | none | reload | Maximum tokens the model may generate per response. Defaults to 8192; raise it for long-form answers or models whose reasoning tokens count against the output budget. |
| `models.<name>.model` | string | `claude-sonnet-4-6` | reload | Model identifier passed to the API (e.g. `"claude-sonnet-4-6"`, `"gpt-4o"`, `"gemini-2.5-pro"`, `"llama3:70b"`). |
| `models.<name>.output_cost_per_mtok` | number | none | reload | Per-1M-token output cost in USD. |
| `models.<name>.provider` | `ModelProvider` | `anthropic` | reload | The provider: `"anthropic"`, `"openai"`, `"gemini"`, `"ollama"` or `"lmstudio"`; the OpenAI-compatible ones may carry options: `provider = { openai = { base_url = "…" } }`. |
| `models.<name>.reasoning_effort` | `ReasoningEffort` | none | reload | How much the model reasons before it answers: `"none"`, `"minimal"`, `"low"`, `"medium"`, `"high"`, `"xhigh"` or `"max"`. Absent = nothing is sent and the provider's default applies. Which levels a model takes is the provider's rule. |

## `[notifications]`

Notification routing: built-in defaults plus user `[[notifications.route]]`
tables.

Each route table has a `sink` and filter keys:
- `min_severity`: one of `debug`, `info`, `warning`, `error` or
  `critical`, from lowest to highest.
- `sources`: any of `webhook`, `scheduler`, `watchdog`, `ghost`,
  `background`, `shell` and `daemon`.
- `names`.
- `statuses`: any of `firing`, `resolved` and `event`.

An empty list matches anything. A `command` route also needs a `command`
key, and only a `command` route may have one. Configured routes add to
the default routes:

| Sink | Default routes (a notice matching any one is routed) |
|---|---|
| `history` | webhook at `warning` or above; any ghost notice; any background notice |
| `chat_notice` | webhook at `warning` or above; any ghost, scheduler or watchdog notice |
| `analyze` | webhook alerts, firing or resolved, at `warning` or above |
| `command` | none: command routes exist only when configured |

With `default_routes = false` only the configured routes apply, so ghost
triggering stops unless an `analyze` route is configured. The alert
registry is not routed: it records every webhook alert at every severity.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `notifications.default_routes` | boolean | `true` | reload | Whether the built-in default routes stay on. Default: `true`. |
| `notifications.route[].command` | string | none | reload |  |
| `notifications.route[].min_severity` | `Severity` | none | reload |  |
| `notifications.route[].names` | array of string | `[]` | reload |  |
| `notifications.route[].sink` | `RouteSink` | none | reload |  |
| `notifications.route[].sources` | array of one of `webhook`, `scheduler`, `watchdog`, `ghost`, `background`, `shell`, `daemon`, `factory` | `[]` | reload |  |
| `notifications.route[].statuses` | array of one of `firing`, `resolved`, `event` | `[]` | reload |  |

## `[retention]`

Retention settings for artifact classes that are swept periodically.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `retention.mailbox_retention` | `ConfigDuration` | `7d` | reload | Keep agent mailbox entries (`agents/<name>/mailbox/<job_id>.json`) this long. `"0s"` = keep forever. Default: `"7d"`. |
| `retention.pane_log_retention` | `ConfigDuration` | `7d` | reload | Keep pane log files (`var/log/panes/<name>.log`) this long. `"0s"` = keep forever. Default: `"7d"`. |

## `[sandbox]`

Sandboxing for agent command execution via sbx (`[sandbox]`).
Nothing here takes effect while `enabled = false`.

One `[sandbox.profile.<name>]` per profile: `network` is `"none"` (no
egress), `"proxy"` (egress via the sbx proxy) or
`{ proxy = { allow = [...], deny = [...] } }` with per-sandbox host lists
(deny beats allow); `kit` is an agent name or a kit (a name under
`~/.daemoneye/kits/`, a path, git or OCI reference); `mixins` are kit
references added after the daemon's `daemoneye` mixin; `kit_args` are
passed as `--kit-arg <kit>.<arg>=<value>`; each
`[[sandbox.profile.<name>.secrets]]` is a `service` secret or a custom
secret (`host` list + `env`, optional `header` list) with a required
`source`; a `cloud = { … }` table runs the profile in the Docker cloud.
Set secrets with `--sandbox <name>` before `create`; a missing env var or
a refused set refuses the sandbox.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `sandbox.chat` | boolean | `true` | reload | Whether a chat session's commands run in its one chat sandbox: foreground commands in a shell inside it, `wait: false` commands in a dedicated shell inside the same sandbox. `false` runs both on the host. Default: true. Live. Used only while `enabled` is on. |
| `sandbox.chat_profile` | string | `chat` | reload | The `[sandbox.profile.<name>]` a chat sandbox is built from. Default: "chat" — with no `[sandbox.profile.chat]` defined, a built-in profile applies (the default profile with `network = "proxy"`). A cloud profile is an error: chat sandboxes are always local. Live. |
| `sandbox.enabled` | boolean | `false` | restart | Master feature flag. Default: false — behaviour is unchanged until set. |
| `sandbox.limits.cpus` | number | `2.0` | restart | CPU quota (`--cpus`). Default: 2.0. |
| `sandbox.limits.memory` | `ByteSize` | `1GiB` | restart | Memory ceiling, a size such as `"1GiB"` or `"512MiB"` (a whole number of MiB); rendered into sbx's `--memory` form (`1g`, `512m`) at create. Default: "1GiB". |
| `sandbox.max_memory` | `MaxMemory` | `auto` | reload | The total memory the running local sandboxes may hold: `"auto"` (half the host's RAM) or a size such as `"8GiB"`. See `daemon/executor/sbx_budget.rs`. |
| `sandbox.profile.<name>.clone` | string | none | reload | The host Git repository this profile's sandbox shell clones at create, an absolute path or `~/…`, passed as `sbx create --clone`. The agent works on an in-sandbox clone of the repository; the host repository is mounted read-only and gains a git remote `sandbox-<n>`, from which the user fetches the agent's commits. Requires `keep = true` — the clone's commits live only in the sandbox until fetched, and `sbx rm` drops them. Applies only to kept sandbox shells (`is_kept_sandbox`): ghosts, chats, `run_sandbox` and trials ignore it. The path must exist, and must not be a refused mount; sbx refuses a path that is not a Git repository at create. A cloud profile takes none. Default: absent. |
| `sandbox.profile.<name>.cloud.platform` | string | none | reload | The cloud sandbox's target platform, `linux/amd64` or `linux/arm64`, passed as `create --platform`. Unset leaves the choice to sbx's server. In TOML: `cloud.platform = "linux/arm64"`. Default: absent. |
| `sandbox.profile.<name>.cloud.size` | `CloudSize` | `small` | reload | The cloud sandbox's shape, sent to sbx as `create --type`. Default: "small". |
| `sandbox.profile.<name>.cloud.ttl` | `ConfigDuration` | `1h` | reload | The cloud sandbox's TTL, in sbx's `30m` / `2h` / `1h30m` shape. The create sends `--ttl <ttl> --on-timeout delete`, so a sandbox never outlives its daemon by accident; a zero ttl is a load error. Default: "1h". |
| `sandbox.profile.<name>.cloud.volumes` | array of string | `[]` | reload | Existing persistent cloud volumes to attach at create, each `NAME:/MOUNTPATH` (made with `sbx --cloud volume create`), passed as `-v <volume>` per entry. sbx calls volumes experimental: when two sandboxes mount one volume, the last to exit overwrites it with its snapshot. In TOML: `cloud.volumes = ["cache:/cache"]`. Default: empty. |
| `sandbox.profile.<name>.cpus` | number | none | reload | The sandbox's CPU count, sent as `sbx create --cpus`. Unset falls back to `[sandbox.limits] cpus`. Applies at the next sandbox create. A cloud sandbox takes none (its size comes from `cloud.size`). In TOML: `[sandbox.profile.<name>] cpus = 4`. Default: absent. |
| `sandbox.profile.<name>.env.<name>` | string | `{}` | reload | Non-secret environment variables set in the sandbox at create, as `-e KEY=VALUE` on the create. The daemon's own `DE_SHELL` is refused, and a secret-looking name warns: secrets belong in `[[sandbox.profile.<name>.secrets]]` or an `env_file`. In TOML: `[sandbox.profile.<name>] env = { KEY = "value" }`. Default: empty. |
| `sandbox.profile.<name>.env_file` | array of string | `[]` | reload | Host files of `KEY=VALUE` lines handed to `sbx create --env-file`, in the profile's order. Each path is absolute, or `~/…` against the daemon's home. In TOML: `[sandbox.profile.<name>] env_file = [...]`. Default: empty. |
| `sandbox.profile.<name>.keep` | boolean | `false` | reload | Keep one long-lived sandbox per profile for sandbox shells, named `de-shell-keep-<profile>`: it keeps its files across shells and daemon restarts, is stopped (never removed) when no shell uses it, and is reused by the next sandbox shell of the profile. Applies only to sandbox shells — ghosts, chats, `run_sandbox` and trials ignore it. A cloud profile takes none. Remove it with `sbx rm de-shell-keep-<profile>`. Default: false. |
| `sandbox.profile.<name>.kit` | string | `shell` | reload | The sbx workload: an agent name such as "shell", or a kit reference. Default: "shell". |
| `sandbox.profile.<name>.kit_args.<name>` | table of string | `{}` | reload | Kit arguments, as kit name → argument → value. In TOML: `[sandbox.profile.<name>.kit_args.<kit>]`. Default: empty. |
| `sandbox.profile.<name>.memory` | `ByteSize` | none | reload | The sandbox's memory, such as `"4GiB"`, sent as `sbx create --memory`. Unset falls back to `[sandbox.limits] memory`. Applies at the next sandbox create. A cloud sandbox takes none (its size comes from `cloud.size`). In TOML: `[sandbox.profile.<name>] memory = "4GiB"`. Default: absent. |
| `sandbox.profile.<name>.mixins` | array of string | `[]` | reload | Extra mixin kit references this profile composes on top of the daemon's `daemoneye` mixin. Default: empty. |
| `sandbox.profile.<name>.mounts[].host` | string | none | reload | The host directory to bind: absolute, or `~/…` expanded against the daemon's `$HOME`. Refused when it is the daemon's own state, sbx's own state, `$HOME` itself, or `/`. |
| `sandbox.profile.<name>.mounts[].path` | string | none | reload | The sandbox path the workspace appears as inside the sandbox. Absolute; never `/`, never `/de` or inside it (DaemonEye stages its own scripts and skills there, and a workspace would shadow them). |
| `sandbox.profile.<name>.mounts[].writable` | boolean | `false` | reload | `true` makes the workspace read-write; `false` (the default) makes it read-only. A fit sets `writable = true` only when a trial showed the target writing there. |
| `sandbox.profile.<name>.network` | `SandboxNetwork` | `none` | reload | The network mode: `"none"` (default, no route out) or `{ proxy = { allow, deny } }` (egress via the containerized proxy on a shared user-defined network, narrowed by `deny` and widened by `allow`). |
| `sandbox.profile.<name>.publish` | array of string | `[]` | reload | Ports this profile's sandbox publishes at create, each an sbx port spec (`"8080"`, `"127.0.0.1:3000:3000/tcp"`); the host side is always loopback. A cloud profile takes none. In TOML: `[sandbox.profile.<name>] publish = [...]`. Default: empty. |
| `sandbox.profile.<name>.pull` | string | none | reload | The create's image pull policy: `always`, `missing` or `never`. Unset means `never` with a `template` and `missing` without one. `always` warns: sbx reaches the registry on every create, which fails while the OS keychain is locked. A cloud sandbox takes none. In TOML: `[sandbox.profile.<name>] pull = "…"`. Default: unset. |
| `sandbox.profile.<name>.secrets[].env` | string | none | reload | A custom secret's environment variable name. Required for custom. |
| `sandbox.profile.<name>.secrets[].header` | array of string | `[]` | reload | A custom secret's bound HTTP headers. |
| `sandbox.profile.<name>.secrets[].host` | array of string | `[]` | reload | A custom secret's bound hosts. Present iff the secret is custom. |
| `sandbox.profile.<name>.secrets[].service` | string | none | reload | A service secret's name (`github`, `anthropic`, …). Present iff the secret is a service secret. |
| `sandbox.profile.<name>.secrets[].source` | `SecretSource` | none | reload | Where the value comes from — exactly one of the three forms: `source = { from_env = "GH_TOKEN" }`, `source = { command = "/usr/bin/pass …" }` or `source = { ref = "op://…" }`. |
| `sandbox.profile.<name>.template` | string | none | reload | A local sbx template tag this profile's sandbox is built from, such as `my-env:v1`, made with `sbx template save`. Passed as `create -t <tag>`; a missing tag fails the create. A cloud sandbox takes none. In TOML: `[sandbox.profile.<name>] template = "…"`. Default: absent (the image builds from its base). |
| `sandbox.profile.<name>.user` | string | none | reload | The user commands in this sandbox run as, `<name\|uid>[:<group\|gid>]`, passed as `sbx exec -u` (local only — a cloud sandbox runs commands as its own user). Default: absent (the sandbox's default user). |
| `sandbox.profile.<name>.workdir` | string | none | reload | The working directory commands in this sandbox start in, passed as `sbx exec -w <dir>` (local only). Default: absent (sbx's own default, the primary workspace). |
| `sandbox.script_profile` | string | none | reload | The `[sandbox.profile.<name>]` a scheduled script job's sandbox is created from. Unset: the default (local, mountless) profile. A profile with a `cloud = { … }` table runs scheduled scripts in a cloud sandbox. Live: applies to the next sandbox created. Used only while `enabled` is on. |

## `[sessions]`

Named session persistence configuration (`[sessions]` in config.toml).

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `sessions.archive_retention` | `ConfigDuration` | `0s` | reload | Delete session archive files whose mtime is older than this duration. `"0s"` = keep forever (default). |
| `sessions.auto_name_enabled` | boolean | `true` | reload | Enable the auto-naming suggestion.  Default: true. |
| `sessions.auto_name_turn_threshold` | integer ≥ 0 | `10` | reload | Automatically propose a session name after this many turns. Set to 0 to disable auto-naming.  Default: 10. |
| `sessions.load_recent_turns` | integer ≥ 0 | `10` | reload | Number of most-recent messages loaded when resuming a saved session. Set to 0 to load the complete history (may exceed context window).  Default: 10. |
| `sessions.log_retention` | `ConfigDuration` | `0s` | reload | Delete an inactive session's chat log (`<id>.jsonl`) and its resume state (`<id>.meta.json`) once the log has not been written for this duration. `"0s"` = keep forever (default). Archives and epoch files are never touched: they have their own lifecycle and feed the index. |

## `[shells]`

Shell-engine settings (`[shells]`).
These values control the PTY-backed shell engine shipped by M20; `rows` and
`cols` are the geometry every production spawn reads (`ShellsConfig::size`,
via `spawn_size`), and the screen model reads `scrollback_lines`.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `shells.cols` | integer 0–65535 | `120` | reload | Columns of the PTY every production spawn opens. Default: 120. |
| `shells.detach_close` | `ConfigDuration` | `1m` | reload | How long a chat session's non-dedicated shells survive its last presence detach. The daemon closes them when the window passes with no presence for the session. `"0s"` = never close on detach. Default: `"1m"`. |
| `shells.exited_retention` | `ConfigDuration` | `5m` | reload | How long an exited shell stays listed before it is reaped. Default: `"5m"`. |
| `shells.handoff_secs` | integer ≥ 0 | `15` | reload | How long a foreground `run_terminal_command` in an interactive chat may keep the turn waiting before the command is handed off instead: the call returns at once with a still-running notice and the command keeps running in the session's shell, its result arriving later as a completion notice. The call's own `timeout_secs` wins when given. `0` turns the hand-off off. Default: 15. |
| `shells.idle_reap` | `ConfigDuration` | `1h` | reload | How long a shell's recording must have been silent — no bytes added to its `.cast` — before the maintenance tick closes it, when it is not a user shell, has no command in flight and its host still answers at a prompt. `"0s"` = never reap. Default: `"1h"`. |
| `shells.log_retention` | `ConfigDuration` | `7d` | reload | How long to keep `var/log/shells/<id>.cast`, to the second (never rounded to whole days). `"0s"` = keep forever. Default: `"7d"`. |
| `shells.max_per_owner` | integer ≥ 0 | `5` | reload | Max concurrent shells one owner (a chat session, a ghost) may hold. 0 = unlimited. Default: 5. |
| `shells.rows` | integer 0–65535 | `40` | reload | Rows of the PTY every production spawn opens. Default: 40. |
| `shells.scrollback_lines` | integer ≥ 0 | `5000` | reload | Rows of scrollback the screen model retains per shell. Default: 5000. |
| `shells.sudo_window` | `ConfigDuration` | `15m` | reload | How long after a shell last completed a sudo command it counts as holding a live sudo session — sudo caches the credential per tty and every PTY shell is its own tty, so a sudo command with no `shell` argument is routed to this session's shell whose sudo is still inside this window. `"0s"` turns the routing off. Default: `"15m"`. |

## `[skills]`

Agent-skills settings (`[skills]`).
How the model sees and loads the installed agent skills: the
`## Available Skills` block in the chat prompt and `activate_skill`.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `skills.catalog_bytes` | `ByteSize` | `4KiB` | reload | The byte budget the `## Available Skills` block in the chat prompt must fit: descriptions are shortened first, then skills are dropped with a `(+N more — list_skills)` line. Default: `"4KiB"`. |
| `skills.enabled` | boolean | `true` | reload | Whether `activate_skill` may load an installed skill into a chat. Default: true. |
| `skills.max_download_bytes` | `ByteSize` | `10MiB` | reload | The largest download `skill install` from an archive or `SKILL.md` URL takes: the streamed body is refused as soon as it passes this, whatever a `Content-Length` header claims. Default: `"10MiB"`. |

## `[webhook]`

Webhook ingestion configuration.
When enabled, DaemonEye listens for HTTP POST alerts from Prometheus
Alertmanager, Grafana, or any generic JSON alerting tool.

| Key | Type | Default | Takes effect | Description |
|---|---|---|---|---|
| `webhook.auto_analyze` | boolean | `true` | restart | Run runbook-based AI analysis when a matching runbook is found. |
| `webhook.bind_addr` | string | `127.0.0.1` | restart | IP address to bind the webhook listener to. Default "127.0.0.1" (localhost only). Set to "0.0.0.0" to accept connections from all interfaces. |
| `webhook.dedup_window` | `ConfigDuration` | `5m` | restart | Suppress duplicate alerts by fingerprint for this duration. Default: `"5m"`. |
| `webhook.enabled` | boolean | `false` | restart | Whether the webhook endpoint is active. Disabled by default. |
| `webhook.port` | integer 0–65535 | `9393` | restart | TCP port to listen on. Default 9393. |
| `webhook.secret` | `Secret` | none | reload | Bearer token: a literal, `{ env = "NAME" }` or `{ file = "PATH" }`. Absent (or `""`) = no auth required. Live: a reload rotates it. Needed when the listener is enabled on a non-loopback `bind_addr`. |

## Value types

### `ByteSize`

A byte size such as "5MiB" or "1GiB" — units B, KiB, MiB, GiB and TiB (powers of 1024, case-sensitive); a bare number is refused

### `CloudSize`

The cloud sandbox's size (`[sandbox.profile.<name>.cloud] size`), sent as
sbx's `--type`: `included` (the allocation the account includes) or a
paid shape.

### `ConfigDuration`

A duration such as "90s", "10m", "1h30m" or "7d" — units d, h, m and s, each at most once, largest first; a bare number is refused

### `DetachKey`

The key that detaches from an attached shell. `ctrl-d` keeps today's
two-press rule (a lone press detaches, two send EOF); any other key
detaches at once, and `Ctrl-d` is an ordinary byte.

### `Environment`

The deployment environment (`[context] environment`).

### `GateSetting`

A gate's mode: "allow" (skip the prompt), "ask" (the user decides every call), "deny" (refuse without asking) — or "safe" on commands and remote_commands only, which auto-approves what the read-only classifier calls safe. The legacy boolean form still loads: true means "allow", false means "ask".

### `GlyphDialect`

The status bar's glyph dialect (`[chat] glyphs`).

### `MaxMemory`

The total memory the daemon's running local sandboxes may hold: "auto" (half the host's RAM) or a size such as "8GiB"

### `ModelProvider`

The model's provider: the bare word, or for the three OpenAI-compatible providers a table with their options

### `ReasoningEffort`

The levels, in the words of the OpenAI-compatible APIs.

### `RouteSink`

The sink a `[[notifications.route]]` table routes to.

### `SandboxNetwork`

How the sandbox reaches the network: "none" (default) or a proxy with allow and deny host lists

### `Secret`

A secret value: the value itself, an environment variable name read when used, or a file read at load

### `SecretSource`

Where a sandbox secret's value comes from: a daemon environment variable, a host command, or a reference sbx resolves

### `Severity`

The five notice severities, ordered least to most urgent.

