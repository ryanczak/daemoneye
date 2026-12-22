# Phase 05d: agent-role

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** phase-05b1 (done), phase-05e (done)
**Estimated diff:** ~200 lines, most of them tests
**Tags:** language=rust, kind=feature, size=s

## Goal

A named agent's `prompt` is stored by `create_agent` and shown by `read_agent`, but it never reaches the model: `build_ghost_prompt` (`src/daemon/ghost/prompt.rs`) always uses `config.ai.role`, so every named agent runs in the configured role (milestone README, Findings and decision 8). This phase makes the agent's prompt its role. A ghost whose config names an agent with a non-empty `prompt` gets that prompt, one blank line, then the built-in base, in place of the configured role's text. A ghost with no agent, or an agent whose prompt is empty, keeps today's prompt.

## Design

**The prompt text.** Add one function, `system_prompt_for_text`, to `src/config/roles.rs` beside `system_prompt`: given a role's text, it returns that text with trailing whitespace trimmed, one blank line, then `BASE_PROMPT`, the same shape `system_prompt` builds. Have `system_prompt` use it, so the two cannot drift apart. Re-export it from `src/config/mod.rs` with `system_prompt`.

**The ghost.** In `build_ghost_prompt`, read the agent name from the session's ghost config (`GhostConfig.agent`, which `apply_agent_to_ghost_config` sets for a runbook's `agent:` and for `spawn_ghost_shell`'s `agent`). When there is one, load it with `crate::agents::load_agent`:
- The agent loads and its `prompt` is non-empty after trimming: the system base is that prompt on top of the base, through the new function.
- The agent has an empty prompt: the configured role, as today, with no log line.
- The agent cannot be loaded (deleted since the run started, or unreadable): the configured role, plus one `log::warn!` naming the ghost's session id, the agent and the error.

Everything after the system base (the execution context, the seeded steps, the skills block, the agents block) is unchanged.

**Text.**
- `AgentConfig.prompt`'s doc comment in `src/agents/mod.rs`: the agent's role, the text placed before the built-in base in its ghosts' system prompt, in place of the configured `[ai] role`; empty means the configured role.
- `create_agent`'s `prompt` parameter description in `src/ai/tools/defs.rs`, which today says "layered on top of the default SRE prompt": the same meaning, in one sentence.
- Nothing in `assets/prompts/` changes.

## Facts

1. Tests that write an agent need a temporary HOME: take `crate::test_home()` once per test (it is not re-entrant) and write the agent with the crate's own agent-writing function, as `src/agents/mod.rs`'s tests do. Never write under the real `~/.daemoneye`.
2. `build_ghost_prompt` reads the session store. Find how the existing ghost tests put a ghost session with a `GhostConfig` into a `SessionStore` (`grep -rn "ghost_config\|GhostConfig {" src/daemon/ghost*`), and follow that.
3. `src/agents/mod.rs` is near the 800-line production cap, so add nothing there except the doc comment. `src/daemon/ghost/prompt.rs` and `src/config/roles.rs` have room. Put new tests in the file's existing test module, or in a new `#[cfg(test)]` child test file if that module's file is over 2000 lines.
4. Never run the `daemoneye` binary (`cargo run` included) without `HOME` set to a temporary directory **on the same command line**.

**Closed file list:** `src/config/roles.rs`, `src/config/mod.rs` (the re-export), `src/daemon/ghost/prompt.rs` and its tests, `src/agents/mod.rs` (the doc comment only), `src/ai/tools/defs.rs` (the one parameter description), this phase doc.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: the new function in `roles.rs`, then `system_prompt` through it. Edit order: `roles.rs` with its test, `mod.rs`, `ghost/prompt.rs`, the ghost tests, the two texts. Commit after each step that builds.

## Tests (names are fixed)

- `system_prompt_for_text_puts_the_text_before_the_base` (`roles.rs`): the result starts with the given text, ends with `BASE_PROMPT`, and `system_prompt("sre")` equals the new function applied to the `sre` role's text.
- `a_ghost_runs_in_its_agents_prompt`: an agent whose prompt is a unique sentence, and a ghost session naming it. The system prompt starts with that sentence, contains `BASE_PROMPT`, and does **not** contain the configured role's first line (the `daemoneye` role's "You are DaemonEye, a conductor").
- `a_ghost_with_no_agent_prompt_keeps_the_configured_role`: one ghost naming an agent whose prompt is empty, one naming no agent. Both system prompts start with the configured role's text.
- `a_ghost_whose_agent_is_gone_keeps_the_configured_role`: a ghost naming an agent that does not exist. The system prompt starts with the configured role's text.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore from the copy, and confirm with `cmp`; the named test must FAIL, and a mutation that does not compile is not evidence)

1. In `build_ghost_prompt`, always use `config.ai.role` (skip the agent lookup) → `a_ghost_runs_in_its_agents_prompt`.
2. Use the agent's prompt even when it is empty → `a_ghost_with_no_agent_prompt_keeps_the_configured_role`.

**Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the Design and the four named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the two mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1 and 2 fail today; run each from `bash -c '…'`, once)

1. `for t in system_prompt_for_text_puts_the_text_before_the_base a_ghost_runs_in_its_agents_prompt a_ghost_with_no_agent_prompt_keeps_the_configured_role a_ghost_whose_agent_is_gone_keeps_the_configured_role; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `grep -c "default SRE prompt" src/ai/tools/defs.rs src/agents/mod.rs` prints `0` for both files.
3. The four gates exit 0.

## Out of scope

- Chat sessions: a chat has no agent, and its role is `[ai] role` or `/prompt`.
- Letting an agent name a role by name (`prompt = "sre"`): the prompt is text.
- Role management tools and the `prompts` approval gate (08a).

## Update Log

<!-- entries appended below this line -->
### Update — 2026-12-22 18:50 (started)

**Task list (edit order):**
1. `src/config/roles.rs`: add `system_prompt_for_text`, route `system_prompt` through it, add `system_prompt_for_text_puts_the_text_before_the_base`.
2. `src/config/mod.rs`: re-export `system_prompt_for_text`.
3. `src/daemon/ghost/prompt.rs`: agent lookup in `build_ghost_prompt` (non-empty prompt → agent role; empty → configured role; unloadable → configured role + `log::warn!` naming session id, agent, error).
4. Ghost tests in `src/daemon/ghost/prompt.rs`: `a_ghost_runs_in_its_agents_prompt`, `a_ghost_with_no_agent_prompt_keeps_the_configured_role`, `a_ghost_whose_agent_is_gone_keeps_the_configured_role`.
5. `src/agents/mod.rs` doc comment on `AgentConfig.prompt` only.
6. `src/ai/tools/defs.rs`: `create_agent`'s `prompt` parameter description.
7. Gates + the two mutation checks + end-to-end evidence.
### Update — 2026-12-22 19:20 (end-to-end verification)

**Acceptance criterion 1** — the four named tests exist:

```
$ for t in system_prompt_for_text_puts_the_text_before_the_base a_ghost_runs_in_its_agents_prompt a_ghost_with_no_agent_prompt_keeps_the_configured_role a_ghost_whose_agent_is_gone_keeps_the_configured_role; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done; echo "criterion-1-exit: $?"
criterion-1-exit: 0
```

(no `missing:` lines; nothing printed)

**Acceptance criterion 2** — the old description text is gone:

```
$ grep -c "default SRE prompt" src/ai/tools/defs.rs src/agents/mod.rs
src/ai/tools/defs.rs:0
src/agents/mod.rs:0
```

(grep exits 1 = no match anywhere, i.e. `0` in both files)

**Acceptance criterion 3** — each named test run once:

```
$ timeout 300 cargo test --lib -- system_prompt_for_text_puts_the_text_before_the_base
test config::roles::tests::system_prompt_for_text_puts_the_text_before_the_base ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4975 filtered out; finished in 0.01s

$ timeout 300 cargo test --lib -- a_ghost_runs_in_its_agents_prompt
test daemon::ghost::ghost_prompt_agent_role_tests::a_ghost_runs_in_its_agents_prompt ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4975 filtered out; finished in 0.04s

$ timeout 300 cargo test --lib -- a_ghost_with_no_agent_prompt_keeps_the_configured_role
test daemon::ghost::ghost_prompt_agent_role_tests::a_ghost_with_no_agent_prompt_keeps_the_configured_role ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4975 filtered out; finished in 0.05s

$ timeout 300 cargo test --lib -- a_ghost_whose_agent_is_gone_keeps_the_configured_role
test daemon::ghost::ghost_prompt_agent_role_tests::a_ghost_whose_agent_is_gone_keeps_the_configured_role ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4975 filtered out; finished in 0.04s
```

**Gates:**

```
$ cargo fmt --all -- --check && echo "fmt: exit 0"
fmt: exit 0
$ cargo build   → Finished `dev` profile
$ cargo clippy --all-targets --all-features -- -D warnings   → Finished `dev` profile
$ cargo test → 17 suites, all "test result: ok … 0 failed"; failing suites: 0
```

**Mutation check 1** — `system_base_for` always uses the configured role
(early return past the agent lookup; file copied first, restored from the
copy, confirmed with `cmp`):

```
failures:
    daemon::ghost::ghost_prompt_agent_role_tests::a_ghost_runs_in_its_agents_prompt

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4975 filtered out; finished in 0.03s
```

**Mutation check 2** — the agent's prompt used even when it is empty
(`Ok(agent) => Some(agent.prompt)`; file copied first, restored from the
copy, confirmed with `cmp`):

```
failures:
    daemon::ghost::ghost_prompt_agent_role_tests::a_ghost_with_no_agent_prompt_keeps_the_configured_role

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4975 filtered out; finished in 0.03s
```

### Update — 2026-12-22 19:43 (complete, server-authored)

**Summary:** Implemented M52 phase 05d (agent-role). `src/config/roles.rs` gained `system_prompt_for_text` (role text trimmed-end, one blank line, then `BASE_PROMPT`), with `system_prompt` routed through it so the shapes cannot drift, re-exported from `config/mod.rs`. `build_ghost_prompt` now looks up the session's `GhostConfig.agent` and, when that agent loads with a non-empty prompt, puts that prompt in place of the configured role's text via the new function; an empty agent prompt, no agent, or an unloadable agent (one `log::warn!` naming the session id, the agent, and the error) keeps today's configured-role prompt. The four fixed-name tests live in `ghost.rs`'s new `ghost_prompt_agent_role_tests` module plus `roles.rs`; `AgentConfig.prompt`'s doc comment and `create_agent`'s `prompt` parameter description were rewritten as specified. All four gates pass (`fmt --check`, `build`, `clippy -D warnings`, full `cargo test` — 17 suites, 0 failures), both mutation checks were run and each made its named test FAIL, and the end-to-end evidence is in the phase doc's Update Log.

**Notes for review:**
- `build_ghost_prompt` exceeded the hygiene gate's 150-line function cap with the lookup inline, so I extracted `system_base_for` in the same file — behavior identical to the spec's design, still inside the closed file list.
- Both mutation checks each ran once and failed the correct named test; the mutated file was copied first, restored from the copy, and confirmed with `cmp` each time.
- Status left at `in-progress` with no hand-written `(complete)` entry, per the lifecycle split; the working tree is clean and the phase's work is committed as three conventional commits.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


TEST
rror ... ok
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
test the_report_compares_with_a_baseline ... ok
test the_first_call_decides ... ok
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
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_skips_test_only_items ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.97s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-18fc87e51bdb2e18)
kill: (53738): No such process
kill: (-54421): No such process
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
- `docs/dev/milestones/M52-ux/phase-05d-agent-role.md` — +83 -1
- `src/agents/mod.rs` — +3 -2
- `src/ai/tools/defs.rs` — +1 -1
- `src/config/mod.rs` — +1 -0
- `src/config/roles.rs` — +28 -0
- `src/daemon/ghost/prompt.rs` — +34 -2
- `src/daemon/ghost.rs` — +104 -0

**Commit:** 35e23aece5ee43e7880fee8433c7a8d96bab9cf0

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-22

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** `system_base_for` extracted in `ghost/prompt.rs` to keep `build_ghost_prompt` under the function cap; the tests sit in `ghost.rs` beside `ghost_prompt_skills_tests`. Both inside the closed list.
- **Calibration:** none. Opus review: approve, four nits (test helper verbosity, one removed blank line, "unreadable" wording for a missing agent, the warn line untested), none worth a bounce.
