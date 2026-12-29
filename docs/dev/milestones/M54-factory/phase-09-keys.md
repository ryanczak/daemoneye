# Phase 09: Keys proven before a run

**Milestone:** M54 Factory foundations
**Status:** in-progress
**Depends on:** phase-05b4
**Estimated diff:** ~700 lines, half tests
**Tags:** language=rust, kind=feature, size=m

Architect-written: it is wiring between the start of a run, IPC, the command line and doctor (PE, 2026-12-28). The review is independent.

## Goal

A run with a bad key, a model that does not exist or an executor that cannot be reached is refused before it starts, with the role and the provider's own words. The same check runs on demand.

## Behaviour

1. **What is proven.** For the architect, the reviewer and the executor: the role's model resolves to a `[models]` entry with a key, and one small call with a tool definition ends well. The call goes through the same client as the role's steps.
2. **The executor** also needs `rexymcp` on the daemon's PATH. Without `[factory.roles] executor_model`, the endpoint and model of the repository's `rexymcp.toml` are tried. The person's `OPENAI_API_KEY` is never sent there.
3. **Start.** `factory start` (command line and chat) checks the repository and the milestone first, then the roles, all at once. One that fails refuses the start and nothing is written. A run that resumes is not checked again.
4. **On demand.** `daemoneye factory check [repo]` and `/factory check [repo]` show one line per role. The command exits with 1 when one fails.
5. **A call has 120 seconds.** Past the daily spend cap no call is made, and that is the reason given. Each call that ends well has its cost record.
6. **Doctor's `factory` row** looks at what is there, with no call: OK with the roles' models, WARN naming what is missing when `[factory]` is configured, OK `not set up` when it is not. Never a FAIL.
7. An error text is masked: a provider can quote the key.

## Scope

- `src/daemon/factory/role_runner/probe.rs` (new), `role_runner.rs`, `role_runner/dispatch.rs`, `mod.rs`; `src/factory/driver.rs` (a default method of `StepRunner`)
- `src/ipc.rs`, `src/ipc_types.rs`, `src/daemon/server/`
- `src/cli/commands/factory.rs`, `factory_run.rs`, `slash_factory.rs`; `src/slash_commands.rs`
- `src/cli/doctor.rs`, `doctor_factory.rs` (new), `doctor_glyphs.rs` (new: a move that keeps `doctor.rs` within its cap)

## Spec

1. **The probes** — each role's model, and the call.
2. **The start** — refused when one fails.
3. **On demand** — the request, the command, the slash command.
4. **Doctor** — the row.
5. **Evidence** — tests, mutations, the four gates.

## Acceptance criteria

- [ ] The four gates pass.
- [ ] A start with a role that fails writes no ledger and no worktree, and names the role.
- [ ] Mutations, each red: a failed probe does not refuse the start; a stream that breaks off counts as proven; an error text is not masked; the person's OpenAI key goes to a `rexymcp.toml` endpoint; the call has no time limit; doctor's row fails instead of warns.
- [ ] No test calls a real provider.

## Out of scope

- A check of the gates or of the sandbox; projects by name (10a).

## Update Log
