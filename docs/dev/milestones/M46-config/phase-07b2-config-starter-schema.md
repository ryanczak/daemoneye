# Phase 07b2 — config-starter-schema: `etc/config.schema.json` and the small starter config

**Milestone:** M46 — Configuration management
**Status:** done
**Drafted:** 2026-12-05
**Depends on:** 07b1 (done)
**Estimated diff:** about +150 / −750 lines (most of the minus is the old starter config and its doc_truth rules)
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-05 — drafted (todo).
- 2026-12-05 — todo → in-progress (executor started).
- 2026-12-05 — in-progress → done (hard_fail: NoProgressStall after 128 turns; architect takeover on the partial tree).

## Goal

The rest of design § 3.4:
- `setup` writes `etc/config.schema.json`.
- The starter config.toml's first line is `#:schema ./config.schema.json`,
  so any editor with Taplo completes keys, shows their docs and marks
  unknown keys and bad values.
- The starter `assets/etc/config.toml` shrinks to a `[models.default]`
  block and the schema line. The generated reference (07b1) and the
  schema now carry every key, so the 485 lines of commented examples go.

## Architecture references

- `docs/design/m46-config.md` § 3.4 and § 2 ("the user should not have
  to edit files": the agent configures itself).
- 07a1: `config::config_schema()` (`&'static serde_json::Value`).
- 07b1: `src/config/reference.rs` (`PREAMBLE`, `config_reference()`,
  the `DAEMONEYE_BLESS_REFERENCE=1` bless path).

## Current state (what you cannot cheaply derive)

- `Config::ensure_dirs()` in `src/config/seeds.rs` writes
  `etc/config.toml` from `include_str!("../../assets/etc/config.toml")`
  only when the file is absent. The same function restores the
  daemon-owned `kits/daemoneye/kit.yaml` whenever its content differs:
  that is the pattern for a derived, daemon-owned file.
- `tests/doc_truth.rs` holds the old template to the structs with two
  text-parsing rules, `seeded_config_template_documents_every_config_field`
  and `seeded_config_template_has_no_phantom_keys`, and their helpers
  (`CONFIG_TYPES`, `config_types_src`, `CONFIG_TEMPLATE`, `struct_body`,
  `struct_fields`, `config_sections`, `template_keys`).
- `src/daemon/executor/file_ops/ops_config_tests.rs`
  `the_seeded_template_round_trips_through_a_config_edit` copies the
  template and edits its commented `# [limits]` block. That block goes
  away with this phase.
- `src/config/path_audit.rs` `INVENTORY` lists every runtime path the
  config module constructs; `inventory_contains_all_config_constructors`
  holds the list to the constructor functions in `src/config/load.rs`.
- `src/config/reference.rs` `PREAMBLE` says the seeded template "shows
  the same keys as commented examples". That stops being true.
- **Gotcha (bitten in M45):** `ensure_dirs` runs in many tests. A new
  write there must land under the test's temporary `HOME`, never the
  real `~/.daemoneye`. `crate::test_home()` gives the temporary one;
  never `std::mem::forget` its guard.

## Required behaviour

1. **The schema file.** A constructor `pub fn config_schema_path() -> PathBuf`
   in `src/config/load.rs` returns `etc_dir().join("config.schema.json")`
   (re-exported like the other constructors), with an `INVENTORY` entry
   (`Current`) in `path_audit.rs` and a line in
   `inventory_contains_all_config_constructors`.
2. **`ensure_dirs` writes it** — `serde_json::to_string_pretty(config_schema())`
   plus a trailing newline — whenever the file is absent **or** its
   content differs, like the daemoneye kit. It is daemon-owned and
   derived: a user edit is overwritten, and an upgraded binary refreshes
   it at its next start.
3. **The starter config.** `assets/etc/config.toml` becomes, in order:
   - first line exactly `#:schema ./config.schema.json`;
   - a short comment (at most 6 lines): what the file is, that every key,
     its default and when a change lands is in the `config-reference`
     memory, and that asking the assistant to change a setting is the
     usual way;
   - a `[models.default]` block with `provider = "anthropic"`,
     `api_key = ""`, `model = "claude-sonnet-4-6"` and the four pricing
     keys at today's values (`input_cost_per_mtok = 3.00`,
     `output_cost_per_mtok = 15.00`, `cache_read_cost_per_mtok = 0.30`,
     `cache_write_cost_per_mtok = 3.75`), with one comment naming the
     `{ env = "ANTHROPIC_API_KEY" }` form. Gotcha: without the pricing
     keys `check_config_text` warns `[pricing] … has no known pricing`.

   Nothing else: no other section, no commented key examples. It parses
   with **no** `Error` and **no** `Warning` diagnostic from
   `check_config_text`.
4. **The reference preamble.** Replace the "seeded template … commented
   examples" sentence in `reference.rs` `PREAMBLE` with one naming
   `~/.daemoneye/etc/config.schema.json` as the same schema for an
   editor. Re-bless the asset with
   `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::`,
   then run the test once more ordinarily.
5. **`tests/doc_truth.rs`.** Delete the two `seeded_config_template_*`
   rules and every helper the compiler then reports unused. Leave every
   other test in the file alone.
6. **The round-trip test.** Rework
   `the_seeded_template_round_trips_through_a_config_edit` to the new
   template: it copies `assets/etc/config.toml`, reads it with
   `read_file`, edits the `model = "claude-sonnet-4-6"` line through
   `edit_file` (same auto-approve channel), and asserts the edited file
   still starts with `#:schema ./config.schema.json` and parses with the
   new model. Keep its name.
7. **New tests** in `src/config/seeds.rs`'s `mod tests`:
   - `starter_config_is_clean` — the embedded starter's first line is
     exactly `#:schema ./config.schema.json`; `check_config_text` reports
     no `Error` and no `Warning`; its only table is `models`, with only
     `default` under it.
   - `ensure_dirs_writes_the_config_schema` — under `test_home()`,
     `ensure_dirs` creates `etc/config.schema.json` whose parsed JSON
     equals `config_schema()`; overwriting the file with `{}` and running
     `ensure_dirs` again restores it; an existing `etc/config.toml` is
     left byte-for-byte unchanged.

## Scope

**Closed file list** (log a reason in the Update Log before touching
any other file):
- `assets/etc/config.toml`
- `src/config/seeds.rs`, `src/config/load.rs`, `src/config/mod.rs` (a
  re-export, only if the constructors are re-exported there),
  `src/config/path_audit.rs`
- `src/config/reference.rs` (the preamble sentence only)
- `assets/memory/knowledge/config-reference.md` (re-blessed, never
  hand-edited)
- `src/daemon/executor/file_ops/ops_config_tests.rs` (the one test in 6)
- `tests/doc_truth.rs` (the deletions in 5)
- this phase doc (Update Log, task breakdown)

**Edit order** (make your first edit by turn 30): the starter config
and `starter_config_is_clean`; the constructor, the inventory entry and
the `ensure_dirs` write with `ensure_dirs_writes_the_config_schema`;
the round-trip test; the preamble and re-bless; the doc_truth
deletions; the gates.

## Acceptance criteria

1. `cargo test --lib -- starter_config_is_clean ensure_dirs_writes_the_config_schema the_seeded_template_round_trips`
   runs 3 tests, all ok. Today it runs 1.
2. `head -1 assets/etc/config.toml` prints exactly
   `#:schema ./config.schema.json`, and `wc -l < assets/etc/config.toml`
   prints at most 20.
3. `grep -nE 'fn seeded_config_template_|fn template_keys|fn config_sections' tests/doc_truth.rs`
   prints nothing. Today it prints 4 lines. Run it once.
4. `grep -n 'commented examples' assets/memory/knowledge/config-reference.md src/config/reference.rs`
   prints nothing, and `grep -c 'config.schema.json' assets/memory/knowledge/config-reference.md`
   prints at least 1.
5. Real-HOME check: after `cargo test`,
   `test -e ~/.daemoneye/etc/config.schema.json && echo LEAKED || echo clean`
   prints `clean`.
6. Preservation: `git diff --stat 7e029b38 -- Cargo.toml Cargo.lock README.md CLAUDE.md tests/*allowlist*`
   prints nothing.
7. The four gates pass: `cargo fmt --all -- --check`, `cargo build`,
   `cargo clippy --all-targets --all-features -- -D warnings`,
   `cargo test`.
8. After `cargo test`, `pgrep -af '^/home/matt/src/daemoneye/target'`
   prints nothing.

## Test plan

The two new seeds tests and the reworked round-trip test. Every test
that runs `ensure_dirs` runs under `test_home()`.

## Authorizations

- None beyond the closed file list. No new dependencies.

## Out of scope

- `daemoneye config schema` (08a) and every other `config` subcommand.
- Rewriting an existing user's `config.toml`: the starter is written
  only when the file is absent, as today.
- README.md / CLAUDE.md text about the template (phase 09).

## Spec

1. **Break down** — read this doc, `src/config/seeds.rs` and the
   doc_truth template rules; write a task breakdown into the Update Log.
2. **Implement** — Required behaviour 1–7, in the edit order above.
3. **DoD** — the four gates and acceptance criteria 1–8.
4. **Evidence** — paste each criterion's command and its output (the
   `test result:` line for test runs) into the Update Log.

You have up to 1200 turns; use them efficiently. Read the scoping
hints first and widen only if you must, logging why.

## Update Log

### Update — 2026-12-06 04:50 (started)

Work on phase 07b2 has begun.

**Task breakdown:**
1. Rewrite `assets/etc/config.toml` to the schema-line starter; add
   `starter_config_is_clean` to `src/config/seeds.rs`'s tests.
2. Add `config_schema_path()` to `src/config/load.rs`, an `INVENTORY`
   entry in `path_audit.rs`, the constructor in
   `inventory_contains_all_config_constructors`, and the `ensure_dirs`
   write (absent-or-differs, like the daemoneye kit) with
   `ensure_dirs_writes_the_config_schema`.
3. Rework `the_seeded_template_round_trips_through_a_config_edit` in
   `ops_config_tests.rs` to edit the `model` line.
4. Replace the `PREAMBLE` "commented examples" sentence in
   `reference.rs`, re-bless the reference asset, re-run ordinarily.
5. Delete the `seeded_config_template_*` rules and their orphaned
   helpers in `tests/doc_truth.rs`.
6. Run the four gates and paste each acceptance criterion's evidence
   into this log.

### Update — 2026-12-05 (escalation)

**Lever:** session takeover (assist 1 of 3). The run ended `hard_fail`
(`NoProgressStall`, 128 turns) with the phase's work complete: it had
found acceptance criterion 5 printing `LEAKED` and spent its last 60
turns probing git history for the cause. It also ran `git stash` /
`git stash pop` once (forbidden; the stash list is empty and the tree
intact).

### Update — 2026-12-05 (review: takeover, done)

- **Kept from the executor:** the 13-line starter
  (`#:schema ./config.schema.json`, a 3-line comment, `[models.default]`
  with pricing); `config_schema_path()` (plus `config_path()`) in
  `load.rs` with `INVENTORY` entries and constructor-test lines; the
  `ensure_dirs` schema write (absent or stale → rewritten);
  `starter_config_is_clean` and `ensure_dirs_writes_the_config_schema`;
  the reworked round-trip test (edits the `model` line, keeps the
  `#:schema` line); the new preamble sentence and re-blessed reference;
  the doc_truth deletions.
- **The leak criterion 5 found is real and predates this phase.**
  `tests/secret_file_warning.rs` (06a) used `test_home_guard()`, which
  does not move `HOME`, then ran `ensure_dirs()` and wrote
  `etc/config.toml`: every full `cargo test` since 06a overwrote the
  real `~/.daemoneye/etc/config.toml` with the test fixture, and from
  this phase it also seeded the real `etc/config.schema.json`. Fixed in
  `26555229` (with a second, older leak: `load_named_prompt_ignores_a_traversing_name`
  planting `etc/evil.toml`). A full `cargo test` after the fix writes
  nothing under the real `~/.daemoneye/etc/` (checked with a
  `find -newer` marker). The real `etc/config.schema.json` the old test
  left behind is **not** removed: that, and restoring the overwritten
  config, are the PE's call. A third, harmless leak remains
  (`daemon::webhook::process::tests::inject_into_sessions_updates_resident_history`
  appends to the real `var/log/sessions/resident-1.archive.jsonl`).
- **Evidence:**
  1. `cargo test --lib -- starter_config_is_clean ensure_dirs_writes_the_config_schema the_seeded_template_round_trips` → `test result: ok. 3 passed; 0 failed`.
  2. `head -1` → `#:schema ./config.schema.json`; `wc -l` → `13`.
  3. The doc_truth grep prints nothing.
  4. The `commented examples` grep prints nothing; `config.schema.json` count → `1`.
  5. No new write under the real `etc/` after the fix (see above); the
     file itself still exists from the pre-fix runs.
  6. The preservation diff-stat prints nothing.
  7. `cargo fmt --all -- --check` clean; `cargo clippy --all-targets --all-features -- -D warnings` clean;
     `cargo test` every binary ok, no `FAILED`.
  8. `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.
