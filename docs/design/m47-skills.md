# M47 — Knowledge: Agent Skills

*Design, 2026-12-07. Status: **approved by the PE 2026-12-07.** The PE
set the goal on 2026-12-07: "The goal of this "Knowledge" milestone is to
enable daemoneye to use Skills designed for use with Claude Code, Hermes,
OpenClaw, and other agentic harnesses. As a Daemoneye user I need to be
able to download and install Skills that add new capabilities or enhance
existing capabilities." The PE decided the four questions in § 1 the same
day. The original "Knowledge & fleet follow-ons" items (shell logs as a
corpus, postmortems, proposed runbooks, fleet fan-out, `requires_review`)
are not in M47; the PE's answers for postmortems (opt-in only, keep the
agent briefing) are recorded for the milestone that takes them.*

## 1. Decisions (PE, 2026-12-07)

1. **Sources:** a git repository (`owner/repo[/path][@ref]` GitHub
   shorthand, or any git URL), a local directory, an archive URL
   (`.skill`, `.zip`, `.tar.gz`), or a direct `SKILL.md` URL. **Not in
   M47:** registries (ClawHub, skills.sh, `/.well-known` indexes) and
   reading other harnesses' skill directories in place.
2. **Trust:** every install is always-asked and shows a static audit; a
   `dangerous` finding refuses the install with no override. A skill's
   scripts run only through the normal `run_terminal_command` approval.
   Nothing a skill declares grants it anything.
3. **Authoring:** the agent may write its own skills (`write_skill`),
   always-asked and validated against the standard, so a procedure it
   learns is a portable skill other harnesses can use.
4. **Ghosts:** a ghost sees only the skills its runbook or agent names;
   none by default.
5. Follows the M46 principle **the agent configures itself**: every
   install, update, removal and authoring step is reachable from chat
   through an approval-gated tool, and from the CLI.

## 2. The format

A skill is a directory holding `SKILL.md`: YAML frontmatter, then a
Markdown body. Optional `scripts/`, `references/`, `assets/`, and any
other files. The portable standard is agentskills.io; every harness in
scope says it follows it, and the differences live in extra frontmatter.

### 2.1 The standard (agentskills.io/specification, fetched 2026-12-07)

| Field | Required | Constraints |
|---|---|---|
| `name` | Yes | Max 64 characters. Lowercase letters, numbers, and hyphens only. Must not start or end with a hyphen. |
| `description` | Yes | Max 1024 characters. Non-empty. Describes what the skill does and when to use it. |
| `license` | No | License name or reference to a bundled license file. |
| `compatibility` | No | Max 500 characters. Indicates environment requirements (intended product, system packages, network access, etc.). |
| `metadata` | No | Arbitrary key-value mapping for additional metadata (a map from string keys to string values). |
| `allowed-tools` | No | Space-separated string of pre-approved tools the skill may use. (Experimental) |

Further: `name` "Must not contain consecutive hyphens (`--`)" and "Must
match the parent directory name". Progressive disclosure: "**Metadata**
(~100 tokens): The `name` and `description` fields are loaded at startup
for all skills … **Instructions** (< 5000 tokens recommended): The full
`SKILL.md` body is loaded when the skill is activated … **Resources** (as
needed)". File references "use relative paths from the skill root".

The integration guide (agentskills.io/integrate-skills) asks clients to
parse **leniently**: a name that does not match its directory or is over
64 characters — "warn, load anyway"; a missing description — skip the
skill; unparseable YAML — skip it (retry once with an unquoted `:` value
quoted). Hide a skill that sets `disable-model-invocation` from the
model's catalog. Exempt activated skill content from pruning.

### 2.2 What real skills carry beyond it

- **`metadata` is not string-to-string in practice.** Hermes nests
  `metadata.hermes.*` maps and lists; OpenClaw writes
  `metadata: { "openclaw": { … } }` as an inline JSON-style map. The
  parser accepts any YAML value under `metadata`.
- **Anthropic's skills** (github.com/anthropics/skills) use only `name`,
  `description`, `license`. Their bodies name files by bare relative
  path ("see REFERENCE.md", `python scripts/check_fillable_fields.py`) and
  expect the skill directory as the base; reference files may sit at the
  root, not under `references/`.
- **Claude Code** adds `when_to_use`, `argument-hint`, `arguments`,
  `disable-model-invocation`, `user-invocable`, `allowed-tools` (string or
  list), `disallowed-tools`, `model`, `effort`, `context: fork`, `agent`,
  `background`, `hooks`, `paths`, `shell`. Body substitutions:
  `$ARGUMENTS`, `$ARGUMENTS[N]`, `$N`, `${CLAUDE_SKILL_DIR}`,
  `${CLAUDE_SESSION_ID}`; `` !`cmd` `` (and a ```` ```! ```` fence) runs a
  shell command **before** the body reaches the model.
- **OpenClaw** adds `homepage`, `user-invocable`,
  `disable-model-invocation`, `{baseDir}` in the body, and
  `metadata.openclaw` with `os`, `requires.{bins,anyBins,env,config}`,
  `primaryEnv`, `emoji`, `install[]` (brew/node/go/uv/download recipes).
- **Hermes** adds `version`, `platforms: [macos, linux]`,
  `required_environment_variables: [{name, prompt, help, required_for}]`,
  `metadata.hermes.{tags,category,requires_toolsets,…}`.

### 2.3 How DaemonEye reads each field

| Field | DaemonEye |
|---|---|
| `name`, `description` | Catalog and activation. Standard constraints are diagnostics: `Error` only for a missing description or unparseable frontmatter (the skill is skipped); a name/directory mismatch or bad charset is a `Warning` at load and an `Error` at install and in `write_skill`. A description over 1024 characters is a `Warning` everywhere, install included (PE, 2026-12-08), so skills written for other harnesses install. |
| `when_to_use` | Appended to the description in the catalog. |
| `license`, `compatibility`, `version`, `homepage` | Shown by `skill info` / `list_skills`. |
| `disable-model-invocation: true` | Left out of the model's catalog; `activate_skill` refuses it; the user can still run it with `/skill`. |
| `user-invocable: false` | `/skill` refuses it. |
| `argument-hint`, `arguments` | Shown by `/skills`; `$ARGUMENTS`, `$ARGUMENTS[N]`, `$N`, `$name` substituted on activation. |
| `${CLAUDE_SKILL_DIR}`, `{baseDir}` | Substituted with the skill's absolute directory (in a ghost's sandbox, the in-VM path — § 6). |
| `` !`cmd` `` and ```` ```! ```` | **Never executed.** Replaced by `[not run: cmd]`, and the activation result says the model may run it through `run_terminal_command`, approved like any command. |
| OS and readiness: `metadata.openclaw.{os,requires.bins,requires.anyBins,requires.env}`, `platforms`, `required_environment_variables` | **Readiness**: checked on the daemon host (binary on `PATH`, variable set in the daemon's environment, OS). A skill that is not ready is still listed, marked `needs: jq, GEMINI_API_KEY`; activation says what is missing. Never a refusal. |
| `metadata.openclaw.install[]` | Shown, never run. |
| `allowed-tools`, `disallowed-tools`, `hooks`, `model`, `effort`, `context`, `agent`, `background`, `paths`, `shell`, `requires.config`, `metadata.hermes.*` (but `tags`) | Recorded and listed by `skill info` as **ignored by DaemonEye**. `allowed-tools` in particular is never an approval grant. |
| Any other key | Ignored, never an error. |

## 3. Storage

- Installed and authored skills live in `~/.daemoneye/skills/<name>/`
  (directory `0700`), a path constructor `skills_dir()` beside
  `kits_dir()`. The scan takes each immediate subdirectory holding
  `SKILL.md` (or `skill.md`); dot-directories are skipped.
- `~/.daemoneye/skills/.lock.json` records, per skill: `source`
  (kind + the string the user gave), the resolved `commit` for git,
  the archive's `sha256` for a download, `content_hash` (sha256 over the
  sorted relative paths and bytes), `installed_at`, `origin`
  (`installed` | `authored`), and the audit summary. Atomic rewrite.
  A skill whose files no longer match `content_hash` is `modified`.
- `daemoneye reindex` and the artifact corpus index each skill's name,
  description and body as `kind = "skill"`, so `search_repository`
  finds skills.
- The knowledge manifest is unchanged; skills get their own catalog
  block (§ 5).

## 4. Install, update, remove

One pipeline behind the CLI (`daemoneye skill …`) and the chat tools.

1. **Fetch into quarantine** — a temp directory under `var/`, removed on
   every exit path.
   - **git:** the `git` CLI through `process::bounded_output` (timeout,
     process group killed on expiry): a shallow clone of the ref, with
     hooks disabled (`-c core.hooksPath=/dev/null`), no submodules, the
     `file://` protocol refused for remote shorthand; the commit is
     `git rev-parse HEAD`. Then the optional `/path` inside the repo.
   - **archive URL:** `reqwest`, `https` only, streamed with a size cap
     (default 10 MiB, `[skills] max_download_bytes`); `.zip`/`.skill`
     and `.tar.gz` extracted with a total-size and file-count cap.
   - **direct `SKILL.md` URL:** the one file.
   - **local path:** copied, never linked.
   - **Every source:** symlinks, hard links, device files, absolute
     paths and `..` components are refused; setuid/setgid bits dropped.
2. **Discover** — every directory holding `SKILL.md` up to depth 4
   (skipping `.git`, `node_modules`). A `.claude-plugin/marketplace.json`
   whose entries list `skills` paths is honoured. Several skills found
   and no name given: the plan lists them and installs none.
3. **Validate** — § 2.3 at install strictness.
4. **Audit** — § 4.1.
5. **Plan** — name, source, commit or hash, file list and size, the
   ignored fields, readiness, the audit findings, and whether it
   replaces an installed skill. A refusal (validation `Error`,
   `dangerous` finding, a name already installed without `update`, a
   `modified` skill on update without `force`) is returned with no
   prompt.
6. **Approve** — the always-asked file-edit panel (never
   session-approved), showing the plan and `SKILL.md`.
7. **Commit** — atomic rename into `skills/<name>/`, lock entry, index.

**Update** re-runs the pipeline from the lock's source (a new ref may be
given). **Remove** deletes the directory and the lock entry
(always-asked).

### 4.1 The audit

Static, over every file, run before the panel. It is a speed bump, not a
guarantee — the approval on every command is the real gate.

- **`dangerous` — refuses the install, no override:** a network fetch
  piped to a shell or interpreter (`curl … | sh`, `wget -O- … | bash`,
  `| python`), base64 or hex decoded into a shell, a password-protected
  archive or an archive inside the bundle, an ELF / Mach-O / PE
  executable, a file over the per-file cap (the padding evasion
  scanners missed in 2026), instructions telling the user or agent to
  download and run a "prerequisite" binary.
- **`warning` — shown in the panel:** a network URL in a script,
  `sudo`, `rm -rf`, `chmod 777`, reads of credential paths (`~/.ssh`,
  `~/.aws`, `.env`, browser profiles, wallet files), prompt-injection
  phrasing ("ignore previous instructions", "do not tell the user"),
  hidden Unicode (bidi controls, zero-width characters), an
  `install[]` recipe.

Context: in Feb 2026 ("ClawHavoc") hundreds of ClawHub skills shipped
"fake prerequisites" — a password-protected ZIP or a base64 shell script
fetched from a paste site — that installed an infostealer; later ones
padded a file to ~22 MB so scanners skipped it. Hermes quarantines and
scans every hub install and its `--force` "does **not** override a
`dangerous` scan verdict"; OpenClaw refuses malicious releases.

## 5. Use in chat

- **Catalog.** An `## Available Skills` block in the system prompt: one
  line per model-invocable skill, `name — description` (plus
  `when_to_use`, plus `needs: …` when not ready), within a byte budget
  (`[skills] catalog_bytes`, default 4 KiB; descriptions are shortened
  first, then skills dropped with `(+N more — list_skills)`). Omitted
  entirely when no skill is installed.
- **`activate_skill(name, arguments?)`** — a **core** tool. Returns
  `<skill_content name="…">` with the substituted body (frontmatter
  stripped), `Skill directory: <abs path>`, the readiness note, and a
  `<skill_resources>` list of the skill's other files (not their
  content). Masked. Read a resource with `read_file`; run a script with
  `run_terminal_command`, approved as usual. Not approval-gated (it
  reads an installed skill). Activating the same skill twice in a
  session returns a short "already active" note.
- **Active skills survive compaction and restart:** the session records
  its activated skills (beside `SessionMeta.loaded_tools`), and the
  compacted context names them so the model can re-activate.
- **Slash commands:** `/skills` lists them; `/skill <name> [args]`
  activates one for the next turn (the user-invocation path, which works
  for `disable-model-invocation` skills).
- **Remote hosts:** a skill's files are on the daemon host. Its scripts
  run in daemon-host shells; a `[hosts.*]` command cannot see them. The
  activation result says so.

## 6. Ghosts

- Runbook frontmatter `skills: [a, b]` and agent config `skills = [...]`
  name the skills a ghost may use; the ghost's catalog and
  `activate_skill` are limited to their union. `activate_skill` of any
  other name is refused with the allowed set named.
- A name that is not installed is an `Error` in the M46 workspace check
  (reported, never gating — PE 2026-12-05) and is refused at run time.
- `spawn_ghost_shell` narrows the child's skills to the caller's, as it
  narrows hosts and scripts.
- **Sandboxed ghosts:** the named skills are copied into the sandbox at
  `/de/skills/<name>/` (`sbx cp`, as scripts are staged), and the
  skill-directory substitution names that path.
- A skill's commands stay under `GhostPolicy` and `ToolPolicy` exactly
  as today.

## 7. Authoring

`write_skill(name, path, content)` creates or replaces one file in
`skills/<name>/` (`path` defaults to `SKILL.md`, relative, no `..`).
Writing `SKILL.md` validates it at install strictness, and a new skill
must start with `SKILL.md`. Always-asked file-edit panel with a diff;
the result runs the audit and returns its findings. Lock entry
`origin = "authored"`. Removal goes through `remove_skill`. Refused to
ghosts.

## 8. Surface

- **Core tool:** `activate_skill`.
- **Deferred group `skills`:** `list_skills` (name, description,
  origin, readiness, `modified`, ignored fields), `install_skill(source,
  name?)`, `update_skill(name, ref?, force?)`, `remove_skill(name)`,
  `write_skill(name, path?, content)`. The four writers are
  approval-gated (`APPROVAL_GATED_TOOLS`) and refused to ghosts.
- **CLI:** `daemoneye skill list | info <name> | install <source>
  [--name n] [--yes] | update <name> | remove <name> | check`
  (`check` validates and audits every installed skill).
- **Doctor:** a `skills` row — WARN on an invalid, `modified`, not-ready
  skill, or an audit warning; never a FAIL.
- **Config:** a new `[skills]` section, live-reloadable: `enabled`
  (default true), `catalog_bytes`, `max_download_bytes`.
- **Dependencies (new):** a YAML parser (none is in the tree: runbook
  frontmatter is hand-parsed, which cannot read multi-line
  descriptions or nested `metadata`), `zip`, and `tar` + `flate2`. The
  architect picks the crates when drafting the phases that need them,
  checking maintenance and advisories. `git` is the system CLI, not a
  crate.
- **Layering:** `skills` joins the knowledge unit (`memory`, `runbook`,
  `scripts`) in `tests/layering.rs`.

## 9. Out of scope

Registries and search (ClawHub, skills.sh, `/.well-known`); reading
`~/.claude/skills`, `~/.agents/skills`, `~/.hermes/skills` or
`~/.openclaw/skills` in place; executing `` !`cmd` `` or `install[]`;
honouring `allowed-tools`, `hooks`, `model`, `context: fork`; injecting
a skill's declared environment variables into shells (readiness reports
them only); running a skill's scripts on a `[hosts.*]` host; publishing
skills; embeddings; the original Knowledge items (shell-log corpus,
postmortems, proposed runbooks, fleet fan-out, `requires_review`).
