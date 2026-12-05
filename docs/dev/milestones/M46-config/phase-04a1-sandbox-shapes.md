# Phase 04a1 — sandbox-shapes: the profile's network and cloud keys nest

**Milestone:** M46 — Configuration management
**Status:** in-progress
**Drafted:** 2026-12-05
**Depends on:** 03b2 (done)
**Estimated diff:** about +350 / −250 lines
**Tags:** language=rust, kind=refactor, size=m

## Status history

- 2026-12-05 — todo → in-progress (executor started; task breakdown in the Update Log).

## Goal

A sandbox profile (`[sandbox.profile.<name>]`, `SandboxProfile` in
`src/config/sandbox.rs`) holds keys that only matter in some modes:
- `proxy_allow` and `proxy_deny` only matter when `network = "proxy"`;
- `ttl` and `cloud_size` only matter when `location = "cloud"`.

Design § 3.1, "Conditional keys nest", makes each of those a shape the
type checks:

```toml
[sandbox.profile.researcher]
network = "none"                                                 # the default
network = "proxy"                                                # proxy, no extra rules
network = { proxy = { allow = ["api.github.com"], deny = [] } }  # proxy with rules
cloud   = { ttl = "2h", size = "small" }   # present = cloud, absent = local
```

The secret sources (`[[sandbox.profile.<name>.secrets]]`) are phase 04a2,
not this one.

## Required behaviour

1. **`network` becomes `SandboxNetwork`**, an enum in
   `src/config/sandbox.rs`:
   - `None`, the default;
   - `Proxy(ProxyRules)`, where `ProxyRules { allow: Vec<String>, deny:
     Vec<String> }` has both lists defaulting to empty and sets
     `deny_unknown_fields`.

   **Deserialize is hand-written**, as a visitor:
   - the string `"none"` → `None`;
   - the string `"proxy"` → `Proxy` with empty lists;
   - a table with exactly one key, `proxy`, whose value deserializes as
     `ProxyRules` → `Proxy(rules)`;
   - anything else (another word, another key, two keys) →
     `de::Error::custom`. The message contains
     ``expected "none", "proxy" or { proxy = { allow = [...], deny = [...] } }``.

   That custom message reaches the 03a value-error path, as
   `ConfigDuration`'s does, so the diagnostic carries the key's path
   (`sandbox.profile.<name>.network`).

   **Serialize:** `None` → `"none"`, and `Proxy` → `{ proxy = { allow,
   deny } }`.
2. **`cloud: Option<CloudProfile>`** replaces `location`, `ttl` and
   `cloud_size`.
   - `CloudProfile { ttl: ConfigDuration, size: CloudSize }` sets
     `deny_unknown_fields`. `ttl` defaults to `"1h"` and `size` to
     `small`.
   - A present table means the profile is cloud, and `cloud = {}` is valid.
     An absent table means local.
3. **A zero cloud ttl is a load `Error`.**
   - Its path is `sandbox.profile.<name>.cloud.ttl`, and its message
     contains `a cloud sandbox needs a deadline`.
   - It joins the `[sandbox]` diagnostics. `SandboxConfig::warnings` /
     `diagnostics` decide the path and severity from the message today;
     keep that pattern.
4. **`ConfigDuration::sbx_ttl()`** goes in `src/config/units.rs`. It
   renders a duration in the `--ttl` shape sbx accepts:
   - `<n>h<n>m<n>s` groups, with zero groups left out and never a `d`;
   - so `"1d"` → `"24h"`, `"1h30m"` → `"1h30m"`, `"90s"` → `"1m30s"`, and
     `"2h"` → `"2h"`.

   `cloud_plan` (`src/shell/sbx.rs`) sends `sbx_ttl()` as the ttl.
5. **Consumers follow the types**; the compiler names each one.
   - **`network_plan`** matches on `SandboxNetwork`, and its lists are
     trimmed as today.
   - **`cloud_plan`** returns `Ok(None)` when there is no `cloud` table. A
     zero ttl is still refused there, as a backstop.
   - **`ttl_has_deadline` is deleted**, and so is its re-export.
   - **The startup check** `p.location == "cloud"`
     (`src/daemon/executor/sbx_lifecycle.rs`) becomes `p.cloud.is_some()`.
   - **Kept as they are:** the `network = "proxy"` warning about the
     global sbx policy, and every other `[sandbox]` warning.
   - **Removed:** the warnings for an invalid `network` or `location`
     word, which are now load errors.
6. **The five old keys are refused.**
   - `proxy_allow`, `proxy_deny`, `location`, `ttl` and `cloud_size` under
     `sandbox.profile.<name>` each give exactly one `Error`, at its own
     path.
   - **Put them in `src/config/key_changes.rs`** (the removed/renamed key
     tables). Add a loop over `sandbox.profile.<name>` entries beside the
     existing `mcp.servers.<name>.timeout_secs` loop in
     `renamed_key_diagnostics`, which iterates a name-keyed map. Do not
     add a second reporting mechanism.
   - Each message contains `was removed in 2.18.0`, so `into_config`
     makes it a `RemovedKeysError`. It also names the new form:
     - `proxy_allow` / `proxy_deny` → ``network = { proxy = { allow = [...] } }``
       (or `deny`);
     - `location` → ``a profile is cloud when it has a cloud = { … } table``;
     - `ttl` → ``cloud = { ttl = "1h" }``;
     - `cloud_size` → ``cloud = { size = "small" }``.
7. **Docs, seeds and fixtures:**
   - `assets/etc/config.toml`'s commented profile example;
   - `assets/memory/knowledge/config-reference.md`. Keep **one row per
     `SandboxProfile` field**: `…network` and `…cloud`, with the nested
     forms described in the range cell. `tests/doc_truth.rs` derives the
     rows from the struct fields, so do not edit it, and do not add
     `…cloud.ttl` rows (they would be phantom keys);
   - the README's sandbox profile keys;
   - `assets/prompts/sre.toml` (the `location = "cloud"` mention);
   - `docs/security.md` (the `proxy_allow` / `location` / `ttl`
     paragraph);
   - every test fixture, including `tests/sbx_live.rs` and
     `tests/sbx_cloud_live.rs`. These compile in plain `cargo test`, but
     **never run them**.

   **Do not edit** `CLAUDE.md` or `docs/architecture.md`; they are fixed
   at the milestone close.

## Tests (names; you write the bodies)

In `src/config/sandbox.rs`'s tests. Each goes through `check_config_text`
or `toml::from_str::<Config>`, as stated:

- `profile_shape_network_forms_parse`:
  - through `toml::from_str::<Config>`:
    - `"none"` → `None`;
    - `"proxy"` → `Proxy` with empty lists;
    - `{ proxy = { allow = ["a.example"], deny = ["b.example"] } }` gives
      those lists;
    - `{ proxy = {} }` → `Proxy` with empty lists;
    - an absent `network` → `None`.
- `profile_shape_network_unknown_word_is_an_error`:
  - through `check_config_text`, `network = "open"` gives exactly one
    `Error`, at `sandbox.profile.ci.network`;
  - its message contains `"none", "proxy"`.
- `profile_shape_cloud_table_makes_a_profile_cloud`:
  - through `sbx::cloud_plan`:
    - no table → `Ok(None)`;
    - `cloud = {}` → ttl `"1h"` and the `small` shape;
    - `cloud = { ttl = "2h", size = "micro" }` → `"2h"` and the micro
      shape.
- `profile_shape_cloud_zero_ttl_is_an_error`:
  - `cloud = { ttl = "0s" }` gives exactly one `Error`, at
    `sandbox.profile.ci.cloud.ttl`.
- `profile_shape_cloud_ttl_renders_for_sbx`:
  - the four `sbx_ttl` examples in Required behaviour 4, plus `"45m"` →
    `"45m"`.
- `profile_shape_moved_profile_keys_are_refused`:
  - each of the five old keys alone, under `[sandbox.profile.ci]`, gives
    exactly one `Error` in total;
  - the Error is at `sandbox.profile.ci.<key>`, and its message contains
    `2.18.0` and the new form's text;
  - `into_config` returns an error that downcasts to `RemovedKeysError`.
- `profile_shape_unknown_cloud_key_is_refused`:
  - `cloud = { sizee = "small" }` gives an `Error` at
    `sandbox.profile.ci.cloud.sizee`, whose message suggests `size`.

**The unknown-key sweep** (`every_config_table_refuses_an_unknown_key`,
`src/config/unknown_key.rs`) must reach the new tables. Its fixture's
sandbox profile gains `cloud = {}` and `network = { proxy = {} }`, and
the sweep probes `…cloud` and `…network.proxy`. The sweep's mutation
check still holds: removing `deny_unknown_fields` from `CloudProfile`
fails it.

**Existing tests:**
- Fixtures move to the new shapes.
- A test that fed an unrepresentable value (an unknown `network` or
  `location` word to `network_plan` / `cloud_plan`, or a ttl of `"none"`
  to `cloud_plan`) is replaced by the load-error test that now covers it.
  Name each replacement in the Update Log.
- `an_unknown_cloud_size_is_a_load_error_at_its_path` and the
  `unknown_key.rs` `cloud_size = "huge"` test move to `cloud = { size =
  "huge" }` at path `sandbox.profile.ci.cloud.size`.
- No other test is deleted or weakened.

## Acceptance criteria

- **The four gates pass:**
  - `cargo fmt --all -- --check`
  - `cargo build`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo test`

  Paste the `test result:` lines into an `(evidence)` entry, never
  per-test `… ok` lines.
- `cargo test --lib -- profile_shape_` runs 7 tests, and all pass. It runs 0
  today. Run it once.
- `grep -nE "pub (network: String|proxy_allow:|proxy_deny:|location:|ttl: String|cloud_size:)" src/config/sandbox.rs`
  prints nothing. It prints 6 lines today. Run it once.
- `grep -rn "ttl_has_deadline" src tests` prints nothing. Run it once.
- `grep -rnE "location ?== ?\"cloud\"|\.location\.as_str\(\)" src` prints
  nothing. Run it once.
- `grep -cE "proxy_allow|proxy_deny|cloud_size|location = " assets/etc/config.toml assets/memory/knowledge/config-reference.md assets/prompts/sre.toml docs/security.md`
  prints `0` for each. Run it once.
- `git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt Cargo.toml docs/architecture.md CLAUDE.md tests/doc_truth.rs`
  prints nothing. Run it once.
  - `src/shell/sbx.rs` is allowlisted at 953 production lines, and its
    count may not grow. Put new helpers in `src/config/`, not there.
- **Closed file list:**
  - `src/config/sandbox.rs`, `units.rs`, `mod.rs`, `unknown_key.rs` and
    `key_changes.rs`;
  - `src/shell/sbx.rs`;
  - `src/daemon/executor/sbx_lifecycle.rs`, `ghost_sandbox.rs`,
    `chat_sandbox.rs`, `sbx_tests.rs` and `ghost_sandbox_cloud_tests.rs`;
  - `src/config/tests.rs`;
  - `tests/sbx_live.rs` and `tests/sbx_cloud_live.rs`;
  - `assets/etc/config.toml`,
    `assets/memory/knowledge/config-reference.md`,
    `assets/prompts/sre.toml`, `docs/security.md` and `README.md`;
  - any other file the compiler names (name each in the Update Log);
  - this doc.
- **Budget:** 1200 turns (`max_turns`); use them efficiently.
  - **First edit by turn 3:** add `SandboxNetwork` and `ProxyRules` to
    `src/config/sandbox.rs`.
  - **Edit order:**
    1. the network type and its deserializer;
    2. swap the field, run `cargo build`, and fix what it names;
    3. `CloudProfile` and `sbx_ttl`;
    4. swap the cloud fields, then build and fix;
    5. the zero-ttl diagnostic;
    6. the moved-key rows;
    7. the tests;
    8. the fixtures (`cargo test` finds them);
    9. the docs.
  - Make an edit at least every 8 turns. Work compiler-first. Do not
    survey callers or search git history.
  - **Never use `sed -i`**; use the edit tools.
  - The post-write lint hook strips imports that only tests use, so gate
    test-only imports with `#[cfg(test)]`.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Required behaviour 1–6 and the tests. Done when
   `cargo build` passes and `cargo test --lib -- profile_shape_` runs 7 tests, all
   passing.
3. **Docs and fixtures.** Required behaviour 7. Done when
   `cargo test --test doc_truth` and `cargo test --lib` pass.
4. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
5. **Capture the evidence.** Done when the `(evidence)` entry is
   written.

## Authorizations

- Retyping and renesting the five profile keys, and refusing the old
  names. The PE approved this on 2026-12-04: design § 3.1 and README
  decision 3, "backward compatibility is not a goal".
- Deleting `ttl_has_deadline`.
- Editing `README.md`, `assets/prompts/sre.toml` and `docs/security.md`
  for these keys.

## Out of scope

- The secret sources (phase 04a2).
- The MCP transports and model providers (phase 04b).
- `CLAUDE.md` and `docs/architecture.md` (the milestone close).
- New dependencies.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-05 15:40 (started)

**Executor started.** Task breakdown:

1. Add `SandboxNetwork` + `ProxyRules` (with the hand-written
   deserialize/serialize) and swap the `network` field; fix `network_plan`.
2. Add `CloudProfile { ttl: ConfigDuration, size: CloudSize }` and swap
   `location`/`ttl`/`cloud_size` for `cloud: Option<CloudProfile>`; fix
   `cloud_plan`, `sbx_lifecycle`'s startup check.
3. Add `ConfigDuration::sbx_ttl()` in `src/config/units.rs`; use it in
   `cloud_plan`.
4. The zero-cloud-ttl diagnostic joins `SandboxConfig::warnings`/
   `diagnostics` (path from the message, as today); `cloud_plan` keeps a
   backstop refusal.
5. The five moved keys go into `src/config/key_changes.rs`, in a loop over
   `sandbox.profile.<name>` beside `renamed_key_diagnostics`'s
   `mcp.servers.<name>` loop.
6. Rewrite the seven `profile_shape_*` tests; update existing tests (the
   unknown-key sweep fixture and probes; the moved `cloud_size` tests).
7. Fixtures: `tests/sbx_live.rs`, `tests/sbx_cloud_live.rs` (never run);
   docs: `assets/etc/config.toml`,
   `assets/memory/knowledge/config-reference.md`, `assets/prompts/sre.toml`,
   `docs/security.md`, `README.md`.
8. Gates + acceptance greps; evidence entry.

<!-- entries appended below this line -->

### Update — 2026-12-05 16:30 (end-to-end verification)

**Positive control:** the same session that ran the profile-shape checks ran the
full gate set on a tree where the old shape's tests are still present — before
the fix, `cargo test --lib` failed on
`config::tests::sandbox_proxy_without_allow_is_a_warning_diagnostic` and
`config::unknown_key::tests::unknown_value_in_a_name_map_entry`; after, all
pass. So the gate set is live.

- `cargo test --lib -- profile_shape_`:
  `test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 3564 filtered
  out; finished in 0.00s` (0 such tests before this phase).
- `grep -nE "pub (network: String|proxy_allow:|proxy_deny:|location:|ttl:
  String|cloud_size:)" src/config/sandbox.rs` → no output (6 lines before).
- `grep -rn "ttl_has_deadline" src tests` → no output.
- `grep -rnE "location ?== ?\"cloud\"|.location.as_str()" src` → no output.
- `grep -cE "proxy_allow|proxy_deny|cloud_size|location = " assets/etc/config.toml
  assets/memory/knowledge/config-reference.md assets/prompts/sre.toml
  docs/security.md README.md` → `0` for each of the five.
- `git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt
  Cargo.toml docs/architecture.md CLAUDE.md tests/doc_truth.rs` → no output.
- `src/shell/sbx.rs` is 943 lines (allowlisted at 953).
- `cargo test --lib`: `test result: ok. 3561 passed; 0 failed; 10 ignored; 0
  measured; 0 filtered out; finished in 147.63s`.
- `cargo test --test doc_truth`: `test result: ok. 19 passed; 0 failed; 0
  ignored; 0 measured; 0 filtered out; finished in 0.05s`.
- `cargo fmt --all -- --check` and `cargo clippy --all-targets --all-features
  -- -D warnings` pass; `cargo build` clean.
