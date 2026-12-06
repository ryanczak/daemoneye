# Phase 07b1 — config-reference-gen: the configuration reference, generated from the schema

**Milestone:** M46 — Configuration management
**Status:** done
**Drafted:** 2026-12-05
**Depends on:** 07a2 (done)
**Estimated diff:** about +450 / −550 lines (most of the minus is the regenerated reference and the deleted doc_truth rules)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-05 — drafted (todo).
- 2026-12-05 — todo → in-progress (executor started).
- 2026-12-05 — in-progress → done (hard_fail: NoProgressStall after 351 turns; architect takeover on the partial tree).

## Goal

Design § 3.4: "The configuration reference replaces the hand-written
`config-reference.md`. A test regenerates it and fails on any
difference." Today `assets/memory/knowledge/config-reference.md` is
written by hand, and `tests/doc_truth.rs` holds it to the `Config`
structs with hand-written rules that parse `types.rs` as text. This
phase renders the reference from `config::config_schema()` and replaces
those rules with one regenerate-and-compare test.

07b2 (not this phase) does the rest of § 3.4: `etc/config.schema.json`,
the `#:schema` line and the shrunken starter config.

## Architecture references

- `docs/design/m46-config.md` § 3.4.
- Phase 07a1/07a2: `src/config/schema.rs` — `config_schema()` (a cached
  `&'static serde_json::Value`, keys sorted, definitions under `$defs`),
  `reload_class(dotted)`, `secret_paths()`.

## Current state (what you cannot cheaply derive)

- The schema already carries what the reference needs. For a field:
  `description` (its doc comment), `default` (from `#[serde(default)]`),
  `type`, `minimum`/`maximum`, `enum`, `format`, a `$ref` to a named
  type in `$defs`, and an `Option<T>` field as
  `anyOf: [{…T…}, {"type": "null"}]`. A root section property is a
  `$ref` plus `default` plus `x-reload`; its prose is the
  `description` of the `$defs` entry it points to.
- The six hand-written types in `schema.rs` (`Secret`,
  `ModelProvider`, `SandboxNetwork`, `SecretSource`, `ConfigDuration`,
  `ByteSize`) each carry a top-level `description`.
- `config-reference.md` is also a **knowledge memory**: `seeds.rs`
  embeds it (`CONFIG_REFERENCE_MEMORY`, `include_str!`) and seeds it to
  `~/.daemoneye/memory/knowledge/`, and `path_audit.rs` and
  `cli/commands/setup.rs` name it. Its YAML frontmatter (`tags`,
  `summary`, `relates_to`) must survive, byte for byte. Those three
  files need no change.
- The hand-written reference carries prose in five sections that has
  no home in the schema yet: `[mcp.servers.<name>]` (naming rules,
  transports, rexyMCP note), `[notifications]` (route filter keys and
  the default-routes table), `[daemon]` ("No keys"), `[sandbox]` (the
  removed docker-era keys) and `[chat]` (the non-UTF-8 fallback).
- `src/config/types.rs` has about 745 production lines against the
  hygiene cap of 800 (`tests/hygiene.rs`; doc comments count). Keep new
  code out of it; doc-comment additions there must stay small.

## Required behaviour

1. **`src/config/reference.rs`** (new; `pub mod reference;` and
   `pub use reference::config_reference;` in `src/config/mod.rs`):
   `pub fn config_reference() -> String` renders the whole markdown
   file from `config_schema()`. It is pure and deterministic.
2. **The document**, top to bottom:
   - The existing frontmatter block, unchanged (a `const`).
   - A fixed preamble (a `const`): the title, what the file is, and how
     a change lands. Carry over today's "How a change lands" paragraph,
     and replace the hard-coded restart-section sentence with one that
     says the `Takes effect` column is generated from the schema's
     reload classes. Add one line saying the file is generated and is
     not to be edited by hand.
   - One `## \`[<section>]\`` per root property of the schema, in the
     schema's (sorted) order. Under it, the section's prose (the
     `description` of its `$defs` entry), then one table.
   - A final `## Value types` section: one `### \`<Name>\`` per named
     `$defs` type that appears in a row's Type column, with its
     `description`.
3. **The table.** Columns `Key | Type | Default | Takes effect | Description`.
   One row per **leaf** key:
   - Recurse through `properties`; unwrap an `Option` (`anyOf`/`oneOf`
     with one `{"type": "null"}` branch) to the other branch; a map
     (`additionalProperties` that is an object) recurses with a
     `<name>` segment; an array whose `items` is an object with
     `properties` recurses with a `[]` suffix on the key
     (`notifications.route[].sink`).
   - Everything else is a leaf: a scalar, an array of scalars, a map of
     scalars (`limits.per_tool.<name>`), or a named `$defs` type that is
     not a plain struct (`Secret`, `ModelProvider`, `ConfigDuration`, …).
   - **Key**: the dotted path in backticks.
   - **Type**: the named type in backticks when the leaf is a `$ref`
     to a non-struct `$defs` entry; otherwise the JSON type
     (`string`, `integer`, `number`, `boolean`, `array of string`, …),
     followed by its range when the schema gives one (`0–65535`,
     `≥ 1`), or "one of `a`, `b`" for an `enum`.
   - **Default**: the schema's `default` in backticks, inline
     (`"30s"` renders as `` `30s` ``; `null` or no default renders
     `none`).
   - **Takes effect**: `reload` when `reload_class(<path with the
     placeholders replaced by any concrete key>)` is `Live`, else
     `restart`.
   - **Description**: the field's `description`, newlines joined into
     spaces.
   - A section with no leaf keys (today `[daemon]`) renders the line
     `No keys.` instead of a table.
4. **Markdown safety.** A `|` inside any cell is written `\|`; nothing
   else is escaped. Gotcha: several descriptions hold `|`-free but
   multi-line text, and the `Secret` description holds braces and
   quotes — render them as they are.
5. **Section prose moves into the schema.** Put each of the five prose
   blocks named in Current state into the doc comment of its section's
   struct (`McpConfig`, `NotificationsConfig`, `DaemonConfig`,
   `SandboxConfig`, `ChatConfig`), shortened where the generated table
   now says the same thing. Drop the two "removed in 2.10.0 / 2.17.0"
   notes: backward compatibility is not a goal of M46, and a removed key
   is already refused with its own message. Keep the notifications
   default-routes table (it is behaviour the schema cannot express); a
   markdown table inside a doc comment is fine.
6. **The asset is generated.** `assets/memory/knowledge/config-reference.md`
   is replaced by `config_reference()`'s output.
7. **Tests**, in `reference.rs`'s `mod tests`:
   - `config_reference_is_generated` — the committed asset
     (`include_str!("../../assets/memory/knowledge/config-reference.md")`)
     equals `config_reference()`. When the environment variable
     `DAEMONEYE_BLESS_REFERENCE=1` is set it first writes
     `config_reference()` to
     `concat!(env!("CARGO_MANIFEST_DIR"), "/assets/memory/knowledge/config-reference.md")`
     and passes; its failure message names that command. Gotcha: the
     `include_str!` is the copy compiled into the test, so after a bless
     run the test needs one more ordinary run to see the new file.
   - `config_reference_rows_reload_class` — the rendered rows for
     `webhook.port` and `daemon`-section keys say `restart`; the rows
     for `webhook.secret`, `sandbox.profile.<name>.network` and
     `ai.prompt` say `reload`.
   - `config_reference_rows_cover_the_schema` — a placeholder row
     exists for each of `models.<name>.api_key`,
     `mcp.servers.<name>.http.url`, `notifications.route[].sink`,
     `sandbox.profile.<name>.cloud`, `limits.per_tool.<name>`, and no
     row's key contains `anyOf`, `oneOf`, `$ref` or `null`.
   - `config_reference_documents_value_types` — `## Value types` has a
     `###` entry for `ConfigDuration`, `ByteSize` and `Secret`, each
     followed by its schema `description`.
   - `config_reference_keeps_the_frontmatter` — the output starts with
     the frontmatter's `---` line and holds `tags:`, `summary:` and
     `relates_to:` unchanged from today's file.
8. **`tests/doc_truth.rs`.** Delete the three hand-written reference
   rules — `config_reference_documents_every_config_field`,
   `config_reference_has_no_phantom_keys`,
   `config_reference_effect_matches_the_restart_only_sections` — and the
   helpers only they use (`CONFIG_REFERENCE`, `reference_rows`,
   `expected_reference_keys`, and any other that the compiler then
   reports unused). The `seeded_config_template_*` tests and their
   helpers stay: 07b2 replaces them.

## Scope

**Closed file list** (log a reason in the Update Log before touching
any other file):
- `src/config/reference.rs` (new)
- `src/config/mod.rs` (the `mod`/`use` lines)
- `src/config/types.rs`, `src/config/mcp.rs`, `src/config/sandbox.rs`
  (doc comments on the five section structs only)
- `assets/memory/knowledge/config-reference.md` (regenerated)
- `tests/doc_truth.rs` (the deletions in 8)
- this phase doc (Update Log, task breakdown)

**Edit order** (make your first edit by turn 40): create
`reference.rs` with `config_reference()` and the frontmatter test;
then the renderer and the other four tests; then bless the asset; then
the doc comments (5), re-bless; then the doc_truth deletions; then the
gates.

## Acceptance criteria

1. `cargo test --lib -- config::reference::` runs 5 tests, all ok.
   Today it runs 0. (Gotcha: the bare filter `config_reference_` also
   matches the existing `seeds::tests::config_reference_is_seeded_and_overwritten`.)
2. `cargo test --test doc_truth` passes, and
   `grep -nE 'fn config_reference_|fn expected_reference_keys|fn reference_rows' tests/doc_truth.rs`
   prints nothing. Today it prints 5 lines. Run it once.
3. `head -5 assets/memory/knowledge/config-reference.md` shows the
   frontmatter exactly as at `972b8917` (`git show 972b8917:assets/memory/knowledge/config-reference.md | head -5`).
4. `grep -c '^## ' assets/memory/knowledge/config-reference.md`
   prints 23 (22 sections plus `Value types`) — today 22.
5. `grep -nE 'Removed in 2\.10\.0|docker-era' assets/memory/knowledge/config-reference.md`
   prints nothing.
6. Preservation: `git diff --stat 972b8917 -- Cargo.toml Cargo.lock README.md CLAUDE.md assets/etc tests/*allowlist*`
   prints nothing.
7. The four gates pass: `cargo fmt --all -- --check`, `cargo build`,
   `cargo clippy --all-targets --all-features -- -D warnings`,
   `cargo test`.
8. After `cargo test`, `pgrep -af '^/home/matt/src/daemoneye/target'`
   prints nothing.

## Test plan

The five `config_reference_` tests above. Ordinary `cargo test` never
writes the asset; only `DAEMONEYE_BLESS_REFERENCE=1` does.

## Authorizations

- None beyond the closed file list. No new dependencies.

## Out of scope

- `etc/config.schema.json`, the `#:schema` line, the starter
  `assets/etc/config.toml` and the `seeded_config_template_*` tests
  (07b2).
- `daemoneye config schema` / `explain` (08a).
- Masking secret defaults: no secret has a non-null default.

## Spec

1. **Break down** — read this doc and `src/config/schema.rs`; write a
   task breakdown into the Update Log.
2. **Implement** — Required behaviour 1–8, in the edit order above.
3. **DoD** — the four gates and acceptance criteria 1–8.
4. **Evidence** — paste each criterion's command and its output (the
   `test result:` line for test runs) into the Update Log.

You have up to 1200 turns; use them efficiently. Read the scoping
hints first and widen only if you must, logging why.

## Update Log

### Update — 2026-12-06 03:35 (started)

**Task breakdown:**
1. Read `src/config/schema.rs` and the current hand-written reference; confirm
   the schema shape the renderer walks (root properties sorted, `$defs`,
   `x-reload`, `anyOf` Option shape, map `additionalProperties`, array
   `items`).
2. Create `src/config/reference.rs` with the frontmatter/preamble consts and
   `config_reference()`, plus the five `config_reference_` tests
   (`config_reference_is_generated` first, with the
   `DAEMONEYE_BLESS_REFERENCE=1` bless path).
3. Wire `pub mod reference;` / `pub use reference::config_reference;` into
   `src/config/mod.rs`.
4. Bless `assets/memory/knowledge/config-reference.md`, then iterate the
   renderer until the five tests pass.
5. Move the five prose blocks into doc comments on `McpConfig`,
   `NotificationsConfig`, `DaemonConfig`, `SandboxConfig`, `ChatConfig`
   (drop the "Removed in 2.10.0 / 2.17.0" notes); re-bless.
6. Delete the three hand-written rules and their exclusive helpers from
   `tests/doc_truth.rs`.
7. Run the four gates and the eight acceptance-criterion commands; paste
   evidence into the Update Log; commit.

### Update — 2026-12-05 (escalation)

**Lever:** session takeover (assist 1 of 3). The run ended `hard_fail`
(`NoProgressStall`, 60 consecutive read-only turns, 351 turns in all)
while chasing two `path_audit` failures. The partial tree held the whole
renderer, the five tests, the moved prose and the doc_truth deletions,
so finishing it in place was cheaper than a re-dispatch.

### Update — 2026-12-05 (review: takeover, done)

- **Kept from the executor:** `src/config/reference.rs`
  (`config_reference()` + the five `config_reference_` tests), the
  `mod.rs` wiring, the prose moved into the `McpConfig`,
  `NotificationsConfig`, `DaemonConfig`, `SandboxConfig` and
  `ChatConfig` doc comments, and the doc_truth deletions.
- **Fixed — row owner.** A field that is a `$ref` (or an `Option` of
  one) rendered its *type's* description and no default
  (`ai.connect_timeout | string | none | … A duration such as …`), and
  the Type cell said `string`/`string or table` instead of the named
  type. `walk_leaf` now carries the property node (`owner`) for the
  row's description and default, and passes the un-dereferenced leaf to
  the Type cell: `ai.connect_timeout | ConfigDuration | 30s | reload |
  TCP/TLS connect budget…`, `webhook.secret | Secret | none | reload |
  Bearer token…`.
- **Fixed — the path audit** (`all_assets_audit_clean_with_empty_quarantine`,
  `seeded_assets_have_no_unknown_fenced_paths`,
  `audit_prompts_exits_zero_on_clean_tree`; the stall). The generated
  reference now surfaces field doc comments, and five of them named
  stale or wildcard paths. Fixed at the source (outside the closed list,
  doc comments only): `models.rs` `ai.prompt` → `~/.daemoneye/etc/prompts/`;
  `types.rs` pane logs → `var/log/panes/<name>.log`, mailboxes →
  `agents/<name>/mailbox/<job_id>.json`, the legacy event log named
  without a path; `shells.rs` → `var/log/shells/<id>.cast`.
- **Evidence:**
  1. `cargo test --lib -- config::reference::` → `test result: ok. 5 passed; 0 failed`.
  2. `cargo test --test doc_truth` ok; the `fn config_reference_|…` grep prints nothing.
  3. `head -5` of the asset equals `git show 972b8917:…config-reference.md | head -5` (diff empty).
  4. `grep -c '^## '` → `23`.
  5. The `Removed in 2.10.0|docker-era` grep prints nothing.
  6. The preservation diff-stat prints nothing.
  7. `cargo fmt --all -- --check` clean; `cargo build` clean;
     `cargo clippy --all-targets --all-features -- -D warnings` clean;
     `cargo test` every binary ok, no `FAILED`.
  8. `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.
- **Drafting note:** a phase that surfaces doc comments into a seeded
  asset meets `path_audit`; name its tests and the placeholder spelling
  (`<name>`, never `*`) in the spec.
