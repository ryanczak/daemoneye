# Phase 02d: repo-config

**Milestone:** M54 — Factory foundations
**Status:** in-progress
**Depends on:** 02c
**Estimated diff:** ~450 lines, more than half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

Add the per-repo factory configuration, `<repo>/.daemoneye/factory.toml`: its types, the four toolchain presets, the rules, and toolchain detection. This phase covers parsing and resolving it; nothing runs the gates yet. Phase 02e writes the file (`factory init`) and generates `rexymcp.toml` from it.

## The file

```toml
preset = "rust"                  # rust | go | python | typescript | custom; required

[gates]                          # every key optional; the preset fills what is missing
setup = ["npm ci"]               # commands run once in a fresh worktree; a list
format = "cargo fmt --all -- --check"
build = "cargo build"
lint = "cargo clippy --all-targets -- -D warnings"
test = "cargo test"

[docs]
root = "docs/dev"                # holds STANDARDS.md, WORKFLOW.md, NEXT.md, milestones/
architecture = "docs/architecture.md"

[watch]
protected = ["docs/dev/STANDARDS.md"]   # a diff touching these parks the run (phase 05)
manifests = ["Cargo.toml"]              # a diff touching these parks it as a dependency change

[sandbox]
profile = "factory"              # optional; overrides [factory.sandboxes] local_profile
```

The comments in this block are not values. Resolving the file gives one config with every value filled in.

**Presets.** These are exact strings; tests pin them.

| Preset | setup | format | build | lint | test | manifests |
|---|---|---|---|---|---|---|
| `rust` | none | `cargo fmt --all -- --check` | `cargo build` | `cargo clippy --all-targets -- -D warnings` | `cargo test` | `Cargo.toml`, `Cargo.lock` |
| `go` | none | `test -z "$(gofmt -l .)"` | `go build ./...` | `go vet ./...` | `go test ./...` | `go.mod`, `go.sum` |
| `python` | none | `ruff format --check .` | `python -m compileall -q .` | `ruff check .` | `pytest` | `pyproject.toml`, `requirements.txt`, `uv.lock`, `poetry.lock` |
| `typescript` | `npm ci` | `npx prettier --check .` | `npx tsc --noEmit` | `npx eslint .` | `npm test` | `package.json`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock` |
| `custom` | none | none | none | none | none | none |

**Resolving.**
- An explicit gate replaces the preset's value for that gate only.
- An explicit `manifests` or `protected` list replaces the default list whole.
- `docs.root` defaults to `docs/dev`, and `docs.architecture` to `docs/architecture.md`.
- The default `protected` list follows the docs root: `<root>/STANDARDS.md`, `<root>/WORKFLOW.md`, then `docs.architecture`.
- `sandbox.profile` is optional, with no default.

**Refusals.** Each message names the dotted key it concerns.
- The file does not parse, or has an unknown key (`deny_unknown_fields` on every table). An unknown preset name is refused the same way.
- `preset` is missing.
- `preset = "custom"` without all four of `format`, `build`, `lint` and `test`. Each missing gate is named.
- A gate command or setup entry that is empty or only whitespace.
- A path in `docs.root`, `docs.architecture`, `watch.protected` or `watch.manifests` that is absolute or has a `..` component.
- The file is missing. The message names the path and says to run `daemoneye factory init`.

**Detection.** A function takes a repo directory and names the preset from the first marker file present: `Cargo.toml` (rust), then `go.mod` (go), then `pyproject.toml` (python), then `package.json` (typescript). If none is present, it names no preset.

## Scope

**Scoping hints.** The closed file list is:
- `src/config/factory_repo.rs` (new): the raw serde types, the resolved type, the presets, resolution, the refusals, the loader that reads `<repo>/.daemoneye/factory.toml`, and detection. If the file passes about 600 lines, put the tests in a sibling `factory_repo_tests.rs`.
- `src/config/mod.rs`: the module declaration and re-exports.
- this phase doc.

Make your first edit by turn 10: create `src/config/factory_repo.rs` with the preset type and `each_preset_fills_its_gates`. You have 1200 turns.

**Facts, so you need not look them up.**
- The serde shape to copy is `SkillsConfig` (`src/config/skills.rs`): `#[serde(deny_unknown_fields)]` on every struct. Make every field of the raw file type an `Option`, so that resolution can tell "not set" from "set". Parse with `toml::from_str`; its error text already names an unknown key.
- A serde enum for `preset` with `#[serde(rename_all = "lowercase")]` gives `rust`, `go`, `python`, `typescript` and `custom`, and refuses any other name.
- Return the refusals as `Result<…, Vec<String>>`; they do not need the `Diagnostic` type.
- This file is not `config.toml`. Do not add it to `Config`, the schema or the reference.
- `tempfile` is a dev-dependency (`tempfile::tempdir()`).
- Read only `skills.rs` and `src/config/factory.rs` (the section 02c added) before your first write.

**Gotcha: hermetic tests.** Detection and loader tests use a `tempfile::tempdir()`, never the real repo or `~/.daemoneye`. The one exception reads this crate's own root, read-only, through `env!("CARGO_MANIFEST_DIR")`.

## Spec

1. **Break down** the work: the preset table, the raw and resolved types, resolution, the refusals, the loader, detection, the tests.
2. **Implement** it. Tests have fixed names:
   - `each_preset_fills_its_gates`: `preset = "rust"` alone resolves to the rust row's four gates, no setup, and its manifests. For `go`, `python` and `typescript`, check the test command and the manifests, plus `typescript`'s setup `npm ci`.
   - `explicit_gates_override_the_preset`: `preset = "rust"` with `gates.test = "cargo nextest run"` resolves `test` to that command and keeps the other three rust gates.
   - `a_custom_preset_needs_every_gate`:
     - `custom` with only `format`, `build` and `lint` is refused with a message naming `gates.test`;
     - with all four it resolves, and its manifests are empty.
   - `an_unknown_repo_key_is_refused`: `[gates] tests = "x"` is refused with a message containing `tests`; `preset = "java"` is refused; a file with no `preset` is refused naming `preset`.
   - `a_blank_gate_command_is_refused`: `gates.build = "   "` is refused naming `gates.build`; `setup = [""]` is refused naming `gates.setup`.
   - `repo_paths_stay_inside_the_repo`: `docs.root = "/etc"`, `protected = ["../x"]` and `manifests = ["/abs"]` are each refused naming their key. `protected = ["a/b.md"]` resolves.
   - `the_protected_paths_follow_the_docs_root`: with `docs.root = "doc"`, `protected` resolves to `doc/STANDARDS.md`, `doc/WORKFLOW.md` and `docs/architecture.md`. An explicit `protected` list replaces it whole.
   - `toolchain_detection_reads_the_marker_files`:
     - each marker alone in a temp dir names its preset;
     - `Cargo.toml` together with `package.json` names rust;
     - an empty dir names none;
     - `env!("CARGO_MANIFEST_DIR")` names rust.
   - `a_missing_factory_toml_says_how_to_make_one`: loading from an empty temp dir is refused with a message that names `.daemoneye/factory.toml` and contains `daemoneye factory init`. A temp dir with a valid `.daemoneye/factory.toml` loads.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, give two production mutations with their failing output, pinning only the `test result:` lines:
   - the `..` check removed, which fails `repo_paths_stay_inside_the_repo`;
   - detection order swapped so `package.json` is checked before `Cargo.toml`, which fails `toolchain_detection_reads_the_marker_files`.

   Restore each and show the test passing. Then give the four gate tails.

## Acceptance criteria

- [ ] `test -f src/config/factory_repo.rs` succeeds.
- [ ] `grep -rhoE 'fn (each_preset_fills_its_gates|explicit_gates_override_the_preset|a_custom_preset_needs_every_gate|an_unknown_repo_key_is_refused|a_blank_gate_command_is_refused|repo_paths_stay_inside_the_repo|the_protected_paths_follow_the_docs_root|toolchain_detection_reads_the_marker_files|a_missing_factory_toml_says_how_to_make_one)\b' src/config | sort -u | wc -l` prints 9.
- [ ] `grep -c 'npx tsc --noEmit' src/config/factory_repo.rs` prints at least 1.
- [ ] All four gates pass.

## Out of scope

- Writing the file and `factory init` (02e), and generating `rexymcp.toml` (02e).
- Running gates or setup commands, and the diff checks that use `protected` and `manifests` (phase 05).
- Checking that `sandbox.profile` names a configured profile (phase 04 places sandboxes).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-27 05:15 (started)

Phase 02d begun. Created `src/config/factory_repo.rs` with the `RepoPreset` enum, the raw
serde types (`deny_unknown_fields` everywhere, every field `Option`), the resolved
`RepoConfig`, the four presets pinned as exact strings, resolution with the preset
defaults and explicit overrides, the refusals (each naming its dotted key), the
`<repo>/.daemoneye/factory.toml` loader and marker-file detection; tests in sibling
`factory_repo_tests.rs` under the nine fixed names. Wired the module into
`src/config/mod.rs` with re-exports.

### Update — 2026-12-27 05:30 (end-to-end verification)

Two production mutations, each pinned to its test's `test result:` line, then restored
and shown passing:

1. The `..` check removed (`if false && p.components().any(…ParentDir)` in
   `path_problem`):
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5172 filtered out; finished in 0.00s`
   — `repo_paths_stay_inside_the_repo` fails.
   Restored: `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5172 filtered out; finished in 0.00s`

2. Detection order swapped so `package.json` is checked before `Cargo.toml`:
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5172 filtered out; finished in 0.00s`
   — `toolchain_detection_reads_the_marker_files` fails.
   Restored: `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5172 filtered out; finished in 0.00s`

Gate tails (final run, after `cargo fmt --all`):

- `cargo build` → `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 7.39s`
- `cargo clippy --all-targets --all-features -- -D warnings` → `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 23.28s`
- `cargo test` → `passed: 5347  failed: 0` (sum of every `test result: ok` line; no failures)
- acceptance greps: `test -f src/config/factory_repo.rs` OK; fixed-name grep count = 9;
  `grep -c 'npx tsc --noEmit'` = 1.
