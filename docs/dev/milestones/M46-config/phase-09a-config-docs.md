# Phase 09a — config-docs: the docs say how configuration works now

**Milestone:** M46 — Configuration management
**Status:** done
**Drafted:** 2026-12-07
**Depends on:** 08f2 (done)
**Estimated diff:** about +250 / −80 lines, docs only

## Status history

- 2026-12-07 — drafted (todo). The PE approved phase 09 on 2026-12-07:
  the architecture.md section, the CLAUDE.md fixes and the live close.
  09 is split: 09a is the docs, and 09b is the live close on pinky.
- 2026-12-07 — started (in-progress): architect takeover, docs only.
- 2026-12-07 — in-progress → done: architect takeover, gates green.

## Goal

The docs describe M46's configuration as it is built. A reader learns
that settings are changed by asking DaemonEye or by `daemoneye config`,
not by editing the file. They learn that one report checks every change,
that secrets are referenced rather than written into config.toml, and
that a restart-only change is applied by a self-restart the chat
survives. Every doc item earlier M46 phases left for "phase 09" is done.

## Architecture references

- `docs/design/m46-config.md` §§ 2–3, the design this documents.
- `docs/architecture.md` § 1.4 (the persistence layer) and § 2 (the
  data flows, where the new configuration section goes).
- The generated reference `assets/memory/knowledge/config-reference.md`,
  which owns every key's name, type and default. The docs point at it
  and never restate a key table.

## Current state (what you cannot cheaply derive)

What earlier phases left for 09, each from its Out-of-scope or review
notes:
- **architecture.md.**
  - § 1.4 names `config.rs`, a single file that is now the `config/`
    module.
  - § 2.5 says "No secret lives in `config.toml`" and names a bearer
    token read from the environment. Since 06b, `http.bearer_token` is
    a `Secret`: `{ env }`, `{ file }` or a literal.
  - The shell-engine GC paragraph names `[shells] exited_retention_secs`,
    `log_retention_days`, `detach_close_secs` and `idle_reap_secs`. They
    are now `exited_retention`, `log_retention`, `detach_close` and
    `idle_reap` (03b1).
  - There is no configuration section.
- **CLAUDE.md.**
  - The `src/config/` Key-files row lists none of M46's modules.
  - The `dispatch_*.rs` row does not name `dispatch_config.rs` (08c1
    review).
  - There are no rows for the restart (`daemon/restart.rs`,
    `restart_notice.rs`), the workspace check, or the CLI's `config`,
    `restart` and restart-prompt modules.
  - The `config::current()` invariant hard-codes the restart-only
    sections. They now come from the schema's `x-reload`
    (`config::schema::restart_sections`).
- **README.md.**
  - Quickstart step 3 tells the user to edit config.toml to add the API
    key.
  - The CLI table has no `config` or `restart` rows.
  - The Configuration intro says every key appears commented in the
    seeded template; since 07b2 the starter is 13 lines.
  - The MCP `http` row names `bearer_token_env` (06b).
  - The "Restart the daemon to pick up the config change" step in the
    ghost walkthrough predates self-restart.
- **Other docs.**
  - `docs/security.md` and `docs/design-reference.md` still say
    `dedup_window_secs` (03b2 review).
  - `security.md`'s file-mode list does not name `etc/secrets/`.
- **The design doc.** `docs/design/m46-config.md` § 3.2 says a dangling
  workspace reference is an `Error`, as if it refused. The PE decided on
  2026-12-05 (NEXT.md) that the workspace check reports and never
  refuses daemon start or reload. `Error` marks a reference the run
  time refuses, and `Warning` one that falls back.
- **Seeded knowledge.** `assets/memory/knowledge/webhook-setup.md` tells
  the reader to add `[webhook]` to config.toml and restart, and to
  `grep` the file to see the state (08c2). The AI reads this file.

## Spec

1. **architecture.md** — fix § 1.4's config entry. Add § 2.7
   "Configuration", one short paragraph or bullet group each for:
   - strict types (`deny_unknown_fields`, enums, unit types, nesting,
     old keys refused by name);
   - one check, one report (`Diagnostic`, every caller, Error vs
     Warning, the workspace check);
   - secrets (`Secret`, `etc/secrets/`);
   - the schema and what is generated from it (`x-reload`, `x-secret`,
     the reference, `config.schema.json`);
   - the `daemoneye config` command and the one edit core;
   - the agent configuring itself (the `config` tool group, always
     asked, ghosts refused, secrets through `CredentialPrompt`);
   - self-restart (the fail-closed checks, the after-turn ordering, the
     handover with the `flock` as the only authority, the notice).
   Also fix § 2.5's MCP auth sentence and the GC paragraph's key names.
2. **CLAUDE.md** — the Key-files rows and the invariant named above.
   Change nothing else.
3. **README.md** — Quickstart step 3 sets the key without an editor:
   `etc/secrets/<name>` at mode 0600, then `daemoneye config set`. Add
   the CLI rows for `config` and `restart`. Rewrite the Configuration
   intro to say how a change is made (ask in chat, or `daemoneye
   config`), how it lands (reload or self-restart) and where the full
   reference lives. Fix the MCP `http` row, the env-var table and the
   ghost walkthrough's restart step.
4. **Other docs and seeded knowledge** — fix `dedup_window_secs` and the
   `security.md` mode list. Bring design § 3.2's workspace-check text
   in line with the PE's 2026-12-05 decision. Rewrite `webhook-setup.md` "Enabling" for
   the config tools, `set_config_secret` and `restart_daemon`.
5. **DoD** — the gates, and the evidence below.

## Acceptance criteria

1. `grep -nE 'exited_retention_secs|log_retention_days|detach_close_secs|idle_reap_secs|dedup_window_secs|bearer_token_env' docs/architecture.md docs/security.md docs/design-reference.md README.md CLAUDE.md assets/memory/knowledge/*.md`
   prints nothing.
2. `grep -n '^### 2.7 Configuration' docs/architecture.md` prints one
   line, and `grep -c 'config.rs' docs/architecture.md` prints `0`.
3. `grep -c 'dispatch_config.rs\|daemon/restart.rs\|restart_notice.rs\|workspace_check.rs\|config_cmd.rs' CLAUDE.md`
   prints at least 5.
4. `grep -n 'EDITOR ~/.daemoneye/etc/config.toml' README.md` prints
   nothing, and `grep -c '^| `daemoneye config \|^| `daemoneye restart' README.md`
   prints at least 2.
5. `grep -n 'Add to `~/.daemoneye/etc/config.toml`' assets/memory/knowledge/webhook-setup.md`
   prints nothing.
6. `cargo test --test doc_truth` passes.
7. Preservation: `git diff --stat HEAD -- src tests Cargo.toml Cargo.lock`
   prints nothing; the phase is docs only.
8. The four gates pass.

## Test plan

No new tests: docs only. `tests/doc_truth.rs` already gates the
CLAUDE.md and README tool tables and the seeded assets, and the
generated reference keeps its own test.

## Authorizations

- The PE approved the architecture.md section and the CLAUDE.md fixes
  on 2026-12-07.

## Out of scope

- The live close: installing the binary, starting the daemon on the
  PE's config, and the chat checks (09b).
- CHANGELOG.md and the version bump, which are part of the milestone
  close.
- architecture.md § 5's roadmap rows, which change at the release.
- Rewriting README's per-section key tables. They match the generated
  reference's key names (checked at drafting), and the reference is
  the source of truth.

## Update Log

### Update — 2026-12-07 (escalation)

**Chosen lever:** session takeover
**Rationale:** a docs-only phase whose main edits (architecture.md, CLAUDE.md)
are contract docs under the PE's 2026-12-07 approval. The executor would
need the same facts pre-injected that writing them takes.

### Update — 2026-12-07 (review: takeover, done)

- **architecture.md:**
  - § 1.4 names `config/`.
  - § 2.5's MCP auth is the `Secret` header and bearer token, and the
    per-call bound is `timeout`.
  - The GC paragraph uses `exited_retention`, `log_retention`,
    `detach_close` and `idle_reap`.
  - The new § 2.7 Configuration covers strict types, one report and the
    workspace check, secrets, the schema and what it generates, the edit
    core, the `config` tool group and self-restart.
- **design m46-config.md § 3.2:** the workspace check reports and never
  refuses (PE, 2026-12-05). Kits are left to doctor's kits row, as 05b
  built it.
- **CLAUDE.md:**
  - The `src/config/` row names M46's modules, and the dispatch row names
    `dispatch_config.rs`.
  - New rows cover the config tool group, the self-restart (`restart.rs`,
    `restart_notice.rs`), the workspace check, and the CLI's `config`,
    `restart` and doctor config row. `stream_prompts_restart.rs` joins the
    chat-prompt row.
  - The `config::current()` invariant reads the restart sections from the
    schema, names the live keys inside them, and names the `flock` as the
    successor's authority.
  - The `src/mcp/` and doctor rows name `bearer_token` as a `Secret`.
- **README.md:**
  - Quickstart step 3 writes the key to `etc/secrets/models.default.api_key`
    (0600) and `config set`s the reference, with no editor.
  - A 2.18.0 upgrade note: strict config, no migration, `config check`.
  - CLI rows for `restart` and the six `config` subcommands.
  - The Configuration intro: ask in chat or use `daemoneye config`, how a
    change lands, the report, secrets, the generated reference and the
    schema.
  - The MCP `http` example and row, and an env-secret note.
  - The ghost walkthrough's webhook step uses a file secret and
    `daemoneye restart`.
- **security.md / design-reference.md:** `webhook.dedup_window`. The mode
  list names `etc/secrets/` and drops the `.bak`, which nothing writes.
- **webhook-setup.md** (seeded knowledge):
  - "Enabling" uses `explain_config_key`, `set_config`,
    `set_config_secret` and `restart_daemon`.
  - A route is added with `set_config` on the whole list.
  - The test step expects a chat notice, not a tmux overlay.
- **Finding (not fixed here; for the PE):** the edit core cannot append an
  element to an array of tables. With `[[notifications.route]]` tables in
  the file, `config set 'notifications.route[1]' …` is refused (checked
  against a throwaway HOME). Adding a route therefore means unsetting the
  list and setting it whole as an inline array, which drops the tables'
  comments. webhook-setup.md documents that path.
- **Evidence** (captured by script, unedited):

```
$ grep -nE 'exited_retention_secs|log_retention_days|detach_close_secs|idle_reap_secs|dedup_window_secs|bearer_token_env' docs/architecture.md docs/security.md docs/design-reference.md README.md CLAUDE.md assets/memory/knowledge/*.md
[exit 1]
$ grep -n '^### 2.7 Configuration' docs/architecture.md; grep -c 'config.rs' docs/architecture.md
361:### 2.7 Configuration
0
[exit 1]
$ grep -c 'dispatch_config.rs\|daemon/restart.rs\|restart_notice.rs\|workspace_check.rs\|config_cmd.rs' CLAUDE.md
5
[exit 0]
$ grep -n 'EDITOR ~/.daemoneye/etc/config.toml' README.md; grep -c '^| `daemoneye config \|^| `daemoneye restart' README.md
7
[exit 0]
$ grep -n 'Add to `~/.daemoneye/etc/config.toml`' assets/memory/knowledge/webhook-setup.md
[exit 1]
$ git diff --stat HEAD -- src tests Cargo.toml Cargo.lock
[exit 0]
```

  Gates:
  - `cargo fmt --all -- --check` is clean.
  - `cargo clippy --all-targets --all-features -- -D warnings` is clean.
  - `cargo test` exited 0 with 16 `test result: ok` lines.
  - The real-HOME `find -newer` marker check printed nothing.
  - `pgrep -af '^/home/matt/src/daemoneye/target'` printed nothing.
