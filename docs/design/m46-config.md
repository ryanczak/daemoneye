# M46 — Configuration management

*Design, 2026-12-04. The PE asked for it on 2026-12-04: "configuring
daemoneye via config.toml is becoming difficult because the number of
configuration parameters and their dependencies are difficult to express".
The PE approved the direction the same day ("let's do it!"), including
breaking the config format, adding `toml_edit`, adding `schemars` as a
direct dependency, and putting secret references in scope. The PE added
§ 3.6 the same day: "we also need to embrace the pattern that the agent
configures itself at the user's request. the user should not have to edit
files to change daemoneye settings."*

## 1. The problem, measured against `a112c525` (2.17.0)

- **Size and spread.** `Config` has 23 top-level sections and about 140
  keys, in `src/config/{types,sandbox,shells,models,mcp}.rs`. Other files
  name config entities: `agents/<n>/config.toml` names a model, a runbook's
  frontmatter names an agent and hosts, and a sandbox profile names kits
  under `kits/`.
- **Typos load cleanly.** Only three structs set `deny_unknown_fields`:
  `McpServerEntry`, `SandboxSecret` and `RouteConfig`. A
  `[sandbox.profile.x]` holding `tll = "2h"` loads, and the TTL stays `1h`.
- **The dependencies between keys are written only in comments, warnings
  and fallbacks.**
  - `ttl` and `cloud_size` apply only when `location = "cloud"`.
  - `proxy_allow` and `proxy_deny` apply only when `network = "proxy"`.
  - An MCP server's stdio fields and http fields exclude each other, and
    a sandbox secret needs exactly one kind and exactly one source. Both
    are checked by hand-written validators.
  - A ghost's sandbox profile is the one **named like its agent**
    (`sbx_lifecycle::profile_for`). When the names differ, the run
    silently gets the default profile.
  - `[sandbox] script_profile` naming no profile is a log warning, and
    the scripts then run on the default profile.
- **Choices are strings.** `provider`, `network`, `location`, `cloud_size`,
  `chat.glyphs` and `execution.backend` are `String`s, each checked late
  if at all. Sixteen keys carry their unit in the name (`_secs`, `_bytes`,
  `_days` …).
- **About a dozen validators work in three styles.** Some log
  (`SandboxConfig::validate`, `LimitsConfig::validate`,
  `DaemonConfig::validate` …), some return `Vec<String>` (`validate_hosts`,
  `validate_mcp`), some return `Result` (`validate_routes`), and two
  quietly correct the value (`validate_budget`, `validate_compaction`).
  `parse_config_text` runs five of them, and daemon startup runs another
  seven. `doctor` sees only "loaded" or the first parse error, and a reload
  reports none of the warnings.
- **Restart-only is decided per section**, hard-coded as `daemon`,
  `webhook`, `sandbox` and `execution`, plus the `webhook.secret`
  exception (`ConfigHandle::reload`).
- **The reference is hand-maintained.** `assets/etc/config.toml` is 501
  lines of commented examples, and
  `assets/memory/knowledge/config-reference.md` is 287 lines that
  `tests/doc_truth.rs` cross-checks by hand-written rules.

## 2. Principle

**The types carry the dependencies, and everything else is derived from
the types.** A key that only means something under another key is
written inside it. A choice is an enum. A reference to another entity is
checked. The docs, the editor schema, the reload classes and the CLI's
`explain` all come from the same declarations, so none of them can drift.

**The user never has to edit a file.** Every setting can be changed by
asking DaemonEye in chat. The AI changes it through the same validated
path the CLI uses, behind an approval that shows the diff. config.toml is
where the settings are stored, not the way the user changes them (§ 3.6).

Backward compatibility is not a goal (PE, 2026-12-04). An old key is
refused at load with its new spelling, extending the existing
`RemovedKeysError`. There is no automatic migration.

## 3. The four layers

### 3.1 Strict types

- **Every config struct sets `deny_unknown_fields`.** An unknown key is an
  error with a did-you-mean hint (`strsim`, already in the tree through
  `clap`). Tables keyed by user names (`models`, `hosts`,
  `sandbox.profile`, `mcp.servers`) stay maps; their *entries* are
  strict.
- **Choices are enums**, deserialized from the same lowercase strings
  they hold today. An invalid value is a parse error naming the valid
  ones, not a startup warning.
- **Units are types.** `Duration` reads `"90s"`, `"10m"` or `"1h30m"`, the
  shape sbx's `--ttl` already uses. `ByteSize` reads `"512KiB"` or
  `"16MiB"`. Keys drop their unit suffix: `first_token_timeout_secs = 600`
  becomes `first_token_timeout = "10m"`. Both parsers are hand-written in
  `src/config/`, with no new dependency.
- **Conditional keys nest.** For example:
  ```toml
  [sandbox.profile.researcher]
  network = { proxy = { allow = ["api.github.com"], deny = [] } }  # or "none"
  cloud   = { ttl = "2h", size = "small" }   # present = cloud, absent = local
  ```
  - An MCP server becomes `stdio = { command = …, args = … }` or
    `http = { url = …, headers = … }`.
  - A sandbox secret's source becomes one of `from_env`, `command` or
    `reference`, as an enum.
  - A model's provider-specific fields move under the provider.
  - Serde's externally tagged enums express all of these with no
    hand-written check.
- **Retired keys go.** `[execution]`, which holds only `backend = "pty"`,
  the sole value, and `[daemon] tmux_session` are removed. The loader
  names them.

### 3.2 One check, one report

`src/config/diagnostic.rs` holds `Diagnostic`, which carries:
- a severity: `Error` or `Warning`;
- a key path, as segments rendered TOML-style
  (`hosts."web.01".ssh`, `notifications.route[2].sink`);
- the file, with the line and column when the key is in it;
- a message, and an optional hint.

`check_config_text(path, text)` returns **every** diagnostic, not the
first, with the `Config` when there is no error.
- Lines come from `toml::de::Error::span()` for parse errors, and from
  `toml::de::DeTable::parse` spans for semantic ones. Both are in `toml`
  1.2, so this needs no new dependency.
- An `Error` refuses daemon start and refuses a reload whole, which keeps
  the running config.
- A `Warning` is logged at start, carried in the reload reply, and shown
  by `doctor` and `config check`.

**Every caller uses the same report:** daemon start, `reload`, `doctor`,
`edit_file` on config.toml and `daemoneye config check`.

**Checks that need the environment stay where they are:**
`self_host_problems` (the daemon's hostname) and `retention_warnings`.

**The workspace check**, added in phase 05, extends this report to the
files that name config entities:
- `agents/*/config.toml`: its model and its sandbox profile;
- runbook frontmatter: its agent and its hosts;
- the kits a profile names — left to `doctor`'s kits row as built (05b):
  a bare kit name may be an sbx built-in, which only sbx can check;
- the prompt `[ai] prompt` names.

The workspace check reports and never refuses daemon start or reload
(PE, 2026-12-05). A dangling reference the run time refuses, such as an
agent's sandbox profile or a runbook host, is an `Error`. One it falls
back from, such as an agent's model, a runbook's agent or the prompt, is
a `Warning` that names the fallback. An agent names its profile
explicitly (`sandbox = "researcher"`); without one it gets the default
profile, `network = "none"`. A profile no agent and no `script_profile`
names is a `Warning`.

### 3.3 Secrets

The `Secret` value type is one of three forms:
- `{ env = "ANTHROPIC_API_KEY" }`;
- `{ file = "~/.daemoneye/etc/secrets/anthropic" }`, read at load;
- a literal string, which is a `Warning` when `config.toml` is group- or
  world-readable.

It applies to `models.<n>.api_key`, `webhook.secret` and the MCP http
headers and bearer token.
- `Debug` and `Serialize` never print the value. The reload diff
  compares a digest of it.
- An absent `api_key` still means the provider's environment variable, as
  today. `config show` names that source.
- sbx sandbox secrets are a separate thing: sbx resolves them, and they
  keep their own sources (§3.1).

### 3.4 The schema and what is generated from it

`schemars` derives a JSON Schema from the config types. The crate is
already in the tree through `rmcp`, so adding it as a direct dependency
adds no new crate. The schema reads the doc comments and serde
attributes. Each key also carries two extensions:
- `x-reload`: `live` or `restart`. `ConfigHandle::reload` reads it
  instead of the hard-coded section list.
- `x-secret`: masked in every rendering.

Generated from the schema:
- `daemoneye config schema` prints it.
- `setup` writes `etc/config.schema.json`, and the starter config.toml's
  first line is `#:schema ./config.schema.json`. Any editor with Taplo
  (VS Code Even Better TOML, Helix, Neovim through taplo-lsp) then
  completes keys, shows their docs, and marks unknown keys and bad
  values.
- The configuration reference replaces the hand-written
  `config-reference.md`. A test regenerates it and fails on any
  difference.
- The starter `assets/etc/config.toml` shrinks to a `[models.default]`
  block and the schema line.

### 3.5 The `daemoneye config` command

| Command | Does |
|---|---|
| `config check [--file F]` | The report of §3.2 (plus the workspace check). Exit 1 on any `Error`. |
| `config show [KEY] [--defaults]` | The effective values, each marked `file` or `default`, secrets masked. |
| `config explain KEY` | The key's doc, type, default, reload class, the keys it depends on and the keys that depend on it. |
| `config get KEY` | One effective value (a secret prints its source, never its value). |
| `config set KEY VALUE` / `config unset KEY` | Edit config.toml with `toml_edit`, keeping comments and order. The candidate file goes through `check_config_text` first; an `Error` refuses and leaves the file unchanged. The write is atomic, then a running daemon reloads and its report is printed. |
| `config schema` | The JSON Schema. |

`toml_edit` is a new direct dependency. It shares `toml_parser` and
`toml_datetime` with `toml` 1.2.

`get`, `set` and `unset` are thin wrappers over **one edit core** in
`src/config/`, which the AI tools of § 3.6 also use. Given a key path and
a value, the core:
1. builds the candidate text with `toml_edit`;
2. checks it;
3. renders the diff, with secrets masked;
4. writes the file atomically;
5. returns the reload report.

The CLI and the AI cannot drift apart, because they share the code.

### 3.6 The agent configures itself

The user asks ("use opus for ghosts", "add web01 as a host", "let
the researcher reach api.github.com", "stop alerting me on info
notices"). DaemonEye then:
1. finds the key or keys involved;
2. explains the change, including whether it applies now or waits for a
   restart;
3. makes the change after the user approves it.

- **AI tools over the edit core:**
  - **Read side:** find a key by what it does, then explain it (its doc,
    type, default, current value, reload class and dependencies) and show
    effective values. These read the schema (§ 3.4), so the AI always
    sees what this build accepts, not what the prompt remembers.
  - **Write side:** set or unset a key, or a whole entry such as a host,
    a model, an MCP server, a sandbox profile or a notification route.
    - The candidate is checked before anything is prompted. An `Error`
      is returned to the model with its diagnostics, and nothing is
      asked.
    - The approval panel shows the diff, with secrets masked, and the
      reload class. It is **always asked**: a session approval never
      covers it.
    - Ghosts are refused, as for `cancel_schedule`: a ghost never
      reconfigures its daemon.
    - The result carries the reload report.
- **Secrets never pass through the model.** When a setting needs a
  secret value, the tool asks the user for it with the existing
  `CredentialPrompt` (echo off; the reply goes to the daemon, not the
  model).
  - The daemon writes the value to `etc/secrets/<name>` (mode `0600`).
  - It sets the key to `{ file = "…" }`.
  - The model sees only the reference. A secret typed into the chat as
    plain text is not what the tool takes.
- **One way in.** The structured tools replace `edit_file`'s config.toml
  exception. `edit_file` refuses `~/.daemoneye/` without exception, and
  the AI changes config only through the edit core. `read_file` of
  config.toml stays, masked.
- **The other settings files already have tools.** Agents, runbooks,
  kits, scripts and schedules do. Phase 05's explicit references (agent →
  profile) reach the AI through `create_agent`. A setting that only a
  hand edit could reach is a gap, and gets a tool or a key.
- **Restart-only keys are kept to a minimum.** Each `x-reload = "restart"`
  key needs a reason, recorded in its doc. In particular, sandbox
  profiles are read when a sandbox is created, so they can apply live.
  For the keys that remain, DaemonEye restarts itself (§ 3.7).
- **The prompt** (`sre.toml`) teaches the pattern: when the user asks for
  different behaviour, look for a setting before suggesting a
  workaround, and say whether the change applies now.

### 3.7 Self-restart

The PE decided on 2026-12-04 that a restart-only change is applied by an
**approval-gated self-restart**, so the user never leaves the chat.

**What already survives a restart:**
- the PTY shell hosts: they are detached, and `adopt_at_startup` adopts
  them;
- sandboxes that a live shell owns;
- schedules: `recover_interrupted` recovers them;
- sessions, which are on disk;
- the chat client, which reconnects by itself (`chat_presence.rs`) and
  gets the catch-up brief.

**What a restart would lose:**
- in-flight ghost runs;
- in-flight chat turns;
- the MCP connections, which reconnect on start.

**How it works:**
- **Entry points:** `daemoneye restart`, `Request::Restart`, and an AI
  tool.
  - The AI tool is always asked and never session-approved.
  - Ghosts are refused.
  - The panel names what is waiting for the restart: the
    `restart_required` keys.
- **Fail closed.** The restart refuses, and the daemon keeps running,
  when:
  - the config file on disk has an `Error` diagnostic, so DaemonEye
    never restarts into a config that would refuse to start;
  - a ghost run is in flight. The refusal names the runs, and an
    explicit `cancel_running` choice cancels them first, recorded as
    `Cancelled`.
- **Ordering.** A restart the AI asks for waits until the asking turn
  has sent its final answer, then begins. Other chat turns in flight are
  waited for, up to a bound, and then refused by name.
- **The handover.**
  - The daemon spawns its successor, `daemoneye daemon --successor`,
    detached. The successor inherits the daemon's own environment, not
    the client's, so API keys taken from env vars survive.
  - The successor waits, with a bound, for the instance `flock`, which
    stays the only authority over who is the daemon.
  - The old daemon shuts down through its normal SIGTERM path. The
    successor then runs the normal startup.
  - The successor is the installed binary, so a restart also picks up
    an upgrade.
  - If the successor fails to start, it records the reason where
    `daemoneye status` and the next `chat` show it.
- **Afterwards.** The reconnected chat shows a notice: the daemon
  restarted (old pid → new pid), and which keys it applied.

## 4. What is not done

- **No `conf.d` split.** The schema, editor support and `config show`
  answer the readability problem without adding merge order and
  duplicate-key rules.
- **No wholesale regrouping of sections.** Keys move only where a
  dependency forces it (§3.1). A regroup would touch about 49 call sites
  that read the config, for little gain.
- **No automatic migration.** An old key is refused and its new location
  is named. The PE's config on pinky is converted by hand at the live
  close.

## 5. Phase plan

The diagnostics come first, because everything reports through them. The
schema comes after the types settle.

| Phase | Delivers |
|---|---|
| 01a/b | `Diagnostic` and `check_config_text`, with every existing config-only validator feeding it at today's severity and startup logging from it; then reload, doctor and `edit_file` move onto the report. |
| 02 | Strictness: `deny_unknown_fields` everywhere, did-you-mean, and `[execution]` and `tmux_session` removed. |
| 03a/b | Value types: the enums, then `Duration` and `ByteSize` with the key renames. |
| 04a/b | Conditional structure: the sandbox profile (network, cloud, secret sources), then the MCP transports and model providers. |
| 05 | Explicit references (agent → profile and model) and the workspace check. |
| 06 | `Secret`. |
| 07a/b | The schema and its extensions, with reload driven by `x-reload`, then the generated reference and the new starter config. |
| 08a/b | `config check/show/explain/schema`, then the edit core and `config get/set/unset`. |
| 08c | The AI config tools over the edit core, the prompt, and `edit_file` losing its config.toml exception. |
| 08d | Secrets set from chat through `CredentialPrompt` into `etc/secrets/`. |
| 08e | `daemoneye restart`: the preconditions and the successor handover. |
| 08f | The restart AI tool, waiting for the turn to end, and the post-restart notice in chat. |
| 09 | Docs, the architecture section, and the live close, converting the PE's config. |

The highest-risk phases are 03 and 04: each changes types that sbx, MCP
and the AI backends read. Each of them lists every construction site and
builds after each one (WORKFLOW § "Prefer additive change shapes").
