# Phase 07a1 — config-schema: a JSON Schema derived from the config types

**Milestone:** M46 — Configuration management
**Status:** done
**Drafted:** 2026-12-05
**Depends on:** 06b (done)
**Estimated diff:** about +350 / −40 lines
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-06 — todo → in-progress (dispatched).
- 2026-12-06 — in-progress → done (executor hard_fail, a read-only stall after 165 turns; architect takeover on the partial tree).

## Goal

Design § 3.4: `schemars` derives one JSON Schema from the config types,
and the docs, the editor support, the reload classes and `config explain`
are generated from it. This phase produces the schema:
- every type reachable from `Config` implements `schemars::JsonSchema`;
- `config::config_schema()` returns the schema.

Phase 07a2 adds the `x-reload` and `x-secret` extensions and drives the
reload from them. Phase 07b generates the reference and writes
`etc/config.schema.json`.

## Architecture references

- `docs/design/m46-config.md` § 3.4 (the schema and what is generated
  from it).
- `docs/dev/milestones/M46-config/README.md`, which names `schemars` as an
  approved direct dependency.

## Current state

- `schemars` 1.2.3 is already in `Cargo.lock` through `rmcp`, with
  `schemars_derive`. Nothing in `src/` uses it.
- `Config` (`src/config/types.rs`) and the section types in
  `src/config/{types,models,sandbox,mcp,shells,secret,units}.rs` derive
  `Deserialize`/`Serialize`. `Config` also reaches three bus enums:
  `crate::bus::Severity`, `crate::bus::Source` and
  `crate::bus::NoticeStatus`.
- Six types have a hand-written `Deserialize`, or take their shape from
  another type:
  - `Secret` (`secret.rs`): a string, `{ env = "NAME" }` or
    `{ file = "PATH" }`.
  - `ModelProvider` (`models.rs`): a provider word, or
    `{ <openai|ollama|lmstudio> = { base_url = … } }`.
  - `SandboxNetwork` (`sandbox.rs`): `"none"`, `"proxy"` or
    `{ proxy = { allow = [...], deny = [...] } }`.
  - `SecretSource` (`sandbox.rs`): `try_from = "SourceFields"`, a table
    with exactly one of `from_env`, `command` or `ref`.
  - `ConfigDuration` and `ByteSize` (`units.rs`): a string with a unit,
    such as `"10m"` or `"5MiB"`. An integer is refused.
- `McpServerEntry` (`mcp.rs`) is `try_from`/`into` `McpServerToml`.

## Required behaviour

1. **Dependency.** Add `schemars = "1"` to `[dependencies]` in
   `Cargo.toml`. The default features include `derive`. `Cargo.lock`
   must gain no new `[[package]]`, only the direct edge.
2. **`JsonSchema` on every type reachable from `Config`:**
   - Add `schemars::JsonSchema` to the derive list of each derived type,
     including the three bus enums and `McpServerToml`. schemars reads
     the serde attributes itself: `rename_all`, `default`,
     `deny_unknown_fields`, `skip_serializing_if`, `try_from` and
     `into`. The doc comments become `description`.
   - **Hand-write `impl JsonSchema`** for the six types above, in a new
     `src/config/schema.rs`. Each impl accepts exactly the forms that
     type's `Deserialize` accepts. Read each `Deserialize` before you
     write its schema.
     - **`Secret`:** a `oneOf` of three branches:
       - a string;
       - an object whose only, required key is `env`, a non-empty string;
       - an object whose only, required key is `file`, a non-empty
         string.

       Each object branch sets `additionalProperties: false`.
     - **`ModelProvider`:** a `oneOf` of two branches:
       - an `enum` of the five words;
       - an object with exactly one property, `openai`, `ollama` or
         `lmstudio`, whose value is the compatible-provider table's
         schema. Generate that with
         `generator.subschema_for::<CompatibleProvider>()` after adding
         the derive to it.
     - **`SandboxNetwork`:** a `oneOf` of two branches:
       - an `enum` of `"none"` and `"proxy"`;
       - an object whose only, required key is `proxy`, holding
         `ProxyRules`.
     - **`SecretSource`:** a `oneOf` of three objects. Each has exactly
       one required key: `from_env`, `command` or `ref`, a string.
       Each sets `additionalProperties: false`.
     - **`ConfigDuration` and `ByteSize`:** `type: string`, with a
       `pattern` that matches every unit form the parser accepts and
       refuses a bare number. A `description` names the units. Take the
       units from `units.rs`: durations accept `s`, `m`, `h` and `d`
       groups; sizes accept `B`, `KiB`, `MiB`, `GiB` and `TiB`. Check
       against the parser's own tests.
   - Put `schema_name()` on each hand-written impl. A name that is not
     unique produces one `$defs` entry for two types, so use the type
     name.
3. **`pub fn config_schema() -> serde_json::Value`** in `schema.rs`,
   re-exported from `src/config/mod.rs`. It returns
   `schemars::schema_for!(Config)` as JSON.
   - The root has `title` `"DaemonEye config.toml"`.
   - `additionalProperties: false` follows from `deny_unknown_fields`.
     Check that it holds at the root and in each section.
4. **Every top-level section is documented.** Each property of the root
   schema has a non-empty `description`, either on the property or on
   the `$defs` entry it references.
   - `Config` has 22 sections, and only some carry a doc comment today.
     Add a one-line doc comment where it is missing, on the `Config`
     field or on the section struct. Say what the section is for, in
     plain words. Do not invent behaviour: read the struct first.
5. **No runtime behaviour changes.** Nothing reads the schema yet except
   the tests.

### schemars 1.x API (pre-injected, from the 1.2.3 source)

```rust
use schemars::{json_schema, JsonSchema, Schema, SchemaGenerator};
use std::borrow::Cow;

impl JsonSchema for MyType {
    fn schema_name() -> Cow<'static, str> {
        "MyType".into()
    }
    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let inner = generator.subschema_for::<Other>(); // a Schema ($ref)
        json_schema!({
            "oneOf": [
                { "type": "string" },
                { "type": "object", "properties": { "x": inner },
                  "required": ["x"], "additionalProperties": false }
            ]
        })
    }
}

let root: Schema = schemars::schema_for!(Config);
let value: serde_json::Value = serde_json::to_value(&root).unwrap();
```

- `json_schema!` takes JSON literal syntax and interpolates Rust
  expressions that implement `Serialize`, such as `inner`.
- Under `SchemaSettings::default()` (draft 2020-12), the definitions live
  under `"$defs"` and references look like `"$ref": "#/$defs/Name"`.
- An `Option<T>` field may come out as `"type": ["T", "null"]` or as
  `anyOf: [<T>, {"type": "null"}]`. A resolver has to handle both.

## Tests (names; you write the bodies)

In `src/config/schema.rs`'s tests, prefix `config_schema_`. That prefix
appears nowhere in the tree today.

- **`config_schema_covers_every_key`:**
  - Parse a fixture config with `parse_config_text`. The fixture sets
    one of everything optional: a `[models.x]` entry with a
    `{ env = … }` `api_key` and a compatible provider table; a
    `[hosts.y]`; one stdio and one http `[mcp.servers.*]` (the http one
    with a header and a `bearer_token`); a `[sandbox.profile.z]` with a
    `[[…secrets]]` entry, a `network = { proxy = … }` and a cloud block;
    a `[[notifications.route]]`; a `[webhook] secret`; and a value for
    each `ConfigDuration` and `ByteSize` key.
  - Serialize the parsed `Config` to `serde_json::Value`. Walk every
    leaf path, and resolve each path in `config_schema()`: object keys
    through `properties`, or through `additionalProperties` for maps;
    `$ref` through `$defs`; `anyOf`/`oneOf` branches tried in turn.
  - Fail naming the first path that does not resolve.
  - Also walk `Config::default()`.
  - **Positive control:** a made-up path such as `ai.no_such_key` must
    fail to resolve.
- **`config_schema_sections_are_documented`:** Required behaviour 4.
  On failure, name every undocumented section.
- **`config_schema_hand_written_types`:** look up each of the six
  hand-written types in `$defs` and check its branches:
  - `Secret`: three branches, the two objects with `required` `["env"]`
    and `["file"]`.
  - `SecretSource`: three branches.
  - `ModelProvider` and `SandboxNetwork`: two branches each, one of
    them an `enum`.
  - The `ConfigDuration` pattern, compiled with the `regex` crate
    (already a dependency): it matches `"90s"`, `"1h30m"` and `"7d"`,
    and refuses `"90"`, `"10x"` and `""`.
  - The `ByteSize` pattern matches `"5MiB"` and `"512B"`, and refuses
    `"5mb"` and `"5"`.
- **`config_schema_refuses_unknown_keys`:** the root and the `$defs`
  entries for `AiConfig`, `SandboxConfig` and `McpConfig` each have
  `additionalProperties: false`.

## Acceptance criteria

- **The four gates pass:**
  - `cargo fmt --all -- --check`
  - `cargo build`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo test`

  Paste the `test result:` lines into an `(evidence)` entry, never
  per-test `… ok` lines.
- `cargo test --lib -- config_schema_` runs 4 tests, and all pass. It
  runs 0 today. Run it once.
- `grep -c '^name = ' Cargo.lock` prints the same number before and
  after. Record both numbers in the evidence.
- `git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt docs/architecture.md CLAUDE.md README.md CHANGELOG.md assets/`
  prints nothing. Run it once.
- **No stray daemons:**
  `pgrep -af '^/home/matt/src/daemoneye/target/debug/daemoneye'` prints
  nothing after the test run. Run it once.
- **Closed file list:**
  - `Cargo.toml` and `Cargo.lock`;
  - `src/config/schema.rs` (new) and `src/config/mod.rs`;
  - `src/config/{types,models,sandbox,mcp,shells,secret,units,kits,glyphs}.rs`,
    for derives and doc comments only;
  - `src/bus/severity.rs` and `src/bus/notice.rs`, for derives only;
  - this doc.

  Name any other file in the Update Log, with the reason.
- **Budget:** 1200 turns (`max_turns`); use them efficiently.
  - **First edit by turn 3:** add `schemars = "1"` to `Cargo.toml`, and
    `pub mod schema;` with an empty `src/config/schema.rs`.
  - **Then, in order:**
    1. add `JsonSchema` to `Config`'s derive and to `config_schema()`;
    2. follow `cargo build`'s errors type by type, adding the derive;
    3. the six hand-written impls, when the compiler names each type;
    4. the four tests, until they pass;
    5. the doc comments the documentation test names.
  - Make an edit at least every 8 turns. Work compiler-first: the
    compiler lists every type that lacks the trait, so do not survey
    the types first.
  - **Never use `sed -i`.**
  - Gate test-only imports with `#[cfg(test)]`; the post-write lint hook
    strips them otherwise.
  - Keep every function under 150 lines.
  - **Never add a line to `tests/hygiene_allowlist.txt`.** The
    hand-written impls go in `schema.rs`, not in the types' own files,
    so `types.rs`, `models.rs` and `sandbox.rs` stay within their caps.
- **Gotchas:**
  - A `JsonSchema` derive on a type with `#[serde(try_from = "X")]`
    needs `X: JsonSchema`. For `SecretSource`, write the impl by hand
    instead; `SourceFields` has a hand-written `Deserialize` too.
  - `CompatibleProvider` and `ProxyRules` are derived, and the
    hand-written impls reference them through `subschema_for`.
  - A field with `#[serde(default = "f")]` makes schemars call `f()` and
    serialize the result as the `default`. That is fine; do not remove
    defaults.
  - A literal `Secret` serializes as `"<secret:…>"`. The coverage test
    uses `{ env = … }` secrets, so no digest lands in a path.
  - `crate::test_home()` is not re-entrant: take it once per test, and
    only if a test needs a HOME.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Derive.** Required behaviours 1–3. Done when `cargo build` passes
   with `config_schema()` in place.
3. **Hand-written impls and tests.** Required behaviour 2's six impls,
   and the four tests. Done when `cargo test --lib -- config_schema_`
   passes.
4. **Document the sections.** Required behaviour 4. Done when
   `config_schema_sections_are_documented` passes.
5. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
6. **Capture the evidence.** Write the `(evidence)` entry, then set
   **Status** to `review`.

## Authorizations

- `schemars` as a direct dependency. The PE approved this on 2026-12-04;
  see the milestone README.
- Doc comments on the config section types. This is an architect
  decision: the schema's `description`s come from them.

## Out of scope

- `x-reload` and `x-secret`, and the reload reading them (phase 07a2).
- The generated reference, `etc/config.schema.json` and the
  `#:schema` line (phase 07b).
- `daemoneye config schema` (phase 08a).
- Doc comments on fields below the section level, beyond what the
  documentation test needs.
- Any behaviour change, and any dependency besides `schemars`.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-06 01:35 (started)

Work has begun on phase 07a1 (config-schema).

**Task breakdown:**

1. Break down. — this entry.
2. Derive. — add `schemars = "1"` to `Cargo.toml`; `pub mod schema;` +
   `config_schema()` in `src/config/schema.rs`; add `JsonSchema` to the
   derive list of every type reachable from `Config`, compiler-first
   (`cargo build` names each one): the config types in
   `types/models/sandbox/mcp/shells/secret/units.rs`, `McpServerToml`,
   `HostEntry` (`src/host.rs`) and the bus enums `Severity`, `Source`,
   `NoticeStatus`. Add `JsonSchema` derives only; the six hand-written
   impls live in `schema.rs` per the phase doc, so the types' own files
   stay within their line caps.
3. Hand-written impls and tests. — `JsonSchema` for `Secret`,
   `ModelProvider`, `SandboxNetwork`, `SecretSource`, `ConfigDuration`
   and `ByteSize` in `schema.rs`, each matching its hand-written
   `Deserialize`; then the four `config_schema_*` tests.
4. Document the sections. — one-line doc comments on each `Config`
   section field or section struct missing one, until
   `config_schema_sections_are_documented` passes.
5. Meet the acceptance criteria. — the four gates once each on the final
   tree; `cargo test --lib -- config_schema_` once; Cargo.lock
   `^name = ` count before/after; `git diff --stat` on the untouched
   file list; `pgrep` for stray daemons.
6. Capture the evidence. — an `(evidence)` Update Log entry, then
   status → `review`.

### Update — 2026-12-06 (escalation)

The run ended `hard_fail` (`NoProgressStall`, 60 consecutive read-only
turns, 165 turns in all), with no gate run and no commit. The partial
tree built:
- `schemars = "1"`;
- the derives, including `HostEntry` in `src/host.rs`, which is outside
  the closed list but is the `[hosts.*]` type;
- `schema.rs` with the six hand-written impls;
- the section doc comments.

The tests were missing. One assist, lever `takeover`, finished the phase
on that tree.

### Update — 2026-12-06 (review: takeover, done)

- **The takeover's changes:**
  - `config_schema()` no longer calls `expect`. It sets `title` on the
    root `Schema` and returns `to_value()`. The non-empty string schema
    is built with `json_schema!`, not parsed from text.
  - The `ConfigDuration` pattern is now the parser's own rule: `d`, `h`,
    `m` and `s` groups, each at most once, largest first, any digits. The
    stall left a pattern that refused leading zeros, which the parser
    accepts.
  - The four `config_schema_` tests are written. The pattern test also
    parses each case with `FromStr`, so the pattern and the parser cannot
    drift apart.
  - The `[sandbox]` doc comment said "container"; it now says sbx
    microVMs.
- **Evidence:**
  - fmt, build and clippy `-D warnings` are clean.
  - `cargo test`: lib `test result: ok. 3611 passed; 0 failed;
    10 ignored`; mcp_client `29 passed`; integration `45 passed;
    2 ignored`; every other suite `ok`.
  - `cargo test --lib -- config_schema_` gives 4 passed.
  - `Cargo.lock` has 417 `name =` lines before and 417 after. The only
    change is the direct `schemars` edge.
  - The protected-files `git diff --stat` prints nothing.
  - `pgrep` printed nothing.
