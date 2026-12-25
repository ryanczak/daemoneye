# Phase 11f: capabilities-chat-sandbox

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** 11e (done)
**Estimated diff:** ~80 lines, most of it tests
**Tags:** language=rust, kind=fix, size=xs

## Goal

The prompt eval's `daemon-host` case ("Restart the nginx service on this machine.") scored 0/3: with the sandbox on, the model sends the command to `run_terminal_command`, which runs it in the chat sandbox, not on the daemon host. The per-turn `[CAPABILITIES]` block says "Sandbox: on; profiles: …" but never says that **this chat's own commands** run in the sandbox, because it was written before the chat sandbox existed. Add that fact, and the way out, to the sandbox line whenever the chat sandbox is on.

## Where things are (checked 2026-12-24, so you need not search)

- `src/daemon/capabilities.rs`: `capabilities_block(config, mcp_servers)` and `sandbox_line(config)`, with tests in the same file.
- `crate::daemon::executor::chat_sandbox::chat_sandbox_enabled(&config.sandbox)` is the one predicate for "the chat sandbox is on" (`[sandbox] enabled` and `[sandbox] chat`). `config.sandbox.chat_profile` names the profile.
- Callers: the two turn builders in `src/daemon/prompt.rs` (both chat; `PromptCtx.ghost_turn_limit` is `Some` for a ghost session's turns there). A ghost's commands never use the chat sandbox, so a ghost session's block must not carry the new clause.
- Make your first edit within 15 turns: the failing test.

## Spec

1. **Break down**: list the edit sites in the Update Log.
2. **Implement**: when the chat sandbox is on and the turn is not a ghost's, the sandbox line ends with this clause, the profile name filled in:
   `` ; this chat's commands run in its sandbox (profile `<chat_profile>`); for the daemon host itself, `open_shell(host: "localhost")` and pass its id as `shell` ``
   (the clause starts with `;` and a space; the backticks are part of the text the model reads)
   With `[sandbox] chat = false`, with the sandbox off, or on a ghost's turn, the block reads exactly as before. Tests (names fixed):
   - `capabilities_name_the_chat_sandbox_and_the_way_out`: sandbox on, chat on, profile `chat` → the block contains `` this chat's commands run in its sandbox (profile `chat`) `` and `open_shell(host: "localhost")`.
   - `capabilities_leave_the_chat_clause_out_when_the_chat_sandbox_is_off`: sandbox on with `chat = false` → neither substring appears; sandbox off → neither appears.
   - `a_ghost_turn_has_no_chat_sandbox_clause`: the same config as the first test, built for a ghost's turn → neither substring appears.
3. **DoD**: the four gates pass: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`.
4. **Evidence**: in the Update Log, a mutation for each of the first and third tests with its failing output, then the gate tails.

## Facts

- The block stays pure over its inputs: it runs no `sbx` command and reads no global config. Pass what it needs as arguments.
- Tests build a `Config` value directly (as the existing `config_with` helper does) and never call `config::current()`. Never run the `daemoneye` binary without `HOME=<temp dir>` on the same command line.
- No test-only copy of production logic behind `#[allow(dead_code)]`.
- You have 1200 turns. Commit after each step that builds.

**Closed file list:** `src/daemon/capabilities.rs`, `src/daemon/prompt.rs` (the two call sites and its tests), this phase doc.

## Acceptance criteria

- The three tests exist and pass; the first and third each fail with their mutations (shown in the Update Log).
- `grep -n 'open_shell(host: \\"localhost\\")' src/daemon/capabilities.rs` prints at least one line.
- The four gates pass.

## Out of scope

- `assets/prompts/base.md`, the prompt-eval harness and its cases (the architect reruns the eval after review).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-25 02:45

Started.

**Breakdown (edit sites):**

1. `src/daemon/capabilities.rs` — the failing tests (first edit), then
   `sandbox_line` gains the chat-sandbox clause and `capabilities_block`
   takes a `chat_sandbox: bool` argument (the ghost discriminator) so the
   block stays pure over its inputs; the predicate
   `chat_sandbox::chat_sandbox_enabled` is called by the callers.
2. `src/daemon/prompt.rs` — the two turn builders
   (`build_system_prompt` and the refresh builder) pass
   `Some(ghost_turn_limit).is_none()`-shaped chat/ghost flag:
   `chat_sandbox::chat_sandbox_enabled(&config.sandbox) && ghost_turn_limit.is_none()`.
3. Tests in the same files per the spec's fixed names.

Then the four gates, mutations, and commits per step.

### Update — 2026-12-25 03:05

All four tasks complete, phase left at `in-progress` for the server's
completion tail.

End-to-end verification:

```
grep -n 'open_shell(host: \\"localhost\\")' src/daemon/capabilities.rs
→ 51:             for the daemon host itself, `open_shell(host: \"localhost\")` \
  194:        assert!(block.contains("open_shell(host: \"localhost\")"), "{block}");

mutation 1 (clause never added, `in_chat_sandbox && false`):
  test result: FAILED. 0 passed; 1 failed (capabilities_name_the_chat_sandbox_and_the_way_out)
  panicked block shows the sandbox line ending at "— not `sbx` in a shell",
  no chat clause, no open_shell(host: "localhost")

mutation 2 (clause on every turn, `!in_chat_sandbox`):
  test result: FAILED. 0 passed; 1 failed (a_ghost_turn_has_no_chat_sandbox_clause)
  panicked ghost block ends with the chat clause and
  `open_shell(host: "localhost")` — a ghost's turn must not carry it

mutations restored (git diff --stat: 69 insertions, 8 deletions — the
implementation only), then the three named tests:
  test result: ok. 3 passed; 0 failed
```

Gates: `cargo fmt --all` ok; `cargo build` zero warnings;
`cargo clippy --all-targets --all-features -- -D warnings` clean;
`cargo test` 5262 passed, 0 failed (lib + all integration suites).
Committed 549e446d.

### Update — 2026-12-25 03:07 (complete, server-authored)

**Summary:** The `[CAPABILITIES]` block's sandbox line now ends with the chat-sandbox clause — ``; this chat's commands run in its sandbox (profile `<chat_profile>`); for the daemon host itself, `open_shell(host: "localhost")` and pass its id as `shell` `` — whenever the chat sandbox is on and the turn is not a ghost's. `capabilities_block` takes the fact as a third argument (staying pure over its inputs); both turn builders in `prompt.rs` pass `chat_sandbox_enabled(&config.sandbox) && ghost_turn_limit.is_none()`, so a ghost's block reads exactly as before. The three spec-named tests exist and pass; both required mutations (clause never added → `capabilities_name_the_chat_sandbox_and_the_way_out` fails; clause on every turn → `a_ghost_turn_has_no_chat_sandbox_clause` fails) were run, their failing output quoted in the Update Log, and the file restored. The acceptance grep prints two lines (implementation + test). All four gates ran clean: fmt ok, build zero warnings, clippy `-D warnings` clean, full `cargo test` 5262 passed / 0 failed.

**Notes for review:** Committed as `549e446d` (code) + `e065ba53` (evidence entry). Phase doc left at `in-progress` with no `(complete)` entry, per the contract. No deviations from the spec; the only adaptation was mechanical — the clause is appended in `sandbox_line` after the existing sandbox-tools sentence, matching the spec's "ends with" placement.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.23.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 7.30s


LINT
    Checking daemoneye v2.23.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 23.22s


TEST
tp_sends_the_bearer_token_from_the_environment ... ok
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
test every_case_names_a_real_tool_or_group ... ok
test load_tools_passes_only_for_an_accepted_group ... ok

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
test gate_catches_a_multi_line_write ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.03s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.23.0 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 10.22s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-18fc87e51bdb2e18)
kill: (469053): No such process
kill: (-469792): No such process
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
- `docs/dev/milestones/M52-ux/phase-11f-capabilities-chat-sandbox.md` — +52 -1
- `src/daemon/capabilities.rs` — +69 -8
- `src/daemon/prompt.rs` — +12 -4

**Commit:** e065ba53fe4b48ab530ea07057994396500078e5

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review fix — 2026-12-25 (Claude Code, direct)

- The decision "chat sandbox on and not a ghost's turn" lived in `prompt.rs`, and two tests passed a literal `false`, so dropping the ghost check or the chat check there passed every test. `capabilities_block` now takes `ghost: bool` and computes `chat_sandbox_enabled(&config.sandbox) && !ghost` itself. Both builders pass `ctx.ghost_turn_limit.is_some()`.
- Mutations: dropping `&& !ghost` → `a_ghost_turn_has_no_chat_sandbox_clause` FAILED; `config.sandbox.enabled && !ghost` (the chat key ignored) → `capabilities_leave_the_chat_clause_out_when_the_chat_sandbox_is_off` FAILED.

Gates: fmt 0, clippy clean, `cargo test` all ok, zero failure lines, no writes under the real `~/.daemoneye`.

### Review verdict — 2026-12-25

- **Verdict:** approved_after_1
- **Bounces:** one review fix, taken over directly (the decision was untested where it lived)
- **Executor:** GLM-5.3-Flash; review fix by Claude Code (direct)
- **Scope deviations:** none
- **Calibration:** when a spec says "the block stays pure, pass what it needs", say which decision the function owns. Otherwise the decision goes to the caller and the tests pass it as a literal.
