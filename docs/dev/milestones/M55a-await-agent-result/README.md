# M55a: Await ghost results without a named agent

**Goal:** A person can ask chat to start a ghost from a runbook with or without a named agent and collect its result using the job ID and agent name returned by `spawn_ghost_shell`. Chat gets the result when it is ready instead of waiting out the timeout. If the daemon knows no result can arrive, chat gets an error instead of waiting.

**Status:** done, 2027-01-01. Released with M55.

**Release:** 2.27.0, with M55.

**Depends on:** None. M55 shares the release but is not a prerequisite for the fix.

## Scope

- When a successful `spawn_ghost_shell` call leaves the ghost with no effective agent, it reports `default` as the name to pass to `await_agent_result`. No agent configuration is required. `default` is a mailbox label in this case, not an agent assignment; the ghost keeps its existing model, tools, and policies.
- `write_mailbox_on_exit` makes the existing result available for an unnamed ghost on both success and failure. `await_agent_result` accepts the reported pair while the ghost runs and returns the result as soon as it observes completion. It also returns an already-published result when called after the ghost finishes. Named agents keep their existing result behavior and agent selection.
- When there is no result and the daemon can establish that none can arrive (for example, the ID identifies a known interactive session, not a ghost job), `await_agent_result` returns an error identifying the job and explaining why no result is available, without waiting for the timeout. A missing mailbox on its own is not proof: an in-flight ghost may not have written it yet, and a result may be readable even after the session is gone. Valid requests whose outcome is unknown retain the existing bounded wait. Invalid names and job IDs are still rejected.

## Out of scope

- Backfilling results for ghosts that already exited without writing a mailbox; changing result retention, the mailbox format, or the tool arguments.
- Changing which agent a ghost runs as, creating a `default` agent, or changing ghost execution, approvals, sandboxing, or chat notifications. This fix covers jobs returned by `spawn_ghost_shell`; it adds no new result-collection contract for other triggers.
- Closing issue #44 or any milestone, or performing release work.

## Phases

| # | Phase | Status |
|---|---|---|
| 01 | Fix issue #44: make unnamed ghost results retrievable, fail fast for known no-result jobs, and cover both paths with regression tests. | done |

## Exit criteria

- Spawn a ghost from a runbook with no `agent:` and pass no agent argument. Without a configured `default` agent, pass the returned job ID and `default` unchanged to `await_agent_result`. Start the wait while the ghost runs and verify it returns the ghost's result on completion, before the configured timeout. Waiting after completion also returns the stored result.
- An unnamed ghost that fails yields its failure result rather than an await timeout. A ghost with a valid named agent still reports its effective name and returns its result through that name.
- A well-formed ID known to identify a non-ghost session returns an explanatory no-result error without a polling delay. An unresolved ID is not declared impossible merely because its mailbox is absent, and invalid names or IDs are still refused. (Changed after the run, see the last note.)
- Regression tests exercise the production spawn, result publication, and await paths, and the repository gates pass.

## Notes

- “No agent” means no effective agent after the existing runbook and spawn-option selection, not merely an omitted `agent:` field when the spawn supplies a valid agent. “At once” means no timeout wait once the daemon has evidence that a result cannot arrive, not that every unrecognized ID is rejected.
- The factory built this in the directory `M56-fix-issue-44-await-agent`, which the phase doc still names. It was renamed at the merge.
- After the run: the plan left an unresolved ID to the timeout, since its result might still come. The independent review showed that it cannot: only a ghost's exit writes a result, and that needs the ghost's session. So a job with neither a session nor a result is an error after one more look, 2 seconds later.
