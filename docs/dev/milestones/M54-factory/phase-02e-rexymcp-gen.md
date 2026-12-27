# Phase 02e: rexymcp-gen

**Milestone:** M54 — Factory foundations
**Status:** in-progress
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
