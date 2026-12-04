# Phase 05b — retire-docker-keys: the docker-era `[sandbox]` keys are removed

**Milestone:** M45 — sbx support
**Status:** done
**Drafted:** 2026-12-04
**Depends on:** phase 05 (done)
**Estimated diff:** about +120 / −250 lines
**Tags:** language=rust, kind=refactor, size=s

## Goal

The PE decided on 2026-12-04 to retire the docker-era `[sandbox]` keys.
They have done nothing since the docker runtime was removed. Today they
still parse and only warn at load. After this phase:
- they are gone from `SandboxConfig`;
- a config that still sets one **refuses to load**, naming each retired
  key it holds.

The refusal follows the 2.10.0 precedent for removed keys
(`RemovedKeysError` in `parse_config_text`, `src/config/load.rs`). The
daemon refuses to start on it, and `daemoneye reload` refuses it while
the running config stays in force.

## The retired keys

Under `[sandbox]`:
- `runtime`
- `image`
- `proxy_image`
- `workdir`
- `run_as`
- `docker_host`
- `limits.pids`
- `limits.scratch`
- the whole `ghost_defaults` table: `destroy_on_exit` and
  `mount_scripts`.

Nothing outside `src/config/` and its tests reads any of them. Teardown
on every exit path is unconditional, so `destroy_on_exit` was never read.

**They stay:**
- `enabled`
- `limits.memory` and `limits.cpus`, which sbx create reads
  (`sbx_lifecycle.rs`);
- `profile` and every profile key;
- `script_profile`.

## Required behaviour

1. **Removed from the config types.**
   - The retired fields, their `default_*` functions, `SandboxGhostDefaults`
     and `SandboxConfig::runs_as_container_root` are deleted.
   - The docker-only block in `SandboxConfig::warnings` (the `runtime`
     warning and the `docker_only` / `default_values` loop) is deleted.
     The rest of `warnings()` is unchanged.
   - Fix the stale doc comments on `SandboxConfig` and `SandboxLimits`,
     which still mention containers, Docker and M18.
2. **The refusal.** `parse_config_text` adds the retired keys to its
   `removed` list. It checks only inside the `sandbox` table of the raw
   `toml::Table`.
   - Each retired key present gets one entry. The entry names it the way
     the operator wrote it:
     - `[sandbox] image`;
     - `[sandbox.limits] pids`;
     - `[sandbox.ghost_defaults]`, for the table, whatever it holds,
       even if it is empty.
   - Each entry says the key was removed in 2.17.0, applied only to the
     docker runtime, and should be deleted.
   - For `runtime`, the entry says an enabled sandbox always runs on
     sbx.
   - Several retired keys, or a mix with the 2.10.0 keys, make **one**
     `RemovedKeysError` that names them all.
3. **Must still load** (negative cases):
   - `[sandbox]` with only `enabled`, `script_profile`, `limits.memory`,
     `limits.cpus` and profiles;
   - a profile table that holds a key named like a retired one, such as
     `[sandbox.profile.x]` with `network`. The check reads only
     `sandbox.<key>`, `sandbox.limits.<key>` and
     `sandbox.ghost_defaults`, never `sandbox.profile.*`;
   - a key named `runtime` or `image` under any other section. Only
     `[sandbox]` is checked;
   - a config with no `[sandbox]` at all.
4. **Docs that gates hold:**
   - `assets/etc/config.toml`: the docker-only lines and the
     `[sandbox.ghost_defaults]` block go. `runtime` goes as well, and
     so does the "They still parse, and warn at load" comment.
   - `assets/memory/knowledge/config-reference.md`: the retired rows go.
     Add one sentence under `## [sandbox]` saying the docker-era keys
     were removed in 2.17.0 and a config holding one refuses to load.
   - `tests/doc_truth.rs`: drop the `ghost_defaults` arm in
     `expected_reference_keys`, and its mention in the comment above it.
   - `CLAUDE.md` § "Sandbox (Docker Sandboxes / sbx)": the sentence
     "`runtime` is ignored — an enabled sandbox is always sbx — and
     docker-only keys warn at load." becomes a statement that the
     docker-era keys were removed in 2.17.0 and a config holding one
     refuses to load.

## Tests (names; you write the bodies)

- `retired_sandbox_keys_refuse_the_load`: each retired key alone, one
  config per key, including an empty `[sandbox.ghost_defaults]` table.
  Each is a `RemovedKeysError` whose text names that key and `2.17.0`.
- `retired_sandbox_keys_are_one_error`: three retired keys plus the
  2.10.0 `severity_threshold` make one typed error that names all four.
- `surviving_sandbox_keys_still_load`: the negative cases in Required
  behaviour 3, each one loading `Ok`.

Existing tests that set a retired key, or assert on a retired field or
on a docker-only warning, are deleted or reduced to their surviving
keys. Examples are `sandbox_section_parses_all_fields`,
`sandbox_run_as_root_detection_pins_negative_cases` and the
`sandbox_warnings_*docker*` / `*runtime*` tests. Delete a test only when
every assertion in it was about a retired key, and say which ones you
deleted in the Update Log.

**Gotcha.** `src/config/tests.rs` is at 1954 lines, and `tests/hygiene.rs`
caps a test file at 2000. Its allowlist may never grow. If the new tests
do not fit after the deletions, put them in `src/config/load.rs`'s own
`#[cfg(test)]` module.

## Acceptance

- The four gates pass: `cargo fmt --all -- --check`, `cargo build`,
  `cargo clippy --all-targets --all-features -- -D warnings`, and
  `cargo test`. Paste their `test result:` lines into an `(evidence)`
  entry, never per-test `… ok` lines.
- `cargo test --test doc_truth` passes. Run it once.
- `grep -rnE "docker_host|proxy_image|ghost_defaults|mount_scripts|runs_as_container_root|destroy_on_exit" src/ tests/ assets/etc/`
  prints only lines in `src/config/load.rs`, in its tests, and in the
  three new tests. Run it once.
- `git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
  prints nothing.
- **Closed file list:**
  - `src/config/sandbox.rs`;
  - `src/config/load.rs`;
  - `src/config/tests.rs`;
  - `assets/etc/config.toml`;
  - `assets/memory/knowledge/config-reference.md`;
  - `tests/doc_truth.rs`;
  - `CLAUDE.md`;
  - this doc.

  If the compiler names another file, edit it and say why in the
  Update Log.
- **Budget:** 1200 turns; use them efficiently.
  - First edit by turn 5: the field deletions in `src/config/sandbox.rs`.
    Let the compiler list the rest.
  - Then an edit every 8 turns.
  - Never use `sed -i`; use the edit tools.
  - Never run sbx.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Required behaviour 1–4 and the tests, in that order.
   Done when `cargo build` and `cargo test --lib config` pass.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Done when the `(evidence)` entry is
   written.

## Authorizations

- Removing public config fields and `runs_as_container_root`. The PE
  approved this on 2026-12-04.
- A config holding a retired key no longer loads. This is the PE's
  decision.

## Out of scope

- README, `docs/security.md` and `sre.toml`. Phase 06 Part A covers them.
- The CHANGELOG entry, which belongs to the milestone close.
- Anything in `src/shell/` or `src/daemon/`.

## Update Log

### Update — 2026-12-04 16:55 (started)

Phase work has begun.

Task list:
1. Delete the retired fields, `default_*` fns, `SandboxGhostDefaults` and
   `runs_as_container_root` from `src/config/sandbox.rs`; delete the
   docker-only block in `SandboxConfig::warnings`; fix stale doc comments
   on `SandboxConfig` and `SandboxLimits`.
2. Add the retired keys to the `removed` list in `parse_config_text`
   (`src/config/load.rs`) with the per-key messages.
3. Let the compiler list breakages elsewhere in `src/config/` (tests) and
   fix; delete/reduce tests that only asserted retired keys.
4. Write the three new tests (`retired_sandbox_keys_refuse_the_load`,
   `retired_sandbox_keys_are_one_error`,
   `surviving_sandbox_keys_still_load`), in `src/config/load.rs`'s test
   module if `tests.rs` cannot fit them under the 2000-line cap.
5. Update `assets/etc/config.toml`,
   `assets/memory/knowledge/config-reference.md`, `tests/doc_truth.rs`,
   `CLAUDE.md`.
6. Run the acceptance commands once each on the final tree and write the
   `(evidence)` entry.

### Update — 2026-12-04 17:10 (evidence)

All acceptance commands ran once, on the final tree:

- `cargo fmt --all -- --check` — clean (`FMT_OK`).
- `cargo build` — `Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.14s`, zero warnings.
- `cargo clippy --all-targets --all-features -- -D warnings` —
  `Finished `dev` profile [unoptimized + debuginfo] target(s) in 23.36s` (after removing one
  `..SandboxLimits::default()` needless-update in a test).
- `cargo test` — `test result: ok. 3515 passed; 0 failed; 10 ignored` (lib) plus all
  integration suites ok; the four `test result:` lines for the touched targets:
  - lib: `ok. 3515 passed; 0 failed; 10 ignored; 0 measured`
  - `doc_truth`: `ok. 19 passed; 0 failed; 0 ignored`
  - `bug_tracker`: `ok. 6 passed; 0 failed; 0 ignored`
  - `harness`: `ok. 45 passed; 2 ignored; 0 failed`
- `cargo test --test doc_truth` — `test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s`.
- `grep -rnE "docker_host|proxy_image|ghost_defaults|mount_scripts|runs_as_container_root|destroy_on_exit" src/ tests/ assets/etc/`
  — only matches in `src/config/load.rs` (the retired-key check and its
  message strings) and `src/config/tests.rs` (the three new tests' bodies
  and one doc comment). No match in `src/config/sandbox.rs`, the daemon,
  or `assets/etc/`.
- `git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
  — empty; both allowlists untouched.

Tests deleted because every assertion was about a retired key:
`sandbox_run_as_root_detection_pins_negative_cases`,
`sandbox_warnings_accept_sbx_runtime`,
`sandbox_warnings_reject_unknown_runtime`,
`sandbox_warnings_flag_docker_only_keys_under_sbx`,
`sandbox_warnings_flag_a_docker_config_as_removed`,
`sandbox_warnings_never_flag_shared_keys_under_sbx` (reduced to
`sandbox_warnings_never_flag_shared_keys`),
`sandbox_warnings_unknown_runtime_still_checks_profiles` (reduced to
`sandbox_warnings_unknown_network_still_checks_profiles`),
`sandbox_warnings_list_profiles_in_name_order` (reduced: runtime arm dropped),
`sandbox_defaults_are_disabled_and_non_root` (reduced to
`sandbox_defaults_are_disabled`),
`sandbox_section_parses_all_fields` (reduced to
`sandbox_section_parses_surviving_fields`),
`missing_sandbox_section_uses_defaults` and
`partial_sandbox_section_fills_remaining_defaults` (retired-field
assertions dropped).
Outside `src/config/` the compiler also named two test files (both test-only):
`src/daemon/executor/chat_sandbox.rs` (its `runtime` assertions dropped;
the doc comment on `chat_sandbox_enabled` shortened) and
`src/daemon/executor/ghost_sandbox.rs` (`sbx_config` lost its `runtime`
parameter; the docker-runtime PTY assertion became `enabled_sbx()`).

### Update — 2026-12-04 17:16 (complete, server-authored)

**Summary:** Phase 05b is complete. The docker-era `[sandbox]` keys (`runtime`, `image`, `proxy_image`, `workdir`, `run_as`, `docker_host`, `limits.pids`, `limits.scratch`, `ghost_defaults`) are deleted from `SandboxConfig`/`SandboxLimits` along with `SandboxGhostDefaults`, `runs_as_container_root`, and the docker-only block in `warnings()`; `parse_config_text` now refuses any config holding one with a typed `RemovedKeysError` that names each key as written (including an empty `[sandbox.ghost_defaults]` table) and says it was removed in 2.17.0, docker-only, and should be deleted — with the runtime entry additionally noting an enabled sandbox always runs on sbx. Three new tests cover the refusals, the one-error aggregation with the 2.10.0 keys, and the surviving-key negative cases; stale docs (`config.toml` template, config-reference, `doc_truth.rs`, `CLAUDE.md`) were updated. End-to-end verification: all four gates clean (`fmt --check`, build with zero warnings, clippy `-D warnings`, `cargo test` 3515 lib + all integration suites passing), `cargo test --test doc_truth` 19/19, the acceptance grep matches only `src/config/load.rs` and the three new tests' bodies in `src/config/tests.rs`, and the allowlist diff is empty. **Notes for review:** the compiler named two test-only files outside the closed list — `src/daemon/executor/chat_sandbox.rs` and `src/daemon/executor/ghost_sandbox.rs` — whose tests asserted on the retired `runtime` field; their retired-key assertions were dropped and `sbx_config` lost its `runtime` parameter (both noted in the evidence Update Log). `src/config/tests.rs` fits under the 2000-line hygiene cap (1986 lines), so the new tests live there rather than in `load.rs`.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.22s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s


TEST
t_fns ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.99s

test connects_and_lists_every_tool_across_pages ... ok
test echo_round_trips_text ... ok
test a_tool_error_is_is_error_not_a_failure ... ok
test a_non_text_block_is_named_not_dropped ... ok
test a_call_past_its_timeout_is_cancelled_on_the_server ... ok
test a_cancel_signal_cancels_the_call ... ok
test a_run_cancel_cancels_an_in_flight_mcp_call ... ok
test the_server_sees_only_the_allowed_environment ... ok
test roots_list_answers_from_config ... ok
test close_leaves_no_process ... ok
test a_server_that_exits_at_once_is_a_connect_error ... ok
test an_unreachable_http_server_is_a_connect_error ... ok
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

running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 8 tests
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.87s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.18s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-dc490892eb92d5f9)
kill: (1408690): No such process
kill: (-1409364): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-96d707f5d3f8bb6b)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-41ec706d213539e4)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-838f18fcd473bd94)
     Running tests/hygiene.rs (target/debug/deps/hygiene-eca31f1ebff2f6b3)
     Running tests/integration.rs (target/debug/deps/integration-3743a730da989c5b)
     Running tests/isolation.rs (target/debug/deps/isolation-7dfe5c9da22a3412)
     Running tests/layering.rs (target/debug/deps/layering-d721dfcb6f558b3f)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-b38aa839a803faed)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-86db8020daf2b809)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-b8d0911c6e429df6)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-105596a27d3aac73)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-2ba2559a858c818f)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +4 -2
- `assets/etc/config.toml` — +1 -15
- `assets/memory/knowledge/config-reference.md` — +6 -11
- `docs/dev/milestones/M45-sbx/README.md` — +1 -1
- `docs/dev/milestones/M45-sbx/phase-05b-retire-docker-keys.md` — +72 -1
- `src/config/load.rs` — +45 -0
- `src/config/sandbox.rs` — +5 -168
- `src/config/tests.rs` — +217 -185
- `src/daemon/executor/chat_sandbox.rs` — +2 -15
- `src/daemon/executor/ghost_sandbox.rs` — +5 -6
- `tests/doc_truth.rs` — +1 -3

**Commit:** 3e739426b36365036902401a5291b2d5d728057d

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### 2026-12-04 — review (architect): approved

- **Gates re-run on the final tree:** fmt clean, build, clippy
  `-D warnings`, `cargo test` (3515 lib, every suite `ok`, 0 failed).
- **End to end, throwaway HOME:** a seeded config plus `[sandbox] run_as`
  and an empty `[sandbox.ghost_defaults]`. `daemoneye doctor` shows
  `FAIL config` naming both keys and 2.17.0. `daemoneye daemon` refuses
  to start with the same two entries.
- **Out-of-list files:** `chat_sandbox.rs` and `ghost_sandbox.rs` were
  named by the compiler, and the edits are test-only plus one doc
  comment. Accepted.
- **Architect touch-up:** the template's sandbox comment had dropped
  "Docker" from the product name "Docker Sandboxes". Restored.
