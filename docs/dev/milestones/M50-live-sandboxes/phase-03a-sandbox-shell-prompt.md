# Phase 03a — sandbox-shell-prompt: the approval panel for opening a sandbox shell

**Milestone:** M50 — Live sandboxes
**Status:** done
**Drafted:** 2026-12-16
**Depends on:** phase 02b
**Estimated diff:** about +350 lines: one pure line builder, two IPC variants, one client panel module, one session grant, one daemon-side ask helper, eight tests
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-16 — drafted (todo).
- 2026-12-16 — work begun: status in-progress (executor).
- 2026-12-16 — review → in-progress: bounced on [bug-03a-1](bugs/bug-03a-1.md) (major: the panel shows the `profile:` line twice, and no test pins the panel's lines) and [bug-03a-2](bugs/bug-03a-2.md) (minor: `draft_grants` keeps its own copy of the network wording instead of calling `network_lines`).
- 2026-12-16 — takeover → done: the architect fixed bug-03a-1 and bug-03a-2 directly (8707860b), following the PE's standing rule to take small bounces over.

## Update Log

### Update — 2026-12-16 07:20 (started)

Work on the sandbox-shell-prompt phase has begun: the pure line builder, the
two IPC variants, the client panel with the per-profile session grant,
`ask`'s denial and the daemon-side ask helper, with the eight named tests.

### Update — 2026-12-16 07:20 (end-to-end verification)

The gate set and the acceptance criteria, run against the real artifacts after
`cargo fmt --all`:

- `cargo fmt --all -- --check` — clean.
- `cargo build` — clean, no new warnings.
- `cargo clippy --all-targets --all-features -- -D warnings` — clean.
- `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0`
  (every `test result:` line is `ok.`; full suite green).
- AC1: the eight named tests all exist — the `for t in …; do grep -rqE
  "fn $t\b" src/ || echo "missing: $t"; done` loop printed nothing.
- AC2: `grep -c "SandboxShellPrompt" src/cli/program_status_emit.rs` → `2`.
- AC3: `grep -c "sandbox_profiles" src/cli/commands/approval.rs` → `3`.
- AC4 (preservation): `git diff 0481bcfc -- src/ipc.rs | grep -c
  "PROTOCOL_VERSION"` → `0`.
- AC5 (preservation): `cargo test --lib draft_grants` →
  `test result: ok. 3 passed; 0 failed; …`.
- AC6 (preservation): full suite's non-`ok.` `test result:` count → `0`.

Mutation checks (each run once against the real test, then restored with the
file byte-identical to the committed copy):

1. Removing the session-grant short-circuit from `decide_sandbox_shell` →
   `test cli::commands::stream::prompts_sandbox::tests::the_sandbox_panel_grants_the_profile_for_the_session ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; …`.
2. Making `parse_sandbox_shell_reply` ignore the reply's id →
   `test daemon::executor::shell_sandbox::ask_tests::ask_sandbox_shell_reads_approved_declined_and_redirect ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; …`.
3. Emitting the secret's `source` in a secret line →
   `test config::sandbox_shell_lines::tests::sandbox_shell_lines_name_every_grant_in_order ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; …`.

Notes: fact 6 applied — `src/ipc.rs` went over the 800-line cap
(808 production lines), so `file src/ipc.rs 808` was added to
`tests/hygiene_allowlist.txt` with a one-line reason, as the fact authorizes.
The daemon-side test drives the real `StreamClient` over in-memory buffers
(the same seam `dispatch_fit_apply.rs`'s tests use), not a hand-rolled fake.


## Goal

M50 decision 2 says opening a sandbox shell is asked. The panel names the profile, the workload or agent, the network plan, the mounts and the secret names, and `[A]pprove session` covers later opens of the same profile in the same session.

This phase builds that ask end to end **without wiring it to a tool**:

- the plain-language lines;
- the `Response::SandboxShellPrompt` and `Request::SandboxShellResponse` frames;
- the chat client's panel, with a per-profile session grant;
- `daemoneye ask`'s automatic denial;
- the daemon-side helper that sends the prompt and reads the reply.

Phase 03b adds `open_shell(sandbox, agent?)`, which calls the helper before `open_sandbox_shell`.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts first. Widen your reading only if a fact proves wrong, and log why in the Update Log. **Make your first edit by turn 8.** Edit 1 is the pure line builder and its test.

## Facts (checked at drafting against `0481bcfc`)

1. **The template to copy is M49's trial prompt.** Follow it at every layer:
   - `Response::TrialPrompt { id, target, grants }` and `Request::TrialResponse { id, approved }` in `src/ipc.rs`, with their serde round-trip tests in the same file's test items;
   - the `kind()` name in `src/ipc_types.rs`;
   - the blocked-state and permission-kind arms in `src/cli/program_status_emit.rs`;
   - `auto_deny_raw_prompt` in `src/cli/commands/ask.rs`, with the test `raw_mode_denies_a_trial_prompt`;
   - the client panel module `src/cli/commands/stream_prompts_trial.rs`, declared in `stream.rs` with `#[path]`;
   - the dispatch arm in `stream_ask.rs`;
   - the daemon side, `ask_once` in `src/daemon/executor/dispatch_fit.rs`: send the frame, then read one reply under `USER_PROMPT_TIMEOUT`. EOF is an error; anything else that is not an approval for this id is a decline.
2. **The difference: this prompt has a session approval and a typed redirect**, as the MCP prompt does:
   - `src/cli/commands/stream_prompts_mcp.rs`: `build_approval_prompt`, `parse_approval_response` and `read_approval_input`; the `✓ auto-approved (session)` line; a grant inserted into `SessionApproval` on `A`;
   - `parse_mcp_reply` in `src/daemon/executor/dispatch_mcp.rs`: approved, declined, or a redirect carrying the typed text, and a reply for another id is a decline.
3. **`SessionApproval`** (`src/cli/commands/approval.rs`) holds the session grants, for example `mcp_tools: HashSet<String>`. Add `sandbox_profiles: HashSet<String>`, keyed by the profile name. Do **not** add it to `summary()` or `GrantSummary`: the status bar's sandbox view is phase 05.
4. **The plain-language wording already exists** for fit drafts. `src/config/fit_grants.rs`'s private `profile_grants` writes `workload: …`, `mixin: …`, `network: none (no host is reachable)` / `network: through the sbx proxy` / `host denied: …`, and `mount: <host> at <path>, read-only|read-write`. Factor the network and mount wording into a shared function so both use it. `draft_grants`'s output must not change: its existing tests (`draft_grants_names_every_grant_in_order` and the others in that file) are the preservation check.
5. **`SandboxSecret`** (`src/config/sandbox.rs`) has `service: Option<String>` (a service secret) or `env: Option<String>` (a custom secret's variable name). A secret line names only those, **never** `source`.
6. **`src/ipc.rs` is about 785 production lines** (its tests begin near line 786), and the cap is 800. If the two variants push it over, add `file src/ipc.rs <n>` to `tests/hygiene_allowlist.txt` with a one-line reason. That is accepted (PE). Keep the variants' doc comments short.
7. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside the test module.
8. **Adding a `Request` or `Response` variant does not bump `PROTOCOL_VERSION`** (CLAUDE.md invariant). Do not bump it.
9. **Calibration from 02a and 02b.** Assert whole values. Use `assert_eq!` on the line vectors and on the panel lines, never `contains` alone. A test of the session grant drives the real handler logic, not a copy of it.

## Closed file list

- `src/config/fit_grants.rs`, and a new `src/config/sandbox_shell_lines.rs` (or the builder inside `fit_grants.rs` if you prefer one file; `config/mod.rs` declares a new module)
- `src/ipc.rs`, `src/ipc_types.rs`
- `src/cli/program_status_emit.rs`, `src/cli/commands/ask.rs`, `src/cli/commands/approval.rs`, `src/cli/commands/stream.rs` (the `#[path]` declaration only), `src/cli/commands/stream_ask.rs`, and a new `src/cli/commands/stream_prompts_sandbox.rs`
- `src/daemon/executor/shell_sandbox.rs` (the ask helper)
- `tests/hygiene_allowlist.txt` (only if fact 6 applies), this phase doc, and the M50 README row

## Edit order

1. **The line builder** (pure, in `config`):

   ```
   pub fn sandbox_shell_lines(profile_name: &str, profile: &SandboxProfile, agent: Option<&str>) -> Vec<String>
   ```

   The lines, in order:
   - `profile: <profile_name>`;
   - `workload: <agent> (an sbx built-in agent)` when `agent` is given, else `workload: <profile.kit>`;
   - one `mixin: <m>` per mixin;
   - the network line or lines, in fit_grants' wording;
   - one `mount: …` per mount, in fit_grants' wording;
   - one `secret: <service>` per service secret and one `secret: <env> (custom)` per custom secret;
   - last, the fixed line `the sandbox is removed when the shell closes`.

   It never reads `source`, so a secret's source can never appear.
2. **The frames.**
   - `Response::SandboxShellPrompt { id: String, profile: String, lines: Vec<String> }`;
   - `Request::SandboxShellResponse { id: String, approved: bool, #[serde(default)] user_message: Option<String> }`;
   - the `kind()` name `SandboxShellPrompt`;
   - the two `program_status_emit` arms;
   - `ask.rs` denies it (`approved: false`, no message).
3. **The session grant.** Add `SessionApproval.sandbox_profiles`.
4. **The client panel**, a new `stream_prompts_sandbox.rs` with a `handle_sandbox_shell_prompt` in the trial handler's shape:
   - the header `\n  ⧉ AI wants to open a shell in a new sandbox\n`, then each line indented four spaces;
   - when the session already holds the profile, commit `  ✓ auto-approved (session)\n` and approve without reading input;
   - otherwise read one answer with `build_approval_prompt("this profile", true)`, parsed by `parse_approval_response`:
     - `A` inserts the profile and commits `  ✓ approved — profile <name> auto-approved for this session\n`;
     - `Y` commits `  ✓ approved\n`;
     - a timeout commits `  ⏱ approval timed out — no shell was opened\n` and declines;
     - a typed message declines and carries the text as `user_message`.
   - Then send `Request::SandboxShellResponse`.
   - Keep the decision logic in a pure function the tests can drive. The pure part takes the panel input (or `None` for a timeout) and `&mut SessionApproval`, and returns `(approved, user_message)` together with the commit lines. That way no renderer is needed in the tests.
5. **The daemon-side helper**, in `shell_sandbox.rs`:

   ```
   pub async fn ask_sandbox_shell<C: ToolClient>(call_id: &str, profile: &str, lines: Vec<String>, client: &mut C) -> anyhow::Result<SandboxShellReply>
   ```

   - `pub enum SandboxShellReply { Approved, Declined, Redirect(String) }`.
   - Mask each line (`crate::ai::mask_sensitive`) before the send.
   - EOF (`Ok(Ok(0))`) is an `Err`. A timeout, a reply for another id, another request kind or an unparseable line is `Declined`.
   - Make it `pub` like `open_sandbox_shell`, so it is not dead code before 03b wires it.

## Tests (named; none exists today)

- `sandbox_shell_lines_name_every_grant_in_order` (config). A profile with kit `k`, one mixin, `network = "proxy"` with one deny, one read-only mount, a service secret `github` and a custom secret `env = "API_TOKEN"` whose source is `from_env = "SHOULD_NOT_SHOW"`. Called with `agent: None`, the result `assert_eq!`s the exact vector. A second call with `Some("claude")` changes only the workload line, again by exact vector. Assert also that no line contains `SHOULD_NOT_SHOW`.
- `sandbox_shell_lines_say_none_for_a_mountless_offline_profile`: the default profile's exact vector (`network: none (no host is reachable)`, with no mount or secret lines).
- `a_sandbox_shell_prompt_round_trips` and `a_sandbox_shell_response_round_trips` (`ipc.rs` tests): serde both ways. `kind()` is `"SandboxShellPrompt"`. A response JSON without `user_message` deserialises to `None`.
- `raw_mode_denies_a_sandbox_shell_prompt` (`ask.rs`).
- `the_sandbox_panel_grants_the_profile_for_the_session` (client, the pure decision function):
  - `"a"` on profile `p` approves and inserts `p`;
  - a second decision on `p` with **no input** (`None` is a timeout, so this proves the grant short-circuits before reading) approves with the auto-approved line;
  - a decision on profile `q` with `None` declines with the timeout line.
- `the_sandbox_panel_redirects_a_typed_message`: input `"use the default profile"` declines with `user_message == Some("use the default profile")` and inserts nothing.
- `ask_sandbox_shell_reads_approved_declined_and_redirect` (`shell_sandbox.rs`). Drive it with a fake `ToolClient`, as `dispatch_fit.rs`'s and `dispatch_mcp.rs`'s tests do:
  - an approving reply for the id gives `Approved`;
  - an approving reply for another id gives `Declined`;
  - a reply carrying `user_message` gives `Redirect`;
  - EOF gives `Err`;
  - the sent frame's `lines` `assert_eq!` the masked input.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Remove the session-grant short-circuit in the decision function → `the_sandbox_panel_grants_the_profile_for_the_session` fails.
2. Make `ask_sandbox_shell` ignore the reply's id → `ask_sandbox_shell_reads_approved_declined_and_redirect` fails.
3. Emit the secret's `source` in a secret line → `sandbox_shell_lines_name_every_grant_in_order` fails.

## Spec

1. **Break down.** Make edit 1 by turn 8, then seed your tasks from the edit order.
2. **Implement.** Make edits 1–5 in order, with the named tests.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass: `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name together with its `test result:` line. Pin only the `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in sandbox_shell_lines_name_every_grant_in_order sandbox_shell_lines_say_none_for_a_mountless_offline_profile a_sandbox_shell_prompt_round_trips a_sandbox_shell_response_round_trips raw_mode_denies_a_sandbox_shell_prompt the_sandbox_panel_grants_the_profile_for_the_session the_sandbox_panel_redirects_a_typed_message ask_sandbox_shell_reads_approved_declined_and_redirect; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done` prints nothing.
2. `grep -c "SandboxShellPrompt" src/cli/program_status_emit.rs` prints `2`.
3. `grep -c "sandbox_profiles" src/cli/commands/approval.rs` prints `1` or more.
4. `git diff 0481bcfc -- src/ipc.rs | grep -c "PROTOCOL_VERSION"` prints `0` (preservation).
5. `cargo test --lib draft_grants 2>&1 | grep "test result"` shows 0 failed (preservation: the fit wording is unchanged).
6. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
7. **Bounce 1 ([bug-03a-1](bugs/bug-03a-1.md)): the panel shows each line once, pinned by a test.**
   - `grep -c '"    profile: {profile}' src/cli/commands/stream_prompts_sandbox.rs` prints `0`. Today it prints `1`.
   - `grep -rqE "fn the_sandbox_panel_shows_each_line_once\b" src/ || echo missing` prints nothing. Today it prints `missing`.
   - That test `assert_eq!`s `sandbox_prompt_lines(&sandbox_shell_lines("p", &SandboxProfile::default(), None))` (the takeover dropped the redundant `profile` argument) to the exact five-element vector: the header, then `"    profile: p\n"`, `"    workload: shell\n"`, `"    network: none (no host is reachable)\n"`, `"    the sandbox is removed when the shell closes\n"`. Import `SandboxProfile` and `sandbox_shell_lines` inside the test module (fact 7).
   - `cargo test --lib the_sandbox_panel_shows_each_line_once 2>&1 | grep 'test result: ok. 1 passed'` prints one line.
   - Mutation, run once after the fix: put the `profile:` push back in `sandbox_prompt_lines`. The new test FAILS. Paste its `test result:` line, and restore with `git checkout -- src/cli/commands/stream_prompts_sandbox.rs`.
8. **Bounce 1 ([bug-03a-2](bugs/bug-03a-2.md)): `draft_grants` uses the shared network wording.**
   - `grep -c "network_lines(&profile.network" src/config/fit_grants.rs` prints `1`. Today it prints `0`.
   - `grep -c '"network: through the sbx proxy"' src/config/fit_grants.rs` prints `2`. Today it prints `3`.
   - Re-run criteria 1–6 once and paste their output. Criterion 5 must still show `3 passed; 0 failed`.

## Out of scope

- `open_shell`'s new arguments and the call to the helper. That is phase 03b.
- The status bar's grant summary and `/sandbox`. That is phase 05.

## Update Log

### Update — 2026-12-16 08:17 (complete, server-authored)

**Summary:** Phase 03a is implemented end to end and committed (status left at `in-progress`; no `(complete)` entry written). `src/config/sandbox_shell_lines.rs` builds the plain-language lines, factoring the network and mount wording into shared `fit_grants` helpers so `draft_grants` output is byte-identical (its 3 tests still pass). `Response::SandboxShellPrompt` / `Request::SandboxShellResponse` round-trip with wire tests; the kind name, both `program_status_emit` arms, `ask.rs`'s raw-mode denial, and the `stream_ask.rs` dispatch arm follow the trial-prompt template. The new `stream_prompts_sandbox.rs` panel keeps its decision logic in the pure `decide_sandbox_shell` (session grant short-circuits the read) and `SessionApproval` gains `sandbox_profiles` — deliberately not in `summary()`. The daemon side gains `ask_sandbox_shell` + `SandboxShellReply` in `shell_sandbox.rs`, pub so 03b can wire it, with EOF an error and anything but an approval for this id a decline. E2E verification: fmt/clippy/build clean, full suite green (`grep -vc 'ok\.'` → 0), all six acceptance criteria outputs recorded in the phase doc's Update Log, and all three mutation checks each failed the named test once before restore.

**Notes for review:** Fact 6 applied as authorized — `src/ipc.rs` reached 808 production lines, so `file src/ipc.rs 808` was added to `tests/hygiene_allowlist.txt`. The daemon-side test drives the real `StreamClient` over in-memory buffers (same seam as `dispatch_fit_apply.rs`'s tests) rather than a hand-rolled fake; the masking assertion compares against `mask_sensitive`'s actual output (`secret:` lines are redacted by the masker, so exact-vector equality uses the masked form). `git status` is clean and the commit includes all 15 touched files.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.21.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 6.50s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


TEST
 ok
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

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.45s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-9a8ec87f6f1f8559)
kill: (3386001): No such process
kill: (-3386700): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-5a6da90ab1e9eb31)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-d8baf12065177406)
     Running tests/config_cli.rs (target/debug/deps/config_cli-ec2d314637a4a563)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-ad4628facc5476c7)
     Running tests/hygiene.rs (target/debug/deps/hygiene-0e6baf80ccd0dbb0)
     Running tests/integration.rs (target/debug/deps/integration-db1f6e4aac01a0a2)
     Running tests/isolation.rs (target/debug/deps/isolation-e06ea5daa164d46a)
     Running tests/layering.rs (target/debug/deps/layering-dd18a88da4d6e563)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-f0aeef2cfcb5675f)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-88f46071eb83187d)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-895a4dd179b8837f)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-b6f05e3d9fa01db1)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-a11c0763e605e87f)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-240594a888a7be78)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M50-live-sandboxes/README.md` — +1 -1
- `docs/dev/milestones/M50-live-sandboxes/phase-03a-sandbox-shell-prompt.md` — +50 -1
- `src/cli/commands/approval.rs` — +6 -0
- `src/cli/commands/ask.rs` — +22 -0
- `src/cli/commands/stream.rs` — +3 -0
- `src/cli/commands/stream_ask.rs` — +7 -0
- `src/cli/commands/stream_prompts_sandbox.rs` — +172 -0
- `src/cli/program_status_emit.rs` — +2 -0
- `src/config/fit_grants.rs` — +29 -5
- `src/config/mod.rs` — +1 -0
- `src/config/sandbox_shell_lines.rs` — +127 -0
- `src/daemon/executor/shell_sandbox.rs` — +170 -0
- `src/ipc.rs` — +97 -0
- `src/ipc_types.rs` — +1 -0
- `tests/hygiene_allowlist.txt` — +3 -0

**Commit:** 3ea9ec5e80a6637dbaa453a936679ad80e5bc186

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Architect spec correction — 2026-12-16 (2dc062b7)

Edit 1 specified secret lines as `secret: <name>`. `mask_sensitive` redacts that form as a `secret: value` assignment, so the panel would have shown `<REDACTED>`. M49's `fit_grants` met the same problem (`a_secret_grant_line_survives_masking`). The architect changed the lines to `secret <service> (an sbx service secret)` and `secret <env> (a custom sbx secret)`, and added `a_sandbox_secret_line_survives_masking`; the old wording makes that test fail (`test result: FAILED. 0 passed; 1 failed`). This was the spec's error, not the executor's.

### Review — 2026-12-16 (bounce 1)

- **Gates (reviewer re-run, once each):** `cargo fmt --all -- --check` clean. `cargo build` 0 warnings. `cargo clippy --all-targets --all-features -- -D warnings` clean. `cargo test` gave 16 `test result: ok.` lines and 0 non-ok lines (4533 lib passed, 10 ignored).
- **Criteria 1–6:** all met. `sbx ls --json` printed `[]` before and after the reviewer's test run. `find ~/.daemoneye -newer <marker>`, excluding `var/log`, `var/run` and `var/index`, listed nothing.
- **Allowlist:** only `file src/ipc.rs 808` was added, and nothing else grew. 808 is the measured count: with the line set to 807, the hygiene gate fails with `grew past its allowlisted 807`.
- **Mutation evidence:** accepted from the Update Log. All three mutations show the named test `FAILED` with its `test result:` line.
- **Behaviour checks that passed:**
  - `draft_grants`' wording matches `0a931b82`.
  - The handler calls the tested `decide_sandbox_shell`, short-circuits on a session grant before reading, and sends one `SandboxShellResponse`.
  - `sandbox_profiles` is not in `summary()`.
  - `ask.rs` denies the prompt. `program_status_emit` has both arms, and the `kind()` name is present.
  - `ask_sandbox_shell`: EOF is `Err`; a wrong id, another kind, an unparseable line or a timeout is `Declined`; the lines are masked before the send.
  - `PROTOCOL_VERSION` is untouched.
  - The diff adds no `unwrap`, `expect` or `panic!` outside test modules.
- **Bounced on:** [bug-03a-1](bugs/bug-03a-1.md) (major) and [bug-03a-2](bugs/bug-03a-2.md) (minor). Criteria 7 and 8 are new and fail on `f4412b4b`.
- **Nits (no bounce):**
  - The allowlist reason says the wire tests push `ipc.rs` past its cap, but test items are not counted. The two variants are what pushed it over.
  - `sandbox_prompt_lines`' header is `format!` with no arguments. `.to_string()` would do.
  - The response round-trip tests use `matches!`, because `Request` has no `PartialEq`. That is acceptable.

### Review verdict — 2026-12-16

- **Verdict:** escalated. The executor built the phase; the architect took over its one bounce.
- **Bounces:** 1.
  - [bug-03a-1](bugs/bug-03a-1.md) (major): the panel printed the `profile:` line twice, and no test pinned the panel lines.
  - [bug-03a-2](bugs/bug-03a-2.md) (minor): `draft_grants` kept its own copy of the network wording instead of sharing it.
- **Executor:**
  - GLM-5.3-Flash built the phase in 176 turns.
  - Claude Opus 5.5 (direct) made the spec correction `2dc062b7` and the bounce fix `8707860b`.
- **Scope deviations:** `file src/ipc.rs 808` was added to the allowlist, as fact 6 authorised.
- **Calibration:**
  - The spec's own error: the secret lines' wording was masked. A plain-language line that passes through `mask_sensitive` must avoid `<word>: <value>` for the masker's key words (`secret`, `token`, `password`, `api_key`), and its test should run the masker.
  - A spec asking for "the tests pin every line" should name the test.
- **Takeover evidence:**
  - fmt and clippy `-D warnings` are clean.
  - `cargo test` printed 16 `test result:` lines, all `ok.`; the lib line was `4534 passed; 0 failed; 10 ignored`.
  - `sbx ls --json` printed `[]` before and after the run.
  - Criterion 7: the grep count is `0`, and `the_sandbox_panel_shows_each_line_once` printed `test result: ok. 1 passed`. Mutation check: adding a second `profile` line makes it fail with `test result: FAILED. 0 passed; 1 failed`.
  - Criterion 8: the grep counts are `1` and `2`, and `draft_grants` printed `3 passed; 0 failed`.
