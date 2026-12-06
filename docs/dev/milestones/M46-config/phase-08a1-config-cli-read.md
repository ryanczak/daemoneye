# Phase 08a1 — config-cli-read: `daemoneye config check`, `schema` and `explain`

**Milestone:** M46 — Configuration management
**Status:** todo
**Drafted:** 2026-12-06
**Depends on:** 07b2 (done)
**Estimated diff:** about +550 / −10 lines
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-06 — drafted (todo).

## Goal

The first read-side commands of design § 3.5:
- `daemoneye config check [--file F]` prints the whole report of § 3.2,
  with the workspace check, and exits 1 on any `Error`.
- `daemoneye config schema` prints the JSON Schema.
- `daemoneye config explain KEY` prints one key's documentation, type,
  default and reload class, read from the schema.

These come before the edit core (08b) and the AI tools (08c), which
reuse the same lookup. `config show` and explain's dependency lines are
phase 08a2.

## Architecture references

- `docs/design/m46-config.md` § 3.2 (the report), § 3.4 (the schema)
  and § 3.5 (the `config` command).
- 07a1/07a2: `src/config/schema.rs`: `config_schema()`,
  `reload_class()`, `secret_paths()`, `deref_schema`, `walk_reload`
  (how the walk steps through `properties`, `additionalProperties`,
  `$ref` and the `anyOf`/`oneOf`/`allOf` branches).
- 07b1: `src/config/reference.rs` (`type_cell`, `default_cell`: the
  type and default words the generated reference prints).
- 05b: `crate::daemon::workspace_check::check_workspace(&Config)`.
  `src/cli/doctor_config.rs` `add_workspace` shows the call.

## Current state (what you cannot cheaply derive)

- **`src/main.rs` is at 789 of the 800-line production cap**
  (`tests/hygiene.rs`) and is not allowlisted. Put the
  `ConfigCommands` enum, its doc comments and all dispatch logic in the
  new CLI module. `main.rs` gains only the `Config { #[command(subcommand)] cmd }`
  variant and one dispatch arm, about 6 lines. `Commands::Mcp` /
  `McpCommands` is the analogue. Clap's derive accepts a
  `#[derive(Subcommand)]` enum defined in another module.
- `main()` runs `Config::ensure_dirs()` before parsing the command line,
  so every `daemoneye` invocation seeds `HOME/.daemoneye`, including
  `etc/config.schema.json`.
- `Config::check_file()` (`src/config/load.rs`) checks
  `etc/config.toml`. It treats a missing file as `Config::default()`
  and adds `secret_file_warnings` (private) to `check_config_text`.
- `daemoneye doctor` sets its exit status through
  `cli::doctor::exit_code`, at the end of `run_doctor`. Use the same
  mechanism for `config check` and `config explain`.
- The hand-written did-you-mean logic is in `src/config/unknown_key.rs`
  (`edit_distance`, private `closest_match`).
- **Gotcha (bitten in M46 06a):** an integration test that runs the
  `daemoneye` binary must set the child's `HOME` to a tempdir
  (`Command::env("HOME", …)`). `test_home_guard()` does **not** move
  `HOME`, and the binary seeds `~/.daemoneye` on every run.

## Required behaviour

1. **`ConfigCommands`.** A `daemoneye config` group with three
   subcommands: `check [--file F]`, `schema` and `explain KEY`. The
   enum and its `run_config` entry point go in a new
   `src/cli/commands/config_cmd.rs`, re-exported from
   `src/cli/commands/mod.rs` as `mcp.rs` is.
2. **`config check`.**
   - Add `Config::check_path(&Path) -> ConfigCheck` to `load.rs`:
     today's `check_file` body, generalised over the path, including
     the secret-file warnings. `check_file` delegates to it with
     `etc/config.toml` and behaves exactly as before.
   - Without `--file`, check `etc/config.toml` through `check_file`.
   - With `--file F`, a missing `F` prints `no such file: F` and exits
     1. It is never treated as the default config.
   - When the check yields a `Config`, append
     `check_workspace(&cfg)`'s diagnostics.
   - Output:
     - one line per diagnostic, its `Display`;
     - then one summary line: `<path>: ok` when there are none,
       otherwise `<path>: N error(s), M warning(s)`.
   - Exit status: 1 when any diagnostic is an `Error`, else 0.
     Warnings exit 0.
   - Put the output text and the exit decision in a pure function
     (diagnostics in; text and an error flag out) so a unit test
     covers it.
3. **`config schema`.**
   - Print `serde_json::to_string_pretty(config_schema())` and a
     newline: byte-identical to the `etc/config.schema.json`
     `ensure_dirs` writes.
4. **`config explain KEY`.** The lookup goes in a new
   `src/config/explain.rs`, exported from `config`:
   `explain(key: &str) -> Result<KeyDoc, String>`. `KeyDoc` has a
   `Display` that the CLI prints. The tools of 08c reuse the same
   function.
   - **Key syntax:**
     - A dotted path. A map entry's segment is any name:
       `models.default.api_key`, `hosts.web01.ssh`.
     - A name containing a dot is quoted: `hosts."web.01".ssh`. This
       is the TOML-style form a `Diagnostic` renders.
     - An array element may carry an index or omit it:
       `notifications.route[2].sink` and `notifications.route.sink`
       both reach the route's `sink`.
   - **The walk:**
     - Follow `properties`, then `additionalProperties` for a map
       entry, then `items` for an array.
     - Dereference `$ref`.
     - Enter the `anyOf`/`oneOf`/`allOf` branches with the step not
       yet taken, as `walk_reload` does.
   - **`KeyDoc` carries:**
     - the key as given;
     - its type and default, in the same words as the generated
       reference. Make `reference.rs`'s `type_cell` and `default_cell`
       `pub(crate)` and call them; do not write a second renderer;
     - its reload class, from `schema::reload_class` with indexes
       stripped: `live` (applies on `daemoneye reload`) or `restart`
       (applies at the next daemon start);
     - whether it is a secret (`x-secret`);
     - its description. Read the property node's own `description`
       first and fall back to the dereferenced definition's. The
       property node is what `reference.rs` calls the row's `owner`.
   - **A section or table** (`webhook`, `models.default`) explains
     itself too: its description, its reload class and the list of
     its keys.
   - **Errors, each exiting 1 with a one-line message:**
     - **An unknown key** names the key and, when one sibling is close
       (reuse `unknown_key.rs`'s did-you-mean: make `closest_match`
       `pub(crate)`), suggests it.
       - `webhook.prot` → names `port`.
       - `webhook.port.extra`, a step past a leaf, is unknown.
       - An empty key is refused.
   - Never print a secret's value. `explain` reads only the schema,
     never the config.

## Scope

**Closed file list** (log a reason in the Update Log before touching
any other file):
- `src/main.rs` (the variant and the arm only)
- `src/cli/commands/config_cmd.rs` (new), `src/cli/commands/mod.rs`
- `src/config/explain.rs` (new), `src/config/mod.rs`,
  `src/config/load.rs` (`check_path`), `src/config/reference.rs`
  (visibility only), `src/config/unknown_key.rs` (visibility only)
- `tests/config_cli.rs` (new)
- this phase doc (Update Log, task breakdown)

**Edit order** (make your first edit by turn 30):
1. `explain.rs` and its unit tests.
2. `check_path`.
3. `config_cmd.rs` with the check renderer and its unit tests.
4. The `main.rs` variant and arm.
5. `tests/config_cli.rs`.
6. The gates.

## Acceptance criteria

1. `cargo test --lib -- config::explain:: config_cmd::` runs at least
   8 tests, all ok. Today it runs 0.
2. `cargo test --test config_cli` passes. It runs the built binary
   with `HOME` set to a tempdir and covers each of the following:
   - `config schema` prints JSON equal to the seeded
     `etc/config.schema.json`;
   - `config check --file` on a valid file exits 0;
   - on a file with an unknown key it exits 1 and names the key;
   - on a missing file it exits 1;
   - `config explain webhook.port` exits 0 and prints the reload class;
   - `config explain no.such.key` exits 1.
3. `wc -l < src/main.rs` prints at most 800, and `cargo test --test hygiene`
   passes.
4. **Real-HOME check:** `touch /tmp/de-08a1-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents -newer /tmp/de-08a1-marker`
   prints nothing.
5. **Preservation:** `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/*allowlist* README.md CLAUDE.md`
   prints nothing at the end of the phase.
6. The four gates pass: `cargo fmt --all -- --check`, `cargo build`,
   `cargo clippy --all-targets --all-features -- -D warnings` and
   `cargo test`.
7. After `cargo test`, `pgrep -af '^/home/matt/src/daemoneye/target'`
   prints nothing.

## Test plan

- **`src/config/explain.rs` unit tests**, one each for:
  - a plain key;
  - a map step;
  - a quoted map key;
  - an array step, with and without an index (the same result);
  - a section listing its keys;
  - a secret key marked secret;
  - one `live` and one `restart` key;
  - the unknown-key cases above with the did-you-mean.
- **`config_cmd.rs` unit tests** for the check renderer:
  - errors → flag set, summary counts;
  - warnings only → flag clear;
  - none → `ok`.
- **`tests/config_cli.rs`** as acceptance criterion 2. The schema test
  needs no special setup: the binary's own `ensure_dirs` seeds the
  file in the temporary `HOME`.

## Authorizations

- None beyond the closed file list. No new dependencies: clap,
  serde_json and tempfile are already in the tree.

## Out of scope

- `config show [KEY] [--defaults]` and explain's "depends on / depended
  on by" lines (08a2).
- `config get/set/unset` and the edit core (08b).
- README / CLAUDE.md text for the `config` commands (phase 09).
- Changing `check_config_text` or any diagnostic's wording.

## Spec

1. **Break down** — read this doc, `src/config/schema.rs`,
   `src/config/reference.rs` and `src/cli/commands/mcp.rs`; write a
   task breakdown into the Update Log.
2. **Implement** — Required behaviour 1–4, in the edit order above.
3. **DoD** — the four gates and acceptance criteria 1–7.
4. **Evidence** — paste each criterion's command and its output (the
   `test result:` line for test runs) into the Update Log.

You have up to 1200 turns; use them efficiently. Read the scoping
hints first and widen only if you must, logging why.

## Update Log
