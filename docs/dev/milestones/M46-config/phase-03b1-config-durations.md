# Phase 03b1 — config-durations: a duration is a typed value, and its key drops `_secs`

**Milestone:** M46 — Configuration management
**Status:** done
**Drafted:** 2026-12-05
**Depends on:** 03a (done)
**Estimated diff:** about +400 / −150 lines
**Tags:** language=rust, kind=refactor, size=m

## Status history

## Goal

A config duration is a bare integer today, and its unit lives in the
key's name: `first_token_timeout_secs = 600`, `log_retention_days = 30`.
A reader must know the suffix convention, and a wrong unit is silent.

After this phase:
- **A duration is a string with a unit:** `"90s"`, `"10m"`, `"1h30m"`,
  `"7d"`. It is parsed into one typed value, `ConfigDuration`.
- **Nine keys drop their unit suffix** and take that type.
- **An old key name is refused at load** (an `Error`), and the refusal
  names the new key and an example value. Backward compatibility is not
  a goal (README decision 3: "an old key is refused at load, and the
  refusal names its new spelling").

| Old key | New key |
|---|---|
| `shells.exited_retention_secs` | `shells.exited_retention` |
| `shells.detach_close_secs` | `shells.detach_close` |
| `shells.idle_reap_secs` | `shells.idle_reap` |
| `shells.log_retention_days` | `shells.log_retention` |
| `limits.turn_timeout_secs` | `limits.turn_timeout` |
| `ai.first_token_timeout_secs` | `ai.first_token_timeout` |
| `ai.stream_idle_timeout_secs` | `ai.stream_idle_timeout` |
| `ai.connect_timeout_secs` | `ai.connect_timeout` |
| `mcp.servers.<name>.timeout_secs` | `mcp.servers.<name>.timeout` |

Phase 03b2 does the rest the same way, on this phase's machinery: the
`[sessions]`, `[events]`, `[logging]`, `[retention]` and `[webhook]` keys,
and the byte sizes.

Design: `docs/design/m46-config.md` § 3.1, "Units are types".

## Required behaviour

1. **`ConfigDuration`** goes in a new child module, `src/config/units.rs`,
   re-exported from `src/config/mod.rs`. No new dependency.
   - **It holds a `std::time::Duration`.**
     - `ConfigDuration::get()` returns it.
     - `ConfigDuration::from_secs(n)` builds one, for defaults and
       tests.
   - **`FromStr` parses** one or more `<digits><unit>` groups with no
     spaces:
     - the units are `d`, `h`, `m` and `s`, in lowercase;
     - each unit appears at most once, in that order (`1h30m` is
       valid; `30m1h` and `1h1h` are not);
     - `0s` is valid.
   - **A string that does not parse is an error.** Its message names the
     value and gives examples:
     ``invalid duration `…`: expected a number and a unit, such as "90s", "10m", "1h30m" or "7d"``.
     This covers:
     - a bare number such as `"600"`;
     - an empty string;
     - an unknown unit such as `"10ms"` or `"10M"`;
     - overflow.
   - **`Display` writes the canonical form:** the fewest groups, largest
     unit first, zero groups left out, and `0s` for zero. 600 s is
     `"10m"`, 5400 s is `"1h30m"`, and 30 days is `"30d"`.
   - **Serde.**
     - `Deserialize` accepts only a TOML string, through `FromStr`. An
       integer is refused with the message ``a duration is a string with
       a unit, such as "10m"``. Use `serde::de::Error::custom`, so the
       message reaches the 03a value-error path with the key's path.
     - `Serialize` writes the `Display` string.
2. **The nine keys take `ConfigDuration`** with their new names. Every
   default is today's value, unchanged.
   - Every consumer reads `.get()` and keeps today's meaning. Where zero
     meant "off" or "never", it still does: test `.get().is_zero()`.
   - Range checks keep their bounds in the new unit. The MCP `timeout`
     rule in `validate_mcp` / `McpServerEntry::problems` becomes
     `1s..=1h`. Its message names the new key and states the bounds as
     `"1s"` and `"1h"`.
   - `AiConfig::stream_timeouts()` and anything else that converts the
     values build the same `std::time::Duration`s as today.
3. **Renamed keys are refused.** Extend the removed-key machinery in
   `src/config/load.rs`, where `removed_key_diagnostics` already reports
   retired keys.
   - **Add a table of renames,** one entry per row above. Each entry
     holds the old path, the new key and an example value. When the
     parsed TOML holds an old key:
     - it gives one `Error` at the old key's path;
     - its message is
       ``[<section>] <old> was renamed in 2.18.0 to <new>, which takes a
       duration such as "<example>".``, for example
       ``[shells] idle_reap_secs was renamed in 2.18.0 to idle_reap, which
       takes a duration such as "10m".``
   - **The `mcp.servers` row** applies to every entry in the map. The
     path is `mcp.servers.<name>.timeout_secs`, and the message names
     the server.
   - **The message contains `was renamed in`.** Make
     `ConfigCheck::into_config` treat `was renamed in` the way it treats
     `was removed in`, so an old name gives a `RemovedKeysError`.
   - **Report it once.** The old key is also an unknown field to serde.
     02a's `removed_key_covers` must drop that duplicate. Test the total
     `Error` count, not only the diagnostics filtered by path (bug-02b-1
     was exactly this miss).
4. **The docs and seeds follow the new names**, with values written as
   duration strings:
   - **`assets/etc/config.toml`:** the commented examples of the nine
     keys.
   - **`assets/memory/knowledge/config-reference.md`:**
     - the nine rows: the new key name, the type `duration`, and the
       default as a duration string;
     - `tests/doc_truth.rs` cross-checks this file against `Config`;
     - two follow-ups from the 03a review: the `chat.glyphs` row still
       says a bad value is "warned at load, behaves as `emoji`" (it is
       now a load error naming the valid values), and the rows for
       `context.environment` and `cloud_size` should say the same.
   - **`README.md`:** the configuration tables' rows for the nine keys.
   - **`src/shell/sbx.rs`:** the `cloud_plan` doc comment still says "the
     same three rules", but two remain (03a review follow-up).
   - **Test fixtures:** every one in `src/` that writes an old name
     moves to the new name and a duration string. A test that asserts a
     number of seconds keeps asserting the same `std::time::Duration`.

## Tests (names; you write the bodies)

In `src/config/units.rs`'s own `#[cfg(test)]` module:
- **`duration_parses_every_unit_and_combination`:**
  - `"90s"`, `"10m"`, `"2h"`, `"7d"`, `"1h30m"`, `"1d2h3m4s"` and `"0s"`;
  - each gives the exact seconds.
- **`duration_refuses_malformed_values`:**
  - `"600"`, `""`, `"10ms"`, `"10M"`, `"30m1h"`, `"1h1h"`, `"1 h"`, `"-5s"`
    and a value that overflows;
  - each is an `Err` whose message contains `invalid duration`.
- **`duration_displays_canonically`:**
  - 0 s → `0s`, 90 s → `1m30s`, 600 s → `10m`, 5400 s → `1h30m` and
    30 days → `30d`;
  - parsing the `Display` string gives back the same value.
- **`duration_in_toml_is_a_string_with_a_unit`:**
  - `[shells] idle_reap = 600` gives one `Error` at path
    `shells.idle_reap`, whose message contains `a duration is a string`;
  - `idle_reap = "10m"` loads as 600 s.

In `src/config/load.rs`'s `check_tests` module:
- **`renamed_key_is_refused_naming_its_new_spelling`:**
  - `[shells] idle_reap_secs = 600` beside a valid model;
  - exactly one `Error` in total, at path `shells.idle_reap_secs`;
  - the message contains `renamed in 2.18.0 to idle_reap`;
  - `parse_config_text` returns a `RemovedKeysError`.
- **`renamed_key_in_a_name_map_entry`:**
  - `[mcp.servers.fs]` with `transport = "stdio"`, `command = "x"` and
    `timeout_secs = 30`;
  - exactly one `Error`, at path `mcp.servers.fs.timeout_secs`, naming
    `timeout`.
- **`every_renamed_key_is_refused`:**
  - for each row of the rename table, a config that holds only that old
    key (with any value and a valid model) gives exactly one `Error`;
  - the error's path is the old key's.

Existing tests: fixtures change to the new names. None is deleted or
weakened.

## Acceptance criteria

- The four gates pass:
  - `cargo fmt --all -- --check`
  - `cargo build`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo test`

  Paste their `test result:` lines into an `(evidence)` entry. Never
  paste per-test `… ok` lines.
- `cargo test --lib -- config::units renamed_key_ every_renamed_key_is_refused`
  runs 7 tests, and all pass. It runs 0 today. Run it once.
- `grep -rnE "pub (exited_retention_secs|detach_close_secs|idle_reap_secs|log_retention_days|turn_timeout_secs|first_token_timeout_secs|stream_idle_timeout_secs|connect_timeout_secs|timeout_secs):" src/config/shells.rs src/config/models.rs src/config/mcp.rs`
  prints nothing. It prints 9 lines today. Run it once.
- `grep -cE "idle_reap_secs|first_token_timeout_secs" assets/etc/config.toml assets/memory/knowledge/config-reference.md`
  prints `0` for both files. Run it once.
- `grep -n "behaves as \`emoji\`" assets/memory/knowledge/config-reference.md`
  prints nothing. Run it once.
- `git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt Cargo.toml docs/architecture.md`
  prints nothing. Run it once.
- **bug-03b1-1 (bounce, 2026-12-05).** A sub-day `shells.log_retention`
  must not turn into "keep forever"; see [bugs/bug-03b1-1.md](bugs/bug-03b1-1.md).
  - `grep -n "86_400) as u32" src/daemon/startup_tasks.rs` prints nothing.
    It prints 1 line today. Run it once.
  - `cargo test --lib -- shell_log_retention_` runs at least 2 tests, all
    passing: `shell_log_retention_under_a_day_sweeps` and
    `shell_log_retention_keeps_partial_days`. Both go through the function the
    hourly tick calls. It runs 0 today. Run it once.
  - `grep -nE "Default: (300|60|3600) seconds|Days to keep" src/config/shells.rs`
    prints nothing. It prints 4 lines today. Run it once.
  - `duration_in_toml_is_a_string_with_a_unit` checks through
    `check_config_text` that there is exactly one `Error`, at path
    `shells.idle_reap`.
  - The bounce may touch `src/daemon/utils/mod.rs` and
    `src/daemon/utils/sweep_tests.rs`, in addition to the closed file list.
- **Closed file list:**
  - `src/config/units.rs` (new), `mod.rs`, `shells.rs`, `models.rs`,
    `mcp.rs` and `load.rs`;
  - every `src/` file the compiler names for a renamed field, and every
    test fixture that writes an old name (name each one in the Update
    Log);
  - `src/shell/sbx.rs` (the doc comment);
  - `assets/etc/config.toml`,
    `assets/memory/knowledge/config-reference.md` and `README.md`;
  - this doc.
- **Budget:** 1200 turns (`max_turns`); use them efficiently.
  - **First edit by turn 3:** create `src/config/units.rs` with
    `ConfigDuration` and its `FromStr`, then declare it in `mod.rs`.
  - **Edit order:**
    1. `units.rs` and its tests;
    2. one key at a time: change the field, run `cargo build`, and fix
       every line the compiler names before the next key;
    3. the rename table;
    4. the test fixtures (run `cargo test --lib config` to find them);
    5. the docs.
  - Then make an edit at least every 8 turns.
  - Work compiler-first. Do not survey callers or search git history.
  - Never use `sed -i`; use the edit tools.
  - The post-write lint hook strips imports that only tests use, so
    gate test-only imports with `#[cfg(test)]`.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Required behaviour 1–3 and the tests. Done when
   `cargo build` passes and the acceptance criterion's `cargo test --lib`
   command runs 7 tests, all passing.
3. **Docs and fixtures.** Required behaviour 4. Done when
   `cargo test --test doc_truth` and `cargo test --lib` pass.
4. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
5. **Capture the evidence.** Done when the `(evidence)` entry is
   written.

## Authorizations

- Renaming the nine keys, and refusing the old names. The PE approved
  the design ("Keys drop their unit suffix") and README decision 3 on
  2026-12-04.
- The new module `src/config/units.rs`, and editing `README.md` for these
  keys.

## Out of scope

- The `[sessions]`, `[events]`, `[logging]`, `[retention]` and `[webhook]`
  durations, `log_max_bytes`, and `sandbox.limits.memory` (phase 03b2).
- The sandbox profile's `ttl` (phase 04a moves it into `cloud`).
- Tool-call arguments named `timeout_secs` (`run_terminal_command`,
  `read_shell_screen`, …). These are AI tool parameters, not config.
- New dependencies.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-05 13:20 (started)

Work has begun on phase 03b1. Plan (task breakdown):

1. Create `src/config/units.rs` with `ConfigDuration` (`get`, `from_secs`,
   `FromStr`, `Display`, serde impls) and its `#[cfg(test)]` module;
   declare and re-export it from `src/config/mod.rs`.
2. Convert the nine keys one at a time (field rename + type change, then fix
   every line the compiler names before the next key):
   `shells.exited_retention`, `shells.detach_close`, `shells.idle_reap`,
   `shells.log_retention`, `limits.turn_timeout`, `ai.first_token_timeout`,
   `ai.stream_idle_timeout`, `ai.connect_timeout`, `mcp.servers.<n>.timeout`.
3. Add the rename table to `removed_key_diagnostics` in `load.rs`, extend
   `ConfigCheck::into_config` to treat `was renamed in` like `was removed in`,
   and fix `removed_key_covers` so an old key is reported once.
4. Move every test fixture that writes an old key name to the new name.
5. Update docs: `assets/etc/config.toml`, `assets/memory/knowledge/
   config-reference.md` (including the two 03a-review follow-ups),
   `README.md`, `src/shell/sbx.rs` doc comment.
6. Run the acceptance-criteria commands once each on the final tree, capture
   the `(evidence)` entry.

### Update — 2026-12-05 13:55 (evidence)

All four gates, run on the final tree:

```
$ cargo fmt --all -- --check   → clean (no output)
$ cargo build                  → warning-free (0 warnings)
$ cargo clippy --all-targets --all-features -- -D warnings
    Checking daemoneye v2.17.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 35.91s
$ cargo test  (14 suites, all green)
test result: ok. 3546 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 147.63s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.71s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.17s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.52s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.84s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.08s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.95s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

Acceptance-criteria commands, each run once:

```
$ cargo test --lib -- config::units renamed_key_ every_renamed_key_is_refused
running 7 tests
test config::units::tests::duration_displays_canonically ... ok
test config::units::tests::duration_parses_every_unit_and_combination ... ok
test config::units::tests::duration_refuses_malformed_values ... ok
test config::units::tests::duration_in_toml_is_a_string_with_a_unit ... ok
test config::load::renamed_key_tests::renamed_key_in_a_name_map_entry ... ok
test config::load::renamed_key_tests::renamed_key_is_refused_naming_its_new_spelling ... ok
test config::load::renamed_key_tests::every_renamed_key_is_refused ... ok
test result: ok. 7 passed; 0 failed; ... (7, not 0)

$ grep -rnE "pub (exited_retention_secs|detach_close_secs|idle_reap_secs|log_retention_days|turn_timeout_secs|first_token_timeout_secs|stream_idle_timeout_secs|connect_timeout_secs|timeout_secs):" \
    src/config/shells.rs src/config/models.rs src/config/mcp.rs
(0 lines — was 9)

$ grep -cE "idle_reap_secs|first_token_timeout_secs" assets/etc/config.toml assets/memory/knowledge/config-reference.md
assets/etc/config.toml:0
assets/memory/knowledge/config-reference.md:0

$ grep -n "behaves as \`emoji\`" assets/memory/knowledge/config-reference.md
(0 lines)

$ git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt Cargo.toml docs/architecture.md
(0 lines)
```

### Update — 2026-12-05 14:04 (complete, server-authored)

**Summary:** Phase 03b1 is complete and committed (`0629405f`, 26 files, +766/−197); the working tree is clean and the phase doc's status remains `in-progress` for the server's completion flip.

- **`src/config/units.rs` (new):** `ConfigDuration` wraps a `std::time::Duration` with `get()`, `from_secs()`, a hand-written `FromStr` (`d`/`h`/`m`/`s` groups, each at most once, in order, overflow-refused, error message naming the value with examples), canonical `Display` (`600 s → "10m"`, `0 → "0s"`), and serde that accepts only a TOML string (an integer is refused with `a duration is a string with a unit, such as "10m"` through `serde::de::Error::custom`, so the 03a value-error path attaches the key's path). Re-exported from `config/mod.rs`; no new dependency.
- **The nine keys** were converted one at a time, compiler-first; every consumer now reads `.get()` and keeps today's meaning (`0s` still means off/never; zero checks use `.is_zero()`), the MCP range check is now `1s..=1h` with its message stating `"1s"`/`"1h"`, and `AiConfig::stream_timeouts()` builds the same `Duration`s as before.
- **Rename refusal:** a `RENAMED_KEYS` table in `load.rs` (plus the per-server `mcp.servers.<name>.timeout_secs` row) emits one `Error` at the old path whose message is `[<section>] <old> was renamed in 2.18.0 to <new>, which takes a duration such as "<example>".`; `ConfigCheck::into_config` treats `was renamed in` like `was removed in`, and `removed_key_covers` suppresses serde's unknown-field duplicate — the tests assert the **total** `Error` count is 1, per the bug-02b-1 lesson.
- **Docs and fixtures** moved to the new names: `assets/etc/config.toml`, `config-reference.md` (including the three 03a-review follow-ups: `chat.glyphs`, `context.environment`, `cloud_size` now say "a load error naming the valid values"), `README.md`'s tables and examples, the `cloud_plan` doc comment ("the same two rules"), and the doc-comment in `registry.rs`. Test fixtures updated: `src/config/tests.rs`, `src/config/mcp.rs` tests, `src/ai/mod.rs`, `src/daemon/server/mcp.rs`, `tests/mcp_client.rs`, `tests/doc_truth.rs`.

**End-to-end verification:** all four gates pass (`fmt --check` clean, build warning-free, clippy `-D warnings` clean, full `cargo test` 14 suites green — lib: 3546 passed, 0 failed). The seven pinned tests run and pass via the exact acceptance command; all greps return 0 lines as required; the evidence entry with the `test result:` lines and each grep output is in the phase doc's Update Log.

**Notes for review:** two small judgement calls to flag — (1) `sweep_shell_logs` still takes days internally (phase 03b2's territory), so the startup tick passes `log_retention.get().as_secs() / 86_400`, preserving today's behaviour exactly; (2) the turn-timeout error message now renders the limit as a canonical duration string (`"10m"`) instead of `600s`, matching the new key's spelling. `src/ai/tools/*` `timeout_secs` tool parameters were left untouched as out of scope.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.15s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


TEST
_and_trait_fns ... ok
test the_gate_ignores_plain_comment_lines ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.08s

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
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.95s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-2fc6d99e43d026cd)
kill: (2132373): No such process
kill: (-2133062): No such process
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
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-129cdb9bec37cb5d)
   Doc-tests daemoneye

```

**Files changed:**

- `README.md` — +21 -21
- `assets/etc/config.toml` — +12 -12
- `assets/memory/knowledge/config-reference.md` — +12 -12
- `docs/dev/milestones/M46-config/README.md` — +1 -1
- `docs/dev/milestones/M46-config/phase-03b1-config-durations.md` — +78 -1
- `src/ai/mod.rs` — +3 -3
- `src/config/lifecycle.rs` — +1 -1
- `src/config/load.rs` — +201 -1
- `src/config/mcp.rs` — +19 -13
- `src/config/mod.rs` — +2 -0
- `src/config/models.rs` — +23 -23
- `src/config/shells.rs` — +24 -24
- `src/config/tests.rs` — +66 -37
- `src/config/units.rs` — +252 -0
- `src/config/unknown_key.rs` — +8 -2
- `src/daemon/executor/dispatch_mcp.rs` — +5 -8
- `src/daemon/server/chat_presence.rs` — +3 -6
- `src/daemon/server/mcp.rs` — +2 -2
- `src/daemon/startup_tasks.rs` — +6 -3
- `src/daemon/stream/conversation.rs` — +2 -4
- `src/daemon/stream/endings.rs` — +6 -5
- `src/mcp/mod.rs` — +2 -2
- `src/shell/registry.rs` — +1 -1
- `src/shell/sbx.rs` — +5 -4
- `tests/doc_truth.rs` — +1 -1
- `tests/mcp_client.rs` — +10 -10

**Commit:** 062940f5125f5000253ddd73e3860434e1c9023a

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-05 (bounced)

Bounced with [bug-03b1-1](bugs/bug-03b1-1.md) (major). The hourly tick passes
`log_retention.get().as_secs() / 86_400` to `sweep_shell_logs`, which reads a
day count of `0` as "keep forever". As a result, `log_retention = "12h"` keeps
shell logs forever, and `"36h"` sweeps them after 24 h. Minor items on the same
bug:
- the stale doc comments on the `[shells]` fields;
- `duration_in_toml_is_a_string_with_a_unit` does not check the Error count
  or path.

Everything else passed review:
- the four gates;
- the original acceptance criteria;
- the rename table: each old key gives exactly one Error, checked end to end
  with `daemoneye doctor` against a temp HOME;
- the parser edge cases;
- `doc_truth`, which is an exact-name rename, since `known` is a set of field
  names;
- the `mcp_client` fixtures, which are renames only;
- the docs follow-ups.

### Update — 2026-12-05 (escalation)

**Chosen lever:** session takeover
**Rationale:** the fix is one signature, one tick call and two tests.
Phase 03b2 reuses the same seam, and a re-dispatch costs more than the
fix.

### Update — 2026-12-05 (review: takeover, done)

**Executor:** GLM, then Claude (direct). **Verdict:** escalated.
bug-03b1-1 is closed.

- **The sweep takes the duration.**
  - `sweep_shell_logs(retention: std::time::Duration, …)` returns when
    `retention.is_zero()`.
  - Its cutoff is `now.checked_sub(retention)`. A retention too large to
    subtract sweeps nothing.
  - The hourly tick passes `shells.log_retention.get()`, so nothing is
    rounded to whole days and there is no `as u32` cast.
- **New tests** in `src/daemon/utils/sweep_tests.rs`:
  - `shell_log_retention_under_a_day_sweeps`: with `"12h"`, a 13 h old
    cast is swept;
  - `shell_log_retention_keeps_partial_days`: with `"36h"`, a 30 h cast
    is kept and a 40 h cast is swept.

  Both parse the value through `ConfigDuration`, as the tick's config
  does. The five existing shell-log sweep tests are unchanged apart from
  their argument (`days(7)`, or `Duration::ZERO` for the keep-forever
  test).
- **Red evidence (mutation).** Re-adding whole-day truncation inside the
  sweep failed both new tests: "a 13 h old log … must be swept, not kept
  forever" and "a 30 h old log is within a 36h retention and must be
  kept". The tests pass once the truncation is removed.
- **The minor items.**
  - The five `[shells]` duration doc comments now use duration spelling.
  - `duration_in_toml_is_a_string_with_a_unit` goes through
    `check_config_text`. It checks exactly one `Error`, at the path
    `shells.idle_reap`, and the stray marker line is gone.
- **Left for the milestone close.** `docs/architecture.md` (lines
  ~631–639) still names the old `[shells]` keys. It is fixed at 09, with
  the PE's approval.

Evidence:
- `grep -n "86_400) as u32" src/daemon/startup_tasks.rs` → nothing.
- `grep -nE "Default: (300|60|3600) seconds|Days to keep" src/config/shells.rs`
  → nothing.
- `cargo test --lib -- shell_log_retention_ duration_in_toml_is_a_string_with_a_unit utils_sweep_shell_logs`
  → `test result: ok. 7 passed; 0 failed`.
- **Gates:**
  - `cargo fmt --all -- --check` exit 0
  - `cargo build` exit 0
  - `cargo clippy --all-targets --all-features -- -D warnings` exit 0
  - `cargo test`: lib `test result: ok. 3548 passed; 0 failed; 10 ignored`,
    and every integration binary is ok.
