# Phase 01b — config-report-consumers: reload, doctor and `edit_file` read the report

**Milestone:** M46 — Configuration management
**Status:** done
**Drafted:** 2026-12-05
**Depends on:** 01a (done)
**Estimated diff:** about +300 / −80 lines
**Tags:** language=rust, kind=feature, size=m

## Status history

## Goal

Phase 01a built one config report. `check_config_text(path, text)`
returns a `ConfigCheck`, which holds every `Diagnostic` and the `Config`
when there is no `Error`. Daemon startup now logs its warnings. Three
other callers still see only a pass/fail result, so they drop every
warning:
- `daemoneye reload` (and the `Response::Reloaded` reply);
- the `config` row of `daemoneye doctor`;
- `edit_file` on `~/.daemoneye/etc/config.toml`.

After this phase, all three carry the report:
- **A reload carries the warnings.** The reply and `daemoneye reload`
  list them. An `Error` still refuses the reload whole, and the refusal
  names every error.
- **Doctor's `config` row:**
  - FAIL on any `Error`;
  - WARN when the report has only warnings;
  - OK when it is clean.
- **`edit_file` on config.toml:**
  - its refusal lists every `Error` in the candidate file;
  - the reload report after the write shows the warnings.

Design: `docs/design/m46-config.md` § 3.2: "A `Warning` is logged at
start, carried in the reload reply, and shown by `doctor` and
`config check`."

## Required behaviour

1. **Reload reads the report.**
   - `ConfigHandle::reload` (`src/config/handle.rs`) loads through
     `Config::check_file()`, not `Config::load()`.
   - `ReloadReport` gains `warnings`: each `Warning` diagnostic's
     `Display` text, in report order. Phase 01a's
     `ConfigCheck::warnings()` yields them.
   - Reload refusals:
     - An `Error` refuses the reload whole and keeps the running config,
       as today. The refusal text is `ConfigCheck::into_config`'s, so it
       names every error, one per line.
     - The webhook-secret refusal is unchanged.
   - A refused reload carries no warnings.
   - `daemon_reload()` hands the warnings to its callers with `applied`
     and `restart_required`. Choose the return shape; a small struct is
     fine.
2. **The wire.** `Response::Reloaded` (`src/ipc.rs`) gains
   `warnings: Vec<String>` under `#[serde(default)]`, so a reply from an
   older daemon without the field still parses (as empty).
   - Do **not** bump `PROTOCOL_VERSION`: a `#[serde(default)]` field is
     backward compatible (CLAUDE.md, Important Invariants).
   - The daemon's `Request::Reload` arm (`src/daemon/server/mod.rs`)
     fills it in.
3. **`format_reload`** (`src/config/handle.rs`, re-exported as
   `cli::commands::format_reload`) takes the warnings as a third
   argument.
   - With no warnings, its output is byte-for-byte today's.
   - With warnings, today's output is followed by a block:
     - a line `warnings (N):`, where `N` is the count;
     - then each warning on its own line, indented two spaces;
     - a warning whose `Display` text spans two lines (its `hint:`
       line) keeps the indent on both lines.

     This also holds when nothing changed: `nothing changed`, then the
     block.
   - `daemoneye reload` (`src/cli/commands/reload.rs`) and `edit_file`'s
     reload report (`format_edit_reload_report` in
     `src/daemon/executor/file_ops/ops.rs`) both print through it.
4. **Doctor's `config` row** (`src/cli/doctor.rs`).
   - `gather` loads through `Config::check_file()`. The rest of
     `gather` reads the report's config, or the defaults when there is
     an `Error`, as it does today.
   - `DoctorInputs.config: Result<(), String>` becomes plain data
     holding the report's error and warning lines (each diagnostic's
     `Display` text). Choose the field names.
   - The row:
     - **FAIL** when there is any `Error`. The detail starts with the
       error count (`1 error`, `2 errors`) and names every error's text.
       When there are warnings too, it ends by naming their count.
     - **WARN** when there are only warnings. The detail starts with the
       warning count and names every warning's text.
     - **OK `loaded`** when the report is clean, as today.
     - The fix for FAIL and WARN stays `fix config.toml in
       ~/.daemoneye/etc/`.
   - **`src/cli/doctor.rs` is about 5 lines under the hygiene cap of
     800 production lines.** Move the `config` row (`config_check` plus
     the new helpers) into a new child module `src/cli/doctor_config.rs`,
     attached with `#[path]` the way `doctor_secrets.rs` is, with its
     tests in that file. `tests/hygiene.rs` must pass without an
     allowlist change.
5. **`edit_file` on config.toml** (`src/daemon/executor/file_ops/ops.rs`,
   the `is_config` check in the `edit` operation). It checks the
   candidate text with `check_config_text`.
   - **Any `Error` refuses:**
     - the result names the path, says the file is unchanged, and lists
       every `Error` diagnostic's `Display` text, one per line;
     - nothing is offered for approval and the file is untouched, as
       today;
     - the refusal says `invalid` instead of today's `unparseable`,
       because it now covers more than TOML syntax.
   - **Warnings alone never refuse.** The edit goes to the approval
     prompt as today, and the reload report after the write lists the
     warnings (behaviour 3).

## Tests (names; you write the bodies)

Put each test in the named module's existing `#[cfg(test)]` block.
`doctor_config.rs` is the exception: it gets its own block.

- `src/config/handle.rs`:
  - `reload_carries_the_reports_warnings`. A file whose only warning is
    `[daemon] tmux_session = "x"` reloads; the report's `warnings` holds
    that diagnostic's `Display` text exactly once; and the swap still
    happens.
  - `reload_refusal_names_every_error`. A file with two bad
    `[[notifications.route]]` tables (one `sink = "command"` with no
    `command`, one `sink = "history"` with a `command`) is refused. The
    error text names both `#1` and `#2`, and the running config is
    unchanged.
- `src/cli/commands/reload.rs`:
  - `format_reload_lists_warnings`. It must contain `warnings (2):` and
    each warning indented two spaces. It must start with `nothing
    changed` when both key lists are empty.
- `src/ipc_tests.rs`:
  - `reloaded_without_warnings_parses_as_empty`. A `Reloaded` JSON line
    with no `warnings` key deserializes, and `warnings` is empty.
  - The existing `Reloaded` round trip also carries one warning.
- `src/cli/doctor_config.rs`:
  - `config_row_fails_naming_every_error`;
  - `config_row_warns_naming_every_warning`;
  - `config_row_is_ok_when_clean`.
- `src/daemon/executor/file_ops/ops_config_tests.rs`:
  - `edit_file_config_refusal_names_every_error`. An edit that makes
    two bad routes is refused. The result names both, contains
    `the file is unchanged`, and offers nothing for approval. The file
    is byte-for-byte unchanged.

Existing tests:
- Calls to `format_reload` and builders of `DoctorInputs` change to fit
  the new signatures, keeping every assertion.
- `edit_file_config_refuses_an_unparseable_result_and_leaves_the_file`
  changes only its `contains("unparseable")` to `contains("invalid")`.
- `doctor_fails_on_a_config_load_error` moves to `doctor_config.rs` with
  its assertions kept.
- No other test is deleted or weakened.

## Acceptance criteria

### Bounce 1 — [bug-01b-1](bugs/bug-01b-1.md) (the four greps fail on `1c424257`)

Two small fixes. Run each command **once**, exactly as written:

- `grep -c 'loaded with' src/cli/doctor_config.rs` prints `0`. It prints
  `2` today. The doctor `config` row's WARN detail starts with the
  warning count (`1 warning: …`, `2 warnings: …; …`), as Required
  behaviour 4 says, and still names every warning's text.
- `grep -c 'starts_with("2 warnings:")' src/cli/doctor_config.rs` prints
  `1`. It prints `0` today. `config_row_warns_naming_every_warning`
  asserts that start; its other assertions stay.
- `grep -c "let _ = i;" src/config/handle.rs` prints `0`. It prints `1`
  today.
- `grep -c "lines().enumerate()" src/config/handle.rs` prints `0`. It
  prints `1` today. `format_reload`'s warning block iterates `w.lines()`
  with no index; its output is byte-for-byte the same.
- `cargo test --lib -- config_row_ format_reload_lists_warnings` runs 4
  tests, and all pass.

Still true after the fix:
- FAIL and OK details are unchanged;
- no other test is changed, deleted or weakened;
- the four gates pass;
- edit only `src/cli/doctor_config.rs`, `src/config/handle.rs` and this
  doc.

### Original criteria

- The four gates pass:
  - `cargo fmt --all -- --check`
  - `cargo build`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo test`

  Paste their `test result:` lines into an `(evidence)` entry. Never
  paste per-test `… ok` lines.
- `cargo test --lib -- reload_carries_the_reports_warnings reload_refusal_names_every_error format_reload_lists_warnings reloaded_without_warnings_parses_as_empty config_row_ edit_file_config_refusal_names_every_error`
  runs 8 tests, and all pass. It runs 0 today. Run it once.
- `grep -n "pub fn reload" -A3 src/config/handle.rs | grep -c check_file`
  prints `1`; it prints `0` today. Run it once.
- `grep -n "pub async fn gather" -A4 src/cli/doctor.rs | grep -c check_file`
  prints `1`; it prints `0` today. Run it once.
  (`glyph_report_line`'s own `Config::load()` stays.)
- `grep -n "fn config_check" src/cli/doctor.rs` prints nothing, and
  `grep -c "fn config_check\|fn config_row" src/cli/doctor_config.rs`
  prints a number ≥ 1. Run each once.
- `grep -n "PROTOCOL_VERSION: u32" src/ipc.rs` prints the same value as
  before the phase (`git diff -- src/ipc.rs | grep -c PROTOCOL_VERSION`
  prints `0`).
- `git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
  prints nothing.
- **Closed file list:**
  - `src/config/handle.rs`;
  - `src/ipc.rs`, `src/ipc_tests.rs`;
  - `src/daemon/server/mod.rs`;
  - `src/cli/commands/reload.rs`;
  - `src/cli/doctor.rs` and `src/cli/doctor_config.rs` (new);
  - `src/daemon/executor/file_ops/ops.rs` and `ops_config_tests.rs`;
  - this doc.

  If the compiler names another file (another `format_reload` or
  `daemon_reload` caller), edit it and say why in the Update Log.
- **Budget:** 1200 turns (`max_turns`); use them efficiently.
  - First edit by turn 5: add `warnings` to `ReloadReport`.
  - **Edit order:**
    1. `handle.rs` (reload, `daemon_reload`, `format_reload`);
    2. `ipc.rs`;
    3. `server/mod.rs`;
    4. `reload.rs`;
    5. `ops.rs`;
    6. `doctor_config.rs`, then `doctor.rs`.

    Run `cargo build` after each step.
  - Then make an edit at least every 8 turns.
  - Never use `sed -i`; use the edit tools.
  - The post-write lint hook strips imports that only tests use, so
    gate test-only imports with `#[cfg(test)]`.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Required behaviour 1–5 and the tests, in that order.
   Done when `cargo build` passes and the acceptance criterion's
   `cargo test --lib -- …` command runs 8 tests, all passing.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Done when the `(evidence)` entry is
   written.

## Authorizations

- Adding the `#[serde(default)]` `warnings` field to `Response::Reloaded`
  without a protocol bump.
- Changing `format_reload`'s signature and every caller.
- Rewording the `edit_file` config refusal from `unparseable` to
  `invalid`, and updating that one assertion.
- The new module `src/cli/doctor_config.rs`.

The PE approved the M46 design on 2026-12-04.

## Out of scope

- Strictness, unknown keys and did-you-mean (phase 02).
- `daemoneye config check` (phase 08a).
- The doctor `mcp` row's own `problems` list.
- `edit_file` losing its config.toml exception (phase 08c).
- Any change to a severity, or to what loads.
- `self_host_problems` and `retention_warnings`.
- New dependencies.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-05 09:40 UTC (started)

**Executor:** (server stamps)

Task breakdown:

1. `src/config/handle.rs`: add `warnings: Vec<String>` to `ReloadReport`;
   route `ConfigHandle::reload` through `Config::check_file()`; thread
   warnings through `daemon_reload` and `format_reload` (third arg).
2. `src/ipc.rs`: add `#[serde(default)] warnings: Vec<String>` to
   `Response::Reloaded`; extend the round-trip test; no protocol bump.
3. `src/ipc_tests.rs`: `reloaded_without_warnings_parses_as_empty`.
4. `src/daemon/server/mod.rs`: fill `warnings` in the `Request::Reload` arm.
5. `src/cli/commands/reload.rs`: pass warnings to `format_reload`;
   `format_reload_lists_warnings` test.
6. `src/daemon/executor/file_ops/ops.rs`: `edit_file` on config.toml
   refuses on any `Error` naming each one (`invalid`), warnings flow to
   the reload report; test in `ops_config_tests.rs`.
7. `src/cli/doctor_config.rs` (new): move `config_check` + helpers +
   tests there; report rows FAIL/WARN/OK per the spec.
8. `src/cli/doctor.rs`: `gather` via `Config::check_file()`;
   `DoctorInputs.config` becomes error/warning line data.
9. Gates + acceptance-criterion commands once each on the final tree;
   `cargo fmt --all`; commit.

### Update — 2026-12-05 09:55 UTC (evidence)

End-to-end verification, run once each on the final tree:

`cargo fmt --all -- --check` → clean (exit 0).

`cargo build` → `Finished \`dev\` profile [unoptimized + debuginfo] target(s)`.

`cargo clippy --all-targets --all-features -- -D warnings` → `Finished \`dev\`
profile [unoptimized + debuginfo] target(s) in 24.20s` (no diagnostics).

`cargo test` → first suite line: `test result: ok. 3529 passed; 0 failed; 10
ignored; 0 measured; 0 filtered out; finished in 148.76s`; all further
`test result:` lines ok (2, 6, 19, 16, 45, 14, 13, 8, 29, 0, 8, 0 passed).

The phase's acceptance-criterion command, exactly as pinned:

```
$ cargo test --lib -- reload_carries_the_reports_warnings reload_refusal_names_every_error format_reload_lists_warnings reloaded_without_warnings_parses_as_empty config_row_ edit_file_config_refusal_names_every_error
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 3531 filtered out; finished in 0.01s
```

Grep criteria:

```
$ grep -n "pub fn reload" -A3 src/config/handle.rs | grep -c check_file
1
$ grep -n "pub async fn gather" -A4 src/cli/doctor.rs | grep -c check_file
1
$ grep -n "fn config_check" src/cli/doctor.rs
(no output)
$ grep -c "fn config_check\|fn config_row" src/cli/doctor_config.rs
4
$ git diff -- src/ipc.rs | grep -c PROTOCOL_VERSION
0
$ git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt
(no output)
```

`tests/hygiene.rs` passes with no allowlist change
(`test result: ok. 16 passed; 0 failed`); `src/cli/doctor.rs` dropped from
1421 to 1408 lines.

Positive control: the 8-test command ran 0 tests before the phase and 8 now —
a count that would differ had the tests not landed. The reload test asserts a
tmux_session warning is present and exactly one per reload (a report with no
warnings would fail it), and the refusal test asserts the running config
survives and the file is byte-for-byte unchanged.

### Update — 2026-12-05 10:18 (complete, server-authored)

**Summary:** Phase 01b is implemented and committed (`feat:` on a clean tree; phase doc status left at `in-progress` for the server's completion tail). `ConfigHandle::reload` now loads through `Config::check_file()`, so `ReloadReport` and a new `ReloadOutcome` carry the report's warnings; `Response::Reloaded` gained `#[serde(default)] warnings: Vec<String>` with no protocol bump; `format_reload` takes the warnings as a third argument and appends a `warnings (N):` block with two-space indentation (including a warning's multi-line hint); doctor's `config` row moved to the new `src/cli/doctor_config.rs` (FAIL naming every error + warning count, WARN naming every warning, OK when clean) and `gather` loads through `check_file`; `edit_file` on config.toml now checks the candidate with `check_config_text`, refusing with `invalid` and naming every `Error` while warnings alone never refuse.

**Notes for review**

- All acceptance criteria verified on the final tree: the pinned 8-test `cargo test --lib` command runs 8 tests, all passing (0 before); both `grep -c check_file` criteria print `1`; `config_check` is gone from `doctor.rs` (4 matches in `doctor_config.rs`); `PROTOCOL_VERSION` diff count 0; hygiene/layering allowlists untouched; `tests/hygiene.rs` passes with no allowlist change (doctor.rs shrank 1421→1408 lines).
- All four gates pass: `fmt --check`, `build`, `clippy -D warnings`, full `cargo test` (3529 lib tests, 0 failed; all integration suites ok).
- Adaptation note: the spec's `format_reload` warning block says a hint line "keeps the indent" — I applied one indent to each line of the warning's `Display`, so a hint renders as four spaces total (two block + two continuation) since the hint line itself carries two leading spaces. The unit test pins that rendering; flag it if the intent was absolute two-space continuation.
- The new `reload_carries_the_reports_warnings` test found the default config also emits a `models.default` pricing warning in the sandbox home; the test counts both rather than assuming a warnings-only file, which is faithful to the real report.
- The moved `doctor_fails_on_a_config_load_error` test lives in `doctor_config.rs`'s test module and reaches `evaluate`/`inputs_base` through `crate::cli::doctor` (they're not re-exported), keeping every original assertion.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.15s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


TEST
nt_lines ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.03s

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
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.92s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-2fc6d99e43d026cd)
kill: (1802540): No such process
kill: (-1803216): No such process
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

- `docs/dev/milestones/M46-config/README.md` — +1 -1
- `docs/dev/milestones/M46-config/phase-01b-config-report-consumers.md` — +75 -1
- `src/cli/commands/reload.rs` — +37 -3
- `src/cli/doctor.rs` — +25 -38
- `src/cli/doctor_config.rs` — +161 -0
- `src/config/handle.rs` — +159 -31
- `src/daemon/executor/file_ops/ops.rs` — +21 -8
- `src/daemon/executor/file_ops/ops_config_tests.rs` — +62 -2
- `src/daemon/server/mod.rs` — +4 -3
- `src/ipc.rs` — +5 -0
- `src/ipc_tests.rs` — +25 -0

**Commit:** b1cb481d13dc264b08e927f7a3a8f4bab7b8a979

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Update — 2026-12-05 (review: bounced)

Reviewer re-ran the four gates on `1c424257`. All pass:
`cargo fmt --all -- --check` exit 0, `cargo build` exit 0, clippy exit 0,
and `cargo test` exit 0 (lib `test result: ok. 3529 passed; 0 failed;
10 ignored`, matching the evidence entry; every integration suite ok).
The pinned 8-test command runs 8 tests, all passing. Both `check_file`
greps print `1`. `fn config_check` is gone from `doctor.rs`, and
`doctor_config.rs` counts `4`. `PROTOCOL_VERSION` is unchanged at `1`.
Neither allowlist changed. Only files on the closed list changed.

**Bounced: [bug-01b-1](bugs/bug-01b-1.md) (minor).**
- The doctor WARN detail reads `loaded with N warnings: …`. Required
  behaviour 4 says it starts with the warning count. The test pins the
  wrong start.
- `format_reload` keeps an unused `enumerate()` index, silenced with
  `let _ = i;`.

The bounce criteria are at the top of § Acceptance criteria. The four
greps fail on the current tree.

Judged acceptable as they are:
- A warning's `hint:` line renders at four spaces. `Diagnostic`'s
  `Display` already indents the hint two spaces under its warning, and
  the block indents every line two more. So the warning sits at two and
  its hint stays nested under it, which is coherent with "keeps the
  indent on both lines".
- `Response::Reloaded.warnings` has `#[serde(default)]`, and the old-reply
  test parses a line with no `warnings` key.
- Both refusal paths in `ConfigHandle::reload` (an `Error`, the webhook
  secret) return `warnings: Vec::new()`. The `Error` refusal text is
  `into_config`'s.
- The FAIL detail is `N error(s): <e1>; <e2>; M warning(s)`: count first,
  every error named, and the warning count at the end.
- `edit_file` refuses only when the candidate has an `Error` diagnostic.
  Warnings fall through to the approval prompt, and the reload report
  prints them through `format_reload`.
- No test was deleted or weakened. `doctor_fails_on_a_config_load_error`
  moved to `doctor_config.rs` with its three assertions. The
  `unparseable` test changed only to `invalid` and gained a
  `the file is unchanged` assertion. Every other change is a signature
  update.
- `reload_carries_the_reports_warnings` counts two warnings. The default
  model resolves no pricing, so a 01a pricing warning is real here. The
  "exactly once" check holds on the second reload's tmux count.
- The executor's red evidence is only "0 tests before". The new tests
  would fail on broken code: the warning block, the row levels, the
  `invalid` wording and the `#1`/`#2` naming are each asserted.

### Update — 2026-12-05 (escalation)

**Chosen lever:** session takeover
**Rationale:** two one-line fixes in two files; a re-dispatch costs more
than the fix.

### Update — 2026-12-05 (review: takeover, done)

**Executor:** Claude (direct). **Verdict:** escalated. bug-01b-1 is closed.

- **Doctor WARN detail.** It now starts with the count:
  `N warning(s): w1; w2`. `config_row_warns_naming_every_warning`
  asserts `starts_with("2 warnings:")`.
- **`format_reload`'s warning loop.** It is `for line in w.lines()`;
  the dead `enumerate()` index and its `let _ = i;` are gone.

Evidence:
- **Bounce criteria**, each run once:
  - `grep -c 'loaded with' src/cli/doctor_config.rs` → `0`
  - `grep -c 'starts_with("2 warnings:")' src/cli/doctor_config.rs` → `1`
  - `grep -c "let _ = i;" src/config/handle.rs` → `0`
  - `grep -c "lines().enumerate()" src/config/handle.rs` → `0`
  - `cargo test --lib -- config_row_ format_reload_lists_warnings` →
    `test result: ok. 4 passed; 0 failed`
- **Gates:**
  - `cargo fmt --all -- --check` exit 0
  - `cargo build` exit 0
  - `cargo clippy --all-targets --all-features -- -D warnings` exit 0
  - `cargo test`: lib `test result: ok. 3529 passed; 0 failed; 10 ignored`,
    and every integration binary is ok.
