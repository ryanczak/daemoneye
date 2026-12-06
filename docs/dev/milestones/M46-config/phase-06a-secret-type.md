# Phase 06a — secret-type: `Secret` for `models.<n>.api_key` and `webhook.secret`

**Milestone:** M46 — Configuration management
**Status:** done
**Drafted:** 2026-12-05
**Depends on:** 05b (done)
**Estimated diff:** about +400 / −60 lines
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-05 — todo → in-progress (dispatched).
- 2026-12-05 — in-progress → review (executor complete, commit 098b6b1d).
- 2026-12-05 — review → done (approved first try).

## Goal

Two config keys hold secret values as plain `String`s:
- `models.<n>.api_key`;
- `webhook.secret`.

Design § 3.3 gives them a `Secret` value type. It takes one of three
forms, and its `Debug` and `Serialize` never print the value. This phase
adds the type and moves those two keys onto it. Phase 06b moves the MCP
http headers and bearer token.

## Required behaviour

1. **`Secret` in a new `src/config/secret.rs`**, re-exported from
   `src/config/mod.rs`. It deserializes from three forms:
   - **A string**, for example `api_key = "sk-…"`: a literal. Its value
     is the string itself.
   - **`{ env = "NAME" }`**: the value is the variable `NAME` in the
     daemon's environment. It is read **when it is used**, not at load,
     so parsing never reads the environment. An unset variable gives
     `""`, the same as an unset provider variable today.
   - **`{ file = "PATH" }`**: the file's content, read **at load**, with
     trailing whitespace trimmed.
     - `PATH` is either absolute or starts with `~/`, which is expanded
       against `HOME`. A relative path is a parse error.
     - A file that is missing, unreadable or empty after trimming is a
       parse error naming the path.

   Every parse error goes through the existing diagnostic machinery, so
   the `Error` names the key, for example `models.default.api_key`.
   A table with no keys, with both `env` and `file`, or with any other
   key is an error naming the forms allowed. `env = ""` and `file = ""`
   are errors too.
   - **`expose(&self) -> String`** returns the value: the literal, the
     file's content, or `std::env::var(NAME).unwrap_or_default()`.
     Nothing else returns the value.
   - **`Debug`** prints only the source: `Secret(literal)`,
     `Secret(env NAME)` or `Secret(file PATH)`.
   - **`Serialize`:**
     - `env` and `file` serialize as the table they were written as, so
       they round-trip.
     - A literal serializes as the string `"<secret:HEX>"`, never the
       value. `HEX` is a hash of the value keyed by a per-process
       random key: one `std::collections::hash_map::RandomState` in a
       `OnceLock`, written as 16 hex digits.
     - So a changed literal changes the reload diff inside one daemon,
       and the digest means nothing outside that process.
     - The `"<secret:…>"` string still parses, as a literal, so a
       serialized `Config` stays parseable. Never write it to a file.
2. **The two keys:**
   - **`ModelEntry.api_key: Option<Secret>`.**
     - Absent means the provider's environment variable, as today.
       `resolve_api_key` returns `expose()` when the key is set.
     - **Empty-string compatibility:** `api_key = ""` still parses and
       means absent (`None`). The seeded `assets/etc/config.toml` and
       existing user files carry it. A `deserialize_with` helper in
       `secret.rs` maps an empty literal to `None`.
     - Serialize skips `None`.
   - **`WebhookConfig.secret: Option<Secret>`.**
     - Absent or `""` (the same helper) means no auth.
     - Every reader works on the exposed value, `""` when absent:
       - `is_authorized` and `validate_webhook_bind`
         (`src/daemon/webhook/server.rs`);
       - the reload's webhook rules (`src/config/handle.rs`);
       - the startup no-auth log (`src/daemon/startup_tasks.rs`);
       - the validation in `src/config/types.rs`.
     - The hand-written `Debug` for `WebhookConfig` keeps its
       `""`/`<redacted>` shape, or derives it now that `Secret`'s
       `Debug` is safe; either is fine.
3. **A literal in a readable file:** when `config.toml`'s mode has any
   group or other bit (`mode & 0o077 != 0`), `Config::check_file` adds
   one `Warning` for each literal `Secret` in the loaded config.
   - The warning sits at that key and suggests `{ env = … }` or
     `{ file = … }`, or `chmod 600`.
   - `check_config_text`, which has no file, adds none.
   - Put the walk (`Config` → the key paths of its literal secrets) in
     `secret.rs`, with a line or two in `check_file`.
4. **No other behaviour changes.** The reload still rotates
   `webhook.secret` and still refuses to empty it on an exposed
   listener. Each key's value still reaches its client unchanged.

## Tests (names; you write the bodies)

In `src/config/secret.rs`'s tests, prefix `config_secret_`. That prefix
appears nowhere in the tree today.

- `config_secret_forms_parse`: each of the three forms parses to its
  source. A literal's `expose()` is its string. A file's `expose()` is
  the file's content, trimmed: write it under `crate::test_home()`,
  taken once.
- `config_secret_env_is_read_at_use`: `{ env = "NAME" }` for a variable
  that nothing sets (a unique name, so no `set_var` is needed) parses,
  and `expose()` is `""`. Parsing it does not fail.
- `config_secret_bad_shapes_are_refused`: each of these is a parse error
  naming the problem:
  - `{}`;
  - `{ env = "A", file = "/x" }`;
  - `{ envv = "A" }`;
  - `{ env = "" }`;
  - `{ file = "relative/path" }`;
  - a missing file;
  - an empty file.
- `config_secret_never_prints_the_value`: for a literal
  `"hunter2-value"`, neither `format!("{:?}")` nor `toml::to_string` /
  `serde_json::to_string` of the secret, nor of a `ModelEntry` and a
  `WebhookConfig` holding it, contains `hunter2-value`.
- `config_secret_serializes_as_it_parses`:
  - the `env` and `file` forms serialize back to the same table, and
    re-parse equal;
  - two literals with different values serialize differently, and the
    same literal serializes the same within one process.
- `config_secret_empty_literal_is_absent`: `api_key = ""` and
  `[webhook] secret = ""` parse to `None`.
- `config_secret_literal_in_readable_file_warns`: under
  `crate::test_home()`, write a `config.toml` with a literal `api_key`.
  - At mode `0o644`, `Config::check_file()` has a `Warning` at
    `models.default.api_key`.
  - At mode `0o600`, it has none.
  - The `{ env = … }` form has none at either mode.

**Existing tests:** update every test that built `api_key: String` or
`secret: String` to the `Option<Secret>` form. Delete none and weaken
none: a webhook test that checked a literal secret still checks it,
through `Secret`.

## Acceptance criteria

- **The four gates pass:**
  - `cargo fmt --all -- --check`
  - `cargo build`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo test`

  Paste the `test result:` lines into an `(evidence)` entry, never
  per-test `… ok` lines.
- `cargo test --lib -- config_secret_` runs 7 tests, and all pass. It
  runs 0 today. Run it once.
- `grep -n "pub api_key: String\|pub secret: String" src/config/models.rs src/config/types.rs`
  prints nothing. It prints 2 lines today. Run it once.
- `git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt Cargo.toml docs/architecture.md CLAUDE.md CHANGELOG.md`
  prints nothing. Run it once.
- **Closed file list:**
  - `src/config/secret.rs` (new) and `src/config/mod.rs`;
  - `src/config/models.rs`, `src/config/types.rs`, `src/config/load.rs`
    (`check_file`) and `src/config/handle.rs`;
  - `src/daemon/webhook/server.rs` and `src/daemon/startup_tasks.rs`;
  - `src/ai/backends/*.rs`, only if a client took `api_key` straight
    from the entry;
  - any test file the compiler names for the type change, plus
    `assets/etc/config.toml` comments, if a comment describes
    `api_key`/`secret` as a plain string;
  - this doc.

  Name any other file in the Update Log, with the reason.
- **Budget:** 1200 turns (`max_turns`); use them efficiently.
  - **First edit by turn 3:** create `src/config/secret.rs` with the
    `Secret` enum and its `mod`/re-export lines.
  - **Then, in order:**
    1. `Deserialize`, `Debug`, `Serialize` and `expose`;
    2. the seven tests, until they pass;
    3. change the two fields, and follow `cargo build`'s errors one at a
       time;
    4. the `check_file` warning.
  - Make an edit at least every 8 turns. Work compiler-first. Do not
    survey callers before the compiler names them.
  - **Never use `sed -i`.**
  - Gate test-only imports with `#[cfg(test)]`; the post-write lint hook
    strips them otherwise.
  - Keep every function under 150 lines.
  - **Never add a line to `tests/hygiene_allowlist.txt`.** If a file
    goes over its cap, move code into `secret.rs`.
- **Gotchas:**
  - Serialize must round-trip for `env` and `file`. Phases 04a2 and 04b1
    were both bounced for serialize-side mistakes.
  - A `#[serde(flatten)]` cannot be combined with `deny_unknown_fields`.
    Use a hand-written visitor, or the `try_from`/`into` TOML-facing
    struct pattern that `SecretSource` in `src/config/sandbox.rs` uses.
  - `crate::test_home()` is not re-entrant: take it once per test.
  - Never print or log a secret value. Never put one in an error
    message.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement `Secret`.** Required behaviour 1 and its tests. Done when
   `cargo test --lib -- config_secret_` passes the tests that need only
   the type.
3. **Move the keys.** Required behaviour 2. Done when `cargo build`
   passes and the field grep prints nothing.
4. **The readable-file warning.** Required behaviour 3. Done when
   `config_secret_literal_in_readable_file_warns` passes.
5. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
6. **Capture the evidence.** Write the `(evidence)` entry, then set
   **Status** to `review`.

## Authorizations

- The `Secret` type and its three forms. The PE approved this on
  2026-12-04: design § 3.3.
- Empty-string compatibility (`""` means absent). This is an architect
  decision: the seeded config writes `api_key = ""`.

## Out of scope

- The MCP http headers and bearer token (phase 06b).
- `config show` naming a secret's source (phase 08a).
- Setting secrets from the chat (phase 08d).
- sbx sandbox secrets (`SecretSource`), which are untouched.
- Masking-filter changes.
- New dependencies.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-05 22:55 (started)

Work has begun. Numbered task list:

1. Implement `Secret` in `src/config/secret.rs` (`mod` + re-export in
   `src/config/mod.rs`): the three parse forms, `expose()`, `Debug`,
   `Serialize`.
2. The seven `config_secret_*` tests in `secret.rs`, until they pass.
3. Move the two keys: `ModelEntry.api_key: Option<Secret>` and
   `WebhookConfig.secret: Option<Secret>` with the empty-literal→`None`
   helper; follow the compiler through every reader (handle.rs reload,
   webhook server, startup_tasks, doctor, cost, tests).
4. The `check_file` readable-file warning for literal secrets, walked from
   `secret.rs`.
5. Run each acceptance-criteria command once on the final tree.
6. Capture the `(evidence)` entry.

### Update — 2026-12-05 (end-to-end verification)

**Command output tails** (full transcripts in `.rexymcp/evidence/`):

- `cargo fmt --all -- --check` — clean.
- `cargo build` — `Finished \`dev\` profile … in 0.16s`, zero warnings.
- `cargo clippy --all-targets --all-features -- -D warnings` — `Finished …
  in 0.19s`.
- `cargo test` — `3602 passed; 0 failed; 10 ignored` (lib) plus every
  integration suite green: `13 passed`, `14 passed; 1 ignored`,
  `16 passed`, `19 passed`, `45 passed; 2 ignored`, `8 passed` (×2),
  `6 passed`, `2 passed`, `29 passed`, `1 passed` (the new
  `tests/secret_file_warning.rs`).
- `cargo test --lib -- config_secret_` — `7 passed; 0 failed`.
- `grep -n "pub api_key: String\|pub secret: String"
  src/config/models.rs src/config/types.rs` — no matches (exit 1).
- `git diff --stat -- tests/hygiene_allowlist.txt
  tests/layering_allowlist.txt Cargo.toml docs/architecture.md CLAUDE.md
  CHANGELOG.md` — empty.

**End-to-end verification** (transcript: `.rexymcp/evidence/e2e.txt`):

- **Positive control, real binary:** `target/debug/daemoneye doctor`
  against a temp HOME whose `config.toml` sets `bad_key_zzz = 1` fails the
  config row: `FAIL  config: 1 error: …models.default.bad_key_zzz: unknown
  key …`. The measurement can fail.
- **Real daemon reload (pidfile pid confirmed `daemoneye`, alive):**
  `api_key = { file = "~/key.txt" }` reloads live — `applied (1 key):
  models.default.api_key`; the same reload **refuses** an unknown key, and
  `grep -c "sk-literal-e2e\|sk-from-file-e2e"` over the daemon log is 0 —
  no secret value is ever logged.
- **Literal-secret warning, real artifact:** `tests/secret_file_warning.rs`
  drives production `Config::check_file` over a real `config.toml` in a
  real `~/.daemoneye/etc/` tree: at `0o644` it emits the
  `models.default.api_key` warning; at `0o600` it emits none.
- **Observation, for review:** through the CLI, `main()` runs
  `Config::ensure_dirs()` before every command, and `ensure_dirs`'s
  `lockdown_permissions` re-chmods `config.toml` to `0600` — so a user's
  relaxed mode is corrected before `check_file` sees it, and the warning is
  only observable through `check_file` itself (the pinned surface). This is
  pre-existing lockdown behavior, untouched this phase.

**Files outside the closed list:** `src/cost.rs` (a test fixture built
`api_key: String::new()`), `tests/isolation.rs` (two fixtures built
`api_key: "test-key".to_string()`), and `tests/secret_file_warning.rs`
(new integration test driving the real `check_file`). Both are on the
compiler's named-list for the type change; the last is the E2E harness.

### Update — 2026-12-06 00:15 (complete, server-authored)

**Summary:** Phase 06a is complete and committed (`feat: add Secret config value type…`, 14 files, +680/−40). `src/config/secret.rs` adds the `Secret` enum — literal, `{ env = "NAME" }` (read at use), `{ file = "PATH" }` (read at load, `~/`-expanded, trailing whitespace trimmed) — with a hand-written visitor that rejects empty/unknown/ambiguous tables, `expose()` as the only value outlet, a value-free `Debug` (`Secret(literal)`/`Secret(env NAME)`/`Secret(file PATH)`), and round-tripping `Serialize` for `env`/`file` while literals serialize as a 16-hex-digit per-process-keyed digest. Both keys moved to `Option<Secret>` via an `empty_literal_is_absent` deserializer (`api_key = ""` still means absent); every reader (reload webhook rules, webhook server auth/bind validation, startup no-auth log, doctor, tests) now works on the exposed value. `Config::check_file` emits one `Warning` per literal secret when the file's mode has group/other bits, with the walk in `secret.rs`.

**Notes for review**

- **End-to-end verification passed with positive controls** (transcript quoted in the phase's `(evidence)` entry): a real-daemon reload applies `api_key = { file = "~/key.txt" }` live, refuses an unknown key, and greps zero secret values from the daemon log; `tests/secret_file_warning.rs` drives production `Config::check_file` on a real config.toml — warns at `0o644`, silent at `0o600`. All four gates green; `cargo test --lib -- config_secret_` = 7 passed; both pinned greps empty; no allowlist/manifest/doc changes.
- **Observation, not a deviation:** `main()`'s pre-existing `ensure_dirs()` lockdown re-chmods `config.toml` to `0o600` before any CLI command's `check_file`, so the new warning is only observable through `check_file` itself (the pinned surface) in production — noted in the evidence entry in case the PE wants lockdown ordering revisited in a later phase.
- Files outside the closed list, all compiler-named for the type change: `src/cost.rs` and `tests/isolation.rs` test fixtures, plus the new `tests/secret_file_warning.rs` E2E harness.
- Phase doc and milestone README status remain `in-progress`; no `(complete)` entry was written — the server owns the completion tail.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


TEST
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


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.08s


running 8 tests
test gate_catches_a_chained_write ... ok
test gate_catches_an_abbreviated_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.04s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-2fc6d99e43d026cd)
kill: (3238766): No such process
kill: (-3239455): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-f7df448ec5be2dc6)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-ae3420df32c2dad7)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-1a60ca35ee33184d)
     Running tests/hygiene.rs (target/debug/deps/hygiene-f77ef73801891215)
     Running tests/integration.rs (target/debug/deps/integration-9bb7c5d8ae49972a)
     Running tests/isolation.rs (target/debug/deps/isolation-5ef9c537eec359c4)
     Running tests/layering.rs (target/debug/deps/layering-068b7d52ff61a0f5)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-704910859f040052)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-7db9902b11d0b9cc)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-0abb39406599f01e)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-936c335a43eb17b7)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-171bee54eb17062c)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-129cdb9bec37cb5d)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M46-config/README.md` — +1 -1
- `docs/dev/milestones/M46-config/phase-06a-secret-type.md` — +67 -1
- `src/config/handle.rs` — +9 -5
- `src/config/load.rs` — +35 -1
- `src/config/mod.rs` — +2 -0
- `src/config/models.rs` — +11 -11
- `src/config/secret.rs` — +470 -0
- `src/config/tests.rs` — +2 -2
- `src/config/types.rs` — +9 -9
- `src/cost.rs` — +1 -1
- `src/daemon/startup_tasks.rs` — +9 -2
- `src/daemon/webhook/server.rs` — +21 -5
- `tests/isolation.rs` — +2 -2
- `tests/secret_file_warning.rs` — +41 -0

**Commit:** 098b6b1d9382164a282fd3345b6fee50549fd343

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-05

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** three files outside the closed list, all named in
  the Update Log. `src/cost.rs` and `tests/isolation.rs` are fixtures the
  compiler named for the type change. `tests/secret_file_warning.rs` is a
  new integration test that mostly duplicates
  `config_secret_literal_in_readable_file_warns` through the public API.
  It is harmless, so I accepted it.
- **Calibration:**
  - The executor's end-to-end runs leaked four temp-HOME daemons
    (`target/debug/daemoneye daemon`, HOME `/tmp/tmp.*`, started
    16:03–16:04). Review stopped each one with `daemoneye stop` under its
    own HOME. A spec that asks for a real-daemon e2e should require
    `pgrep -af '^target/debug/daemoneye daemon'` to print nothing at the
    end.
  - The executor's evidence entry is titled `(end-to-end verification)`,
    not `(evidence)`. It paraphrases the `test result:` counts instead of
    pasting the lines. The server-authored entry carries the real tails.
- **Reviewer re-run:** all four gates pass. The lib suite has 3602 passed
  and 0 failed; every integration suite is green.
  `cargo test --lib -- config_secret_` runs 7 and all 7 pass. The field
  grep prints nothing. The allowlists, `Cargo.toml`, `CLAUDE.md`,
  `docs/architecture.md` and `CHANGELOG.md` are unchanged.
- **Mutations** (each run on the tree, then restored with `cp`; the tree
  was clean afterwards):
  - A literal serialized as its value: `config_secret_never_prints_the_value`
    fails.
  - `Debug` printing the literal: the same test fails.
  - The file form serialized as its content instead of its path:
    `config_secret_serializes_as_it_parses` fails.
- **Observations for the PE (no action this phase):**
  - `main()`'s `ensure_dirs` lockdown re-chmods `config.toml` to `0600`
    before any CLI command runs. The readable-file warning therefore shows
    only when something calls `check_file` directly (the daemon's own
    reload path does).
  - `{ file = … }` serializes as its path. A reload after the file's
    *content* changes applies the new value but does not list
    `models.<n>.api_key` under `applied`. This follows the spec; 08a
    (`config show` sources) may want to account for it.
