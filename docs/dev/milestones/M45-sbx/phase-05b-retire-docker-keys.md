# Phase 05b — retire-docker-keys: the docker-era `[sandbox]` keys are removed

**Milestone:** M45 — sbx support
**Status:** todo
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
