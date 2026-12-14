# Phase 05 — runbook-profile: the `profile:` frontmatter key, its precedence over the agent's `sandbox`, and the workspace check

**Milestone:** M49 — Sandbox fitting
**Status:** in-progress
**Drafted:** 2026-12-13
**Depends on:** phase 04
**Estimated diff:** about +200 / −15 lines (mostly tests)
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-13 — drafted (todo).

## Goal

A fitted runbook binds its sandbox through a new frontmatter key (M49 README § Decisions, "Full runbook fitting": "Runbooks gain a `profile:` frontmatter key"):

```markdown
---
enabled: true
agent: researcher
profile: fit-disk-report
---
```

Today a ghost's sandbox profile comes only from its agent (`AgentConfig.sandbox`). `apply_agent_to_ghost_config` (`src/agents/mod.rs`) copies it with the comment "a runbook cannot set it", and a runbook with no agent always gets the default profile.

After this phase:
- `profile: <name>` in a runbook's frontmatter sets `GhostConfig.sandbox_profile`.
- It **wins over** the agent's `sandbox`. The agent's `sandbox` applies only when the runbook names no profile.
- The workspace check reports a runbook `profile:` that names no configured profile, and no longer calls a profile that only a runbook names "unused".

What a name that is not configured does at run time is unchanged: `ghost_profile` refuses the run, and the ghost never falls back to the default profile.

## Architecture references (facts, so you need not re-read the tree)

- `src/runbook.rs` `parse_frontmatter`, around lines 66–131.
  - The flat keys are read with `parse_string_field(frontmatter, "<key>")`, which returns `Option<String>`.
  - The `GhostConfig { … }` literal sets `sandbox_profile: None` at line 110.
  - Its tests sit in `mod tests` from line 357, for example `runbook_parses_allow_tui_input` at line 573, which parses a raw string with `parse_frontmatter`.
- `src/agents/mod.rs` `apply_agent_to_ghost_config`, lines 244–283. The last two lines are:
  ```rust
      // sandbox_profile comes only from the agent — a runbook cannot set it.
      ghost_config.sandbox_profile = agent.sandbox.clone();
  ```
  - Every ghost spawn path builds its config from the runbook's own `rb.ghost_config`, through `merge_runbook_ghost_config(&rb)` or `merge_runbook_ghost_config_from(&rb, base)`, where `base` is `rb.ghost_config.clone()` with `agent` replaced: see `src/daemon/executor/knowledge/ghost.rs` around line 205.
  - Then, only when an agent loads, they call `apply_agent_to_ghost_config`.
  - So the change to precedence lives only in `apply_agent_to_ghost_config`.
  - Its tests: `agent_sandbox_reference_reaches_ghost_config`, at line 459.
- `src/ipc_types.rs`, lines 192–196: the `GhostConfig.sandbox_profile` doc comment ("Copied from the agent's `AgentConfig.sandbox` at spawn; a runbook cannot set it.").
- `src/daemon/executor/ghost_sandbox.rs` `ghost_profile`, lines 224–243.
  - Its `Err` text today is `sandbox unavailable: agent {agent} names sandbox profile {name}, which is not configured`.
  - The test at line 983 asserts that exact string.
- `src/daemon/workspace_check.rs`:
  - `agent_diagnostics`, whose agent `sandbox` check is at lines 89–101: an `error(…)` at key `sandbox`;
  - `runbook_diagnostics(cfg, agents, out)`, lines 120–187, which loads each runbook with `crate::runbook::load_runbook` and checks `agent:` and `hosts:`;
  - `unused_profile_diagnostics(cfg, agents, out)`, lines 284–311;
  - `check_workspace`, lines 19–26, which calls them in order;
  - tests in `mod tests` from line 403. The helper `runbook(name, frontmatter)` at line 429 writes a runbook. `workspace_check_runbook_dangling_agent_and_host`, at line 474, shows the test `HOME` and config setup to copy.
- `crate::agents::save_agent(&AgentConfig)`, at `src/agents/mod.rs:177`, writes an agent. The `sample_config(name)` test helper builds one.

## Required behaviour

1. **Parse `profile:`.** In `parse_frontmatter`, set `sandbox_profile: parse_string_field(frontmatter, "profile")` in place of `None`. Add `profile` to the function's doc comment where it lists the keys.
2. **Precedence.** In `apply_agent_to_ghost_config`, apply `agent.sandbox` only when `ghost_config.sandbox_profile.is_none()`. Replace the comment with one saying that the runbook's `profile:` wins and the agent's `sandbox` fills in when the runbook names none. Update the function's doc comment to match.
3. **The doc comment** on `GhostConfig.sandbox_profile` (`ipc_types.rs`) says it comes from the runbook's `profile:` frontmatter, else the agent's `sandbox`, and that a name that is not configured refuses the run.
4. **The refusal names both sources.** `ghost_profile`'s `Err` becomes:
   `sandbox unavailable: sandbox profile {name} is not configured (named by the runbook's profile: or agent {agent}'s sandbox)`.
   - `{agent}` is the same value it uses today: the ghost's agent, or `(none)`.
   - Update the expected string in the test at line 983 to this text. Change nothing else in that test.
   - Update `ghost_profile`'s doc comment to match.
5. **The workspace check.**
   - In `runbook_diagnostics`, a runbook whose `ghost_config.sandbox_profile` names no key of `cfg.sandbox.profile` gives an `error(&file, KeyPath::new().key("profile"), …)`. The message is `runbook {name} names sandbox profile {profile}, which has no [sandbox.profile.{profile}]; its ghost runs are refused`. Like the agent check, it is not gated on `[sandbox] enabled`.
   - `runbook_diagnostics` returns the profile names its runbooks name, a `Vec<String>`. `check_workspace` passes them to `unused_profile_diagnostics` as a new `runbook_profiles: &[String]` parameter.
   - A profile is "named" when any of them equals it. The unused warning's text gains "no runbook (`profile:`)" in its list of what names nothing.
6. **Nothing else changes.**
   - A runbook without `profile:` behaves exactly as today, with or without an agent.
   - `GhostConfig` gains no field, and `PROTOCOL_VERSION` is untouched.
   - `profile:` takes only a profile name. A `host` keyword, meaning "no sandbox", is **not** part of this phase. `profile: host` is just a profile named `host`, refused like any other unconfigured name.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any other file.
- `src/runbook.rs`
- `src/agents/mod.rs`
- `src/ipc_types.rs`: the doc comment only.
- `src/daemon/executor/ghost_sandbox.rs`: `ghost_profile`, and the one test string.
- `src/daemon/workspace_check.rs`
- `tests/hygiene_allowlist.txt`, only if a gate requires it.
- This phase doc, and its row in the milestone README.

**Edit order. Your first file edit is step 1, by turn 10.**
1. Behaviour 1 and the test `runbook_parses_profile`. Run `cargo test --lib runbook_parses_profile` once, and paste the `test result:` line.
2. Behaviours 2 and 3, and the two `agents` tests.
3. Behaviour 4.
4. Behaviour 5, and the two workspace-check tests.
5. Run the mutation checks, then the gates.

**The tests.** Use these names. Each one is listed with what it must assert.
- `src/runbook.rs`: `runbook_parses_profile`.
  - Frontmatter with `profile: fit-disk` gives `ghost_config.sandbox_profile == Some("fit-disk")`.
  - The same frontmatter without the line gives `None`.
- `src/agents/mod.rs`:
  - `runbook_profile_wins_over_agent_sandbox`. Build a `GhostConfig` with `sandbox_profile: Some("from-runbook")`, and an agent with `sandbox: Some("from-agent")`. After `apply_agent_to_ghost_config` it is `Some("from-runbook")`. With the runbook's `None`, it is `Some("from-agent")`.
  - `merged_runbook_keeps_its_profile_over_the_agent`. Under `crate::test_home()`, which returns `(guard, dir)`; hold both and take it once:
    - save an agent `researcher` with `sandbox = Some("from-agent")` the way the existing agent tests save one;
    - write a runbook whose frontmatter has `agent: researcher` and `profile: from-runbook`;
    - load the runbook, and `merge_runbook_ghost_config` gives `sandbox_profile == Some("from-runbook")`;
    - so does `merge_runbook_ghost_config_from(&rb, base)` with `base` = `rb.ghost_config.clone()` and `agent` set to `researcher`, which is the `spawn_ghost_shell` path.
- `src/daemon/workspace_check.rs`, under a test `HOME` the way the existing runbook tests there do it:
  - `runbook_profile_naming_no_profile_is_an_error`: a runbook with `profile: nope` and no `[sandbox.profile.nope]` gives an `Error` whose key path ends in `profile` and whose message names `nope`.
  - `a_profile_named_only_by_a_runbook_is_not_unused`: with `[sandbox] enabled = true`, a `[sandbox.profile.fit]` named by no agent, no host and not `script_profile`, and a runbook with `profile: fit`, gives no unused-profile `Warning` for `fit`. Without the runbook it gives one, which is the positive control in the same test.
- These pass **unchanged**: `agent_sandbox_reference_reaches_ghost_config`, `agent_sandbox_reference_round_trips`, `runbook_parses_allow_tui_input`, and every existing `workspace_check` test.

**Gotchas.**
- **Caps.** Production headroom is about 440 lines in `runbook.rs`, about 450 in `agents/mod.rs`, about 400 in `workspace_check.rs` and about 220 in `ghost_sandbox.rs`. No file should come near its cap. If one does go over, add one allowlist line with the new count and log the reason; never shrink code to fit.
- **Real `HOME`.** Any test that writes a runbook or an agent takes `crate::test_home()`. No test writes under the real `HOME`; the architect runs a leak check at review.
- **The `clippy --fix` hook** deletes imports only tests use, so put test-only imports inside the test module. Do not use `sed -i`, and add no new `#[allow]`.
- **The `parse_string_field` doc comment** above it is wrong today: it describes an integer field. Leave it; it is not this phase's.

## Acceptance criteria

Today criterion 1 prints five `missing:` lines and criterion 2 prints `0`. In criterion 3 the first grep prints `0`, and the second prints `1` for `src/agents/mod.rs`.

1. **The tests exist.** `cargo test` passes, and this loop prints nothing:
   `for t in runbook_parses_profile runbook_profile_wins_over_agent_sandbox merged_runbook_keeps_its_profile_over_the_agent runbook_profile_naming_no_profile_is_an_error a_profile_named_only_by_a_runbook_is_not_unused; do grep -rqE "fn $t\\b" src/ || echo "missing: $t"; done`
2. **Parsed.** `grep -c 'parse_string_field(frontmatter, "profile")' src/runbook.rs` prints `1`.
3. **The new refusal text.** `grep -c "is not configured (named by the runbook's profile:" src/daemon/executor/ghost_sandbox.rs` prints at least `1`, and `grep -c 'a runbook cannot set it' src/agents/mod.rs src/ipc_types.rs` prints `0` for both files.
4. **Mutation checks, run once each.** Paste the `test result:` lines.
   - Put back the unconditional `ghost_config.sandbox_profile = agent.sandbox.clone();`. `runbook_profile_wins_over_agent_sandbox` and `merged_runbook_keeps_its_profile_over_the_agent` fail. Restore it.
   - Make `unused_profile_diagnostics` ignore `runbook_profiles`. `a_profile_named_only_by_a_runbook_is_not_unused` fails. Restore it.
5. **Preservation.**
   - `git diff --stat HEAD -- src/ipc.rs Cargo.toml Cargo.lock` prints nothing.
   - `cargo test --lib -- agent_sandbox runbook_parses workspace_check ghost_profile` passes.
   - `cargo test --test hygiene --test layering --test doc_truth` passes.
6. **Evidence.** Paste into the Update Log:
   - the line from edit step 1;
   - the lines from criterion 4;
   - the green lines for criteria 1, 2, 3 and 5.

## Test plan

- The unit tests above.
- At review (the architect): a real-`HOME` leak check, and the lib suite under the logging `sbx` shim.

## Authorizations

- The `profile:` key, the precedence change, the refusal's new text and the one test string it changes, the workspace-check additions and the tests.
- An allowlist line with a stated reason, if a cap needs it.

## Out of scope

- A `host` value meaning "run this runbook's ghost unsandboxed". That is a PE decision, not this phase's.
- `write_runbook`, `sre.toml`, CLAUDE.md and README docs: phase 10.
- Narrowing a spawned child's profile to its caller's.
- The trial ghost: phase 08.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–6, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance criteria 1–5 hold.
4. **Evidence** — criterion 6: paste the outputs into the Update Log, then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-14 06:44 (started)

Work begun: parsing `profile:` frontmatter, its precedence over the agent's `sandbox`, the refusal text naming both sources, the workspace-check additions and the five named tests.

**Task breakdown:**
1. Parse `profile:` in `parse_frontmatter` + `runbook_parses_profile` test.
2. Precedence in `apply_agent_to_ghost_config`, `GhostConfig.sandbox_profile` doc comment, two agents tests.
3. `ghost_profile` refusal text naming both sources + its test string.
4. Workspace check: runbook `profile:` error, `runbook_profiles` passed to `unused_profile_diagnostics`, two tests.
5. Mutation checks, gates, evidence.

### Update — 2026-12-14 07:20 (end-to-end verification)

**Edit step 1** (`cargo test --lib runbook_parses_profile`):
```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4389 filtered out; finished in 0.00s
```

**Criterion 1 — the tests exist** (the loop printed nothing, so no `missing:` lines):
```
for t in runbook_parses_profile runbook_profile_wins_over_agent_sandbox merged_runbook_keeps_its_profile_over_the_agent runbook_profile_naming_no_profile_is_an_error a_profile_named_only_by_a_runbook_is_not_unused; do grep -rqE "fn $t\\b" src/ || echo "missing: $t"; done
(loop done — no output)
cargo test: passed: 4562 failed: 0 across all suites
```

**Criterion 2 — parsed:**
```
$ grep -c 'parse_string_field(frontmatter, "profile")' src/runbook.rs
1
```

**Criterion 3 — the new refusal text:**
```
$ grep -c "is not configured (named by the runbook's profile:" src/daemon/executor/ghost_sandbox.rs
1
$ grep -c 'a runbook cannot set it' src/agents/mod.rs src/ipc_types.rs
src/agents/mod.rs:0
src/ipc_types.rs:0
```

**Criterion 4 — mutation checks, run once each:**
```
Mutation 1 — unconditional `ghost_config.sandbox_profile = agent.sandbox.clone();` restored:
test agents::tests::runbook_profile_wins_over_agent_sandbox ... FAILED
test agents::tests::merged_runbook_keeps_its_profile_over_the_agent ... FAILED
test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 4392 filtered out
(then restored; both tests pass again)

Mutation 2 — `unused_profile_diagnostics` ignoring `runbook_profiles`:
test daemon::workspace_check::tests::a_profile_named_only_by_a_runbook_is_not_unused ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4393 filtered out
(then restored; the test passes again)
```

**Criterion 5 — preservation:**
```
$ git diff --stat HEAD -- src/ipc.rs Cargo.toml Cargo.lock
(no output)
$ cargo test --lib -- agent_sandbox runbook_parses workspace_check ghost_profile
test result: ok. 34 passed; 0 failed; 0 ignored; 0 measured; 4360 filtered out
$ cargo test --test hygiene --test layering --test doc_truth
test result: ok. 14 passed (hygiene); 16 passed (layering); 13 passed (doc_truth); 0 failed
```

**Gates:**
```
cargo fmt --all: clean
cargo build: Finished `dev` profile, zero warnings
cargo clippy --all-targets --all-features -- -D warnings: Finished, zero warnings
cargo test: 4562 passed, 0 failed
```

**Caps:** no file over its cap — `agents/mod.rs` 808 and `workspace_check.rs` 968 lines include their test modules under the 800/2000-line production/test caps; `cargo test --test hygiene` passes with no new allowlist line needed.

**Notes:** One deviation from the spec's test sketch: `a_profile_named_only_by_a_runbook_is_not_unused` deletes the runbook file for the positive control instead of taking a second `test_home()` — the test-HOME lock is held for the test body, so a second `test_home()` inside it deadlocked (observed: the workspace_check suite hung >60 s per test). The positive control still runs in the same session with the same config. Also fixed a stale read the edit tool flagged in `agents/mod.rs` mid-phase (the verifier caught a mismatched brace left by an interrupted patch; repaired and re-verified).
