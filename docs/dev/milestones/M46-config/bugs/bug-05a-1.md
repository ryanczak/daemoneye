# Bug 1 on phase-05a: the refusal omits the agent and catches scheduled scripts, and the red test is not red

**Severity:** major
**Status:** closed
**Filed:** 2026-12-05

## What's wrong

### 1. The refusal does not name the agent (major)

`src/daemon/executor/ghost_sandbox.rs:77-84`:

```rust
if let Some(name) = profile
    && !cfg.profile.contains_key(name)
{
    return Err(format!(
        "sandbox unavailable: agent names sandbox profile {name}, \
             which is not configured"
    ));
}
```

- Required behaviour 3 says the reason "names the agent and the profile".
  The example is `sandbox unavailable: agent researcher names sandbox
  profile web-research, which is not configured`.
- The executor's message names only the profile. "agent names sandbox
  profile nope" also reads as if the agent were called "names".
- The executor's note says the agent name was not reachable. It is. The
  lookup at `src/daemon/executor/ghost_exec_helpers.rs:269-273` reads
  `sandbox_profile` from the same `GhostConfig` that carries `agent`.

### 2. A scheduled script's dangling `script_profile` now refuses (major)

The check sits in `ensure_sandbox`, which three callers share:

- the ghost run (`ghost_exec_helpers.rs:276`, through `ensure_ghost_sandbox`);
- chat (`chat_sandbox.rs:50`, which always passes `None`, so it is not
  affected);
- scheduled scripts (`src/daemon/scheduled.rs:568-575`, which passes
  `config.sandbox.script_profile`).

Before this phase, a `script_profile` with no `[sandbox.profile.<name>]`
ran on the default profile. Now the job fails with `sandbox unavailable:
agent names sandbox profile <name>, which is not configured`.

- Required behaviour 3 says "A scheduled script's `[sandbox]
  script_profile` … unchanged".
- The config warning still promises the old behaviour, at
  `src/config/sandbox.rs:518-524`: "`[sandbox] script_profile = … names
  no [sandbox.profile.…] — scheduled scripts run on the default (local)
  profile`".
- The new message also names an agent, and a scheduled script has none.

### 3. `agent_sandbox_reference_named_like_the_agent_is_not_used` is not red on the parent (major)

`ghost_sandbox.rs:747-795` passes `None` straight to
`ensure_ghost_sandbox`. It never builds a `GhostConfig` or a session, and
never reaches the lookup this phase changed (`ghost_exec_helpers.rs:272`).
It is `ensure_ghost_sandbox_creates_once` with an unused `researcher`
profile added, so it passes on `90a5c516` too.

The reviewer mutated `ghost_exec_helpers.rs:272` from
`g.sandbox_profile.clone()` back to `g.agent.clone()`. All five tests
still passed:

```
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 3592 filtered out
```

So nothing tests the rule this phase exists for: the ghost's profile
comes from `sandbox_profile`, never from the agent name.

### 4. The seeded config template still states the old rule (minor)

`assets/etc/config.toml:282-283`:

```
# Per-profile policy, keyed by agent name (a ghost's sandbox uses its agent's
# profile; chat uses the default: network "none").
```

This is the same sentence the phase replaced in the README. Every fresh
install seeds it. (This file is outside the closed list. Fix it here and
name it in the Update Log.)

### 5. No test covers the `create_agent` `sandbox` parameter (minor)

The parameter was threaded through `args.rs`, `pending.rs`,
`pending_wire.rs`, `dispatch_artifacts.rs` and `knowledge/agents.rs`, but
no test checks it. A `sandbox` dropped at any of those steps would pass
every test. (STANDARDS §3: new code is covered by tests.)

## What should happen

- A ghost (local or cloud) whose agent names a profile that is not
  configured is refused before preflight or any sbx call. The reason is
  exactly `sandbox unavailable: agent <agent> names sandbox profile
  <profile>, which is not configured`.
- A scheduled script whose `script_profile` names no profile runs on the
  default profile, as before this phase and as the config warning says.
  Chat is unchanged.
- A test drives the `GhostConfig` → profile step itself, with agent
  `researcher`, `sandbox_profile: None` and a configured `researcher`
  proxy profile. It fails if that step reads the agent name.
  - Where the step lives (a small helper, or another seam) is the
    executor's choice.
  - Show the red: make the mutation, paste the failing `test result:`
    line, then revert.
- `create_agent` with `"sandbox": "web"` reaches
  `ArtifactCall::CreateAgent { sandbox: Some("web"), .. }`, and
  `to_tool_call` writes it back. One test covers both.
- The seeded config comment describes the explicit `sandbox = "<profile>"`
  reference.

## Root cause

- Items 1 and 2: the dangling check was put in the shared `ensure_sandbox`.
  That function knows no agent, and it also serves `script_profile`. The
  check belongs on the ghost path only: in `ensure_ghost_sandbox`, or just
  before it, where the `GhostConfig` is in hand. Both the local and the
  cloud ghost go through that path.
- Item 3: the test exercises `ensure_ghost_sandbox(None)`, which this
  phase did not change. It does not exercise the `GhostConfig` lookup,
  which it did change.

## Definition of done

- [x] `grep -rn "agent researcher names sandbox profile nope, which is not configured" src/daemon/executor/`
      prints at least one line: a test asserts the exact reason. (Today
      it prints nothing.)
- [x] `cargo test --lib -- agent_sandbox_reference_` runs 8 tests, and
      all pass. (Today it runs 5.) The three new ones:
  - `agent_sandbox_reference_lookup_ignores_the_agent_name`: drives the
    `GhostConfig` → profile step, as above.
  - `agent_sandbox_reference_dangling_script_profile_falls_back`: a
    `SandboxKind::Ghost` sandbox for a scheduled job with
    `script_profile = Some("missing")` and no such profile. Its `create`
    argv carries `NetworkPlan::None`, and there is no `Err`.
  - `agent_sandbox_reference_create_agent_carries_sandbox`: the
    `create_agent` round trip, as above.
- [x] `agent_sandbox_reference_missing_profile_refuses` still asserts that
      the fake runner recorded **no** sbx call.
- [x] Mutation evidence in the Update Log: with the profile step changed
      to read `g.agent`, `cargo test --lib -- agent_sandbox_reference_`
      fails. Paste the `test result:` line, then revert.
- [x] `grep -c "keyed by agent name" assets/etc/config.toml` prints `0`.
      (Today it prints `1`.)
- [x] `git diff --stat 90a5c516 -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt Cargo.toml docs/architecture.md CLAUDE.md CHANGELOG.md tests/doc_truth.rs`
      prints nothing.
- [x] All four gates pass.
