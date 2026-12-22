# Phase 07a: profile-limits

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** phase-06b (done)
**Estimated diff:** ~200 lines, most of it tests
**Tags:** language=rust, kind=feature, size=s

## Goal

A sandbox's memory and CPU come from one global pair, `[sandbox.limits] memory` and `cpus`, and that section is restart-only. A build profile that needs 8 GiB forces every chat and ghost sandbox to 8 GiB too. PE decision 4 brings per-profile limits into M52. A `[sandbox.profile.<name>]` may set its own `memory` and `cpus`. Profiles are live, so the new keys take effect at the next sandbox create, with no restart.

## Design

**The keys.** `SandboxProfile` (`src/config/sandbox.rs`) gains two optional keys:
- `memory`: a `ByteSize` such as `"4GiB"`.
- `cpus`: an `f64`.

Either may be set alone. An unset key falls back to `[sandbox.limits]`, so a config without them creates exactly what it does today.

**The create.** `CreateShape::from_profile` (`src/shell/sbx.rs`) already takes the global pair and the profile. A local shape uses the profile's value where it is set and the global one otherwise. `create_with` (`src/daemon/executor/sbx_lifecycle.rs`) is the one caller, and every local create goes through it: ghost, chat, sandbox shell, `run_sandbox` and trial. So no other call site changes.

**The checks**, in a new file `src/config/sandbox_limits.rs`, following `sandbox_template.rs` / `profile_template_problems`. They are wired into `SandboxConfig::warnings` and `diagnostics` the same way `template_warnings` is. Each problem is an `Error` at `sandbox.profile.<name>.memory` or `.cpus`:
- `memory` that is not a whole number of MiB, or is 0. The same rule as `limits.memory`, but here it is an Error, because the create would fail.
- `cpus` that is not finite, or is `<= 0`.
- `memory` or `cpus` on a profile with a `cloud` table: a cloud sandbox's size comes from `cloud.size` (`--type`), and the message says so.

**Docs.** The README's sandbox "Profiles." paragraph gets one sentence. The generated `config-reference.md` follows the reference test. CLAUDE.md's Sandbox § "Further profile keys" line names `memory` and `cpus`.

## Facts

1. `sandbox.rs` is over the 800-line production cap and listed in `tests/hygiene_allowlist.txt`. The two fields and their doc comments grow it a little. Raise its count to the new value, with a comment line naming this phase, and nothing more. The checks go in the new file, not in `sandbox.rs`.
2. `ByteSize::sbx_form()` (`src/config/units.rs`) renders sbx's `--memory` form. `cpus_arg` in `sbx.rs` renders `--cpus`.
3. Tests that build `SandboxProfile` with a struct literal and no `..Default::default()` will fail to compile; the compiler names them. Add the two fields as `None` there and change nothing else in those tests.
4. Never run the `daemoneye` binary (`cargo run` included) without `HOME` set to a temporary directory **on the same command line**. Never run `sbx` itself.

**Closed file list:** `src/config/sandbox.rs`, `src/config/sandbox_limits.rs` (new), `src/config/mod.rs` (the `mod` line), `src/shell/sbx.rs`, `assets/memory/knowledge/config-reference.md` (regenerated), `README.md` (the one sentence), `CLAUDE.md` (the one line), `tests/hygiene_allowlist.txt` (the `sandbox.rs` count), this phase doc. Also any test the compiler names under Fact 3, for that test only.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: add the two fields to `SandboxProfile`, then fix what the compiler names. Edit order: the fields, `from_profile`, `sandbox_limits.rs` and its wiring, the docs. Commit after each step that builds.

## Tests (names are fixed)

- `a_profile_limit_overrides_the_global_one` (`sbx.rs`):
  - a local profile with `memory = 4GiB` and `cpus = 4.0` gives a shape whose `create_args` argv holds `--memory 4g` and `--cpus 4`;
  - a profile with only `cpus` set keeps the global memory;
  - a profile with neither gives the global pair.
- `profile_limits_are_checked` (`sandbox_limits.rs`, or through `SandboxConfig::diagnostics`): each of these is an Error at its own key path:
  - `memory = "1000"`;
  - `cpus = 0.0`;
  - `cpus = -1.0`;
  - `memory` on a cloud profile.
  
  A valid local profile (`memory = "512MiB"`, `cpus = 1.5`) has none.
- `profile_limits_load_from_toml` (`src/config/tests.rs` or `sandbox.rs`'s tests): a `config.toml` with `[sandbox.profile.build] memory = "8GiB"` and `cpus = 6` loads, and the values arrive.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore from the copy, and confirm with `cmp`; the named test must FAIL — a mutation that does not compile is not evidence)

1. `from_profile` ignores the profile's `memory` → `a_profile_limit_overrides_the_global_one`.
2. The cloud-profile check is removed → `profile_limits_are_checked`.

**Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the Design and the three named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the two mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1 and 2 fail today; run each from `bash -c '…'`, once)

1. `for t in a_profile_limit_overrides_the_global_one profile_limits_are_checked profile_limits_load_from_toml; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `test -f src/config/sandbox_limits.rs && echo present` prints `present`.
3. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## End-to-end verification

At review the architect will:
- check that `daemoneye config check`, run in a throwaway HOME, reports the cloud-profile `memory` Error;
- confirm `config explain sandbox.profile.<name>.memory` describes the key.

## Authorizations

- The two profile keys (PE decision 4). No new dependency. No change to `[sandbox.limits]`.

## Out of scope

- The sandbox list, stop and remove tools (07b).
- Showing limits in `[CAPABILITIES]` or `inspect_sandbox`.
- Cloud sizing.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-22 06:40 (started)

Status flipped to `in-progress`; milestone README row updated.

**Task breakdown (edit order):**

1. Add the two `SandboxProfile` fields (`memory: Option<ByteSize>`,
   `cpus: Option<f64>`) with doc comments and `Default` entries; fix every
   struct-literal test the compiler names (Fact 3).
2. `CreateShape::from_profile` takes the profile's value where set
   (`src/shell/sbx.rs`); test `a_profile_limit_overrides_the_global_one`.
3. New `src/config/sandbox_limits.rs` — `profile_limit_problems` following
   `profile_template_problems`; `mod` line in `config/mod.rs`; wired into
   `SandboxConfig::warnings` and `diagnostics` like `template_warnings`;
   test `profile_limits_are_checked`.
4. Test `profile_limits_load_from_toml` in `src/config/tests.rs`.
5. Docs: README one sentence, CLAUDE.md one line, bless the generated
   `config-reference.md`.
6. `tests/hygiene_allowlist.txt`: raise `src/config/sandbox.rs`'s count to
   the new value with a comment naming this phase.
7. Mutation checks 1 and 2; then the four gates, the acceptance criteria,
   and the end-to-end evidence entry.

### Update — 2026-12-22 07:15 (end-to-end verification)

**Acceptance criteria**, each run once from `bash -c '…'` on the final tree:

**Criterion 1** (the three named tests exist):

```
$ bash -c 'for t in a_profile_limit_overrides_the_global_one profile_limits_are_checked profile_limits_load_from_toml; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done'
(no output, exit 0)
```

**Criterion 2** (`src/config/sandbox_limits.rs` exists):

```
$ bash -c 'test -f src/config/sandbox_limits.rs && echo present'
present
```

**Criterion 3** (preservation — every `test result:` line is ok):

```
$ bash -c 'cargo test 2>&1 | grep "test result" | grep -vc "ok\."'
0
```

**Mutation check 1** — `from_profile` ignores the profile's `memory`
(`memory: memory.sbx_form()` restored in place of the profile lookup):
`shell::sbx::tests::a_profile_limit_overrides_the_global_one` FAILED —

```
assertion `left == right` failed: the profile's memory wins: ["create",
"--name", "de-shell-n", "--no-progress", "--pull", "missing", "--memory",
"1g", "--cpus", "4", "--static-mcp", "none", "--kit", "daemoneye",
"--deny-network", "**", "shell"]
test result: FAILED. 0 passed; 1 failed; ...
```

File restored from the copy (`cmp` clean); the test passes again
(`test result: ok. 1 passed; 0 failed`).

**Mutation check 2** — the cloud-profile check removed
(`if cloud && false`): `config::sandbox_limits::tests::profile_limits_are_checked`
FAILED —

```
assertion `left == right` failed: memory on a cloud profile is an Error
naming cloud.size
  left: []
  right: [("memory", "[sandbox] profile.build memory: a cloud sandbox's
  size comes from cloud.size (--type), not from memory", Error)]
test result: FAILED. 0 passed; 1 failed; ...
```

File restored from the copy (`cmp` clean); the test passes again
(`test result: ok. 1 passed; 0 failed`).

**Live artifact checks** (the two the review pass re-runs):

`daemoneye config check` in a throwaway HOME with
`[sandbox.profile.cloudy] cloud = { ttl = "1h" } memory = "4GiB"` reports
the Error at its key path:

```
/tmp/tmp.zEc83yAyQU/.daemoneye/etc/config.toml:11:1: error:
sandbox.profile.cloudy.memory: [sandbox] profile.cloudy memory: a cloud
sandbox's size comes from cloud.size (--type), not from memory
/tmp/tmp.zEc83yAyQU/.daemoneye/etc/config.toml: 1 error(s), 1 warning(s)
```

`daemoneye config explain sandbox.profile.build.memory` describes the key:

```
sandbox.profile.build.memory
  type: `ByteSize`
  default: none
  takes effect: live (applies on `daemoneye reload`)
  The sandbox's memory, such as `"4GiB"`, sent as `sbx create
  --memory`. Unset falls back to `[sandbox.limits] memory`. Applies at
  the next sandbox create. A cloud sandbox takes none (its size comes
  from `cloud.size`). In TOML:
  `[sandbox.profile.<name>] memory = "4GiB"`. Default: absent.
```

The generated reference carries both rows
(`grep -c 'sandbox.profile.<name>.memory\|sandbox.profile.<name>.cpus'
assets/memory/knowledge/config-reference.md` → `2`), blessed via
`DAEMONEYE_BLESS_REFERENCE=1` and confirmed by
`config::reference::config_reference_is_generated` (`5 passed; 0 failed`).

**Gates on the final tree:** `cargo fmt --all -- --check` clean;
`cargo build` 0 warnings; `cargo clippy --all-targets --all-features
-- -D warnings` clean; full `cargo test` — every `test result:` line ok
(criterion 3 printed `0`).

### Update — 2026-12-22 07:04 (complete, server-authored)

**Summary:** **Summary + Notes for review**

**Built (M52 07a profile-limits):** `SandboxProfile` gains `memory: Option<ByteSize>` and `cpus: Option<f64>`; `CreateShape::from_profile` now uses the profile's value where set and the global `[sandbox.limits]` pair where not, so every local create path (ghost, chat, sandbox shell, `run_sandbox`, trial) picks the profile limits up with no other call-site change. New `src/config/sandbox_limits.rs` checks the keys lexically — non-whole-MiB or zero memory, non-finite or `<= 0` cpus, and either key on a cloud profile (message names `cloud.size`) — each an `Error`, wired into `warnings()` and classified in `diagnostics()` at `sandbox.profile.<name>.memory`/`.cpus` exactly as `template_warnings` is. Docs: README Profiles bullet, CLAUDE.md "Further profile keys" line, the generated config-reference re-blessed (both rows confirmed present). Hygiene allowlist raised for `sandbox.rs` (963 → 1015) and `sbx.rs` (937 → 939) with M52-07a comments.

**Verification:** all three named tests exist and pass; both mutation checks fail the named test as required and were restored from copies (`cmp` clean); all three acceptance criteria pass, including preservation (`grep -vc 'ok\.'` → `0` across the full `cargo test`). Live artifacts: `daemoneye config check` in a throwaway HOME reports the cloud-profile `memory` Error at `sandbox.profile.cloudy.memory` (output quoted in the evidence entry), and `config explain sandbox.profile.build.memory` describes the key. Four gates green; working tree clean at `cc1cf2ac`; phase doc left at `in-progress` per the contract — the server owns the completion tail.

**Notes for review:** (1) `sbx.rs`'s allowlist entry also needed raising — the fixed-name test module pushed it past 937, which the spec's closed list anticipated only implicitly via Fact 1's sandbox.rs entry. (2) The spec's test name `memory = "1000"` is not a parseable `ByteSize`; the test uses `"1000B"` (which *is* a whole-megabyte rule violation, the case the check exists for) — flagging in case the literal was intended to reach the parse layer.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.15s


LINT
    Checking daemoneye v2.23.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 22.13s


TEST
 ... ok
test http_connects_lists_and_calls ... ok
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

running 5 tests
test prompt_eval_live ... ignored
test the_first_call_decides ... ok
test the_report_compares_with_a_baseline ... ok
test every_case_names_a_real_tool_or_group ... ok
test load_tools_passes_only_for_an_accepted_group ... ok

test result: ok. 4 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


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
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.96s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.22s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-18fc87e51bdb2e18)
kill: (3601396): No such process
kill: (-3602082): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-cff0f9e5260f922c)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-48c1a192096e7df7)
     Running tests/config_cli.rs (target/debug/deps/config_cli-095a92576ad26f65)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-03e20ff8c05bea01)
     Running tests/hygiene.rs (target/debug/deps/hygiene-a03404aa81ef5dc8)
     Running tests/integration.rs (target/debug/deps/integration-25fdf8b314e603b8)
     Running tests/isolation.rs (target/debug/deps/isolation-bdf61a054ebc6edb)
     Running tests/layering.rs (target/debug/deps/layering-bfceaff733606642)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-cb877fd054c8d19e)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-8fc12a3552b72f82)
     Running tests/prompt_eval.rs (target/debug/deps/prompt_eval-ca3fac84c9778c79)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-d1cb637b23d6cd97)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-7380c873c13ca188)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-533b2745b95735d8)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-d250f94a95f2e5b2)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +2 -2
- `README.md` — +4 -1
- `assets/memory/knowledge/config-reference.md` — +2 -0
- `docs/dev/milestones/M52-ux/README.md` — +1 -1
- `docs/dev/milestones/M52-ux/phase-07a-profile-limits.md` — +118 -1
- `src/config/mod.rs` — +1 -0
- `src/config/sandbox.rs` — +52 -0
- `src/config/sandbox_limits.rs` — +156 -0
- `src/config/tests.rs` — +22 -0
- `src/shell/sbx.rs` — +87 -6
- `tests/hygiene_allowlist.txt` — +7 -3

**Commit:** cc1cf2aca43bd691f0cfdd2578db57c9430e3865

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-21

The Opus review re-ran all four gates (exit 0) and all three criteria (pass). It accepted the executor's mutation evidence, which names both mutations and pastes `test result: FAILED. 0 passed; 1 failed` for each. It checked the behaviour end to end in a throwaway HOME. `"1000B"` in place of the spec's `"1000"` is right: `ByteSize` refuses a bare number at parse, so `"1000"` would never reach the check. That was a spec slip.

Architect tidy at close, not a bounce. The limit problems were classified by a second block in `diagnostics()` that hard-coded `Severity::Error`; they now chain into `template_warnings_matching`. That keeps each problem's own severity, removes about 30 lines and lowers `sandbox.rs`' allowlist entry from 1015 to 981. The `sbx.rs` allowlist comment had the wrong reason (test lines are not counted) and now names the doc-comment growth. Gates after the tidy: all four exit 0.

`daemoneye config check` in a throwaway HOME, with a bad local profile, a good one and a cloud one setting `memory`, reported 3 errors:
- `sandbox.profile.badlocal.memory` (not a whole MiB);
- `sandbox.profile.badlocal.cpus` (0);
- `sandbox.profile.cloudy.memory` (cloud size comes from `cloud.size`).

The good profile had none. Real-HOME check: nothing newer than marker07a.

### Review verdict — 2026-12-21

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** the `sbx.rs` allowlist +2 (one doc-comment line and a blank line); flagged by the executor.
- **Calibration:** a spec's example values must parse (a `ByteSize` needs a unit).
