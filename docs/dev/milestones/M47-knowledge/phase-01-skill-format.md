# Phase 01 — skill-format: parse and validate `SKILL.md`, read the harness extensions, check readiness

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** in-progress
**Drafted:** 2026-12-07
**Depends on:** none (the design, `docs/design/m47-skills.md`, approved 2026-12-07)
**Estimated diff:** about +750 / −25 lines (most of it tests)
**Tags:** language=rust, kind=feature, size=l

## Status history

- 2026-12-07 — drafted (todo).

## Goal

A new pure module, `src/skills/`, that turns one `SKILL.md` file's text
into a `Skill` plus a list of diagnostics. It reads Agent Skills written
for Claude Code, Hermes and OpenClaw, and it works out whether the
daemon host has what a skill needs (its OS, binaries and environment
variables). Nothing calls it yet. Phase 02 scans `~/.daemoneye/skills/`
with it, and phase 03 puts skills in front of the model.

## Architecture references

- `docs/design/m47-skills.md` § 2 (the format, and the table in § 2.3
  saying how DaemonEye reads each field) — **read § 2 in full first.**
- `src/config/diagnostic.rs`: `Diagnostic`, `KeyPath` and `Severity`.
  Reuse them; do not make a new diagnostic type.
- `tests/layering.rs`: the layer table, and `KNOWLEDGE_UNIT`.

## Current state (what you cannot cheaply derive)

- The tree has **no YAML parser**. Runbook frontmatter is hand-parsed
  (`src/runbook.rs`). That parser cannot read a folded multi-line
  `description: >` or nested `metadata` maps, and real skills use both.
- The architect checked `serde-saphyr` 3.0.0 (pure Rust, no unsafe)
  with `default-features = false, features = ["deserialize"]` on this
  toolchain (rustc 1.97). `serde_saphyr::from_str::<serde_json::Value>(text)`
  read all of these shapes:
  - a folded `description: >` (the value comes back ending in `\n`, so
    trim it);
  - nested Hermes maps;
  - OpenClaw's inline `{ "openclaw": { … } }` map;
  - Claude Code's `allowed-tools: Read, Bash(*)`.
  `version: 1.0.0` comes back as a string, but a bare `1.0` is a number.
  An unquoted colon (`description: Use when: things happen`) fails with
  `mapping values are not allowed in this context`.
- `src/cli/doctor.rs` has a private `on_path(command) -> bool` (a `PATH`
  lookup for an executable file). Readiness needs the same lookup, and
  `skills` sits below `cli` in the layer table.

## Real frontmatter to test against

These were fetched 2026-12-07. Use them as fixtures, trimmed as needed.

anthropics/skills `skills/pdf/SKILL.md` (this repo uses only `name`,
`description` and `license`):

```yaml
name: pdf
description: Use this skill whenever the user wants to do anything with PDF files. … If the user mentions a .pdf file or asks to produce one, use this skill.
license: Complete terms in LICENSE.txt
```

Hermes (`~/.hermes/skills`):

```yaml
name: my-skill
description: Brief description of what this skill does
version: 1.0.0
platforms: [macos, linux]
metadata:
  hermes:
    tags: [python, automation]
    category: devops
    requires_toolsets: [terminal]
    config:
      - key: my.setting
        default: "value"
required_environment_variables:
  - name: TENOR_API_KEY
    prompt: Tenor API key
    required_for: full functionality
```

OpenClaw (note `metadata` is a single inline map):

```yaml
name: gemini-image
description: Generate images with Gemini.
metadata:
  { "openclaw": { "requires": { "bins": ["uv"], "env": ["GEMINI_API_KEY"], "config": ["browser.enabled"] },
      "primaryEnv": "GEMINI_API_KEY", "os": ["darwin", "linux"] } }
```

Claude Code (a plugin skill):

```yaml
name: dispatch
description: >
  Dispatch a phase to the local-LLM executor via execute_phase. Use after
  /rexymcp:architect has drafted a phase doc and the user is ready to run it.
model: sonnet
argument-hint: "<phase>"
allowed-tools: Read, Bash(*)
disable-model-invocation: true
```

## Required behaviour

1. **Dependency.** Add `serde-saphyr = { version = "3", default-features = false, features = ["deserialize"] }`.
   Frontmatter is parsed into a `serde_json::Value`, never into a typed
   struct, so an unknown key or a nested `metadata` value can never be a
   parse error.

2. **Parse.** Add one entry point that takes the skill's directory name,
   the file text and a strictness (`Load` or `Install`). It returns the
   skill, if there is one, together with every diagnostic. Each diagnostic
   is a `config::Diagnostic`: its `file` is `<dir>/SKILL.md` and its
   `path` is the frontmatter key, for example
   `metadata.openclaw.requires.bins`.
   - **Frontmatter fences.** The text must open with a `---` line, and the
     frontmatter ends at the next `---` line. Accept `\r\n` line endings
     and a leading UTF-8 BOM. With no frontmatter there is no skill (an
     `Error`).
   - **Size.** Frontmatter over 64 KiB is an `Error` with no skill, and it
     is never handed to the YAML parser.
   - **Unparseable YAML.** Retry once, after wrapping in double quotes the
     value of each top-level `key: value` line whose unquoted value
     contains `": "` (escape `\` and `"`). If the retry parses, the
     result is a `Warning` at `Load` and an `Error` at `Install`. If it
     still fails, or the top level is not a mapping, it is an `Error` with
     no skill.
   - **Body.** Everything after the closing fence, verbatim.

3. **Validation** (the standard, design § 2.1). A *violation* is a
   `Warning` at `Load` and an `Error` at `Install`. A *skip* is an
   `Error` with no skill at both levels.
   - **`description`.** Missing, empty or not a string: skip. Over 1024
     characters: violation.
   - **`name`.**
     - Missing: the skill takes the directory name, and it is a violation.
     - Violations: over 64 characters, a character outside ASCII `a-z`,
       `0-9` and `-`, a leading or trailing `-`, a `--`, or a name that
       differs from the directory name.
     - Must be flagged: `PDF`, `-pdf`, `pdf-`, `pd--f`, `pdf_tool`, a
       65-character name, and `pdf` in a directory named `pdf-tools`.
     - Must pass: `pdf-tools2` in `pdf-tools2`.
   - **`compatibility`.** Over 500 characters: violation.
   - **`license`, `compatibility`, `version`, `homepage`, `when_to_use`.**
     A value that is not a string (or number, for `version`) is a
     `Warning`, and the field is dropped.
   - **Any other key** is never a diagnostic.

4. **Harness readout** (design § 2.3). The `Skill` carries:
   - **Text fields:** `name`, `description` (trimmed), the `when_to_use`,
     `license`, `compatibility`, `version` and `homepage` it has, and the
     body.
   - **`model_invocable`.** False when `disable-model-invocation` is
     `true`; accept a bool or the string `"true"`.
   - **`user_invocable`.** False when `user-invocable` is false; default
     true.
   - **`argument_hint`.**
   - **`tags`.** From `metadata.hermes.tags`, or a top-level `tags` list.
   - **`ignored`.** The sorted dotted names of the fields present that
     DaemonEye ignores:
     - `allowed-tools`, `disallowed-tools`, `hooks`, `model`, `effort`,
       `context`, `agent`, `background`, `paths`, `shell`;
     - `metadata.openclaw.requires.config`, `metadata.openclaw.install`;
     - each `metadata.hermes.<key>` other than `tags`.
   - **`requirements`.** The OS list, the binaries, the any-of binaries
     and the environment variables, collected from:
     - `metadata.openclaw.os`, normalised `darwin`→`macos` and
       `win32`→`windows`;
     - `platforms`;
     - `metadata.openclaw.requires.{bins,anyBins,env}`;
     - `metadata.openclaw.primaryEnv`;
     - each `required_environment_variables[].name`.
     Each list is deduplicated.
   - **Legacy OpenClaw names.** When `metadata.openclaw` is absent, read
     `metadata.clawdbot`, then `metadata.clawdis`, the same way.
   - **`metadata` given as a string.** When the string parses as a JSON
     object, read it as that object.

5. **Readiness.** A function takes the requirements and a probe
   (`on_path(bin)`, `env_set(name)`, the host OS as `linux`, `macos` or
   `windows`). It returns what is missing as readable items, for example
   `os: macos`, `bin: jq`, `any of: rg, ag`, `env: GEMINI_API_KEY`.
   Nothing missing means ready. Add a host probe that reads `PATH`, the
   process environment and `std::env::consts::OS`.
   - Move doctor's `on_path` to `src/util.rs` as `pub fn on_path`. Doctor
     calls it there, with its behaviour unchanged.

6. **Module and layering.**
   - Declare it as `pub mod skills;` in `src/lib.rs`. It must be `pub`,
     not `pub(crate)`: nothing calls it yet, and a `pub(crate)` item with
     no caller fails clippy as dead code.
   - In `tests/layering.rs`, add `skills` to the domain layer and to
     `KNOWLEDGE_UNIT`.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `Cargo.toml`, `Cargo.lock`
- `src/lib.rs`, `src/util.rs`, `src/cli/doctor.rs` (the `on_path` move only)
- `src/skills/` (new: split it by concern, with tests in sibling
  `*_tests.rs` files, as `src/memory/index/` does)
- `tests/fixtures/skills/` (new, if you prefer file fixtures to inline
  strings)
- `tests/layering.rs`
- this phase doc (Update Log)

**Edit order.** Make your first edit by turn 30.
1. `Cargo.toml` (the dependency), `src/lib.rs`, `tests/layering.rs`.
2. The parse tests, red.
3. Parse and validation.
4. The readout tests, then the readout.
5. The readiness tests, then readiness and the `on_path` move.
6. The gates.

## Gotchas

- **Hygiene caps** (`tests/hygiene.rs`): at most 800 production lines
  per file, at most 2000 test lines per file, at most 150 lines per
  function. Split from the start; never add an allowlist line.
- **The `lint_fix` hook.** A post-write `cargo clippy --fix` can delete
  an import that only tests use. Keep test-only imports inside the test
  modules.
- **No new dependency besides `serde-saphyr`.** In particular no
  `which` crate and no YAML `Value` crate; `serde_json::Value` is the
  value type.
- **Pure module.** Nothing in `src/skills/` reads the filesystem or
  `~/.daemoneye`; the host probe reads only `PATH`, the environment and
  the OS. Its tests inject a fake probe.

## Acceptance criteria

1. `cargo test --lib -- skills::` passes, and includes tests with these
   names (the module path is yours):
   - `parses_the_standard_fields` (the anthropics `pdf` frontmatter)
   - `folded_description_is_read_and_trimmed`
   - `nested_hermes_metadata_loads` (tags, the ignored `metadata.hermes.*`
     names, platforms and the environment variable in requirements)
   - `inline_openclaw_metadata_loads` (bins, env, primaryEnv
     deduplicated, `darwin`→`macos`, `requires.config` ignored)
   - `clawdbot_metadata_is_read_when_openclaw_is_absent`
   - `metadata_as_a_json_string_is_read`
   - `claude_code_fields_are_listed_as_ignored` (`allowed-tools`,
     `model`, and `disable-model-invocation` making it not
     model-invocable)
   - `unknown_keys_are_not_diagnostics`
   - `unquoted_colon_loads_on_retry_with_a_warning`, and the same text
     at `Install` gives an `Error`
   - `missing_description_is_skipped`
   - `unparseable_frontmatter_is_skipped`
   - `missing_frontmatter_is_skipped`
   - `oversized_frontmatter_is_skipped`
   - `crlf_and_bom_are_accepted`
   - `name_rules_flag_every_bad_name` (each must-be-flagged name in
     Required behaviour 3, at both levels, with the right severity)
   - `a_good_name_passes`
   - `missing_name_takes_the_directory_name`
   - `long_description_and_compatibility_are_violations`
   - `readiness_reports_missing_os_bins_and_env`
   - `any_bins_is_satisfied_by_one`
   - `nothing_required_is_ready`
2. **Preservation:** `cargo test --test layering` and `cargo test --test hygiene` pass.
3. **Preservation:** `cargo test --lib -- doctor` passes.
4. `grep -n 'serde-saphyr' Cargo.toml` prints one line, and
   `grep -n 'fn on_path' src/cli/doctor.rs` prints nothing.
5. **Preservation:**
   `git diff --stat HEAD -- src/daemon src/ai src/ipc.rs src/ipc_types.rs src/runbook.rs tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
   prints nothing.
6. **Preservation — real-HOME check:**
   `touch /tmp/de-m47-01-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents ~/.daemoneye/skills -newer /tmp/de-m47-01-marker 2>/dev/null`
   prints nothing.
7. **Preservation:** the four gates pass: `cargo fmt --all -- --check`, `cargo build`,
   `cargo clippy --all-targets --all-features -- -D warnings`, and
   `cargo test`. After them,
   `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.
8. **Mechanical evidence.** Run each command above with its output
   redirected to a file. Paste each file into the Update Log unedited,
   with whole `test result:` lines.

## Test plan

- Unit tests in `src/skills/*_tests.rs` (criterion 1). Use the four real
  frontmatters above, and inline strings for the edge cases.
- The existing `layering`, `hygiene` and doctor tests (criteria 2–3).

## Authorizations

- New dependency: `serde-saphyr` 3 with default features off and
  `deserialize` on. Nothing else.
- No IPC change, no new `unsafe`, no config key.

## Out of scope

- Reading `~/.daemoneye/skills/` from disk, the lock file, and the CLI
  (phase 02).
- The catalog, `activate_skill`, and the body substitutions
  (`$ARGUMENTS`, `${CLAUDE_SKILL_DIR}`, `{baseDir}`, `` !`cmd` ``)
  (phase 03).
- Install, audit and authoring (phases 04–08).
- CLAUDE.md, README and the architecture doc (phase 12).

## Spec

1. **Break down** — read this doc, design § 2, and
   `src/config/diagnostic.rs`. Then write a task breakdown into the
   Update Log.
2. **Implement** — Required behaviour 1–6, in the edit order above.
3. **DoD** — the four gates and acceptance criteria 1–7.
4. **Evidence** — criterion 8: each criterion's command and its
   captured output in the Update Log.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log

### Update — 2026-12-08 01:29 (progress)

Work has begun. Task breakdown for this phase, per Spec item 1:

1. **Parse** — `src/skills/parse.rs` (+ `parse_tests.rs`): fence/BOM/CRLF
   handling, the 64 KiB cap, the `serde-saphyr` → `serde_json::Value` parse
   with the unquoted-`:` retry, the `Load`/`Install` strictness split for
   that retry, and the body capture.
2. **Validate** — `src/skills/validate.rs` (+ `validate_tests.rs`): the
   standard rules of design § 2.1 — `description` skip/violation, the `name`
   rules (charset, length, edges, `--`, directory match), `compatibility`,
   the not-a-string warnings for `license`/`version`/`homepage`/
   `when_to_use`, unknown keys silent.
3. **Harness readout** — `src/skills/readout.rs` (+ `readout_tests.rs`):
   the `Skill` struct fields from design § 2.3 — text fields,
   `model_invocable`/`user_invocable`, `argument_hint`, `tags`, the sorted
   `ignored` list, `requirements` (OS, bins, anyBins, env, primaryEnv,
   `required_environment_variables`), the legacy `clawdbot`/`clawdis` names,
   and `metadata` as a JSON string.
4. **Readiness** — `src/skills/readiness.rs` (+ tests): the missing-items
   check against an injected probe; the host probe in the same file reading
   `PATH`, the environment and `std::env::consts::OS`; doctor's `on_path`
   moves to `src/util.rs`.
5. **Wiring** — `Cargo.toml` (serde-saphyr), `src/lib.rs`
   (`pub mod skills;`), `tests/layering.rs` (domain layer +
   `KNOWLEDGE_UNIT`).
6. **Gates and evidence** — the four gates, acceptance criteria 1–7, and
   the mechanical evidence of criterion 8.

File layout follows `src/memory/index/`: concern files with sibling
`*_tests.rs` files, all under the closed file list.
