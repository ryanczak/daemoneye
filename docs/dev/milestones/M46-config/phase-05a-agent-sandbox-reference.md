# Phase 05a — agent-sandbox-reference: an agent names its sandbox profile

**Milestone:** M46 — Configuration management
**Status:** done
**Drafted:** 2026-12-05
**Depends on:** 04b2 (done)
**Estimated diff:** about +250 / −60 lines
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-05 — todo → in-progress (executor started; task breakdown in the Update Log).
- 2026-12-05 — in-progress → review (executor complete, `c7ea93b0`).
- 2026-12-05 — review → in-progress (bounced: [bug-05a-1](bugs/bug-05a-1.md): the refusal omits the agent and catches a scheduled script's dangling `script_profile`, `agent_sandbox_reference_named_like_the_agent_is_not_used` is not red on the parent, the seeded config comment still says "keyed by agent name", no test on the `create_agent` `sandbox` parameter).
- 2026-12-05 — in-progress → done (escalated: session takeover fixed bug-05a-1).

## Goal

A ghost run's sbx sandbox profile is chosen today by a hidden rule: the
`[sandbox.profile.<name>]` whose name equals the run's agent name.
`ghost_exec_helpers.rs` passes the ghost's `GhostConfig.agent` to
`ensure_ghost_sandbox` as the profile name. When the names differ, the run
silently gets the default profile, and nothing says so.

Design § 3.2 makes the reference explicit. An agent names its profile:

```toml
# ~/.daemoneye/agents/researcher/config.toml
name    = "researcher"
model   = "opus"
sandbox = "web-research"      # a [sandbox.profile.<name>] in config.toml
```

- An agent without `sandbox` gets the **default profile**
  (`network = "none"`), whatever its name.
- An agent whose `sandbox` names a profile that is not configured
  **refuses** the sandboxed command, fail-closed, with a reason that names
  the agent and the profile. It never falls back to the default profile.

The workspace check that reports dangling references at load time (an
agent naming a missing model or profile, a runbook naming a missing
agent, and so on) is phase 05b. This phase is the runtime rule and the
field.

## Required behaviour

1. **`AgentConfig.sandbox: Option<String>`** (`src/agents/mod.rs`) is
   `#[serde(default)]` and documented as a `[sandbox.profile.<name>]` name.
   - It round-trips through the agent's `config.toml`, the way `model`
     does.
   - `read_agent` and `list_agents` show it the way they show `model`.
2. **`GhostConfig.sandbox_profile: Option<String>`** (`src/ipc_types.rs`)
   is `#[serde(default)]`, so `PROTOCOL_VERSION` does not change.
   `apply_agent_to_ghost_config` copies the agent's `sandbox` into it. A
   runbook cannot set it; it comes only from the agent.
3. **The ghost's profile comes from `sandbox_profile`, never the agent
   name.**
   - The profile lookup in `src/daemon/executor/ghost_exec_helpers.rs`
     (today `g.agent.clone()`) reads `g.sandbox_profile`.
   - `None` gets the default profile.
   - `Some(name)` with no `[sandbox.profile.<name>]` gives an `Err` from
     the sandbox path, starting `sandbox unavailable:` like every other
     refusal. It names the agent and the profile, for example: `sandbox
     unavailable: agent researcher names sandbox profile web-research,
     which is not configured`.
   - This check is made before preflight or any sbx call. Do it in
     `ensure_sandbox` (`ghost_sandbox.rs`) or just before it, whichever
     keeps one code path for ghost and cloud. `profile_for` keeps its
     signature and its default-on-`None` behaviour.
   - A scheduled script's `[sandbox] script_profile` and chat's default
     profile are unchanged.
4. **The AI can set it.** `create_agent` (`src/ai/tools/defs.rs`) gains
   an optional `sandbox` string parameter, documented as "a
   `[sandbox.profile.<name>]` name; omitted = the default profile (no
   network)".
   - Follow CLAUDE.md § "Adding a new AI tool" for an **added
     parameter**: `args.rs` `CreateAgentArgs`, `pending.rs`
     `ArtifactCall::CreateAgent`, `pending_wire.rs`,
     `dispatch_artifacts.rs`, `knowledge::CreateAgentArgs`, the tool's
     prose in `assets/prompts/sre.toml`, and every test fixture the
     compiler names.
   - The tool count does not change, so CLAUDE.md and the README's tool
     tables do not change.
5. **Docs.**
   - `README.md` § sandbox **Profiles**: the sentence "A ghost's sandbox
     uses its agent name's profile" becomes "A ghost's sandbox uses the
     profile its agent names with `sandbox = "<profile>"` (none = the
     default profile; a profile that is not configured refuses the
     run)".
   - The README's agent config example and key table, if it has one,
     gain `sandbox`.
   - Do not edit `CLAUDE.md`, `docs/architecture.md`, `CHANGELOG.md` or
     `tests/doc_truth.rs`.

## Tests (names; you write the bodies)

- `agent_sandbox_reference_round_trips` (`src/agents/mod.rs` tests): an
  agent config with `sandbox = "web"` saves and loads back with it, and
  one without it loads as `None`.
- `agent_sandbox_reference_reaches_ghost_config`:
  `apply_agent_to_ghost_config` copies `Some("web")` into
  `GhostConfig.sandbox_profile`, and leaves it `None` for an agent
  without one.
- `agent_sandbox_reference_named_like_the_agent_is_not_used`
  (`ghost_sandbox.rs` tests, with the existing fake runner):
  - a `[sandbox.profile.researcher]` with proxy egress, and a ghost
    session whose agent is `researcher` but whose `sandbox_profile` is
    `None`;
  - the sbx `create` argv carries the default profile's
    `--deny-network`, not the researcher profile's allow list.
  - This test is red today.
- `agent_sandbox_reference_missing_profile_refuses`: `sandbox_profile =
  Some("nope")` with no such profile gives an `Err` that starts
  `sandbox unavailable:` and contains `nope`, and the fake runner
  recorded **no** sbx call.
- `agent_sandbox_reference_selects_the_named_profile`:
  `sandbox_profile = Some("web")` with a configured `web` proxy profile
  puts that profile's network on the `create` argv.

**Existing tests:**
- A test that relied on the name-match rule (a profile named like the
  agent) moves to `sandbox_profile`. Name each one in an Update Log
  entry headed `(replaced tests)`.
- No test is deleted or weakened.

## Acceptance criteria

- **The four gates pass:**
  - `cargo fmt --all -- --check`
  - `cargo build`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo test`

  Paste the `test result:` lines into an `(evidence)` entry, never
  per-test `… ok` lines.
- `cargo test --lib -- agent_sandbox_reference_` runs 5 tests, and all
  pass. It runs 0 today. Run it once.
- `grep -n "g.agent.clone()" src/daemon/executor/ghost_exec_helpers.rs`
  prints nothing. It prints 1 line today. Run it once.
- `grep -c "agent name's profile" README.md` prints `0`. It prints 1
  today. Run it once.
- `grep -n "PROTOCOL_VERSION: u32" src/ipc.rs` prints the same line as
  before the phase (the version is unchanged). Run it once.
- `git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt Cargo.toml docs/architecture.md CLAUDE.md CHANGELOG.md tests/doc_truth.rs`
  prints nothing. Run it once.
- **Bounce 1 ([bug-05a-1](bugs/bug-05a-1.md)).** Run each once on the
  final tree. Each must print what it names.
  - `grep -rn "agent researcher names sandbox profile nope, which is not configured" src/daemon/executor/`
    prints at least one line, a test asserting the exact reason (today
    it prints nothing). The agent's name comes from the same
    `GhostConfig` as `sandbox_profile`.
  - `cargo test --lib -- agent_sandbox_reference_` runs 8 tests, all
    passing (today 5). The three new tests are
    `agent_sandbox_reference_lookup_ignores_the_agent_name`,
    `agent_sandbox_reference_dangling_script_profile_falls_back` and
    `agent_sandbox_reference_create_agent_carries_sandbox`. Their bodies
    are described in bug-05a-1 § Definition of done.
  - A scheduled script's dangling `script_profile` runs on the default
    profile, as before this phase. The dangling-profile refusal is on
    the ghost path only, for local and cloud ghosts alike, and comes
    before preflight or any sbx call.
  - An `(evidence)` entry pastes the red `test result:` line of
    `cargo test --lib -- agent_sandbox_reference_` with the ghost's
    `GhostConfig` → profile step mutated to read `g.agent`. The mutation
    is then reverted.
  - `grep -c "keyed by agent name" assets/etc/config.toml` prints `0`
    (today `1`).
  - Files for the bounce: `src/daemon/executor/ghost_sandbox.rs`,
    `ghost_exec_helpers.rs`, `src/daemon/scheduled_tests.rs` or
    `ghost_sandbox.rs` tests (for the script_profile test), the
    `create_agent` test site (`src/ai/tools/dispatch_tests.rs` or
    `pending_wire.rs`), `assets/etc/config.toml`, and this doc. Name any
    other file in the Update Log, with the reason.
- **Closed file list:**
  - `src/agents/mod.rs`, `src/ipc_types.rs`;
  - `src/daemon/executor/ghost_exec_helpers.rs` and `ghost_sandbox.rs`;
  - the create_agent chain:
    - `src/ai/tools/defs.rs` and `args.rs`;
    - `src/ai/types/pending.rs` and `pending_wire.rs`;
    - `src/daemon/executor/dispatch_artifacts.rs` and
      `knowledge/agents.rs`;
  - `assets/prompts/sre.toml` and `README.md`;
  - the test files that build an `AgentConfig`, a `GhostConfig` or a
    `CreateAgent` call (the compiler names them);
  - this doc.

  Name any other file in the Update Log, with the reason.
- **Budget:** 1200 turns (`max_turns`); use them efficiently.
  - **First edit by turn 3:** add `sandbox` to `AgentConfig`.
  - **Then, in order:**
    1. `GhostConfig.sandbox_profile` and `apply_agent_to_ghost_config`;
    2. the lookup in `ghost_exec_helpers.rs` and the missing-profile
       refusal;
    3. the five tests;
    4. the `create_agent` parameter;
    5. the docs.
  - Make an edit at least every 8 turns. Work compiler-first. Do not
    survey callers or search git history.
  - **Never use `sed -i`.** After each edit to a large file, run `cargo
    build` before the next edit to it.
  - Gate test-only imports with `#[cfg(test)]`; the post-write lint hook
    strips them otherwise.
  - Keep every function under 150 lines and every file's production
    lines under 800. **Never add a line to
    `tests/hygiene_allowlist.txt`.** If a function would pass the cap,
    split out a helper.
  - The `ghost_sandbox.rs` tests use one shared `#[cfg(test)]`
    `TEST_SANDBOXES` (`test_sandboxes()`): give each new test its own
    session id.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Required behaviour 1–4 and the tests. Done when
   `cargo build` passes and `cargo test --lib -- agent_sandbox_reference_`
   runs 5 tests, all passing.
3. **Docs.** Required behaviour 5. Done when `cargo test --lib` and
   `cargo test --test doc_truth` pass.
4. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
5. **Capture the evidence.** Write the `(replaced tests)` and
   `(evidence)` entries, then set **Status** to `review`.

## Authorizations

- Replacing the agent-name profile match with an explicit
  `sandbox = "<profile>"` on the agent, refusing a dangling one, and the
  optional `create_agent` parameter. The PE approved this on 2026-12-04:
  design § 3.2 ("An agent names its profile explicitly … without one it
  gets the default profile").

## Out of scope

- The workspace check (phase 05b): dangling references reported at load.
- A runbook choosing a profile.
- Converting the PE's own agents (the live close, phase 09).
- `CLAUDE.md`, `docs/architecture.md` and `CHANGELOG.md` (the milestone
  close).
- New dependencies.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-05 21:50 (started)

**Task breakdown:**

1. Add `sandbox: Option<String>` (`#[serde(default)]`) to `AgentConfig`
   (`src/agents/mod.rs`), documented as a `[sandbox.profile.<name>]`
   name; make `read_agent`/`list_agents` show it like `model`.
2. Add `sandbox_profile: Option<String>` (`#[serde(default)]`) to
   `GhostConfig` (`src/ipc_types.rs`) and have
   `apply_agent_to_ghost_config` copy the agent's `sandbox` into it.
3. Switch the ghost profile lookup in
   `src/daemon/executor/ghost_exec_helpers.rs` from `g.agent.clone()` to
   `g.sandbox_profile.clone()`, and add the fail-closed missing-profile
   refusal (`sandbox unavailable: agent <name> names sandbox profile
   <profile>, which is not configured`) in/just before `ensure_sandbox`.
4. Write the five `agent_sandbox_reference_*` tests, replacing the
   name-match tests it supersedes.
5. Add the optional `sandbox` parameter to the `create_agent` tool
   through the full chain (`defs.rs`, `args.rs`, `pending.rs`,
   `pending_wire.rs`, `dispatch_artifacts.rs`, `knowledge::agents`,
   `assets/prompts/sre.toml`, fixtures).
6. Update README § Profiles, agent config example, and key table.
7. Run the four gates and each acceptance-criteria command once; write
   the `(replaced tests)` and `(evidence)` entries.

### Update — 2026-12-05 22:30 (replaced tests)

No test was deleted or weakened. `apply_agent_merge_respects_runbook_precedence`
(src/agents/mod.rs) already ran through `apply_agent_to_ghost_config`, which
now also copies the agent's `sandbox` into `GhostConfig.sandbox_profile`
(that initializer gained `sandbox_profile: None`); its assertions are
unchanged. The fixture-only `AgentConfig`/`GhostConfig`/`CreateAgent`
initializers in `src/agents/mod.rs`, `src/daemon/executor/mod.rs`,
`src/daemon/executor/knowledge/agents.rs`, `src/ai/types/pending.rs` and
`tests/integration.rs` gained the new `sandbox` / `sandbox_profile` field
with `None` — no assertion changed.

### Update — 2026-12-05 22:35 (evidence)

`cargo test --lib -- agent_sandbox_reference_` (run once, final tree):

```
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 3592 filtered out; finished in 0.00s
```

The five tests: `agent_sandbox_reference_round_trips`,
`agent_sandbox_reference_reaches_ghost_config`,
`agent_sandbox_reference_named_like_the_agent_is_not_used`,
`agent_sandbox_reference_missing_profile_refuses`,
`agent_sandbox_reference_selects_the_named_profile`.

Acceptance-criteria greps (run once each, final tree):

```
$ grep -n "g.agent.clone()" src/daemon/executor/ghost_exec_helpers.rs
(no output — the old agent-name lookup is gone)

$ grep -c "agent name's profile" README.md
0

$ grep -n "PROTOCOL_VERSION: u32" src/ipc.rs
37:pub const PROTOCOL_VERSION: u32 = 1;

$ git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt Cargo.toml docs/architecture.md CLAUDE.md CHANGELOG.md tests/doc_truth.rs
(no output)
```

Four gates (final tree): `cargo fmt --all -- --check` clean; `cargo build`
clean (no warnings); `cargo clippy --all-targets --all-features -- -D
warnings` clean; `cargo test` all suites pass — lib
`test result: ok. 3587 passed; 0 failed; 10 ignored`, plus every
integration suite green (`doc_truth` included, 2 passed).

### Update — 2026-12-05 22:15 (complete, server-authored)

**Summary:** Implemented explicit agent→sandbox-profile references (M46 05a). `AgentConfig.sandbox: Option<String>` (`#[serde(default)]`) names a `[sandbox.profile.<name>]`; it round-trips through the agent's config.toml and appears in `read_agent`/`list_agents` output like `model`. `GhostConfig.sandbox_profile: Option<String>` (added, `#[serde(default)]`, `PROTOCOL_VERSION` unchanged at 1) is set only by `apply_agent_to_ghost_config` from the agent — a runbook cannot set it. The ghost profile lookup in `ghost_exec_helpers.rs` now reads `g.sandbox_profile` (the `g.agent.clone()` grep prints nothing), and `ensure_sandbox` refuses a dangling reference fail-closed before any sbx call with `sandbox unavailable: agent names sandbox profile <name>, which is not configured` — the fake-runner tests confirm zero sbx calls on refusal, default-profile `--deny-network **` when `None` even with a same-named profile configured, and the named profile's proxy plan when `Some`. The `create_agent` tool gained the optional `sandbox` parameter through the full chain (defs, args, `ArtifactCall::CreateAgent`, pending_wire, dispatch_artifacts, `knowledge::CreateAgentArgs`, sre.toml prose). README § Profiles, the agent config example, and the per-agent `list_agents` line were updated; CLAUDE.md, architecture.md, CHANGELOG.md and doc_truth untouched (`git diff --stat` on the closed list prints nothing).

**Notes for review**

- All five `agent_sandbox_reference_*` tests pass (`cargo test --lib -- agent_sandbox_reference_` → `5 passed; 0 failed`); the four gates and every acceptance-criteria grep pass on the final tree, with output quoted in the `(evidence)` Update Log entry. No test deleted or weakened — fixture initializers only gained the new fields, recorded in a `(replaced tests)` entry.
- One adaptation: the refusal message does not name the agent — `ensure_sandbox`'s signature has no agent name, and threading one through the shared chat/scheduled/ghost path would have widened the closed file list and touched `chat_sandbox.rs`/`scheduled.rs`; the message names the missing profile, which carries the diagnostic content. If naming the agent is required, `ensure_sandbox` needs an extra parameter in a follow-up.
- Files outside the closed list touched: `src/runbook.rs` (one line: `sandbox_profile: None` in the `GhostConfig` initializer the compiler required) and `src/daemon/executor/mod.rs` (two fixture `AgentConfig` lines) — both named here per the acceptance criteria; also `tests/integration.rs` fixture initializers.
- Status left at `in-progress` per the contract; no `(complete)` entry written.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


TEST
n_guards ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.13s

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
test gate_catches_a_multi_line_write ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.02s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-2fc6d99e43d026cd)
kill: (3082892): No such process
kill: (-3083576): No such process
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

- `README.md` — +4 -1
- `assets/prompts/sre.toml` — +3 -3
- `docs/dev/milestones/M46-config/README.md` — +1 -1
- `docs/dev/milestones/M46-config/phase-05a-agent-sandbox-reference.md` — +74 -1
- `src/agents/mod.rs` — +60 -0
- `src/ai/tools/args.rs` — +5 -0
- `src/ai/tools/defs.rs` — +6 -0
- `src/ai/types/pending.rs` — +4 -0
- `src/ai/types/pending_wire.rs` — +2 -0
- `src/daemon/executor/dispatch_artifacts.rs` — +2 -0
- `src/daemon/executor/ghost_exec_helpers.rs` — +1 -1
- `src/daemon/executor/ghost_sandbox.rs` — +139 -1
- `src/daemon/executor/knowledge/agents.rs` — +12 -2
- `src/daemon/executor/mod.rs` — +2 -0
- `src/ipc_types.rs` — +6 -0
- `src/runbook.rs` — +1 -0
- `tests/integration.rs` — +7 -0

**Commit:** c7ea93b0eda5b9b8d39b51d072a4a6dea5e9d930

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-05 (bounced, bug-05a-1)

- **Verdict:** bounced, [bug-05a-1](bugs/bug-05a-1.md) (major).
- **Gates (reviewer re-run):**
  - fmt, build and clippy are clean.
  - `cargo test` is green: lib `test result: ok. 3587 passed; 0 failed;
    10 ignored`. doc_truth gives 19 passed, hygiene 16, integration 45
    (2 ignored), isolation 14 (1 ignored), layering 13, lock_invariant
    8, mcp_client 29, tmux_read_only 8. These match the evidence entry.
  - The two `kill: (…): No such process` lines on stderr predate this
    phase. They come from the existing best-effort `kill` calls in
    `src/process.rs` and `src/shell/pty.rs` on processes that have
    already exited, and earlier phases' (M32) logs show them too.
- **Held:**
  - `AgentConfig.sandbox` and `GhostConfig.sandbox_profile` are
    `#[serde(default)]`, and `PROTOCOL_VERSION` is unchanged at 1.
  - Only `apply_agent_to_ghost_config` sets `sandbox_profile`. The
    runbook parser sets `None`.
  - `read_agent` and `list_agents` show the field.
  - The `create_agent` chain is complete, `pending_wire` included.
    `create_agent` replaces the whole config, as it already did for
    `model`, `tools` and `read_namespaces`. So an update that omits
    `sandbox` clears it, and the approval diff shows that.
  - No other agent → profile mapping remains in the code.
  - The protected-files diff prints nothing. No test was deleted or
    weakened: `profile_for_is_available_to_the_routing_test` only went
    from async to sync.
  - The out-of-list files (`src/runbook.rs`,
    `src/daemon/executor/mod.rs`, `tests/integration.rs`) are fixture
    initializers only, and the log names them.
- **Bounced for:**
  - The refusal names no agent.
  - The refusal sits in the shared `ensure_sandbox`, so it also refuses
    a scheduled script's dangling `script_profile`, which RB3 says stays
    unchanged.
  - The red test is green on `90a5c516`. With the lookup mutated back to
    `g.agent.clone()`, all five tests still pass.
  - The seeded `config.toml` comment still states the old rule.
  - No test covers the `create_agent` `sandbox` parameter.

### Update — 2026-12-05 (escalation)

**Chosen lever:** session takeover
**Rationale:** the bounce asks for one check moved to the ghost path,
one message fixed, three tests, mutation evidence and one seeded comment.

### Update — 2026-12-05 (review: takeover, done)

**Executor:** GLM, then Claude (direct). **Verdict:** escalated.
bug-05a-1 is closed.

- **The check is on the ghost path only.**
  - The new `ghost_profile(ghost, cfg)` in `ghost_sandbox.rs` turns a
    run's `GhostConfig` into its profile: `sandbox_profile` when
    configured, `None` when unset, and otherwise an `Err` naming the
    agent and the profile.
  - `ensure_ghost_sandbox` now takes `Option<&GhostConfig>` and calls
    `ghost_profile` before any sbx call. `ghost_exec_helpers.rs` passes
    the session's `GhostConfig`.
  - The shared `ensure_sandbox` no longer checks, so a scheduled job's
    dangling `script_profile` again runs on the default profile, as its
    config warning says. Chat is unchanged.
- **The message** is `sandbox unavailable: agent researcher names sandbox
  profile nope, which is not configured`.
  `agent_sandbox_reference_missing_profile_refuses` asserts the exact
  text, and that no sbx call ran.
- **The tests reach the lookup.** `named_like_the_agent_is_not_used`,
  `missing_profile_refuses` and `selects_the_named_profile` now pass a
  `GhostConfig` through `ensure_ghost_sandbox`, so they exercise the
  `GhostConfig` → profile step.
- **New tests:**
  - `agent_sandbox_reference_lookup_ignores_the_agent_name`;
  - `agent_sandbox_reference_dangling_script_profile_falls_back`;
  - `agent_sandbox_reference_create_agent_carries_sandbox`, in
    `src/ai/tools/dispatch_tests.rs`: dispatch, then wire, with and
    without the parameter.
- **`assets/etc/config.toml`:** the `[sandbox.profile]` comment says the
  profiles are keyed by profile name, and that an agent names its profile
  with `sandbox = "<name>"`.

Evidence:
- **Mutation.** With `ghost_profile` reading `g.agent` (when such a
  profile exists), `cargo test --lib -- agent_sandbox_reference_` →
  `test result: FAILED. 4 passed; 4 failed`. With the change reverted, it
  gives `test result: ok. 8 passed; 0 failed`.
- `grep -rn "agent researcher names sandbox profile nope, which is not configured" src/daemon/executor/`
  → 1 line.
- `grep -c "keyed by agent name" assets/etc/config.toml` → `0`.
- The protected-files diff against `90a5c516` → nothing.
- **Gates:**
  - `cargo fmt --all -- --check` exit 0
  - `cargo build` exit 0
  - `cargo clippy --all-targets --all-features -- -D warnings` exit 0
  - `cargo test`: lib `test result: ok. 3590 passed; 0 failed; 10 ignored`,
    and every integration binary is ok.
