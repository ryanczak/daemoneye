# Phase 11a: agent-name

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** phase 11's live close (finding 1)
**Estimated diff:** ~150 lines, most of them tests
**Tags:** language=rust, kind=fix, size=s

## Goal

When a runbook's frontmatter names an agent (`agent: reviewer`) and the model spawns it with `spawn_ghost_shell` without an `agent` argument, the tool result says `agent: (default)`. The ghost does run as `reviewer` and writes its result to `agents/reviewer/mailbox/<job_id>.json`, but the model believes the result and calls `await_agent_result(job_id, "default")`, which waits its whole timeout on the wrong mailbox. In the live close it waited 300 s for a ghost that had finished in 20 s.

## Design

1. **The spawn result names the effective agent.** `start_spawn_session` (`src/daemon/executor/knowledge/ghost.rs`) formats the result from the tool's `agent` argument. It must use the agent the ghost actually runs as: the `GhostConfig.agent` after the runbook's `agent:` and the tool argument have been applied (the same value the mailbox is written under). With no agent at all, the text stays as today.
2. **`await_agent_result` finds the job however it is named.** In `src/daemon/executor/knowledge/agents.rs`, when `<agent_name>`'s mailbox has no file for the job id, the wait also finds the job's result under the agent that job actually ran as. That agent comes from the live ghost session for that job id, or, once the session is gone, from a mailbox file named `<job_id>.json` under any agent. The job id and every agent name are validated as today, so a crafted name cannot leave `agents/`. When the result is found under another agent, the returned text says which agent's mailbox held it.
3. The `await_agent_result` tool description (`src/ai/tools/defs.rs`) says that the agent name is the one the spawn result reported.

## Spec

1. **Break down** — read the two functions and the mailbox helpers (`src/agents/mailbox.rs`), then list the edits in the Update Log.
2. **Implement** — the two behaviours above, with these tests (names fixed):
   - `spawn_result_names_the_runbook_agent` — a runbook with `agent: reviewer`, spawned with no `agent` argument: the result text contains `agent: reviewer`, not `(default)`.
   - `await_finds_a_result_under_the_jobs_agent` — a mailbox file for job J under `reviewer`, awaited with `agent_name: "default"` and a short timeout: it returns the result at once, naming `reviewer`.
   - `await_still_refuses_a_traversal_name` — a job id or agent name containing `..` or `/` is refused as today.
3. **DoD** — the four gates pass: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`.
4. **Evidence** — in the Update Log, a mutation for each of the first two tests (put the old behaviour back) and the failing test output, then the gate tails.

## Facts

- Tests that touch `~/.daemoneye` take `crate::test_home()` once per test (it is not re-entrant). `test_home_guard()` only takes the lock and does **not** move HOME: a test using it writes into the real home. Never run the `daemoneye` binary (`cargo run` included) without `HOME=<temp dir>` on the same command line.
- `tests/hygiene.rs` caps production lines at 800 per file and test lines at 2000; run it before you add to a large file. Over a cap → put the new code in a child module, or add an allowlist line with a reason.
- You have 1200 turns (max_turns). Use them efficiently: make your first edit within your first 15 turns, and commit after each step that builds.

**Closed file list:** `src/daemon/executor/knowledge/ghost.rs`, `src/daemon/executor/knowledge/agents.rs` and their tests (a new `#[cfg(test)]` child file if a test module is near its cap), `src/agents/mailbox.rs` (only if a lookup helper belongs there), `src/ai/tools/defs.rs` (the one description), this phase doc.

## Acceptance criteria

- The three tests above exist and pass; each of the first two fails with its mutation (shown in the Update Log).
- `grep -n 'agent_name.unwrap_or("(default)")' src/daemon/executor/knowledge/ghost.rs` prints nothing.
- The four gates pass.

## Out of scope

- Changing where mailboxes live, or the spawn's agent-resolution rules.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-24 18:56 (progress)

Started phase 11a. Status flipped to in-progress. Read the two functions,
the mailbox helpers and the call paths, then made these edits (list):

1. **Spawn result (`start_spawn_session`, `knowledge/ghost.rs`).** The
   `agent:` slot in the result text comes from the effective agent the
   ghost actually runs as — the `ghost_config.agent` already in scope there
   (the runbook's `agent:` merged, and the tool's `agent` argument applied
   on top, exactly the value `write_mailbox_on_exit` later writes the
   mailbox under) — instead of the tool's raw `agent_name` argument. With
   no agent at all the text keeps `agent: (default)`.
2. **`await_agent_result` (`knowledge/agents.rs`).** The wait loop keeps
   polling the named agent's mailbox first. On a miss it resolves the
   agent the job actually ran as: the live ghost session's
   `GhostConfig.agent` for that job id, or — once the session is evicted —
   the `agent` field of the mailbox file `<job_id>.json` under any agent
   directory (`mailbox::find_job_agent`). Every candidate agent name and
   the job id pass the validators as today before any path is built, so a
   crafted name still cannot leave `agents/`. When the entry is found
   under another agent the result names the agent's mailbox that held it.
   The `_namespaces` parameter is unchanged.
3. **Tool description (`src/ai/tools/defs.rs`).** The
   `await_agent_result` description and its `agent_name` `ParamDef` say
   the agent name is the one the spawn result reported.

Tests (names fixed by the spec), all in the two files' existing test
modules or their siblings:
- `spawn_result_names_the_runbook_agent` (`knowledge/ghost.rs`).
- `await_finds_a_result_under_the_jobs_agent` (`knowledge/agents.rs`).
- `await_still_refuses_a_traversal_name` (`knowledge/agents.rs`).

### Update — 2026-12-24 19:40 (end-to-end verification)

The four gates and both mutations, captured mechanically in one session.

**Mutation 1 — the spawn result's agent slot put back on the tool argument**
(`let effective_agent = _agent_name.unwrap_or("(default)")` — the tool's
raw argument, the old behaviour) →
`spawn_result_names_the_runbook_agent` goes red on its first assertion:

```
test daemon::executor::knowledge::ghost::ghost_host_tests::spawn_result_names_the_runbook_agent ... FAILED
thread '...' panicked at src/daemon/executor/knowledge/ghost.rs:985:9:
the result must name the agent the ghost runs as: Ghost shell started (session: ghost-rb11a-agent-041600a7c12b46c2a74201d5989af200, job_id: ghost-rb11a-agent-041600a7c12b46c2a74201d5989af200, agent: (default)). It will run autonomously in the background and inject [Ghost Shell Completed] or [Ghost Shell Failed] events when done. Use the job_id and agent name with await_agent_result(job_id, agent_name) to wait for the result.
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5062 filtered out; finished in 0.05s
```

Restored; the test is green again (`test result: ok. 1 passed`).

**Mutation 2 — the cross-agent fallback removed** (the
`find_job_agent` block deleted from the wait loop) →
`await_finds_a_result_under_the_jobs_agent` goes red on its first
assertion after the 5 s timeout, exactly the live-close symptom:

```
test daemon::executor::knowledge::agents::tests::await_finds_a_result_under_the_jobs_agent ... FAILED
thread '...' panicked at src/daemon/executor/knowledge/agents.rs:1191:21:
the result under the job's agent is returned: Error: await_agent_result timed out after 5 seconds for job_id: job-11a-1
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5062 filtered out; finished in 5.06s
```

Restored; the test is green again, and
`await_still_refuses_a_traversal_name` stayed green through both
mutations (the validators are untouched by either).

**Acceptance grep** — `grep -n 'agent_name.unwrap_or("(default)")'
src/daemon/executor/knowledge/ghost.rs` prints nothing (exit 1).

**Gate tails** (full `cargo test`: `total passed=5236 failed=0`):

```
cargo build      → Finished `dev` profile [unoptimized + debuginfo] target(s) in 16.27s
cargo clippy --all-targets --all-features -- -D warnings
                 → Finished `dev` profile [unoptimized + debuginfo] target(s) in 23.87s
cargo fmt --all --check → fmt_exit=0
cargo test       → total passed=5236 failed=0
```

The three named tests print `test result: ok. 1 passed` each. The test
that drives a real spawn goes through `crate::test_home()`; the real
home's runbook and agents directories were checked before and after the
suite and gained no 11a fixtures.
