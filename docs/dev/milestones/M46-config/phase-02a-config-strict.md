# Phase 02a — config-strict: an unknown key is an error with a did-you-mean

**Milestone:** M46 — Configuration management
**Status:** todo
**Drafted:** 2026-12-05
**Depends on:** 01b (done)
**Estimated diff:** about +350 / −20 lines
**Tags:** language=rust, kind=feature, size=m

## Status history

## Goal

Today most config structs accept any key. A typo such as
`[limits] per_turn_tool_calls = 5`, or `[hosts.web] usr = "ops"`, loads
silently, and the setting the user meant never applies. Only three
structs set `#[serde(deny_unknown_fields)]`: `[sandbox]`,
`[mcp.servers.<name>]` and `[[notifications.route]]`.

After this phase:
- **Every struct that `config.toml` deserializes into refuses an
  unknown key.** The refusal is an `Error` diagnostic in the phase 01a
  report, so it refuses a start, a reload, and an `edit_file`, and shows
  on the doctor `config` row.
- **The error names the key path, the line and column, and a hint:**
  - the closest valid key (`did you mean \`user\`?`), when one is close;
  - otherwise the list of valid keys.
- **Tables keyed by user-chosen names stay maps:** `models`, `hosts`,
  `sandbox.profile` and `mcp.servers`. Their entries are strict.

Design: `docs/design/m46-config.md` § 3.1, first bullet. The design
names the `strsim` crate for the hint. This phase writes a small edit
distance by hand instead, because no dependency besides `toml_edit` and
`schemars` is approved (README decision 4).

## Required behaviour

1. **`#[serde(deny_unknown_fields)]` on every struct that `Config`
   deserializes through.** Start from `Config` (`src/config/types.rs`)
   and follow every field type, in `types.rs`, `models.rs`,
   `sandbox.rs`, `shells.rs` and `mcp.rs`, and in any type outside
   `src/config/` that a config field holds.
   - A `BTreeMap`/`HashMap` keyed by a user's name stays a map.
   - Serde does not support `deny_unknown_fields` together with
     `#[serde(flatten)]`; `src/config/` uses no `flatten` today. If you
     meet one, stop and say so in the Update Log; do not remove it.
   - A field kept only to read an old key (an alias) stays as it is.
2. **The unknown-key diagnostic.** It goes in a new child module,
   `src/config/unknown_key.rs`, which `src/config/mod.rs` declares.
   `check_config_text` (`src/config/load.rs`) calls it when
   `toml::from_str` fails with an unknown-field error. Any other
   deserialize error stays as today.
   - **Detect** it from the error message. serde formats it as:
     - ``unknown field `X`, expected `a` or `b` ``
     - ``unknown field `X`, expected one of `a`, `b`, `c` ``
     - ``unknown field `X`, there are no fields ``

     See the excerpt below.
   - **Path:** the `KeyPath` of the key whose span is the error's span.
     Walk `toml::de::DeTable::parse(text)` the way `locate` does in
     `src/config/diagnostic.rs`. The path ends in `X`. If no key
     matches, use the empty path, as today.
   - **Location:** the line and column of the span, as today.
   - **Message:** ``unknown key `X` ``.
   - **Hint:**
     - ``did you mean `Y`?``, where `Y` is the valid name at the
       smallest edit distance from `X`, when that distance is at most 2;
       on a tie, the first such name in the list.
     - Otherwise ``valid keys: `a`, `b`, `c` ``, all the expected names
       in serde's order.
     - When there are no fields, no hint.
   - **Edit distance:** a hand-written Levenshtein over chars,
     `fn edit_distance(a: &str, b: &str) -> usize`, in `unknown_key.rs`.
     No new dependency.
   - **A removed key is reported once.** Phase 01a's removed-key
     diagnostics (`[webhook] severity_threshold`, the retired `[sandbox]`
     keys, …) already name the key. When the unknown key's path equals a
     removed-key diagnostic's path, drop the unknown-key diagnostic and
     keep the removed-key one, so `RemovedKeysError` behaves as today.
3. **Only the first unknown key is reported.** serde stops at the first
   error, and that is acceptable in this phase. The user fixes it and
   re-checks. (The schema of phase 07a can find them all later.)
4. **The fixtures still load.**
   - `assets/etc/config.toml`, the seeded starter config, must load with
     no `Error`.
   - So must every config text in the existing tests that expects
     success.
   - If a test fixture holds a key that is really unknown (a typo or a
     stale key), fix the fixture and name it in the Update Log. Never
     loosen a struct to make a fixture pass.

### Reference: toml 1.2.3 and serde, measured 2026-12-05

```text
struct Host { ssh: String, user: Option<String> }   // deny_unknown_fields
"[hosts.web]\nssh = \"a\"\nusr = \"b\"\n"
  err.message() = "unknown field `usr`, expected `ssh` or `user`"
  err.span()    = Some(22..25)          // exactly the key token `usr`

struct Lim { total, per_turn, per_session }          // deny_unknown_fields
"[limits]\ntotal = 1\nper_tun = 2\n"
  message = "unknown field `per_tun`, expected one of `total`, `per_turn`, `per_session`"
  span    = Some(19..26)

"[limitz]\nx=1\n"            (unknown top-level table)
  message = "unknown field `limitz`, expected `hosts` or `limits`"
  span    = Some(1..7)        // the header's key token

"limits = { per_sesion = 3 }\n"   (inline table)
  message = "unknown field `per_sesion`, expected one of `total`, `per_turn`, `per_session`"
  span    = Some(11..21)
```

`err.message()` holds serde's text alone. `err.to_string()` adds toml's
"TOML parse error at line …" frame, so use `message()`.

## Tests (names; you write the bodies)

All of them go in `src/config/unknown_key.rs`'s own `#[cfg(test)]`
module. `src/config/tests.rs` is 10 lines under its 2000-line test cap.
Do not add to it.

- **`edit_distance_counts_edits`:**
  - `("usr", "user")` → 1
  - `("per_tun", "per_turn")` → 1
  - `("abc", "abc")` → 0
  - `("", "ab")` → 2
  - `("kitten", "sitting")` → 3
- **`unknown_key_names_its_path_line_and_closest_key`.**
  - `[hosts."web.01"]` with `ssh` and `usr`.
  - The single `Error` has the path `hosts."web.01".usr`, the line of
    `usr`, the message ``unknown key `usr` `` and the hint
    ``did you mean `user`?``.
- **`unknown_key_without_a_close_match_lists_the_valid_keys`.**
  - `[limits] zzzzzz = 1`.
  - The hint starts with `valid keys:` and names at least two of the
    `[limits]` fields.
- **`unknown_top_level_table_is_refused`.**
  - `[limitz]` beside a valid `[models.default]`.
  - Path `limitz`, hint ``did you mean `limits`?``, and `config` is
    `None`.
- **`unknown_key_in_an_inline_table_is_located`.** It has the inline
  form's line and column.
- **`removed_key_is_reported_once`.**
  - A `[webhook] severity_threshold = "warning"` file gives exactly one
    diagnostic whose path ends in `severity_threshold`.
  - `parse_config_text` still returns a `RemovedKeysError`.
- **`every_config_table_refuses_an_unknown_key`.** This is the strictness
  sweep, and it guards every struct.
  - Build a fixture text with one entry in each map:
    - `[models.default]`;
    - `[hosts.web]`;
    - `[sandbox.profile.p]`;
    - `[mcp.servers.s]`;
    - one `[[notifications.route]]`.
  - Add every section that `toml::to_string(&Config::default())` emits.
  - Check that the fixture is clean.
  - Then, for each table path in the fixture (walk it as a
    `toml::Table`, descending into tables and arrays of tables, but not
    into the maps' own key level), insert `zz_unknown_key = 1` into that
    table alone. Assert that `check_config_text` gives an `Error` whose
    path ends in `zz_unknown_key`.
  - The assertion message names the table that accepted it.
  - It must fail on today's tree. Note in the Update Log which tables
    failed before the attributes were added.

Existing tests: none is deleted or weakened. A test fixture with a truly
unknown key may be corrected (behaviour 4).

## Acceptance criteria

- The four gates pass:
  - `cargo fmt --all -- --check`
  - `cargo build`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo test`

  Paste their `test result:` lines into an `(evidence)` entry. Never
  paste per-test `… ok` lines.
- `cargo test --lib config::unknown_key` runs 7 tests, and all pass. It
  runs 0 today. Run it once.
- **Red evidence:** before adding the attributes, run
  `every_config_table_refuses_an_unknown_key` once, and paste its
  failure line naming the first table that accepted the key.
- `grep -c "deny_unknown_fields" src/config/types.rs` prints a number
  ≥ 10. It prints 1 today. Run it once.
- `grep -n "strsim" Cargo.toml` prints nothing. Run it once.
- `git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt Cargo.toml`
  prints nothing. Run it once.
- **Closed file list:**
  - `src/config/unknown_key.rs` (new) and `src/config/mod.rs`;
  - `src/config/load.rs`, `types.rs`, `models.rs`, `sandbox.rs`,
    `shells.rs` and `mcp.rs`;
  - test fixtures that hold a truly unknown key (name each one);
  - this doc.

  If the compiler or a test names another file, edit it and say why in
  the Update Log.
- **Budget:** 1200 turns (`max_turns`); use them efficiently.
  - **First edit by turn 5:** create `src/config/unknown_key.rs` with
    `edit_distance` and its test, then declare it in `mod.rs`.
  - **Edit order:**
    1. `unknown_key.rs`: the distance, then parsing the message, then
       finding the path;
    2. the call from `check_config_text`;
    3. the sweep test, run red once;
    4. the attributes, one file at a time, with `cargo build` after each;
    5. the fixtures.
  - Then an edit at least every 8 turns.
  - Never use `sed -i`; use the edit tools.
  - The post-write lint hook strips imports that only tests use. Gate
    test-only imports with `#[cfg(test)]`.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Required behaviour 1–4 and the tests, in the edit
   order above. Done when `cargo build` passes and
   `cargo test --lib config::unknown_key` runs 7 tests, all passing.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Done when the `(evidence)` entry is
   written.

## Authorizations

- Adding `#[serde(deny_unknown_fields)]` to every config struct. This
  breaks any config that holds an unknown key; the PE decided backward
  compatibility is not a goal (README decision 3).
- Correcting test fixtures that hold a truly unknown key.
- The new module `src/config/unknown_key.rs`.

## Out of scope

- Removing `[execution]` and `[daemon] tmux_session` (phase 02b).
- Reporting more than the first unknown key.
- Enums, units and nested shapes (phases 03–04).
- Agent configs, runbooks and prompt files (phase 05).
- Any new dependency, including `strsim`.

## Update Log

<!-- entries appended below this line -->
