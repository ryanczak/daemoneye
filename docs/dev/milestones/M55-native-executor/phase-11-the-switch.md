# Phase 11: The switch

**Milestone:** M55 Native executor
**Status:** in-progress
**Depends on:** 10
**Estimated diff:** ~4,500 lines, nearly all removed
**Tags:** language=rust, kind=refactor, size=l

Written by the architect.

## Goal

DaemonEye's own executor is the only one. rexyMCP's code, settings and user docs go.

## Behaviour

**1. One executor.** A dispatch step is the agent that `[factory.roles] executor` names. `[factory.executor] native` goes; it was in no release.

**2. What goes.**
- `role_runner/dispatch.rs`, `executor_box.rs`, `factory/executor.rs` and `config/factory_rexymcp.rs`, with their tests. What others use of them moves to where it is used: `FILE_BYTES` and `NotPacked` (`work_box.rs`), `generate_factory_toml` (`factory_repo.rs`), the executor's name on a cost record.
- the executor that never goes to the cloud: `place_executor`, and the pool's network rule for a model in a sandbox
- rexyMCP's model in the probe, in `doctor` and in `factory check`, and the `--repo` that named the file to read it from
- `tests/factory_compare_live.rs`, which has done its work

**3. What a configuration from before says.**
- `[factory.roles] executor_model` is refused with what to do: name the model in `agents/factory-executor/config.toml`.
- `[executor] project_id` in a repository's `factory.toml` is refused with: delete the table.
- `factory add` reads no `rexymcp.toml`. The preset has the gates, and the file can be changed before the commit.

**4. A run from before the switch** goes on. Its ledger is read as it is. A dispatch that a restart cut off begins again with the executor of today.

**5. An MCP server is still an MCP server.** rexyMCP stays usable as one of the `[mcp.servers]`. The docs take another example.

**6. User docs.** README, CLAUDE.md and the generated reference say what there is now: the agent and its model, `fix`, `check` and `filter` of `factory.toml`, `factory results` and `factory log`. `docs/architecture.md` has one line of today's design that is wrong; its text is the PE's to approve.

History stays as it is. The workflow docs are phase 12's.

## Acceptance criteria

- [ ] No production code names rexyMCP. Check: `! git grep -il rexymcp -- src assets README.md ':!*_tests.rs' ':!src/skills' ':!src/config/key_changes.rs' ':!src/ipc/run/result.rs' ':!src/daemon/factory/role_runner/put_back.rs'`
- [ ] A dispatch runs the agent with no setting. Check: test `the_executors_work_is_one_commit_with_its_word_in_the_doc`
- [ ] The old key says what to do. Check: test `the_executor_model_key_says_where_the_model_goes`
- [ ] A dispatch of before, cut off by a restart, begins again. Check: test `a_dispatch_from_before_the_switch_begins_again`
- [ ] The docs match. For the reviewer

## Out of scope

The workflow docs (phase 12), the live close (phase 13), this repository's own `rexymcp.toml`.

## Update Log

### Written by the architect, 2027-01-01

rexyMCP's code, settings and user docs are gone, and a dispatch is always the agent's. Notes for the review:

- The tests of the old dispatch that were about the factory and not about rexyMCP run against the executor now: `dispatch_tests.rs` is new under its old name.
- `StepTree::take` had no caller left. Its tests are about `take_back`, which reads the same untrusted bundle.
- `factory check` takes no name any more, so a word after it is an error. The request is still `{"FactoryCheck":{}}`, and one of an older client is understood.
- Every project that 2.26.0 set up has an `[executor]` table in its `factory.toml`. It is refused with what to do, as every removed key is.

- A step that 2.26 left cut off can have a `rexymcp.toml` with a model's key in its directory. The next try of the step removes it (`put_back.rs`, the one place that still knows the name).

Known and left: ledgers of before keep "(rexyMCP)" in a model's name.

### Review verdict — 2027-01-01

- **Verdict:** approved_first_try
- **Reviewer:** Claude Opus, independent, at `f8db9bda`: all gates green, and eleven of twelve mutations caught.
- **Found, both minor, and fixed after it:** the key file above stayed on disk; no test held `doctor` to the executor (`doctor_sees_every_role`). Three comments were out of date.
- **Not checked:** a real upgrade from 2.26, and the cloud. Phase 13 does both.
- **Open:** the two lines of `docs/architecture.md`, which wait for the PE. The phase is done with them.
