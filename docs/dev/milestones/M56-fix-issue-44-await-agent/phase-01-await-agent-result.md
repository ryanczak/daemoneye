# Phase 01: Return results from ghosts without a named agent

**Milestone:** M55a Await ghost results without a named agent  
**Status:** todo  
**Depends on:** none  
**Tags:** language=rust, kind=bugfix, size=s

## Goal

A caller can pass the job ID and name from `spawn_ghost_shell` straight to `await_agent_result` and receive the ghost's result, whether or not it ran as a named agent. A wait on a known non-ghost job ID returns an explanatory error instead of polling until timeout.

## Spec

1. **Report and publish under the same name** — In `src/daemon/executor/knowledge/ghost.rs` (`start_spawn_session`) and `src/daemon/ghost.rs` (`write_mailbox_on_exit`), use the same mailbox naming rule: the effective configured name if present, otherwise the literal `default`. Keep the rule in `src/agents/mailbox.rs` so the advertised name and write destination agree. For a ghost with no effective agent, the existing writer must publish both success and failure at `agents/default/mailbox/<job_id>.json` under the DaemonEye home, using the existing job ID, result format, and masking. `default` is only a mailbox label: leave `GhostConfig.agent` unset and do not create or load a `default` agent config on this path. Keep named-agent selection and result behavior unchanged.
2. **Fail fast only when the daemon knows** — In `src/daemon/executor/knowledge/agents.rs` (`await_agent_result`), check the session identified by the requested **job ID**, not the caller's session ID. Supply the daemon's `SessionStore` from the existing dispatch path in `src/daemon/executor/dispatch_memory.rs`; the dispatcher already has it in `ArtifactCtx`. Validate both arguments before doing mailbox I/O. Preserve the requested-mailbox read and the existing lookup under another valid name before classifying a missing result. A finished mailbox can outlive a session and should still be returned. If there is no finished result and the store positively identifies an interactive session, return a normal tool error result naming the job ID and saying that it is not a ghost and cannot produce a result. Do not sleep before returning that error or hold the session lock across mailbox I/O or a poll delay. A live ghost without a finished mailbox can still publish; an absent session does not prove impossibility either. Preserve the existing polling, timeout cap, and client keepalive for those cases.
3. **Give the model the right contract** — In `src/ai/tools/defs.rs`, describe `await_agent_result` as accepting the name returned by `spawn_ghost_shell`, including `default` for a ghost without an agent, and returning early when the daemon knows there can be no result. Do not change the tool arguments or defaults.
4. **Exercise the production paths** — Add hermetic regression coverage in the existing test modules for ghost startup, mailbox publication, and await. Load a real fixture runbook in a temporary DaemonEye home; use the production spawn outcome's actual job ID and advertised name. Drive the real exit writer, not a mailbox entry assembled by the test to stand in for it. Use paused Tokio time or controlled polling for pending, completion, and timeout checks, and a mock if an AI backend is needed. Show that the unnamed round-trip and known-interactive tests fail against the old behavior and pass with the fix. Report what the fixture run exercised and returned; do not rely on a live provider.

## Tests

- `await_returns_an_unnamed_ghost_result_after_publication` — Spawn from a runbook with no `agent:` and no spawn agent argument. Assert `default` is advertised, no `default` agent config is required or created, and the ghost session's agent is still unset. Start the wait using the reported pair, show it is pending before publication, then run the exit writer and show the expected `Complete` result and assistant output are returned on the next poll, before the timeout. Await the same pair again after removing the ghost session and verify the stored result is still returned.
- `await_returns_an_unnamed_ghost_failure` — Use the reported pair for an unnamed ghost whose production exit writer receives an error. Await returns the stored `Failed` status and error, not a timeout.
- `await_returns_a_named_ghost_result_under_its_reported_name` — Spawn a fixture runbook naming a valid agent and assert its reported name and session agent agree. Publish through the exit writer and collect the result with the advertised pair.
- `await_finds_a_result_under_the_jobs_agent` (existing) — Preserve coverage for lookup under a different name.
- `await_refuses_a_known_interactive_job_without_polling` — Insert an interactive session with a valid ID and no mailbox; drive production await dispatch with a nonzero timeout and a different caller session ID. Assert it returns an error with the job ID and the reason without advancing to a mailbox polling interval or the timeout.
- `await_keeps_the_timeout_for_an_unknown_job` — For a valid ID with no session or mailbox, show that await stays pending until the configured deadline, then returns the timeout for that ID.
- `await_still_refuses_a_traversal_name` (existing) — Preserve coverage for rejection of invalid names and IDs.

## Acceptance criteria

- [ ] The exact pair returned by spawn collects an unnamed ghost's result before timeout, without an agent assignment or config, and can read the stored result after session eviction. Check: test `await_returns_an_unnamed_ghost_result_after_publication`
- [ ] An unnamed ghost's failure is reported as a failed result, not an await error or timeout. Check: test `await_returns_an_unnamed_ghost_failure`
- [ ] An explicitly named ghost still publishes and returns its result under the name spawn reported. Check: test `await_returns_a_named_ghost_result_under_its_reported_name`
- [ ] Existing cross-mailbox lookup still finds a finished result. Check: test `await_finds_a_result_under_the_jobs_agent`
- [ ] A known interactive job returns a no-result error without a mailbox polling delay. Check: test `await_refuses_a_known_interactive_job_without_polling`
- [ ] An unknown valid ID retains its bounded wait. Check: test `await_keeps_the_timeout_for_an_unknown_job`
- [ ] Invalid names and IDs are still rejected. Check: test `await_still_refuses_a_traversal_name`
- [ ] The tool description matches the result contract, with unchanged arguments and defaults. Check: reviewer

## Out of scope

- Backfilling old mailboxes, changing result format or retention, adding job history or a new lifecycle tracker, or replacing polling with notifications.
- Changing agent selection, ghost execution or policy, adding a result-collection contract for other triggers, or creating a configured `default` agent.
- New dependencies, release work, or closing issue #44 or the milestone.

## Update Log

- Draft baseline: traced the failure in the current checkout. `start_spawn_session` emits `(default)` for `None`; the await validator rejects its parentheses. Entering `default` passes validation, but `write_mailbox_on_exit` returns at the absent agent and leaves the await loop with nothing to read. No end-to-end reproduction ran during drafting: the baseline Cargo test attempt was still compiling when it reached its limit. The regression tests above are the runtime reproduction.
