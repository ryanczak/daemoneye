# Phase 08a2 — config-show: `daemoneye config show` and explain's dependencies

**Milestone:** M46 — Configuration management
**Status:** done
**Drafted:** 2026-12-06
**Depends on:** 08a1 (done)
**Estimated diff:** about +600 / −10 lines
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-06 — drafted (todo).
- 2026-12-06 — todo → in-progress (executor started).
- 2026-12-06 — in-progress → done (hard_fail: NoProgressStall after 71 turns with no edit; architect takeover).

## Goal

The rest of 08a, from design § 3.5:
- **`daemoneye config show [KEY] [--defaults]`** prints the effective
  values, each marked `file` or `default`, with secrets masked.
- **`config explain KEY`** gains two lines:
  - **depends on** — the keys this key depends on;
  - **depended on by** — the keys that depend on it.

  Both are read from a new `x-depends-on` schema mark, so they cannot
  drift from the code. The AI tools of 08c reuse both functions.

## Architecture references

- `docs/design/m46-config.md` § 3.5 and § 3.3 (secrets are never
  printed).
- 08a1:
  - `src/config/explain.rs`: `explain()`, `KeyDoc` and the key parser
    (dotted, quoted names, `[n]` indexes);
  - `src/cli/commands/config_cmd.rs`: `ConfigCommands`, `run_config`
    and the exit-status mechanism;
  - `tests/config_cli.rs`: the `TestHome` harness that runs the binary
    under a temporary `HOME`.
- 07a2: `src/config/schema.rs`, specifically `secret_paths()` and its
  `walk_secrets`. That walk is the pattern for gathering a schema
  extension with the dotted path of its owner.

## Current state (what you cannot cheaply derive)

- **`Config` derives `Serialize`.** `Secret`'s `Serialize`
  (`src/config/secret.rs`) writes a literal as `"<secret:DIGEST>"` and
  writes the `{ env = … }` and `{ file = … }` forms as tables.
  - `show` must print neither the digest nor the value of a literal.
    Print the env and file forms; they name a source, not a value.
  - `schema::secret_paths()` lists the dotted secret paths, with `*`
    for a map key.
- An `Option` field that is `None` does not serialize, so an unset
  optional key has no line in `show`. That is the intended behaviour.
- `Config::check_file()` returns the effective `Config` with
  `check_config_text`'s corrections applied: for example, the
  compaction pair reset when `target_pct < compact_at_pct`. `show`
  prints that corrected config.
- **Schemars 1:** `#[schemars(extend("x-depends-on" = [ … ]))]` adds an
  extension. The value is `json!` syntax, so an array of strings works.
  07a2 used `extend("x-reload" = "live")` the same way.
- **Gotcha (M46 06a):** every test that runs the binary sets the
  child's `HOME` to a tempdir. `TestHome` already does this; reuse it.
  Never write under the real `~/.daemoneye`.

## Required behaviour

1. **`config show [KEY] [--defaults]`.** The logic goes in a new
   `src/config/show.rs` as a pure function over the effective `Config`
   and the file's text. The CLI arm in `config_cmd.rs` only prints its
   lines and sets the exit status.
   - **Leaves:**
     - Serialize the effective config to a `toml::Value` and walk it to
       its leaves.
     - A scalar, an array of scalars, and an empty array are leaves.
     - An array of tables steps into each element as `name[i]`.
     - Render each leaf as one line, `path = value  # file` or
       `path = value  # default`.
     - The path is written in the form `Diagnostic` uses: dotted, with
       a name containing a dot quoted (`hosts."web.01".ssh`), and
       `[i]` for an array element.
     - The value is the TOML inline rendering.
   - **The mark:** `file` when the leaf's path exists in the parsed
     config file text, otherwise `default`. Compare paths only, never
     values. The file's `"60s"` may serialize as another spelling of
     the same duration, and it is still `file`.
   - **Secrets:** a leaf whose path matches `secret_paths()` (`*`
     matches any name) and whose value is a string prints `"<secret>"`.
     Never print the digest or the value. An env or file form prints
     as its table, for example `{ env = "OPENAI_API_KEY" }`.
   - **Selection:**
     - Without `KEY` and without `--defaults`: only the `file` leaves.
     - With `--defaults`: every leaf, each marked.
     - With `KEY`: every leaf at or under `KEY`, defaults included. A
       leaf is under `KEY` when its rendered path equals `KEY` or
       continues it with `.` or `[`.
     - `KEY` is checked with `explain()` first. An unknown key prints
       explain's error and exits 1.
     - A known key with no effective value, such as an unset `Option`,
       prints `<KEY>: not set` and exits 0.
   - **A config with an `Error`:** print each `Error` diagnostic and
     `run \`daemoneye config check\` for the full report`, then exit 1.
     `show` never prints a config it would refuse.
2. **`x-depends-on`.** Mark these fields, and only these, in this
   phase. Each target is a dotted path; `<name>` stands for any map
   key.
   - `webhook.secret` → `webhook.bind_addr`, `webhook.enabled`. A
     non-loopback bind needs a secret.
   - `sandbox.script_profile` → `sandbox.profile.<name>`,
     `sandbox.enabled`.
   - `sandbox.profile` → `sandbox.enabled`.
   - `compaction.target_pct` → `compaction.compact_at_pct`. The target
     must not be below the trigger.
   - `notifications.route` → `notifications.default_routes`. Routes add
     to the default routes.
   - Add each with a one-clause reason in the field's doc comment if it
     does not already say so. The generated reference may then change:
     re-bless with `DAEMONEYE_BLESS_REFERENCE=1` and never hand-edit
     it.
3. **The dependency edges.**
   - Add `schema::dependency_edges() -> Vec<(String, String)>`: every
     `(owner, target)` pair from the whole schema.
     - The owner is the marked field's dotted path, with `<name>` for a
       map key, gathered like `walk_secrets`.
     - The list is sorted and deduplicated.
   - `KeyDoc` gains `depends_on` and `depended_on_by`, both
     `Vec<String>`.
     - `explain()` fills `depends_on` from the edges whose owner
       matches the key, and `depended_on_by` from the edges whose
       target matches it.
     - Match segment by segment: `<name>` matches any one segment, and
       `[n]` indexes and quoting are ignored.
     - So `explain("webhook.bind_addr")` is depended on by
       `webhook.secret`, and `explain("sandbox.profile.foo")` is
       depended on by `sandbox.script_profile`.
   - `KeyDoc`'s `Display` prints `depends on:` and `depended on by:`
     lines only when they are non-empty.

## Scope

**Closed file list** (log a reason in the Update Log before touching
any other file):
- `src/config/show.rs` (new), `src/config/mod.rs`
- `src/config/explain.rs`, `src/config/schema.rs`
- the struct files holding the five marked fields:
  `src/config/types.rs` and `src/config/sandbox.rs` (the marks and
  their doc comments only)
- `assets/memory/knowledge/config-reference.md` (re-blessed only)
- `src/cli/commands/config_cmd.rs`
- `tests/config_cli.rs`
- this phase doc (Update Log, task breakdown)

**Edit order** (make your first edit by turn 30):
1. The marks and `dependency_edges` with their tests.
2. `KeyDoc`'s two fields and their `Display`.
3. `show.rs` and its unit tests.
4. The CLI arm.
5. The `tests/config_cli.rs` cases.
6. The re-bless.
7. The gates.

## Acceptance criteria

1. `cargo test --lib -- config::show:: config::explain:: config::schema::`
   passes, with at least 8 new tests across `show` and the dependency
   edges. Today `config::show::` matches nothing.
2. `cargo test --test config_cli` passes and covers each of the
   following, with the binary under a temporary `HOME` and a
   `config.toml` setting `webhook.port = 9500` and a literal
   `api_key = "sk-test-literal-XYZ"` on `[models.default]`:
   - `config show` prints a `webhook.port = 9500` line marked `file`,
     and no line marked `default`;
   - `config show --defaults` also prints `webhook.dedup_window` marked
     `default`;
   - no output of `config show` or `config show --defaults` contains
     `sk-test-literal-XYZ` or `<secret:`;
   - `config show models.default.api_key` prints `"<secret>"`;
   - `config show no.such.key` exits 1;
   - `config explain webhook.bind_addr` prints `depended on by:` naming
     `webhook.secret`.
3. A unit test holds every edge to the schema: each owner and each
   target, with `<name>` replaced by a concrete name, is accepted by
   `explain()`.
4. **Real-HOME check:**
   `touch /tmp/de-08a2-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents -newer /tmp/de-08a2-marker`
   prints nothing.
5. **Preservation:**
   `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/*allowlist* README.md CLAUDE.md src/main.rs`
   prints nothing at the end of the phase. `src/main.rs` needs no
   change, because `show` is a new `ConfigCommands` variant.
6. The four gates pass: `cargo fmt --all -- --check`, `cargo build`,
   `cargo clippy --all-targets --all-features -- -D warnings` and
   `cargo test`.
7. After `cargo test`, `pgrep -af '^/home/matt/src/daemoneye/target'`
   prints nothing.

## Test plan

- **`show.rs` unit tests**, built from `check_config_text` on inline
  text:
  - file vs default marks, including a duration written in another
    spelling, which is still `file`;
  - the literal secret masked, the env form printed;
  - an array of tables indexed;
  - `KEY` selection on a section, a leaf and an array element;
  - the unset `Option` case;
  - a name with a dot quoted in the path.
- **Dependency tests:**
  - `dependency_edges` lists the five owners;
  - the both-direction explain cases above;
  - the schema-consistency test in acceptance criterion 3.
- **`tests/config_cli.rs`** as acceptance criterion 2.

## Authorizations

- None beyond the closed file list. No new dependencies: `toml` and
  `serde_json` are already in the tree.

## Out of scope

- `config get/set/unset` and the edit core (08b).
- Dependency marks beyond the five above. More can be added when
  08c's tools need them.
- README and CLAUDE.md text (phase 09).

## Spec

1. **Break down** — read this doc, `src/config/explain.rs`,
   `src/config/schema.rs` (`secret_paths`) and
   `src/cli/commands/config_cmd.rs`; write a task breakdown into the
   Update Log.
2. **Implement** — Required behaviour 1–3, in the edit order above.
3. **DoD** — the four gates and acceptance criteria 1–7.
4. **Evidence** — paste each criterion's command and its output (the
   `test result:` line for test runs) into the Update Log.

You have up to 1200 turns; use them efficiently. Read the scoping
hints first and widen only if you must, logging why.

## Update Log

### Update — 2026-12-06 (escalation)

**Lever:** session takeover (assist 1 of 3). The run ended `hard_fail`
(`NoProgressStall`, 60 consecutive read-only turns, 71 in all) with no
source edit: only the status flips. The architect implemented the
phase directly.

### Update — 2026-12-06 (review: takeover, done)

- **`x-depends-on`** on the five fields named in Required behaviour 2,
  each with a reason clause in its doc comment. The reference was
  re-blessed: three description cells changed.
- **`schema::dependency_edges()`** walks the schema like
  `walk_secrets`, reading the mark on the property node before
  following its `$ref`. It uses `<name>` for a map key and adds no
  segment for array items.
- **`KeyDoc`** gains `depends_on` and `depended_on_by`.
  - `explain()` fills them by matching the key's segments against each
    edge, with `<name>` as a wildcard.
  - `Display` prints a `depends on:` and a `depended on by:` line, only
    when each is non-empty.
- **`src/config/show.rs`:**
  - `show_lines(cfg, file_text, key, defaults)` returns `ShowLine`s.
  - Leaves are walked over the serialized effective config.
  - A path counts as `file` when the file has it; only paths are
    compared, never values.
  - A secret path stops the walk. A string there prints `"<secret>"`;
    a table prints inline.
  - `KEY` is checked with `explain()`, then selects by segment; an
    index-less array step selects every element.
  - `explain.rs` gains `key_segments`, which parses `KEY` the way
    `explain` does.
- **`config show [KEY] [--defaults]`** in `config_cmd.rs`:
  - a config with an `Error` prints the errors and the
    `config check` hint, then exits 1;
  - a known key with no value prints `<KEY>: not set`.
- **Checked against the PE's real config (a copy, in a temp `HOME`):**
  64 lines. `models.default.api_key` and `webhook.secret` print
  `"<secret>"`, and neither literal value appears anywhere in the
  output.
- **Evidence:**
  1. `cargo test --lib -- config::show:: config::explain:: config::schema:: config_cmd::`
     gave `test result: ok. 38 passed; 0 failed`, including 7 `show`
     tests and 3 dependency tests.
  2. `cargo test --test config_cli` gave `test result: ok. 11 passed; 0 failed`.
  3. `every_dependency_edge_names_keys_explain_accepts` passes.
  4. The real-HOME `find -newer` marker check after `cargo test`
     printed nothing.
  5. The preservation diff-stat (Cargo, allowlists, README.md,
     CLAUDE.md, `src/main.rs`) is empty.
  6. Gates:
     - `cargo fmt --all -- --check` is clean;
     - clippy with `-D warnings` is clean;
     - `cargo test` exits 0, with 16 `test result: ok` and no `FAILED`.
  7. `pgrep -af '^/home/matt/src/daemoneye/target'` printed nothing.
