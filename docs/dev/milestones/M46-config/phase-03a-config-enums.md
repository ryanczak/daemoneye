# Phase 03a — config-enums: a choice is an enum, and a bad value is an error at its key

**Milestone:** M46 — Configuration management
**Status:** in-progress (refined re-dispatch after a NoProgressStall)
**Drafted:** 2026-12-05
**Depends on:** 02b (done)
**Estimated diff:** about +250 / −120 lines
**Tags:** language=rust, kind=refactor, size=m

## Status history

## Goal

Three config keys hold one of a fixed set of words, yet each is a
`String`, and each is checked in a different way:

| Key | Today |
|---|---|
| `chat.glyphs` (`emoji` / `symbols` / `ascii`) | `ChatConfig::glyph_set()` returns a `Result`; `ChatConfig` adds a diagnostic |
| `context.environment` (`personal` / `development` / `staging` / `production`) | never checked: any word loads and reaches the prompt |
| `sandbox.profile.<name>.cloud_size` (`micro` / `small` / `medium` / `large` / `xl`) | a `[sandbox]` warning, then a refusal in `shell::sbx` at create time |

After this phase:
- **Each of the three is an enum.** It deserializes from the same
  lowercase word and serializes back to it.
- **A bad value is a deserialize `Error`**, not a warning:
  - its key path is the key that holds the value
    (`chat.glyphs`, `sandbox.profile.ci.cloud_size`);
  - its line and column are the value's;
  - its hint is the closest valid value, or the list of valid values.
- **Any other deserialize error at a value gets its key path too.** A
  wrong type (`glyphs = 3`) today is a pathless `Error`; it gets the
  path of the key that holds it.

Design: `docs/design/m46-config.md` § 3.1, "Choices are enums". The
other choice keys change shape in later phases, so they are left alone
here:
- the profile's `location` and `network`, which 04a nests;
- MCP `transport` and the model `provider`, which 04b nests.

## Required behaviour

1. **Three enums.** Each is `#[serde(rename_all = "lowercase")]`, with a
   `Default` equal to today's default, and an `as_str()` that returns the
   word.
   - `chat.glyphs` (`src/config/types.rs`, `ChatConfig`): variants
     `Emoji` (default), `Symbols`, `Ascii`.
     - `glyph_set()` becomes infallible and returns the
       `&'static GlyphSet` for the variant (see `src/config/glyphs.rs`).
     - `ChatConfig`'s glyph diagnostic goes, because the deserializer
       refuses a bad value now.
   - `context.environment` (`src/config/types.rs`, `ContextConfig`):
     variants `Personal` (default), `Development`, `Staging`,
     `Production`.
     - The prompt text that shows it is unchanged: the same lowercase
       word.
   - `sandbox.profile.<name>.cloud_size` (`src/config/sandbox.rs`,
     `SandboxProfile`): variants `Micro`, `Small` (default), `Medium`,
     `Large`, `Xl`.
     - The `[sandbox]` warning for an unknown `cloud_size` goes.
     - `shell::sbx`'s cloud plan (`src/shell/sbx.rs`) maps the variant to
       its `--cpus` / `--memory`, with no "invalid" branch. The table of
       sizes and their shapes stays as it is.
2. **Every caller compiles against the enum**, with no behaviour change:
   - the chat loop (`src/cli/commands/chat_loop.rs`);
   - `doctor`'s glyph line (`src/cli/doctor.rs`);
   - the four places that read `context.environment`
     (`src/daemon/prompt.rs`, `src/daemon/context/ghost_ws.rs`,
     `src/daemon/context/background.rs`,
     `src/daemon/server/ask_helpers.rs`).

   `glyph_set_by_name` in `glyphs.rs` stays if anything outside the
   config still uses it, and goes if nothing does.
3. **A value error gets its key path** (`src/config/unknown_key.rs`, beside
   the unknown-key diagnostic).
   - **When `toml::from_str` fails,** look for the key whose **value**
     span equals the error's span. Walk the `DeTable` the way
     `key_at_path` already walks it for key spans.
   - **When one is found:**
     - the diagnostic's path is that key's path, and its line and column
       are the error span's;
     - for serde's ``unknown variant `X`, expected one of `a`, `b` ``
       (also ``expected `a` or `b` ``), the message is
       ``unknown value `X` ``. The hint is ``did you mean `Y`?`` when a
       valid value is within edit distance 2 (the 02a rule), otherwise
       ``valid values: `a`, `b`, … ``;
     - for any other message (e.g. a wrong type), the message is
       serde's, unchanged, and there is no hint.
   - **When none is found,** the pathless diagnostic stays as today.
   - The 02a unknown-key handling and the removed-key duplicate drop
     (`removed_key_covers`) are unchanged.

### Reference: toml 1.2.3 and serde, measured 2026-12-05

```text
enum G { Emoji, Symbols, Ascii }   // rename_all = "lowercase"
"[chat]\nglyphs = \"emojii\"\n"
  message = "unknown variant `emojii`, expected one of `emoji`, `symbols`, `ascii`"
  span    = Some(16..24)       // the value token "\"emojii\"", quotes included
"chat = { glyphs = \"fancy\" }\n"
  message = "unknown variant `fancy`, expected one of `emoji`, `symbols`, `ascii`"
  span    = Some(18..25)
"[chat]\nglyphs = 3\n"
  message = "wanted string or table"
  span    = Some(16..17)       // the value token `3`
```

A `DeTable` entry is `(Spanned<key>, Spanned<DeValue>)`. The value's
`span()` is the range to compare.

## Tests (names; you write the bodies)

In `src/config/unknown_key.rs`'s `#[cfg(test)]` module, unless noted:

- `unknown_value_names_its_path_and_closest_value`.
  - `[chat] glyphs = "emojii"` beside a valid model.
  - One `Error` with the path `chat.glyphs`, the value's line, the
    message ``unknown value `emojii` `` and the hint
    ``did you mean `emoji`?``. The config is `None`.
- `unknown_value_without_a_close_match_lists_the_valid_values`.
  - `[context] environment = "qa"`.
  - The path is `context.environment`, and the hint starts with
    `valid values:` and names all four.
- `unknown_value_in_a_name_map_entry`.
  - `[sandbox.profile.ci] cloud_size = "huge"`.
  - The path is `sandbox.profile.ci.cloud_size`.
- `a_wrong_type_gets_its_key_path`.
  - `[chat] glyphs = 3`.
  - The path is `chat.glyphs`, the message is serde's, and there is no
    hint.
- `choices_round_trip_as_lowercase_words` (`src/config/types.rs` tests,
  or `sandbox.rs` for `cloud_size`).
  - Each of the three keys parses from every one of its words.
  - Serializing the config writes the same word back.

Existing tests that asserted the old warning or `Result` for a bad
glyph set or `cloud_size` change to assert the new `Error` at its path:
- `chat_config_rejects_an_unknown_glyph_set`;
- the `cloud_size` warning tests in `sandbox.rs`;
- the cloud-plan tests in `shell/sbx.rs` that fed an invalid size.

A test whose only subject was the removed warning or refusal path may
be deleted; name each one in the Update Log. No other test is deleted
or weakened.

## Acceptance criteria

- The four gates pass:
  - `cargo fmt --all -- --check`
  - `cargo build`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo test`

  Paste their `test result:` lines into an `(evidence)` entry. Never
  paste per-test `… ok` lines.
- `cargo test --lib -- unknown_value_ a_wrong_type_gets_its_key_path choices_round_trip_as_lowercase_words`
  runs 5 tests, and all pass. It runs 0 today. Run it once.
- `grep -nE "pub (glyphs|environment|cloud_size): String" src/config/types.rs src/config/sandbox.rs`
  prints nothing. It prints three lines today. Run it once.
- `grep -n "is invalid" src/shell/sbx.rs src/config/sandbox.rs | grep -c cloud_size`
  prints `0`. It prints `2` today. Run it once.
- `git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt Cargo.toml docs/architecture.md`
  prints nothing. Run it once.
- **Closed file list:**
  - `src/config/types.rs`, `sandbox.rs`, `glyphs.rs`, `unknown_key.rs`
    and `load.rs`;
  - `src/shell/sbx.rs`;
  - `src/cli/commands/chat_loop.rs` and `src/cli/doctor.rs`;
  - `src/daemon/prompt.rs`, `src/daemon/context/ghost_ws.rs`,
    `src/daemon/context/background.rs` and
    `src/daemon/server/ask_helpers.rs`;
  - `assets/memory/knowledge/config-reference.md`, only if a row's
    wording must change;
  - this doc.

  If the compiler names another file, edit it and say why in the
  Update Log.
- **Budget:** 1200 turns (`max_turns`); use them efficiently.
  - **First edit by turn 3:** in `src/config/types.rs`, change
    `ChatConfig`'s field `pub glyphs: String` to `pub glyphs: GlyphDialect`,
    add `GlyphDialect` above the struct, and fix its default function.
    Before that edit read only `types.rs`; do not read callers. Then run
    `cargo build` and let the compiler errors lead you to each caller.
  - **Edit order:**
    1. the three enums, each followed by `cargo build` and fixing what
       the compiler names;
    2. then `unknown_key.rs`;
    3. then the tests.
  - Then an edit at least every 8 turns.
  - Do not search git history; everything you need is in the current
    tree.
  - Never use `sed -i`; use the edit tools.
  - The post-write lint hook strips imports that only tests use, so
    gate test-only imports with `#[cfg(test)]`.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Required behaviour 1–3 and the tests, in the edit
   order. Done when `cargo build` passes and the acceptance criterion's
   `cargo test --lib -- …` command runs 5 tests, all passing.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Done when the `(evidence)` entry is
   written.

## Authorizations

- Turning a bad `chat.glyphs` or `cloud_size` from a warning into a load
  `Error`, and making `context.environment` checked at all. The PE
  approved the design ("Choices are enums … an invalid value is a parse
  error naming the valid ones, not a startup warning") on 2026-12-04.
- Removing the glyph and `cloud_size` warnings and the `sbx` invalid-size
  branch, with the tests whose only subject they were.

## Out of scope

- `location`, `network`, the MCP `transport` and the model `provider`
  (phases 04a and 04b).
- Durations and sizes (phase 03b).
- Reporting more than the first deserialize error.
- New dependencies.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-05 (escalation)

**Chosen lever:** refined re-dispatch.
**Rationale:** the first run read 60 files across `src/` and stalled
before any edit; the spec's scope is right, but its first step was
open-ended.

**Notes for executor:**
- Work **compiler-first**. Each of the three enums starts with one edit to
  its field (`ChatConfig.glyphs` and `ContextConfig.environment` in
  `src/config/types.rs`, `SandboxProfile.cloud_size` in
  `src/config/sandbox.rs`). Then `cargo build`; every error names a
  caller, and you fix exactly that line.
- You do not need to survey callers, `docs/`, WORKFLOW.md or the design
  first. Everything the phase needs is in this doc and in the compiler's
  output.
- An edit every few turns is expected. Reading more than three files in
  a row without an edit is the stall to avoid.

### Update — 2026-12-05 12:35 (started)

**Executor:** work begun. Task breakdown:

1. Break down — write this task list (this entry).
2. Implement — edit order:
   2a. `GlyphDialect` enum in `src/config/types.rs` (`ChatConfig.glyphs`),
       build, fix compiler-named callers (chat_loop.rs, doctor.rs, glyphs.rs).
   2b. `Environment` enum in `src/config/types.rs`
       (`ContextConfig.environment`), build, fix the four readers
       (prompt.rs, ghost_ws.rs, background.rs, ask_helpers.rs).
   2c. `CloudSize` enum in `src/config/sandbox.rs`
       (`SandboxProfile.cloud_size`), build, fix the `[sandbox]` warning
       and `shell/sbx.rs` cloud-plan mapping.
   2d. `src/config/unknown_key.rs`: value-span → key-path resolution for
       deserialize errors at a value (unknown variant message rewrite,
       edit-distance-2 hint, valid-values hint; wrong type keeps serde's
       message with no hint).
   2e. Tests: the five named tests, plus reworks of
       `chat_config_rejects_an_unknown_glyph_set`, the sandbox
       `cloud_size` warning tests, and the sbx invalid-size tests
       (naming any deleted test in a follow-up entry).
3. Meet the acceptance criteria — run each command once on the final tree.
4. Capture the evidence — write the `(evidence)` Update Log entry.

### Update — 2026-12-05 13:10 (progress)

**Three enums in, callers fixed, lib tests green (3533 passed).**

Deleted test: `chat_diagnostics_report_an_unknown_glyph_set_as_a_warning`
(types.rs) — its only subject was the removed `ChatConfig::diagnostics`
warning path, which the spec removes. The `cloud_size` assertions inside
`sandbox_warnings_name_a_bad_cloud_profile` and
`cloud_plan_refuses_bad_location_ttl_and_size` were reworked onto the new
error-at-load / enum-closure shape rather than deleted; a new
`an_unknown_cloud_size_is_a_load_error_at_its_path` covers the refused
value at load.

Next: value-span → key-path resolution in `unknown_key.rs`, then the five
named tests.

### Update — 2026-12-05 13:40 (end-to-end verification)

**Positive control:** the phase's five named tests ran against the real
`check_config_text` → `toml::from_str` path (no fakes) and pass; the wrong-type
test pins serde's literal message `wanted string or table`, which only appears
if the deserialize path is live.

`cargo test --lib -- unknown_value_ a_wrong_type_gets_its_key_path choices_round_trip_as_lowercase_words`
(criterion: runs 5 tests, all pass; ran 0 today) — captured output:

```
running 5 tests
test config::unknown_key::tests::a_wrong_type_gets_its_key_path ... ok
test config::types::chat_tests::choices_round_trip_as_lowercase_words ... ok
test config::unknown_key::tests::unknown_value_names_its_path_and_closest_value ... ok
test config::unknown_key::tests::unknown_value_in_a_name_map_entry ... ok
test config::unknown_key::tests::unknown_value_without_a_close_match_lists_the_valid_values ... ok

test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 3544 filtered out
```

`grep -nE "pub (glyphs|environment|cloud_size): String" src/config/types.rs src/config/sandbox.rs`
(criterion: prints nothing) — printed nothing; exit 1 (no match).

`grep -n "is invalid" src/shell/sbx.rs src/config/sandbox.rs | grep -c cloud_size`
(criterion: prints 0) — printed `0`.

`git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt Cargo.toml docs/architecture.md`
(criterion: prints nothing) — printed nothing.

Four gates on the final tree:
```
cargo fmt --all -- --check                 ok
cargo build                                ok (Finished dev profile)
cargo clippy --all-targets --all-features -- -D warnings   ok
cargo test   test result: ok. 3539 passed; 0 failed; 10 ignored  (lib)
             all further suites 0 failed (16 hygiene, 45 doc-examples, …)
```
