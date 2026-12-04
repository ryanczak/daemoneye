# Phase 05b — retire-docker-keys: the docker-era `[sandbox]` keys are removed

**Milestone:** M45 — sbx support
**Status:** in-progress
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
