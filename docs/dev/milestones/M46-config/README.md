# M46 — Configuration management

**Goal:** DaemonEye's configuration says what it means. A typo, a key
that does not apply, or a reference to something that does not exist is
reported with its file, line and key path, never silently ignored. The
dependencies between keys are written into the config's own structure.
One schema drives the docs, editor completion, reload behaviour and a
`daemoneye config` command that checks, shows, explains and edits the
config. **The user never has to edit a file:** DaemonEye changes its own
settings when asked in chat, through the same validated path, behind an
approval.

**Status:** done. Scoped 2026-12-04 against `2e6b19f7` (2.17.0); the
PE approved the design the same day. Closed 2026-12-07 as 2.18.0.
**Patch 2.18.1** (PE, 2026-12-07): phases 10a–10c fix 09b's three chat
findings.

**Release:** 2.18.0

**Depends on:** M45 (released as 2.17.0).

**Sources:** the PE (2026-12-04): "configuring daemoneye via config.toml
is becoming difficult because the number of configuration parameters
and their dependencies are difficult to express … backward
compatibility is not an issue. Given that, what is the best
configuration management architecture?" The design is
[`docs/design/m46-config.md`](../../../design/m46-config.md).

## Decisions (PE, 2026-12-04)

1. **Numbering.** Configuration management is M46, released as 2.18.0.
   Knowledge moves to M47, and DaemonEye as an MCP server follows it.
2. **Scope.** Four parts:
   - validation and `config check`;
   - a key schema;
   - the introspection commands `show` and `explain`;
   - the editing commands `get`, `set` and `unset`.
3. **Backward compatibility is not a goal.**
   - The config format may break.
   - An old key is refused at load, and the refusal names its new
     spelling.
   - There is no automatic migration.
4. **Dependencies:** `toml_edit` (new) and `schemars` (a new direct
   dependency, already in the tree through `rmcp`).
5. **Secret references are in scope**: `{ env = … }`, `{ file = … }` or
   a literal.
6. **The agent configures itself** (PE, 2026-12-04, added after the
   design): "we also need to embrace the pattern that the agent
   configures itself at the user's request. the user should not have to
   edit files to change daemoneye settings." Design § 3.6.
7. **Restart-only changes are applied by an approval-gated
   self-restart** (PE, 2026-12-04). Restart-only keys are kept to a
   minimum first. Design § 3.7.
8. **Out:**
   - splitting config.toml into `conf.d` files;
   - regrouping sections wholesale;
   - automatic migration.

## Exit criteria

- **No typo loads.** Every config struct rejects unknown keys. The error
  names the file, line, column and key path, with a did-you-mean when a
  close key exists.
- **One check.** Daemon start, `reload`, `doctor`, `edit_file` on
  config.toml and `daemoneye config check` all report the same
  diagnostics, every one of them, not just the first. An error refuses
  the start or the reload; a warning is reported.
- **Dependencies are structural.** A key that applies only under another
  key can be written only inside it: sandbox network and cloud, MCP
  transport, model provider, sandbox secret source. Every choice is an
  enum. Durations and sizes are typed values, not `_secs` or `_bytes`
  integers.
- **References are checked.**
  - An agent names its sandbox profile explicitly.
  - These are all checked across files: the agent's model and profile,
    `script_profile`, a runbook's agent and hosts, a profile's kits, and
    `[ai] prompt`.
  - A dangling reference is an error.
- **Secrets.** API keys, the webhook secret and MCP credentials take
  `env`, `file` or a literal. No rendering of the config prints a value.
- **One schema.**
  - The JSON Schema comes from the types.
  - Each key's reload class comes from the schema.
  - The configuration reference is generated, and a test holds it.
  - Seeding writes `etc/config.schema.json`, and config.toml's
    `#:schema` line points an editor at it.
- **The CLI.** `daemoneye config check|show|explain|get|set|unset|schema`.
  `set` and `unset` keep comments, refuse an invalid result, write
  atomically, and reload a running daemon.
- **Self-configuration.**
  - Asked in chat, DaemonEye finds the setting, explains it, and changes
    it after an approval that shows the diff and says whether the change
    applies now or after a restart. A ghost is refused.
  - A secret the user supplies reaches the config through a masked
    prompt, never through the model.
  - `edit_file` no longer writes config.toml, so the AI changes config
    only through the edit core.
  - Every restart-only key records why it needs a restart.
- **Self-restart.**
  - `daemoneye restart` and an always-asked AI tool restart the daemon.
    The chat reconnects and says what was applied.
  - Shells, sandboxes, schedules and sessions survive.
  - It refuses while the on-disk config has an error, or while a ghost
    run is in flight (unless the user chose to cancel the runs), and
    the running daemon stays up.
- **Live close.** The PE's config on pinky is converted, and the daemon
  starts on it. `config check` is clean and `doctor` is green. A `set`
  round-trips through a reload. In a live chat, DaemonEye makes three
  requested changes with no file edited by hand: a host added, a model
  switched, and an API key set through the masked prompt. A restart-only
  change is applied by a self-restart that the chat survives.

## Architecture references

- [`docs/design/m46-config.md`](../../../design/m46-config.md): the
  design.
- `docs/architecture.md` § 1.4 (the persistence layer, which names
  config.toml) and § 5 (roadmap). A configuration section is added at
  the close, with the PE's approval.

## Phases

Drafted on demand. The plan is design doc § 5.

| #  | Phase | Status |
|----|-------|--------|
| 01a | config-diagnostics ([phase-01a-config-diagnostics.md](phase-01a-config-diagnostics.md)) | done |
| 01b | config-report-consumers ([phase-01b-config-report-consumers.md](phase-01b-config-report-consumers.md)) | done |
| 02a | config-strict ([phase-02a-config-strict.md](phase-02a-config-strict.md)) | done |
| 02b | config-retire ([phase-02b-config-retire.md](phase-02b-config-retire.md)) | done |
| 03a | config-enums ([phase-03a-config-enums.md](phase-03a-config-enums.md)) | done |
| 03b1 | config-durations ([phase-03b1-config-durations.md](phase-03b1-config-durations.md)) | done |
| 03b2 | config-units-rest ([phase-03b2-config-units-rest.md](phase-03b2-config-units-rest.md)) | done |
| 04a1 | sandbox-shapes ([phase-04a1-sandbox-shapes.md](phase-04a1-sandbox-shapes.md)) | done |
| 04a2 | sandbox-secret-source ([phase-04a2-sandbox-secret-source.md](phase-04a2-sandbox-secret-source.md)) | done |
| 04b1 | mcp-transports ([phase-04b1-mcp-transports.md](phase-04b1-mcp-transports.md)) | done |
| 04b2 | model-providers ([phase-04b2-model-providers.md](phase-04b2-model-providers.md)) | done |
| 05a | agent-sandbox-reference ([phase-05a-agent-sandbox-reference.md](phase-05a-agent-sandbox-reference.md)) | done |
| 05b | workspace-check ([phase-05b-workspace-check.md](phase-05b-workspace-check.md)) | done |
| 06a | secret-type ([phase-06a-secret-type.md](phase-06a-secret-type.md)) | done |
| 06b | mcp-secrets ([phase-06b-mcp-secrets.md](phase-06b-mcp-secrets.md)) | done |
| 07a1 | config-schema ([phase-07a1-config-schema.md](phase-07a1-config-schema.md)) | done |
| 07a2 | schema-reload ([phase-07a2-schema-reload.md](phase-07a2-schema-reload.md)) | done |
| 07b1 | config-reference-gen ([phase-07b1-config-reference-gen.md](phase-07b1-config-reference-gen.md)) | done |
| 07b2 | config-starter-schema ([phase-07b2-config-starter-schema.md](phase-07b2-config-starter-schema.md)) | done |
| 08a1 | config-cli-read ([phase-08a1-config-cli-read.md](phase-08a1-config-cli-read.md)) | done |
| 08a2 | config-show ([phase-08a2-config-show.md](phase-08a2-config-show.md)) | done |
| 08b1 | config-edit-core ([phase-08b1-config-edit-core.md](phase-08b1-config-edit-core.md)) | done |
| 08b2 | config-cli-edit ([phase-08b2-config-cli-edit.md](phase-08b2-config-cli-edit.md)) | done |
| 08c1 | config-ai-tools ([phase-08c1-config-ai-tools.md](phase-08c1-config-ai-tools.md)) | done |
| 08c2 | config-ai-prompt ([phase-08c2-config-ai-prompt.md](phase-08c2-config-ai-prompt.md)) | done |
| 08d | config-ai-secrets ([phase-08d-config-ai-secrets.md](phase-08d-config-ai-secrets.md)) | done |
| 08e1 | daemon-restart ([phase-08e1-daemon-restart.md](phase-08e1-daemon-restart.md)) | done |
| 08e2 | restart-preconditions ([phase-08e2-restart-preconditions.md](phase-08e2-restart-preconditions.md)) | done |
| 08f1 | restart-tool ([phase-08f1-restart-tool.md](phase-08f1-restart-tool.md)) | done |
| 08f2 | restart-notice ([phase-08f2-restart-notice.md](phase-08f2-restart-notice.md)) | done |
| 09a | config-docs ([phase-09a-config-docs.md](phase-09a-config-docs.md)) | done |
| 09b | config-live-close ([phase-09b-config-live-close.md](phase-09b-config-live-close.md)) | done |
| 09c | config-close-findings ([phase-09c-config-close-findings.md](phase-09c-config-close-findings.md)) | done |
| 10a | loaded-tools-survive-restart ([phase-10a-loaded-tools-survive-restart.md](phase-10a-loaded-tools-survive-restart.md)) | done        |
| 10b | running-value ([phase-10b-running-value.md](phase-10b-running-value.md)) | done |
| 10c | move-literal-secret ([phase-10c-move-literal-secret.md](phase-10c-move-literal-secret.md)) | in-progress |

## Notes

- `toml` 1.2 exposes `toml::de::DeTable::parse` (spanned keys and values)
  and `toml::de::Error::span()`. Line and column come from these, with no
  new dependency. `toml_edit` is needed only for `set` and `unset`.
- `assets/memory/knowledge/config-reference.md` is a knowledge memory
  the AI reads as well as a doc, and `tests/doc_truth.rs` cross-checks
  it. Every phase that renames a key updates it, along with
  `assets/etc/config.toml`, until 07b generates the reference.

## Retrospective (2026-12-07)

**Exit criteria:**
- **No typo loads.** Every config struct denies unknown keys. The
  diagnostic names the file, line, column and key path, with a
  did-you-mean hint (01a, 02a). Removed and renamed keys are refused at
  their old path, naming the new one (02b).
- **One check.** Daemon start, `reload`, `doctor`, the edit core and
  `config check` read one report with every diagnostic in it (01b). An
  `Error` refuses start and reload. Amended by the PE on 2026-12-05: the
  workspace check (agents, runbooks, `[ai] prompt`) only reports. Its
  `Error` marks a reference the run time refuses (05b).
- **Dependencies are structural.** MCP transport, model provider,
  sandbox network and cloud, and the sandbox secret source are nested
  enums (03a, 04a1–04b2). Durations and sizes are typed strings (03b1,
  03b2).
- **References are checked.** An agent names its sandbox profile
  explicitly (05a). Agents, runbooks, profiles' kits, `script_profile`
  and `[ai] prompt` are checked across files (05b).
- **Secrets.** `env`, `file` or a literal for model keys, the webhook
  secret and MCP credentials (06a, 06b). No rendering prints a value.
  Live: neither of the PE's key values appears in any of 8263 log,
  session and memory files.
- **One schema.** The JSON Schema comes from the types. Reload classes
  come from `x-reload`. The reference is generated and held by a test,
  and `etc/config.schema.json` is seeded and named by the starter config
  (07a1–07b2).
- **The CLI.** `daemoneye config check|show|explain|get|set|unset|schema`
  (08a1–08b2). `set` and `unset` keep comments and refuse an invalid
  result. They write atomically and reload a running daemon. Since 09c
  they also append, replace and remove one array element, such as a
  notification route.
- **Self-configuration.** The `config` tool group (08c1, 08c2), the
  masked secret prompt (08d), and `edit_file` refused on config.toml.
  Live in the PE's chat: a host, a model switch, a key through the
  masked prompt, and an appended route, with no file edited by hand.
- **Self-restart.** `daemoneye restart` and `restart_daemon` (08e1–08f2).
  - On the PE's daemon there were three restarts: one by
    `daemoneye restart` and two by `restart_daemon`.
  - Each time, the chat reconnected and named the applied key, the
    chat's shell was adopted, and the scheduled jobs kept running.
  - The refusals (a config error, or a ghost run in flight) are covered
    by tests, not exercised live.
- **Live close** (09b, after 09c fixed what the first live pass found).
- **Every gate passes:** fmt, clippy, `cargo test` (lib 3776),
  hygiene, layering and doc_truth.

**Phases (33):**
- 06a and 08c2 were approved first try.
- 18 phases bounced, with 21 bug reports, and the architect took each
  bounce over: 01a, 01b, 02b, 03b1, 03b2, 04a1, 04a2, 04b1, 04b2, 05a,
  06b, 07a2, 08a1, 08b1, 08e1, 08e2, 08f2 and 09c.
- 11 ended in an executor hard_fail, mostly no-progress stalls, and the
  architect took them over: 02a, 03a, 05b, 07a1, 07b1, 07b2, 08a2, 08b2,
  08c1, 08d and 08f1.
- 09a and 09b were architect work.

**Lessons:**
- **The live close found what the tests did not.** The edit core could
  not add a notification route (an array-of-tables element). And
  `setup`, the webhook bind refusal, the pricing warning, doctor's fix
  hints and the host errors still told the user to edit config.toml. A
  principle like "the user never edits a file" needs a sweep of every
  user- and AI-facing string, not only the new code (09c).
- **The stall threshold.** The PE raised the read-only and no-edit
  thresholds from 60 to 100 after 08e1. From 07a1 to 08e1, 7 of 12
  dispatches stalled. Since then, 1 of 4 has (08f1, at 425 turns). It is
  a small sample; keep 100.
- **A test wrote the real config.** A 06a test overwrote the real
  `~/.daemoneye/etc/config.toml` on every `cargo test` (fixed in
  `26555229`). Every review since has run a `find -newer` check on the
  real HOME.

**Follow-ups (not in M46):**
- **A restart drops the session's loaded tool groups**
  (`SessionEntry.loaded_tools` is in memory only). Afterwards the AI
  changed a key with `daemoneye config set` through the shell, without
  the masked-diff panel (09b finding 1).
- **No way to see the running value of a restart-only key.** `config
  show` reads the file (09b finding 2).
- **No tool moves an existing literal key into a secrets file.** The AI
  did it with a shell script (09b finding 3).
- **A wrong warning at every start.** With an OpenAI-compatible
  endpoint, the daemon logs "API key for provider 'openai' should start
  with 'sk-'" for a key that is not OpenAI's.
- **The PE's config:** the `researcher` and `sysadmin` agents name models
  (`gemini-pro`, `lmstudio`) that have no entry.
