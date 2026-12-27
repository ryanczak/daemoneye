# Phase 02e: rexymcp-gen

**Milestone:** M54 — Factory foundations
**Status:** done
**Depends on:** 02c, 02d
**Estimated diff:** ~400 lines, more than half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

Add the pure text generation the factory needs around the executor. No command or file write uses it yet; 02f's `daemoneye factory init` and phase 08's executor step call it.
1. **A repo's project id.** `.daemoneye/factory.toml` gains an optional `[executor] project_id`: rexyMCP's stable telemetry id for the repo.
2. **`rexymcp.toml`**, generated from a resolved repo config, the project id and the executor's `[models.*]` entry. The driver writes it into each run's worktree; it is never committed and never holds a secret.
3. **The `factory.toml` text** that `init` proposes for a preset. It resolves back, through 02d's resolver, to the same config.
4. **Importing an existing `rexymcp.toml`**: its project id and its four gate commands.

## Behaviour

**`[executor] project_id`** (`src/config/factory_repo.rs`):
- The new table is `[executor]`, with one key, `project_id`. It is `deny_unknown_fields` like the others.
- `RepoConfig` gains `project_id: Option<String>`.
- A value that is not a UUID is refused, naming `executor.project_id`. Use `uuid::Uuid::parse_str`; `uuid` is already a dependency.
- A file without the table resolves as it does today, with `project_id` `None`.

**Generating `rexymcp.toml`.** A function takes the `RepoConfig`, the project id and the executor's `ModelEntry`, and returns the file text:
- It refuses an entry whose provider is `anthropic` or `gemini` (rexyMCP speaks only the OpenAI-compatible API). The refusal names the provider.
- It writes exactly these tables and keys, and nothing else, so rexyMCP's own defaults apply to the rest:
  - `[project] id`: the project id.
  - `[executor]`:
    - `provider` is `"openai"`, `"ollama"` or `"lmstudio"`, after the entry's provider;
    - `model` is the entry's `model`;
    - `base_url` is `ModelEntry::effective_base_url()`;
    - `max_tokens` is `effective_max_tokens()`.
  - `[budget]`: `context_length` is `context_window()`, and `max_turns` is 1200.
  - `[commands]`: `format`, `build`, `lint` and `test` are the repo's four gate commands.
- **It never writes `api_key`**, whatever the entry holds. The worktree must not hold a secret.
- Build the text through `toml`'s serializer (a `toml::Table` or serde structs), not by joining strings, so a command holding quotes or `$(…)` is escaped correctly.

**The `factory.toml` text for a preset.** A function takes a `RepoPreset`, an optional set of four imported gate commands and a project id. It returns the text `init` writes:
- a short `#` comment header naming the file and pointing at `daemoneye factory init`;
- `preset`;
- a `[gates]` table with all four commands written out: the imported ones when given, else the preset's;
- `[docs]` with the two defaults;
- `[executor] project_id`.

Resolving that text through `resolve_factory_repo` must give the same preset, the same four gates and the same project id. `RepoPreset` needs a lowercase name (`rust`, `go`, `python`, `typescript`, `custom`) for this; give it `as_str` or `Display`.

**Importing `rexymcp.toml`.** A function takes the text of an existing `rexymcp.toml` and returns:
- its `[project] id`, if present;
- its four commands (`[commands] format`, `build`, `lint`, `test`), only when all four are present.

Other keys are ignored, as are rexyMCP-only commands such as `lint_fix` and `format_fix`. Text that does not parse as TOML is refused, naming the parse error.

## Scope

**Scoping hints.** The closed file list is:
- `src/config/factory_repo.rs`: the `[executor]` table, `project_id`, the preset's lowercase name. It is 326 lines.
- `src/config/factory_rexymcp.rs` (new): the three functions and their tests. If it passes about 600 lines, move the tests to a sibling `factory_rexymcp_tests.rs`.
- `src/config/factory_repo_tests.rs`: the `project_id` tests.
- `src/config/mod.rs`: the module declaration and re-exports.
- this phase doc.

Make your first edit by turn 10: add the `[executor]` table and `project_id` to `factory_repo.rs`, with `a_project_id_must_be_a_uuid`. You have 1200 turns.

**Facts, so you need not look them up.**
- 02d's public API, re-exported from `crate::config`: `RepoPreset`, `RepoConfig { preset, setup, format, build, lint, test, docs_root, docs_architecture, protected, manifests, sandbox_profile }`, `resolve_factory_repo(&str) -> Result<RepoConfig, Vec<String>>`, `load_factory_repo(&Path)` and `detect_preset(&Path)`. Its raw serde types are private to `factory_repo.rs`. Add the `[executor]` table there in the same style.
- `ModelEntry` and `ModelProvider` live in `src/config/models.rs`. `ModelProvider` has the variants `Anthropic`, `Gemini`, `Openai(_)`, `Ollama(_)` and `Lmstudio(_)`, and the entry has `effective_base_url()`, `effective_max_tokens()` and `context_window()`. A test can build an entry by parsing a small `[models.x]` TOML into `Config`, as the 02c tests do in `src/config/factory.rs`.
- To read generated text back in a test, parse it with `toml::from_str::<toml::Table>` and check the values. Never compare the whole text as a string.
- Read only `factory_repo.rs`, the `ModelEntry` impl and one 02c test before your first write.

## Spec

1. **Break down** the work: `project_id`, the preset name, `rexymcp.toml` generation, the `factory.toml` text, the import, the tests.
2. **Implement** it. Tests have fixed names:
   - `a_project_id_must_be_a_uuid` (`factory_repo_tests.rs`):
     - `[executor] project_id = "28f9c994-9516-4002-ba8c-ca0d42faa8c8"` resolves to that id;
     - `"not-a-uuid"` is refused naming `executor.project_id`;
     - no table resolves to `None`;
     - an unknown key under `[executor]` is refused.
   - `the_generated_rexymcp_toml_carries_the_executor_and_gates`: an `lmstudio` entry with `base_url = "http://h:8000/v1"`, `model = "glm"`, `max_tokens = 65536` and `context_window_tokens = 1048576`, with a rust repo config, generates text that parses to:
     - `project.id`;
     - `executor.provider = "lmstudio"`, `executor.model = "glm"`, `executor.base_url = "http://h:8000/v1"`, `executor.max_tokens = 65536`;
     - `budget.context_length = 1048576`, `budget.max_turns = 1200`;
     - the four rust gate commands under `commands`;
     - no other top-level tables.
   - `the_generated_rexymcp_toml_never_holds_a_key`: an `openai` entry with `api_key = "sk-test-literal"` generates text without `api_key` and without `sk-test-literal`.
   - `an_anthropic_executor_is_refused`: an `anthropic` entry and a `gemini` entry are each refused.
   - `a_gate_command_with_quotes_survives_generation`: the go preset's format gate, `test -z "$(gofmt -l .)"`, comes back unchanged from the parsed text.
   - `each_preset_text_resolves_back`: for each of rust, go, python and typescript, the generated `factory.toml` text resolves through `resolve_factory_repo` to that preset's four gates and the given project id.
   - `imported_gates_win_over_the_preset`: the text for rust, with imported commands `cargo fmt --all` / `cargo build` / `cargo clippy --all-targets --all-features -- -D warnings` / `cargo test`, resolves to those four.
   - `an_existing_rexymcp_toml_is_imported`: a text holding `[project] id`, the four commands and `lint_fix` imports the id and exactly the four. Missing `test` gives no commands but keeps the id. Text that is not TOML is refused.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, give two production mutations with their failing output, pinning only the `test result:` lines:
   - `api_key` copied from the entry into `[executor]`, which fails `the_generated_rexymcp_toml_never_holds_a_key`;
   - the UUID check removed, which fails `a_project_id_must_be_a_uuid`.

   Restore each and show the test passing. Then give the four gate tails.

## Acceptance criteria

- [ ] `test -f src/config/factory_rexymcp.rs` succeeds.
- [ ] `grep -rhoE 'fn (a_project_id_must_be_a_uuid|the_generated_rexymcp_toml_carries_the_executor_and_gates|the_generated_rexymcp_toml_never_holds_a_key|an_anthropic_executor_is_refused|a_gate_command_with_quotes_survives_generation|each_preset_text_resolves_back|imported_gates_win_over_the_preset|an_existing_rexymcp_toml_is_imported)\b' src/config | sort -u | wc -l` prints 8.
- [ ] `grep -c 'api_key' src/config/factory_rexymcp.rs` matches only test code and comments. The reviewer reads each hit.
- [ ] All four gates pass.

## Out of scope

- `daemoneye factory init` and any file write (02f).
- Writing `rexymcp.toml` into a worktree, and keeping it out of commits (phases 05 and 08).
- Choosing the executor entry from `[factory.roles] executor_model` (the caller passes the entry).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-26 22:42 (started)

Work begun on the Spec items: the `[executor] project_id` table in
`factory_repo.rs`, the preset's lowercase name, the new
`src/config/factory_rexymcp.rs` (generation, factory.toml text, import) and
its tests, plus the `a_project_id_must_be_a_uuid` tests in
`factory_repo_tests.rs`.

### Update — 2026-12-27 06:47 (complete, server-authored)

**Summary:** Implemented phase 02e in `src/config/factory_rexymcp.rs` (new, 158 lines + 184 test lines): `generate_rexymcp_toml` (built via `toml::Table`, never writes `api_key`, refuses `anthropic`/`gemini` naming the provider), `generate_factory_toml` (comment header, preset, `[gates]` from imports or the preset's own resolved gates, `[docs]` defaults, `[executor] project_id`), and `import_rexymcp_toml` (project id + the four gates only when all present, ignoring `lint_fix`/`format_fix`, naming the TOML parse error on bad text). `factory_repo.rs` gained the `deny_unknown_fields` `[executor]` table with a UUID check on `project_id` (`uuid::Uuid::parse_str`, refusal names `executor.project_id`), `RepoConfig::project_id`, and `RepoPreset::as_str()`. All 8 spec-pinned tests exist and pass; both acceptance grep checks pass (file exists; 8 unique test fns; the only `api_key` hits in `factory_rexymcp*` are the test's own construction and assertion). All four gates pass: fmt clean, build zero warnings, clippy `-D warnings` clean, `cargo test` 17/17 suites ok, 0 failures (5171 lib tests).

**Notes for review**

- End-to-end evidence with two production mutations, per the spec: (1) inserting `api_key` into the executor table made `the_generated_rexymcp_toml_never_holds_a_key` fail — `test result: FAILED. 0 passed; 1 failed`; restored, `test result: ok. 1 passed`. (2) removing the UUID check made `a_project_id_must_be_a_uuid` fail — `test result: FAILED. 0 passed; 1 failed`; restored, `test result: ok. 1 passed`. Gate tails: fmt (no output, clean), build `Finished dev profile`, clippy `Finished dev profile`, test `test result: ok. 5171 passed; 0 failed; 10 ignored`.
- Deviation worth noting: `generate_factory_toml` returns `Result` — for the `custom` preset there are no builtin gates, so a missing/incomplete import is a refusal rather than an empty `[gates]` table. The four builtin presets never hit this path.
- One process note: my test-file edits were repeatedly reverted on disk mid-session (the file kept snapping back to an earlier version, which produced several phantom compile errors); I worked around it and the final content is verified by the passing gates, but the reviewer may want to know the workspace had an external writer active.
- Left `Status: in-progress` and no `(complete)` entry per the executor contract; committed as `2b747beb` with a clean `git status`.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.23s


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
test gate_catches_an_abbreviated_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.78s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-3c7b1007bc0c11ba)
kill: (823655): No such process
kill: (-824359): No such process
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

- `src/config/factory_repo.rs` — +32 -0
- `src/config/factory_repo_tests.rs` — +27 -0
- `src/config/factory_rexymcp.rs` — +158 -0
- `src/config/factory_rexymcp_tests.rs` — +184 -0
- `src/config/mod.rs` — +4 -0

**Commit:** 2b747beb46623cfbb7398509c6a74fef2317be22

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).


### Review verdict — 2026-12-27

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** two, both accepted. `generate_factory_toml` returns `Result`, refusing a `custom` preset with no complete import rather than writing an empty `[gates]`; and its project id is `Option<&str>`, so the text may leave `[executor]` out.
- **Calibration:** none

Reviewer re-run: `cargo fmt --all` left the tree clean, `cargo build` and `cargo clippy --all-targets --all-features -- -D warnings` finished with no warnings, and `cargo test` passed with `test result: ok. 5171 passed; 0 failed; 10 ignored` for the lib and every other suite ok. The criteria hold: the file exists, the test-name grep prints 8, and `grep -c api_key src/config/factory_rexymcp.rs` has no hits (the tests are in `factory_rexymcp_tests.rs`). `generate_rexymcp_toml` builds a `toml::Table` with exactly the four listed tables and keys, never reads `entry.api_key`, and refuses `anthropic` and `gemini` through `ModelProvider::name()`. The import's `expect("collected exactly four")` converts a collect over a four-element array, an invariant proven on the spot (§2.1). No files under the real HOME's `~/.daemoneye` (outside `var/`) changed after the dispatch marker.

Non-blocking findings for 02f: `generate_factory_toml` writes its values with Rust's `{:?}` and the project id raw. This matches TOML for printable text, but an imported command holding a control character would come out as `\u{1b}`, which is not valid TOML, and an id holding a quote would break the line. 02f's `init` should check that the proposed text resolves before it writes it, or quote the values through `toml::Value`.
