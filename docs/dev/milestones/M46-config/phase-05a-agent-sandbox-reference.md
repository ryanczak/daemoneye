# Phase 05a — agent-sandbox-reference: an agent names its sandbox profile

**Milestone:** M46 — Configuration management
**Status:** in-progress
**Drafted:** 2026-12-05
**Depends on:** 04b2 (done)
**Estimated diff:** about +250 / −60 lines
**Tags:** language=rust, kind=feature, size=m

## Status history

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
