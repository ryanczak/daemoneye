# Bug 5 on phase-07e3b: six parts of the setup have no test

**Severity:** minor
**Status:** fixed (e3b14ba4, takeover)
**Filed:** 2026-12-28

## What's wrong

Each of these mutations of `src/daemon/factory/role_runner.rs`, one at a time, leaves all 13 tests of `daemon::factory::role_runner` green:

| Mutation | What the phase doc asks for |
|---|---|
| the README read from `place.repo` | "its `README.md` read from the worktree" |
| `next_phase: state.phase + 7` | "the step's phase number", from the `StepRef` and never from the state |
| `phases: vec![]` | `phase_lines(state)` |
| `role_tool_names(role, None)` | "the tools from `role_tool_names` with the agent's `tools` policy" |
| `protected: vec![]` in the `DocsScope` of `HostTools` | "the docs scope of the repo config" |
| `run_id: "x"` in `RoleCost` | "the run's id for the cost records" |

The third would tell the architect that no phase exists yet, and the fourth would give an agent a tool its policy denies.

## What should happen

`STANDARDS.md` § 3.3: a test fails when the production line is broken.

## Root cause

The fixture's state is always phase 1 with no earlier outcome, the README is the same in both checkouts, the agent has no tool policy, no test edits a protected path with `edit_file`, and none reads the cost record.

## Definition of done

- [ ] `a_brief_says_where_the_run_is` in `src/daemon/factory/role_runner_tests.rs` passes: a step of phase 2, on a state that still says phase 1 and has an approved phase 1, with a README changed only on the run branch. It fails under each of the first three mutations.
- [ ] Each of the other three mutations fails a test.
- [ ] The Update Log pastes the failing line of each of the six.
