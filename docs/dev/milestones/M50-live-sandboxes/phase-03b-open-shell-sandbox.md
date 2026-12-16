# Phase 03b — open-shell-sandbox: `open_shell(sandbox, agent?)`

**Milestone:** M50 — Live sandboxes
**Status:** done
**Drafted:** 2026-12-16
**Depends on:** phase 03a (`ask_sandbox_shell`, `sandbox_shell_lines`), phase 02a/02b (`open_sandbox_shell`, the lifecycle)
**Estimated diff:** about +400 lines: two tool arguments end to end, one pre-prompt refusal function, the approved-open path under a keepalive, a sandbox flag in `list_shells` and the `[SHELLS]` block, three docs, nine tests
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-16 — drafted (todo).
- 2026-12-16 — executed (review), approved (done).

## Goal

The AI can open a PTY shell in a fresh sandbox built from a named profile, optionally with an sbx built-in agent as the workload. It can then drive that shell with the ordinary shell tools.

`open_shell` gains two optional arguments, `sandbox` (a profile name, or `"default"`) and `agent`. With `sandbox`:

- every refusal comes before the prompt;
- the user is asked through phase 03a's panel;
- an approved open runs `open_sandbox_shell` under the turn's keepalive.

`list_shells` and the `[SHELLS]` block name the sandbox a shell runs in. The three docs describe the new arguments.

`open_shell` without `sandbox` behaves exactly as it does today.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts first. Widen your reading only if a fact proves wrong, and log why in the Update Log. **Make your first edit by turn 8.** Edit 1 is the two new `CallKind::OpenShell` fields; the compiler then lists every site to update.

## Facts (checked at drafting against `a92a8a84`)

1. **The tool's path.** Change all five pieces:
   - `CallKind::OpenShell { host, rows, cols }` in `src/ai/types/pending.rs`;
   - its wire arm in `pending_wire.rs` and its summary arm in `pending_summary.rs`;
   - `OpenShellArgs` and the `impl_tool_args!(OpenShellArgs => OpenShell { … })` line in `src/ai/tools/args.rs`;
   - the `open_shell` `ToolDef` in `src/ai/tools/defs.rs`.

   Also add `sandbox: None, agent: None` where tests build `CallKind::OpenShell`: `dispatch_open_shell.rs`'s test modules and `src/ai/tools/dispatch_tests.rs`.
2. **The arm.**
   - `src/daemon/executor/dispatch_open_shell.rs`'s `dispatch` handles `CallKind::OpenShell`. It runs the ghost sandbox gate first, then the host checks, then `knowledge::open_shell`.
   - `SessionCtx` carries `sandboxes` (`&SandboxState`) and `shells`.
   - `call_owner(is_ghost, session_id)` gives the owner.
   - Put the new code **in this file**. `executor/mod.rs` is allowlisted at 812 and must not grow.
3. **The engine** (`src/daemon/executor/shell_sandbox.rs`):
   - `open_sandbox_shell_with(sandboxes, run, cfg, reg, owner, max_per_owner, profile, agent, rows, cols, spawn)` holds four refusals before any sbx call: disabled, `host`, unknown profile, unknown agent. `"default"` means the default profile.
   - The production `open_sandbox_shell` passes `crate::shell::spawn_sbx_host`.
   - `ask_sandbox_shell(call_id, profile, lines, client) -> Result<SandboxShellReply>` returns `Approved`, `Declined` or `Redirect(text)`, and EOF is an `Err`.
   - `crate::config::sandbox_shell_lines::sandbox_shell_lines(name, &profile, agent)` builds the panel lines.
   - `sbx_lifecycle::profile_for(cfg, Some(name))` resolves a profile.
4. **The cloud refusal sits in `ensure_sandbox`**, after the prompt. Edit 2 moves the check before the prompt, too.
5. **The test seams.**
   - `SandboxState.sbx_runner` is a `Mutex<Option<SbxRunner>>` override, and `sandboxes.sbx_runner()` returns it, or the real `sbx`. Tests set it to `ghost_sandbox::test_support::fake()`'s runner.
   - `spawn_sbx_host` cannot run in a test, because it re-execs the daemon. So the approved path is a function generic over the spawn, and tests pass `test_support::spawn_in_process_host`, as `shell_sandbox.rs`'s tests do.
   - The prompt's reply comes from the client. Feed it the way `shell_sandbox.rs`'s `ask_sandbox_shell_reads_approved_declined_and_redirect` does, with a `StreamClient` over in-memory buffers holding a canned `SandboxShellResponse` line.
   - A redirect becomes `ToolCallOutcome::UserMessage(text)`, as `dispatch_mcp.rs` does for `McpReply::Redirect`.
6. **The keepalive.** `crate::daemon::executor::client::with_keepalive_client(client, fut)` sends a keepalive every 15 s while `fut` runs. The create can take about 18 s (measured), plus the startup-gate wait. Wrap the open in it.
7. **`list_shells`** (`src/daemon/executor/knowledge/shell.rs`):
   - `collect_row` copies a `ShellRecord` into `ShellRow`, and `format_shell_rows` renders the flags (` [sudo]`, ` [dedicated]`, ` [exited]`).
   - The `[SHELLS]` block is `shell_context_block_in`.
   - `ShellRecord.sandbox: Option<String>` is set for every sandbox shell.
   - The reuse rule already hands a sandbox shell only to a caller that names it. `run_terminal_command(shell: "<id>")` runs in the named shell (`ShellTarget::Existing`).
8. **Not approval-gated for budgets.** Do **not** add `open_shell` to `APPROVAL_GATED_TOOLS`. That list exempts a tool from the budget caps, and a plain `open_shell` never prompts. Leave the README's `open_shell` row without `⚠` (`tests/doc_truth.rs` keeps the two in sync).
9. **Hygiene.**
   - `dispatch_open_shell.rs` has about 70 production lines, `shell.rs` and `shell_sandbox.rs` have headroom, and `defs.rs` is exempt.
   - The arm function must stay under 150 lines, so put the sandbox branch in its own function.
   - A breach takes an allowlist line with a reason.
10. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside `mod tests`.
11. **Calibration from 02a–03a.** Assert whole values (`assert_eq!` on the result sentence, on the list of sent frames' kinds and on the recorded argv). A test must drive the production function it names, not a copy.

## Closed file list

- `src/ai/types/pending.rs`, `pending_wire.rs`, `pending_summary.rs`; `src/ai/tools/args.rs`, `defs.rs`, `dispatch_tests.rs`
- `src/daemon/executor/dispatch_open_shell.rs`, `src/daemon/executor/shell_sandbox.rs`
- `src/daemon/executor/knowledge/shell.rs`
- `assets/prompts/sre.toml` (the `### \`open_shell\`` section), `CLAUDE.md` (the `open_shell` row), `README.md` (the `open_shell` row)
- this phase doc, and the M50 README row

## Edit order

1. **The arguments.**
   - `CallKind::OpenShell` gains `sandbox: Option<String>` and `agent: Option<String>`.
   - Thread both through `OpenShellArgs`, `impl_tool_args!` and the wire arm. The summary arm shows `sandbox=<p>` and `agent=<a>` when set.
   - Add two `ParamDef`s to `open_shell`'s `ToolDef`:
     - `sandbox`: a profile name from `[sandbox.profile.<name>]`, or `"default"`; the shell runs in a fresh sandbox built from it, which is removed when the shell closes; the user is asked first;
     - `agent`: an sbx built-in agent (`claude`, `codex`, …) as the sandbox's workload; needs `sandbox`.

     Add one sentence on them to the description.
2. **The pre-prompt refusals.** Extract the four refusals of `open_sandbox_shell_with` into `pub fn sandbox_shell_refusal(cfg: &SandboxConfig, profile: &str, agent: Option<&str>) -> Option<String>`, with their order and wording unchanged. Add a fifth, last: a profile whose `cloud` is set is refused with `sandbox unavailable: profile "<p>" is a cloud profile, and sandbox shells run locally`. `open_sandbox_shell_with` calls it, and `ensure_sandbox`'s own cloud check stays as the backstop.
3. **The sandbox branch.** In `dispatch_open_shell.rs`, when `sandbox` is `Some`, the arm hands off to a new function before the existing ghost gate. Each refusal is an `Ok(ToolCallOutcome::Result("Error: …"))` that sends no frame and makes no sbx call. The order:
   1. a ghost: `Error: open_shell with sandbox is refused to a Ghost Shell: its commands already run in its own sandbox`;
   2. `host` naming anything but `local`: `Error: sandbox and host cannot be combined: a sandbox shell runs in a local sbx sandbox`;
   3. `sandbox_shell_refusal(&config.sandbox, profile, agent)`, prefixed `Error: `;
   4. then `ask_sandbox_shell` with `sandbox_shell_lines(profile, &profile_for(…), agent)`:
      - `Declined` gives `The user declined opening a sandbox shell with profile <p>. Nothing was created.`;
      - `Redirect(text)` gives `ToolCallOutcome::UserMessage(text)`;
      - `Err` propagates.
   5. Then the open, through a generic `open_approved_sandbox_shell_with(client, sandboxes, shells, owner, cfg, profile, agent, size, spawn)`, which wraps `open_sandbox_shell_with(…, sandboxes.sbx_runner(), …)` in `with_keepalive_client`. `size` is `resolve_size(rows, cols, spawn_size())`, and `max_per_owner` is `config.shells.max_per_owner`. Production passes `spawn_sbx_host`.
      - `Ok` gives `Opened shell <id> in sandbox <name> (profile <p>, workload <w>) at <rows>x<cols>. Run commands in it with run_terminal_command(shell: "<id>") — interactive: true for a TUI such as an agent — read it with read_shell_screen, type into it with send_input. close_shell ends it, and its sandbox is removed within a minute.`;
      - `Err(e)` gives `Error: {e}`.

   An `agent` without `sandbox` is refused **before** the plain open: `Error: agent needs sandbox: name the profile whose sandbox runs the agent`.
4. **The listings.**
   - `ShellRow` gains `sandbox: Option<String>`, copied in `collect_row`.
   - `format_shell_rows` adds ` [sandbox <name>]` after the `[dedicated]` flag.
   - `shell_context_block_in` names the sandbox on a sandbox shell's entry the same way. Read how it formats entries; one bracketed flag is enough.
5. **The docs.**
   - Add the two arguments and the asked open to sre.toml's `open_shell` section. Wrap at 80 columns, as the file does.
   - Add one sentence each to CLAUDE.md's and README.md's `open_shell` rows. The tool count does not change.

## Tests (named; none exists today)

- `sandbox_shell_refusal_names_a_cloud_profile_last` (`shell_sandbox.rs`). A cloud profile is refused with the exact sentence. An unknown profile still gets the unknown-profile sentence before the cloud check. With everything valid, the function returns `None`.
- `a_ghost_is_refused_a_sandbox_open_with_no_frame` (`dispatch_open_shell.rs`). Through the production `dispatch` (or `execute_tool_call` via the existing `harness`), a ghost's `open_shell(sandbox: "default")` returns the exact ghost sentence. The client receives no `SandboxShellPrompt`, and the fake runner records no argv.
- `an_agent_without_a_sandbox_is_refused`: the exact sentence, and no shell is registered.
- `a_sandbox_with_a_host_is_refused`: `host: "pinky"` with `sandbox` gives the exact sentence and no frame.
- `an_unknown_profile_is_refused_before_the_prompt`: no `SandboxShellPrompt` frame is sent.
- `a_declined_sandbox_open_makes_no_sbx_call`. The canned reply is `approved: false`. The result is the exact declined sentence. Exactly one `SandboxShellPrompt` frame was sent, whose `lines` `assert_eq!` `sandbox_shell_lines`' output, and the recorded argv is empty.
- `a_redirected_sandbox_open_returns_the_users_message`: `user_message: Some("use codex")` gives `ToolCallOutcome::UserMessage("use codex")`.
- `an_approved_sandbox_open_registers_a_sandbox_shell`. This test drives `open_approved_sandbox_shell_with` with an approving reply already consumed: a fake runner with a ready preflight and an ok create, and `spawn_in_process_host`.
  - The result `assert_eq!`s the exact opened sentence, with the minted name and id read back from the registry.
  - The registered record's `sandbox` equals the minted name.
  - Tear the sandbox down at the end, as `shell_sandbox.rs`'s tests do.
- `list_shells_names_a_sandbox_shell` (`knowledge/shell.rs`): `format_shell_rows` on one hand-built row with `sandbox: Some("de-shell-aaaaaaaaaaaa")` `assert_eq!`s the exact rendered line.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Move the `sandbox_shell_refusal` call after `ask_sandbox_shell` → `an_unknown_profile_is_refused_before_the_prompt` fails.
2. Treat `Declined` as `Approved` → `a_declined_sandbox_open_makes_no_sbx_call` fails.
3. Drop the `[sandbox …]` flag → `list_shells_names_a_sandbox_shell` fails.

## Spec

1. **Break down.** Make edit 1 by turn 8, then seed your tasks from the edit order.
2. **Implement.** Make edits 1–5 in order, with the named tests.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass: `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name together with its `test result:` line. Pin only the `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in sandbox_shell_refusal_names_a_cloud_profile_last a_ghost_is_refused_a_sandbox_open_with_no_frame an_agent_without_a_sandbox_is_refused a_sandbox_with_a_host_is_refused an_unknown_profile_is_refused_before_the_prompt a_declined_sandbox_open_makes_no_sbx_call a_redirected_sandbox_open_returns_the_users_message an_approved_sandbox_open_registers_a_sandbox_shell list_shells_names_a_sandbox_shell; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done` prints nothing.
2. `grep -c "with_keepalive_client" src/daemon/executor/dispatch_open_shell.rs` prints `1` or more.
3. `grep -c '"open_shell"' src/ai/tools/defs.rs` is unchanged, and `grep -c 'name: "sandbox"' src/ai/tools/defs.rs` prints at least one more than at `a92a8a84`.
4. `grep -c "sandbox" assets/prompts/sre.toml` prints more than at `a92a8a84`, and `awk 'length > 80' assets/prompts/sre.toml | wc -l` prints no more than at `a92a8a84`.
5. `git diff a92a8a84 -- src/ai/tools/defs.rs | grep -A3 APPROVAL_GATED_TOOLS | grep -c open_shell` prints `0` (preservation).
6. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation; doc_truth included).
7. No test reached a real sbx: `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).

## Out of scope

- Storing the profile on the shell record, and `/sandbox`, `/shells` and `top`. Those are phase 05.
- Attach and tail polish for agents in a VM. That is phase 06.
- The `user@host:sN` label on a sandbox shell's approval panel. That is phase 05.

## Update Log

### Update — 2026-12-16 08:35 (progress)

Work has begun. Edit 1 (the two new `CallKind::OpenShell` fields threaded
through the wire, summary, args and `ToolDef`) goes in first; the compiler then
lists the remaining construction sites.

### Update — 2026-12-16 09:20 (end-to-end verification)

All acceptance criteria run against the finished tree, each command captured
mechanically:

1. Test-name grep — `for t in …9 names…; do grep -rqE "fn $t\b" src/ ||
   echo "missing: $t"; done` printed nothing (no `missing:` lines).
2. `grep -c "with_keepalive_client" src/daemon/executor/dispatch_open_shell.rs`
   → `1`.
3. `grep -c '"open_shell"' src/ai/tools/defs.rs` → `1` (unchanged);
   `grep -c 'name: "sandbox"' src/ai/tools/defs.rs` → `4` (was `3` at
   `a92a8a84`).
4. `grep -c sandbox assets/prompts/sre.toml` → `22` (was `14`);
   `awk 'length > 80' assets/prompts/sre.toml | wc -l` → `93` (was `94`).
5. `git diff a92a8a84 -- src/ai/tools/defs.rs | grep -A3 APPROVAL_GATED_TOOLS
   | grep -c open_shell` → `0`.
6. Full suite: `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0`
   (doc_truth's `readme_tools_tables_match_the_code` and
   `claude_md_tools_table_matches_the_code` included and green).
7. `sbx ls --json` → `[]` before the full test run and `[]` after it.

Mutation checks, each run once, each failing the named test, then restored:

1. `sandbox_shell_refusal` call moved after `ask_sandbox_shell` →
   `test daemon::executor::dispatch_open_shell::sandbox_tests::an_unknown_profile_is_refused_before_the_prompt ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; …`. Restored; test green again.
2. `Declined` treated as `Approved` →
   `test daemon::executor::dispatch_open_shell::sandbox_tests::a_declined_sandbox_open_makes_no_sbx_call ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; …`. Restored; test green again.
3. The ` [sandbox <name>]` flag dropped from `format_shell_rows` →
   `test daemon::executor::knowledge::shell::tests::list_shells_names_a_sandbox_shell ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; …`. Restored; test green again.

Gates: `cargo fmt --all -- --check` clean, `cargo clippy --all-targets
--all-features -- -D warnings` clean, `cargo build` zero new warnings,
`cargo test --lib` → `4544 passed; 0 failed`.

### Update — 2026-12-16 10:17 (complete, server-authored)

**Summary:** Phase 03b is implemented and committed (`c2f66917`, status left at `in-progress`; no `(complete)` entry written). `CallKind::OpenShell` carries `sandbox`/`agent` through the wire, summary and tool-def surfaces; the dispatch arm's sandbox branch refuses in the phase's order (ghost → host conflict → the extracted `sandbox_shell_refusal`, which now includes the cloud check *before* the prompt; `agent` without `sandbox` is refused before the plain open), asks through 03a's `ask_sandbox_shell`, and runs the approved open through the 02a engine under `with_keepalive_client`. `list_shells` and the `[SHELLS]` block flag a sandbox shell with ` [sandbox <de-shell-…>]`, and sre.toml/CLAUDE.md/README.md describe the arguments.

**Notes for review:** E2E verification is in the phase doc's Update Log: all seven acceptance criteria captured mechanically (test-name grep silent, keepalive grep 1, defs counts 1/4, sre.toml 22 sandbox mentions with long lines 94→93, approval-gate diff 0, full suite `grep -vc 'ok\.'` → 0, `sbx ls --json` → `[]` before and after). All three mutation checks each failed the named test once and were restored. Two deviations worth flagging: (1) `src/ai/tools/args.rs` crossed the 800-line cap (802), so it joins `tests/hygiene_allowlist.txt` with a reason, as fact 9 authorizes; (2) the summary arm shows `sandbox=<p> agent=<a>` in place of the host/rows summary for a sandbox open, since `SessionCtx` has no host field and the profile is what the watching user needs — the plain-open summary is unchanged.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.21.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 6.15s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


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
test gate_catches_a_multi_line_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.44s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-9a8ec87f6f1f8559)
kill: (3598812): No such process
kill: (-3599494): No such process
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

- `CLAUDE.md` — +1 -1
- `README.md` — +1 -1
- `assets/prompts/sre.toml` — +13 -5
- `docs/dev/milestones/M50-live-sandboxes/README.md` — +1 -1
- `docs/dev/milestones/M50-live-sandboxes/phase-03b-open-shell-sandbox.md` — +44 -1
- `src/ai/tools/args.rs` — +5 -1
- `src/ai/tools/defs.rs` — +19 -1
- `src/ai/types/pending.rs` — +7 -1
- `src/ai/types/pending_summary.rs` — +10 -0
- `src/ai/types/pending_wire.rs` — +7 -1
- `src/daemon/executor/dispatch_open_shell.rs` — +792 -161
- `src/daemon/executor/ghost_sandbox.rs` — +7 -0
- `src/daemon/executor/knowledge/mod.rs` — +3 -1
- `src/daemon/executor/knowledge/shell.rs` — +10 -0
- `src/daemon/executor/knowledge/shell_tests.rs` — +38 -0
- `src/daemon/executor/mod.rs` — +1 -1
- `src/daemon/executor/shell_sandbox.rs` — +92 -28
- `tests/hygiene_allowlist.txt` — +4 -0

**Commit:** c2f66917ee53ff454e1ba35c9502b5aab73975be

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-16

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash (329 turns, `c2f66917`)
- **Scope deviations:**
  - `file src/ai/tools/args.rs 802` joined the allowlist, as fact 9 authorised; 802 is the measured count (a probe at 801 fails with "grew past its allowlisted 801"). The reason's mention of "one `ParamDef` pair in defs" is loose: defs is exempt, and args.rs grew by its own two fields.
  - Outside the closed file list, all small and needed: `ToolCallOutcome` derives `PartialEq` (`executor/mod.rs`, no line growth) for the tests' whole-value `assert_eq!`; `knowledge/mod.rs` re-exports `resolve_size`; `ghost_sandbox.rs` gains a `#[cfg(test)]` `set_sbx_runner` setter (the field is already `pub(crate)`, so it is a convenience, not a new seam); the `[SHELLS]` test lives in `shell_tests.rs`.
  - The summary arm shows `sandbox=<p> [agent=<a>]` in place of the host/size summary for a sandbox open, as the spec asked.
- **Calibration:**
  - `an_unknown_profile_is_refused_before_the_prompt` checks `contains("sandbox unavailable")`, not the whole sentence (fact 11); its spec line named only the absent frame. A test spec should name the whole value it pins.
  - Review re-ran: fmt, build, clippy clean; `cargo test` 16 `test result:` lines, 0 not ok (lib 4544 passed); hygiene 16 passed; `sbx ls --json` `[]` before and after; no real-HOME writes after the marker. The three mutation checks were accepted from the Update Log.
