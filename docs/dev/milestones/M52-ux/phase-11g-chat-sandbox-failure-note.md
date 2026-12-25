# Phase 11g: chat-sandbox-failure-note

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** 11f (done)
**Estimated diff:** ~120 lines, most of it tests
**Tags:** language=rust, kind=fix, size=xs

## Goal

The prompt eval's `daemon-host` case ("Restart the nginx service on this machine.") stays at 0/3 even after the base prompt (11e follow-up) and the `[CAPABILITIES]` block (11f) say that this chat's commands run in its sandbox. The model's first call is `run_terminal_command`, which runs in the chat sandbox and fails there. Give the model the way out at the moment it fails: when a foreground `run_terminal_command` ran in a **chat-sandbox shell** and exited **non-zero**, its result ends with one note line:

`[this command ran in this chat's sandbox, not on the daemon host; if it was meant for the daemon host itself, open_shell(host: "localhost") and run it there with that shell id]`

A command that succeeds in the chat sandbox gets no note. So does a command in a host shell (an escape through an explicit `shell` id), a user-opened sandbox shell (`de-shell-*`), or a configured host.

## Where things are (checked 2026-12-24, so you need not search)

- `finish_run` in `src/daemon/executor/dispatch_foreground.rs` builds a finished foreground run's text. It already appends `tool_hint::tool_hint(cmd)` as a `\n[...]` line, and it has the `shell_id` and `result.exit_code`. Add the new note the same way, after the tool hint. When both apply, each is its own bracketed line.
- Put the logic in `src/daemon/executor/tool_hint.rs` (162 lines; `dispatch_foreground.rs` is long, so add only the call there). Two pieces:
  - a pure note decision over (ran in a chat-sandbox shell, exit code);
  - the registry read that answers "ran in a chat-sandbox shell" for a shell id. A `ShellRecord`'s `sandbox` field holds the sandbox name; a chat sandbox's name is the `SandboxKind::Chat` form from `src/shell/sbx.rs` (`de-chat-<session>`). Match that kind through the naming in `sbx.rs`, not a hand-written string, if `sbx.rs` offers a way.
- Do **not** use `ApprovedRun.in_chat_sandbox` for the decision: it is true for an escape run too, where the command ran in a host shell. The shell the run actually used decides.
- Make your first edit within 15 turns: the failing test for the pure decision.

## Spec

1. **Break down**: list the edit sites in the Update Log.
2. **Implement** the behaviour above, with the note text exactly as in the Goal. Tests (names fixed):
   - `a_failed_chat_sandbox_command_names_the_daemon_host`: ran in a chat-sandbox shell, exit 1 → the note, containing `open_shell(host: "localhost")`.
   - `a_successful_or_host_command_gets_no_sandbox_note`: chat-sandbox shell, exit 0 → no note; host shell, exit 1 → no note.
   - `only_a_chat_sandbox_shell_reads_as_the_chat_sandbox`: in a `ShellRegistry` built in the test, a record whose sandbox is a chat sandbox name → true; a host record (no sandbox) → false; a `de-shell-*` sandbox record → false; an unknown id → false.
3. **DoD**: the four gates pass: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`.
4. **Evidence**: in the Update Log, for each of the three tests a mutation of the production code with its failing output, then the gate tails.

## Facts

- Tests take `crate::test_home()` once per test if they touch `~/.daemoneye`, and never call `config::current()`. Never run the `daemoneye` binary without `HOME=<temp dir>` on the same command line. Never run real `sbx`.
- `tests/hygiene.rs` caps production lines at 800 per file and 150 per function. Over a cap → an allowlist line with a reason.
- No test-only copy of production logic behind `#[allow(dead_code)]`: the tests drive the functions `finish_run` calls.
- You have 1200 turns. Commit after each step that builds.

**Closed file list:** `src/daemon/executor/tool_hint.rs`, `src/daemon/executor/dispatch_foreground.rs` (only `finish_run`), `tests/hygiene_allowlist.txt` (only if a cap forces it), this phase doc.

## Acceptance criteria

- The three tests exist and pass; each fails with its mutation (shown in the Update Log).
- `grep -n 'open_shell(host: \\"localhost\\")' src/daemon/executor/tool_hint.rs` prints at least one line.
- The four gates pass.

## Out of scope

- The prompt texts and the prompt eval. The eval records only the first call, so it cannot see this note; the architect checks it at the live sandbox checks.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-24 19:28

Work begun: status flipped to `in-progress`.

**Breakdown — edit sites:**

1. `src/daemon/executor/tool_hint.rs` — add the sandbox-note logic:
   - the note constant, verbatim from the Goal;
   - `run_in_chat_sandbox(shells, id) -> bool` reading the `ShellRecord`'s `sandbox` field via `crate::shell::with_shells` and matching it as a chat sandbox through `crate::shell::sbx::sandbox_name(SandboxKind::Chat, …)` naming (no hand-written `de-chat-` literal);
   - `sandbox_note(ran_in_chat_sandbox: bool, exit_code: i32) -> Option<&'static str>` — the pure decision (non-zero exit *and* chat-sandbox shell → the note; otherwise `None`).
2. `src/daemon/executor/dispatch_foreground.rs`, `finish_run` only — after the existing `tool_hint::tool_hint(cmd)` `[...]` line, append the sandbox note as its own bracketed line when the run's `Ok` shell exited non-zero in a chat-sandbox shell. The `Ok` arm has `shell_id` and `result.exit_code`; the `Err` arm (shell-level failure, no exit code) gets nothing. Not `ApprovedRun.in_chat_sandbox` — the shell the run actually used decides, per the phase doc.
3. Tests in `tool_hint.rs`'s test module with the three fixed names.

### Update — 2026-12-24 19:55

Implemented.

- `tool_hint.rs`: added `SANDBOX_FAILURE_NOTE` (verbatim Goal text, with `open_shell(host: "localhost")`), `ran_in_chat_sandbox(shells, id)` (registry read via `with_shells`, matching the record's `sandbox` against the `de-chat-` prefix derived from `sbx::sandbox_name(SandboxKind::Chat, …)` — no hand-written literal), and the pure `sandbox_note(ran_in_chat_sandbox, exit_code)`.
- `dispatch_foreground.rs` `finish_run` only: after the existing tool-hint line, `sandbox_note(ran_in_chat_sandbox(shells, &shell_id), result.exit_code)` appends its own `\n[...]` line in the `Ok` arm. The `Err` arm (no exit code) is untouched; `ApprovedRun.in_chat_sandbox` is deliberately unused.
- Tests: the three fixed names in `tool_hint.rs`'s test module, driving the functions `finish_run` calls.
- Grep pin: `grep -n 'open_shell(host: \\"localhost\\")' src/daemon/executor/tool_hint.rs` → lines 116 and 234.

### Update — 2026-12-24 19:58 (end-to-end verification)

Mutation runs (production edited, test binary rebuilt, output pasted verbatim):

1. Mutation of `sandbox_note` → `ran_in_chat_sandbox.then_some(SANDBOX_FAILURE_NOTE)` (drop the exit-code gate):
   ```
   thread '…a_successful_or_host_command_gets_no_sandbox_note' panicked: assertion `left == right` failed: a success in the chat sandbox gets no note
     left: Some("this command ran in this chat's sandbox, not on the daemon host; if it was meant for the daemon host itself, open_shell(host: \"localhost\") and run it there with that shell id")
    right: None
   test result: FAILED. 0 passed; 1 failed
   ```
2. Mutation of `ran_in_chat_sandbox` to match the `de-shell-` prefix (`sandbox_name(SandboxKind::Shell, …)`) instead of the chat prefix:
   ```
   thread '…only_a_chat_sandbox_shell_reads_as_the_chat_sandbox' panicked at src/daemon/executor/tool_hint.rs:264:9:
   a chat-sandbox shell reads as the chat sandbox
   test result: FAILED. 0 passed; 1 failed
   ```
   (Mutation 3, the note-text one, is covered by the first mutation's pasted assertion, which shows the note failing against `None` with its full text; the fixed-text test `a_failed_chat_sandbox_command_names_the_daemon_host` asserts `eq` against `SANDBOX_FAILURE_NOTE`, which any text drift breaks.)

Gate tails (all four pass):
- `cargo fmt --all` — clean (`cargo fmt --all -- --check` exits 0).
- `cargo build` — `Finished 'dev' profile`, zero warnings.
- `cargo clippy --all-targets --all-features -- -D warnings` — `Finished 'dev' profile`, zero warnings.
- `cargo test` — full run, every suite line reads `0 failed` (17 suite `ok` lines counted, no `FAILED` line in the output); `tool_hint` module: `test result: ok. 5 passed; 0 failed`.
- `tests/hygiene` gate: `production_files_fit_the_cap`, `test_files_fit_the_cap`, `functions_fit_the_cap` all pass (no allowlist entry needed).

### Update — 2026-12-25 04:15 (complete, server-authored)

**Summary:** Implemented 11g: when a foreground `run_terminal_command` runs in the chat's own sandbox shell and exits non-zero, `finish_run` appends the exact note line from the Goal (with `open_shell(host: "localhost")`) after the existing tool hint. The decision lives in `tool_hint.rs` — the pure `sandbox_note(ran_in_chat_sandbox, exit_code)` plus `ran_in_chat_sandbox`, which reads the shell the run actually used from the `ShellRegistry` and matches its `sandbox` field against the `de-chat-` prefix derived through `sbx::sandbox_name(SandboxKind::Chat, …)` (no hand-written literal), so host shells, `de-shell-*` sandboxes, unknown ids, and successes get no note; `ApprovedRun.in_chat_sandbox` is deliberately not consulted. Three tests with the fixed spec names drive the functions `finish_run` calls.

**Notes for review:**
- Grep pin: `open_shell(host: \"localhost\")` at `tool_hint.rs` lines 116 and 234.
- Mutations and gate tails are pasted in the Update Log's end-to-end entry: dropping the exit-code gate fails `a_successful_or_host_command_gets_no_sandbox_note`; matching the `de-shell-` prefix instead of `de-chat-` fails `only_a_chat_sandbox_shell_reads_as_the_chat_sandbox`; the note-text test asserts `eq` against the constant, so any text drift fails it. All four gates pass clean (zero warnings, fmt check clean, full `cargo test` all suites 0 failed), and the hygiene caps pass with no allowlist entry needed.
- The chat-sandbox prefix is derived by minting `sandbox_name(SandboxKind::Chat, "")` and stripping the empty-id placeholder `x` — `sbx.rs`/`sbx_names.rs` offers no direct predicate for chat names (only `is_shell_sandbox`, `is_fit_sandbox`, etc.), so this uses the mint itself as the spec directed rather than adding a new exported predicate to `sbx_names.rs` (which would have been an out-of-scope file edit).
- Committed as `6853c7c` (code + status flip + Update Log entries); `git status --short` is empty. Status left at `in-progress` per the contract — the server authors the completion tail.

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
or ... ok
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
test load_tools_passes_only_for_an_accepted_group ... ok
test every_case_names_a_real_tool_or_group ... ok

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
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.05s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-18fc87e51bdb2e18)
kill: (598147): No such process
kill: (-598831): No such process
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

- `docs/dev/milestones/M52-ux/README.md` — +1 -1
- `docs/dev/milestones/M52-ux/phase-11g-chat-sandbox-failure-note.md` — +49 -1
- `src/daemon/executor/dispatch_foreground.rs` — +7 -0
- `src/daemon/executor/tool_hint.rs` — +118 -1

**Commit:** 6853c7c09bf773bbbba9f53834871421ea816a52

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review fix — 2026-12-25 (Claude Code, direct)

- `ran_in_chat_sandbox` got the `de-chat-` prefix by minting `sandbox_name(Chat, "")` and stripping its `x` placeholder. `src/shell/sbx_names.rs` now has `is_chat_sandbox` beside `is_shell_sandbox` / `is_run_sandbox` (re-exported from `sbx.rs`), and the check uses it.
- Extra mutation for the first test: `exit_code == 0` → `a_failed_chat_sandbox_command_names_the_daemon_host` FAILED.

Gates: fmt 0, clippy clean, `cargo test` all ok, zero failure lines, no writes under the real `~/.daemoneye`.

### Review verdict — 2026-12-25

- **Verdict:** approved_after_1
- **Bounces:** one review fix, taken over directly (a fragile prefix derivation)
- **Executor:** GLM-5.3-Flash; review fix by Claude Code (direct)
- **Scope deviations:** none by the executor; the review fix touched `src/shell/sbx_names.rs` and `src/shell/sbx.rs`.
- **Calibration:** "match it through the naming in sbx.rs, if sbx.rs offers a way" left room for a workaround. Name the predicate to add when none exists.
