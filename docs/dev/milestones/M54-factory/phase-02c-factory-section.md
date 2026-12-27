# Phase 02c: factory-section

**Milestone:** M54 — Factory foundations
**Status:** done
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

### Update — 2026-12-27 04:49 (progress)

Implemented the phase end to end. `src/config/factory.rs` holds `FactoryConfig`,
`FactoryRoles`, `FactorySandboxes` (each `deny_unknown_fields`, `Default`, doc
comment per field, `default_*` fn per field after the `SkillsConfig` shape),
`workspace_root_against(&Path)` for the `~/` resolution, and
`factory_diagnostics(&Config, file, text)` producing `Diagnostic`s at located
key paths. The `factory` field went into `Config` copying the `skills` field
(`#[serde(default)]`, `#[schemars(extend("x-reload" = "live"))]`); the Default
impl initialises it; `load.rs` gathers the diagnostics beside `mcp_diagnostics`;
the reference asset was regenerated with `DAEMONEYE_BLESS_REFERENCE=1` and the
unblessed test now passes. All eight named tests exist and pass, plus a ninth
(`a_local_profile_no_profile_configured_warns_when_sandboxing_is_on`) pinning
the warning rule; the test helper `warnings()` filters to `factory.` paths so
the unrelated no-pricing warning on the test's `[models.default]` entry cannot
mask the assertion. No test elsewhere needed updating —
`unknown_key::every_config_table_refuses_an_unknown_key` sweeps tables
generically and passes with `[factory]` added.

Two mutation runs (pinned `test result:` lines only):

1. The no-`cloud`-table Error arm removed (`Some(profile) if profile.cloud.is_none()`
   arm deleted from `sandbox_diagnostics`):
   ```
   test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5163 filtered out; finished in 0.00s
   ```
   Restored — the arm back in place:
   ```
   test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5163 filtered out; finished in 0.00s
   ```

2. The default `max_concurrent_runs` set to 2:
   ```
   test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5163 filtered out; finished in 0.00s
   ```
   Restored — the default back at 1, both mutated tests run together:
   ```
   test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 5162 filtered out; finished in 0.00s
   ```

Gate tails:

```
cargo build 2>&1 | tail -3
    Compiling daemoneye v2.25.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 6.67s

cargo clippy --all-targets --all-features -- -D warnings 2>&1 | tail -3
    Checking daemoneye v2.25.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 23.46s

cargo test (whole run: the lib binary's summary line, then the doc-tests tail)
test result: ok. 5154 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 265.62s
   Doc-tests daemoneye
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(`cargo fmt --all` ran clean immediately before staging; `cargo fmt --all --
--check` prints nothing.)

### Update — 2026-12-27 04:49 (end-to-end verification)

Positive control: `daemoneye config explain no.such.key` in the same session
exits 1 with "unknown config key" — the explain path is live and would have
failed against a schema without the section. Criterion 4 against the built
binary with a throwaway `HOME` (a temp dir; the session's destructive-command
guard refused `rm -rf` on it, so the dirs were left for tmp cleanup — no host
state touched):

```
$ T=$(mktemp -d); HOME=$T ./target/debug/daemoneye config explain factory.max_concurrent_runs; echo "exit: $?"
factory.max_concurrent_runs
  type: integer ≥ 0
  default: `1`
  takes effect: live (applies on `daemoneye reload`)
  How many factory runs may execute at once; further starts wait.
  Default: 1.
exit: 0
$ HOME=$T ./target/debug/daemoneye config explain factory.sandboxes.cloud_profile; echo "exit: $?"
factory.sandboxes.cloud_profile
  type: string
  default: none
  takes effect: live (applies on `daemoneye reload`)
  The `[sandbox.profile.<name>]` a factory run's cloud sandbox is
  created from. A cloud profile is a profile with a `cloud` table.
  Required when `cloud` is above zero.
exit: 0
```

Criterion 1: `test -f src/config/factory.rs` — succeeds.
Criterion 2: the eight-name grep prints `8`.
Criterion 3: `grep -q 'factory.sandboxes.cloud_profile' assets/memory/knowledge/config-reference.md` — succeeds (1 match).
Criterion 5: all four gates pass (tails in the previous entry).

### Update — 2026-12-27 04:56 (complete, server-authored)

**Summary:** Phase 02c is complete and committed (`5ba29f3d` code, `a92b35ff` update log). I added `src/config/factory.rs` (~612 lines, more than half tests) with `FactoryConfig`, `FactoryRoles` and `FactorySandboxes` — every table `deny_unknown_fields` with a `Default` and per-field `default_*` fns copied from the `SkillsConfig` shape — plus `workspace_root_against(&Path)` for the `~/` expansion and `factory_diagnostics()` covering all four diagnostic rules (impossible limits, non-OpenAI-compatible `executor_model`, cloud-without-cloud-profile errors, the dangling-local-profile warning). The `factory` field landed in `Config` exactly like `skills` (`#[serde(default)]`, `x-reload = "live"`), `load.rs` gathers the diagnostics beside `mcp_diagnostics`, and the reference asset was regenerated via `DAEMONEYE_BLESS_REFERENCE=1`. All eight spec-pinned tests (plus a ninth pinning the warning rule) pass; both required production mutations were shown red then green; all four gates pass.

**Notes for review**

- **Positive control:** in the same session as the criterion-4 check, `config explain no.such.key` exited 1 with "unknown config key", so the explain path is provably live against the built binary.
- **Adaptation:** the spec's `rm -rf $T` cleanup in criterion 4 was refused by this session's destructive-command guard; I ran the check verbatim otherwise and left the temp dirs for tmp cleanup — no host state touched, `HOME` was a fresh `mktemp -d`.
- **Deviation (cosmetic):** the test helper `warnings()` filters diagnostics to `factory.` paths because the fixture's `[models.default]` entry draws an unrelated no-pricing warning; the factory assertion itself is unchanged.
- **Scope:** the unknown-key sweep test (`every_config_table_refuses_an_unknown_key`) needed no update — it sweeps tables generically and passed with `[factory]` added.
- Phase doc status left at `in-progress`; no `(complete)` entry written — the completion tail is yours.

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
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.82s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-3c7b1007bc0c11ba)
kill: (620699): No such process
kill: (-621388): No such process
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

- `assets/memory/knowledge/config-reference.md` — +20 -0
- `docs/dev/milestones/M54-factory/phase-02c-factory-section.md` — +94 -0
- `src/config/factory.rs` — +612 -0
- `src/config/load.rs` — +1 -0
- `src/config/mod.rs` — +2 -0
- `src/config/types.rs` — +7 -0

**Commit:** a92b35ff72b2dbc596a1ce0176216bdbc459a4f6

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-27

- **Verdict:** approved_first_try
- **Bounces:** none (the first dispatch's `NoProgressStall` was answered by a refined re-dispatch, not a bounce)
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** none. A ninth test, `a_local_profile_no_profile_configured_warns_when_sandboxing_is_on`, pins the warning rule the Spec listed but gave no test name.
- **Calibration:** The cloud-profile rule reads two ways. The implementation checks `cloud_profile` only when `cloud` > 0, so `cloud_profile = "ghost"` with `cloud = 0` gets no diagnostic (probed with `config check --file`). The Spec's list ("a `cloud_profile` naming no `[sandbox.profile.<name>]`") can be read as unconditional. The narrower reading matches the local-profile rule, which is conditioned on `local` > 0, and it does not let an unused key refuse the whole reload. If the unconditional reading was meant, 02d can tighten it. Nits left for a later touch: `workspace_root_against`'s doc comment has a garbled second sentence ("anything else is taken as relative to `home`'s current directory convention is not applied"). The local-profile warning says the runs "fall back to the default profile", which nothing implements yet (phase 04 decides). Reviewer re-ran all four gates: fmt clean, build and clippy clean, `cargo test` lib `test result: ok. 5154 passed; 0 failed; 10 ignored`. Criterion 4 run with a `mktemp -d` HOME printed `default: \`1\`` and exited 0. The real-HOME check found two new files under `~/.daemoneye/memory/knowledge/`. The PE's own daemon wrote them (their frontmatter quotes the PE), and the executor's session log names neither file nor `.daemoneye/memory`, so they are not a leak.
