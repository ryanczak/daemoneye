# Phase 02d: repo-config

**Milestone:** M54 — Factory foundations
**Status:** done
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

### Update — 2026-12-27 05:37 (complete, server-authored)

**Summary:** Implemented phase 02d: `src/config/factory_repo.rs` (326 lines) with the `RepoPreset` enum, the four toolchain presets pinned as exact strings (rust/go/python/typescript/custom), the raw `deny_unknown_fields` serde types with every field `Option`, resolution into a fully-filled `RepoConfig` (explicit gates override one preset gate; explicit `manifests`/`protected` replace the defaults whole; protected defaults follow the docs root), refusals each naming their dotted key, the `<repo>/.daemoneye/factory.toml` loader (missing file names the path and points at `daemoneye factory init`), and marker-file detection in the pinned order — plus 220 lines of tests in sibling `factory_repo_tests.rs` under the nine fixed spec names, wired into `src/config/mod.rs`.

**Notes for review:**
- One mid-run fix: the raw table structs needed `Default` derives for the `unwrap_or_default()` resolution path (verifier caught the compile errors; fixed).
- Both required production mutations were run and pinned: removing the `..` check fails `repo_paths_stay_inside_the_repo`, and swapping `package.json` ahead of `Cargo.toml` fails `toolchain_detection_reads_the_marker_files`; both restored and passing (test-result lines quoted in the Update Log's end-to-end entry).
- All four gates pass: fmt clean, build clean, clippy `-D warnings` clean, 5347 tests passed / 0 failed. Acceptance greps: fixed-name count = 9, `npx tsc --noEmit` = 1, file exists.
- Phase status left at `in-progress`; no completion entry written — the server authors that tail. Working tree clean after commit `a23edcdf`.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


TEST

test http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_sends_the_static_headers ... ok
test http_a_bad_or_reserved_header_is_refused_by_name ... ok
test http_an_authorization_header_is_refused_by_name ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
test http_a_call_past_its_timeout_is_timed_out ... ok
test supervisor_connects_every_enabled_server ... ok
test supervisor_catalog_lists_a_connected_servers_tools ... ok
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 6 tests
test prompt_eval_live ... ignored
test the_first_call_decides ... ok
test route_constraints_judge_the_first_call ... ok
test the_report_compares_with_a_baseline ... ok
test load_tools_passes_only_for_an_accepted_group ... ok
test every_case_names_a_real_tool_or_group ... ok

test result: ok. 5 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 2 tests
test a_resize_reaches_the_vm ... ignored
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.82s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-3c7b1007bc0c11ba)
kill: (695131): No such process
kill: (-695835): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-96637e594ee9d315)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-3f33b4506b7845b3)
     Running tests/config_cli.rs (target/debug/deps/config_cli-ea372f20b9643f55)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-301651d38a447d98)
     Running tests/hygiene.rs (target/debug/deps/hygiene-ad3ee0504063145c)
     Running tests/integration.rs (target/debug/deps/integration-99b3ee85a71f1520)
     Running tests/isolation.rs (target/debug/deps/isolation-e93bb47c15da6cfb)
     Running tests/layering.rs (target/debug/deps/layering-fb7d8700321308b0)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-5642605bfd90a871)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-669249bc0b95c15e)
     Running tests/prompt_eval.rs (target/debug/deps/prompt_eval-2c37c0e540853b66)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-b748ce201a49960b)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-922b5ab611791dd9)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-1b5c93861339116c)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-018cf2534ef21825)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M54-factory/phase-02d-repo-config.md` — +34 -0
- `src/config/factory_repo.rs` — +326 -0
- `src/config/factory_repo_tests.rs` — +220 -0
- `src/config/mod.rs` — +4 -0

**Commit:** a23edcdfdd1d840f016cbed4000ad725923df583

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-27

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** none
- **Calibration:** none
- **Gates (reviewer re-run):** `cargo fmt --all` clean; `cargo build` and `cargo clippy --all-targets --all-features -- -D warnings` exit 0; `cargo test` exit 0 (lib `test result: ok. 5163 passed; 0 failed; 10 ignored`, every other binary ok). Acceptance: file exists, fixed-name count 9, `npx tsc --noEmit` 1.
- **Checked against the Spec:** every preset string matches the table; an explicit gate overrides one gate and explicit `manifests` / `protected` lists replace the defaults whole; the default `protected` follows `docs.root`; detection order Cargo.toml → go.mod → pyproject.toml → package.json; the missing-file message names `<repo>/.daemoneye/factory.toml` and `daemoneye factory init`. A reviewer probe (a throwaway test, removed) confirmed: bare `custom` names all four of `gates.format/build/lint/test`; `setup = ["ok", " "]` names `gates.setup[1]`; `docs.root = "a/../b"` and `docs.architecture = "/x.md"` are each refused by key. Tests are hermetic (tempdirs; only `CARGO_MANIFEST_DIR` read). Mutation evidence in the Update Log accepted.
- **Minor observations (not bugs, for 02e to weigh):** a missing `custom` gate reads "is empty" rather than "is missing"; a bad `docs.root` also yields derived `watch.protected` refusals; toml's unknown-key text names the bare key (`tests`) with source context, not `gates.tests` (as the phase doc's facts allowed); `load_factory_repo` reports any read error (permission, a directory) as the missing-file message.
- **Real-HOME check:** three files under `~/.daemoneye` newer than the marker (`etc/config.toml`, `memory/knowledge/brain-host-glm53fp4.md`) were written 21:41–21:42, after the run ended, by the PE's own daemon; the session log has no command writing under `~/.daemoneye`. No leak.
