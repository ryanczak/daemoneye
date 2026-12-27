# Phase 02c: factory-section

**Milestone:** M54 — Factory foundations
**Status:** in-progress
**Depends on:** 02b
**Estimated diff:** ~400 lines, more than half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

Add the daemon-wide `[factory]` section to `config.toml`. It covers the schema, the generated reference, and the load-time diagnostics. Nothing reads the section yet. The run driver (phase 04) and sandbox placement read it later.

The milestone's config phase is split in three:
- 02c: this section;
- 02d: the per-repo `.daemoneye/factory.toml`, its presets and toolchain detection;
- 02e: the `rexymcp.toml` generation and `daemoneye factory init`.

## The section

```toml
[factory]
workspace_root = "~/src/daemoneye-factory"  # where run worktrees go; a leading "~/" is the user's home
max_concurrent_runs = 1                     # 0 is an Error
cost_cap_usd = 25.0                         # optional; unset = no cap (the default until phase 12 measures one); <= 0 is an Error
max_assists = 3                             # escalation round trips per phase before the run parks
max_step_turns = 200                        # model turns per role step before the run parks; 0 is an Error

[factory.roles]
architect = "factory-architect"   # agent names; phase 07 seeds these agents. Not checked here
reviewer = "factory-reviewer"
executor_model = "default1"       # optional: a [models.<name>] entry for the rexyMCP executor

[factory.sandboxes]
local_profile = "factory"
local = 2
cloud_profile = "factory-cloud"   # optional
cloud = 0
```

The comments in this block are not values. The defaults are:
- `workspace_root` `"~/src/daemoneye-factory"`;
- `max_concurrent_runs` 1;
- `cost_cap_usd` unset;
- `max_assists` 3;
- `max_step_turns` 200;
- `architect` `"factory-architect"`, `reviewer` `"factory-reviewer"`, `executor_model` unset;
- `local_profile` `"factory"`, `local` 2, `cloud_profile` unset, `cloud` 0.

**The rules:**
- Every table uses `deny_unknown_fields` and has a `Default`.
- Every field has a doc comment. These comments become the generated reference text, so write them for a user.
- The section is reloaded live (`x-reload = "live"`).
- Give `FactoryConfig` a method that resolves `workspace_root` against a given home directory. A leading `~/` is replaced by that home; an absolute path is unchanged.

**Load-time diagnostics.** These run beside the existing ones (`host_diagnostics`, `mcp_diagnostics`, … in `load.rs`). Each names its dotted key, as the others do.
- **Error:** `max_concurrent_runs` = 0, `max_step_turns` = 0, or `cost_cap_usd` <= 0.
- **Error:** `executor_model` names no `[models.*]` entry, or names one whose provider is `anthropic` or `gemini`. rexyMCP speaks only the OpenAI-compatible API: `openai`, `ollama` and `lmstudio` are fine.
- **Error:** `cloud` > 0 with no `cloud_profile`; a `cloud_profile` naming no `[sandbox.profile.<name>]`; or a `cloud_profile` naming a profile with no `cloud` table (a profile is a cloud profile exactly when its `cloud` table is set).
- **Warning:** `[sandbox] enabled = true`, `local` > 0, and `local_profile` names no configured profile.
- `local = 0` with `cloud` > 0 and a valid cloud profile is valid and gets no diagnostic (PE decision 6).

## Scope

**Scoping hints.** The closed file list is:
- `src/config/factory.rs` (new): the types, the defaults, the home resolution, the diagnostics function and its tests;
- `src/config/types.rs`: the `factory` field and its default. It has about 85 lines of headroom under the 800-line cap;
- `src/config/mod.rs`: the module declaration and re-exports;
- `src/config/load.rs`: one call to the new diagnostics function beside the others. It has about 150 lines of headroom;
- `assets/memory/knowledge/config-reference.md`: regenerated, never hand-edited (see below);
- this phase doc.

If a test elsewhere fails because it enumerates the config sections, update that test and say why in the Update Log. Make your first edit by turn 15: create `src/config/factory.rs` with the types and `factory_defaults_match_the_milestone`. You have 1200 turns.

**Facts, so you need not look them up.** The first run spent 100 turns reading the schema and reference machinery and made no edit.
- **Defaults reach the schema by themselves.** `schemars` reads each field's `#[serde(default = "fn")]` and puts that value in the schema's `default`. The reference and `config explain` print that value (`reference::default_cell`). Copy the shape of `SkillsConfig` in `src/config/skills.rs`: `#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]`, `#[serde(deny_unknown_fields)]`, a `default_*` fn per field, and `impl Default`. There is no `x-default` and no `schemars(default …)` attribute; do not search for one.
- **The section field in `Config`** (`src/config/types.rs`) copies the `skills` field exactly: `#[serde(default)]`, `#[schemars(extend("x-reload" = "live"))]`, a doc comment, then `pub factory: FactoryConfig`. Add `factory: FactoryConfig::default()` in `impl Default for Config`. A nested table (`roles`, `sandboxes`) is a field of `FactoryConfig` with `#[serde(default)]`.
- **Diagnostics:** copy `host_diagnostics` in `src/config/load.rs`, which shows the `Diagnostic` constructor, the key path and how its result is gathered.
- **Edit order:**
  1. Write `src/config/factory.rs` with the types and the first test.
  2. Add the field.
  3. `cargo build`.
  4. Write the remaining tests and the diagnostics.
  5. Bless the reference.

  Read only `skills.rs`, the `skills` field in `types.rs` and `host_diagnostics` before your first write, and write within your first 10 tool calls.

**Regenerating the reference.** `config_reference_is_generated` fails until the asset is regenerated. Run `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::` once, then run the test again normally.

**Gotcha: the real HOME.** No test may write under the real `~/.daemoneye`; feed the config as text (`check_config_text` takes text). A test that sets `HOME` takes `test_home_guard()` once. The executor's `export HOME` does not carry between bash calls.

## Spec

1. **Break down** the work: the types and defaults, the field in `Config`, the diagnostics, the reference regeneration, the tests.
2. **Implement** it. The tests have fixed names and live in `src/config/factory.rs`:
   - `factory_defaults_match_the_milestone`: `Config::default().factory` holds every default listed above.
   - `a_factory_section_parses_every_key`: a TOML text that sets every key with non-default values parses into exactly those values.
   - `an_unknown_factory_key_is_refused`: `check_config_text` on a config with `[factory] max_runs = 2` reports an Error naming `factory.max_runs`. Add the same for an unknown key under `[factory.sandboxes]`.
   - `the_workspace_root_expands_home`: with home `/h`, `~/src/x` resolves to `/h/src/x` and `/abs/x` stays `/abs/x`.
   - `factory_diagnostics_refuse_impossible_limits`: `max_concurrent_runs = 0`, `max_step_turns = 0` and `cost_cap_usd = 0.0` each give one Error naming its key. The default section gives none.
   - `the_executor_model_must_be_openai_compatible`: an unknown name is an Error, an `anthropic` entry is an Error, and an `lmstudio` entry with a `base_url` gives nothing.
   - `cloud_sandboxes_need_a_cloud_profile`:
     - each of these is an Error: `cloud = 2` with no profile; a profile that is not configured; a configured profile with no `cloud` table;
     - `local = 0, cloud = 3` with a configured cloud profile gives nothing.
   - `factory_is_live_reloaded`: `reload_class("factory.max_concurrent_runs")` and `reload_class("factory.sandboxes.cloud")` are both `Live`.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, give two production mutations with their failing output, pinning only the `test result:` lines:
   - the "no `cloud` table" Error removed, which fails `cloud_sandboxes_need_a_cloud_profile`;
   - the default `max_concurrent_runs` set to 2, which fails `factory_defaults_match_the_milestone`.

   Restore each and show the test passing. Then give the four gate tails.

## Acceptance criteria

- [ ] `test -f src/config/factory.rs` succeeds.
- [ ] `grep -hoE 'fn (factory_defaults_match_the_milestone|a_factory_section_parses_every_key|an_unknown_factory_key_is_refused|the_workspace_root_expands_home|factory_diagnostics_refuse_impossible_limits|the_executor_model_must_be_openai_compatible|cloud_sandboxes_need_a_cloud_profile|factory_is_live_reloaded)\b' src/config/factory.rs | sort -u | wc -l` prints 8.
- [ ] `grep -q 'factory.sandboxes.cloud_profile' assets/memory/knowledge/config-reference.md` succeeds.
- [ ] After `cargo build`, `T=$(mktemp -d); HOME=$T target/debug/daemoneye config explain factory.max_concurrent_runs; rm -rf $T` exits 0 and prints `default: \`1\``. Today it prints "unknown config key" and exits 1.
- [ ] All four gates pass.

## Out of scope

- Reading the section anywhere (the driver, placement), the factory agents and their seeding, the agents' existence check.
- `.daemoneye/factory.toml` (02d) and `rexymcp.toml` (02e).
- Doctor, `status` and the docs (phases 09 to 11).

## Update Log

<!-- entries appended below this line -->

### Escalation — 2026-12-27 (refined re-dispatch, assist 1)

The first run (`606f2346`) hard-failed with `NoProgressStall` after 100 read-only turns and no edit. It was searching for how defaults reach the schema (`x-default`, `schemars(default`), a mechanism that does not exist. The Scope section now has a "Facts, so you need not look them up" block: the analogue to copy (`SkillsConfig`, the `skills` field, `host_diagnostics`), an edit order, and a 10-tool-call first-write limit. The behaviour, the tests and the acceptance criteria are unchanged.
