# Phase 02: The role

**Milestone:** M55 Native executor
**Status:** in-progress
**Depends on:** 01
**Estimated diff:** ~450 lines, more than half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

The executor's step has its task list, its brief and its place in the configuration. No run starts the step yet; phase 03 does that.

## What is there already

Commit `47693e10` is the skeleton. Read `git show 47693e10` first. It has:
- `Task::Execute`, with its agent file `assets/agents/factory-executor/config.toml`, its system prompt and its host tools.
- `submit_work`: `src/factory/execute.rs` has its schema and `parse_work_result`. The role loop ends with `StepEnd::Work`.
- `STEP_TOOL_NAMES` in `src/ai/tools/dynamic.rs` with the name `update_tasks`: a call to it reaches `RoleTools::run` as `CallKind::Mcp { name, arguments }`. The role loop lets a tool through when `result_tools(step.task)` lists it. Nothing offers or answers `update_tasks` yet. That is this phase's work.

## Behaviour

**1. The task list** (new `src/factory/tasks.rs`, pure). `TaskList::from_doc(text)` takes the tasks from a phase doc's `## Spec` section, which ends at the next `## ` heading.
- A task is a line that starts with a number, a dot and a space (`3. **Name** — …`). Its title is the bold text at its start, else the line's text. A title has no control characters and at most 120 characters.
- Lines inside a fenced code block and indented lines are no tasks. Without any task the list has one: `Do what the phase doc asks`.
- The tasks are numbered 1, 2, 3 in their order, whatever numbers the doc has. Each is `todo`, `in_progress` or `done`, and starts as `todo`.
- `render()` gives one line for each: `[ ] 1. Name`, `[~] 2. Name`, `[x] 3. Name`.
- The list can be written as JSON and read back (`serde`).

**2. `update_tasks`.** Its arguments are `{"tasks": [{"id": 2, "state": "done"}], "add": ["a title"]}`. Both keys are optional, and a call with neither only shows the list.
- `add` puts new tasks at the end. No call removes a task or changes a title.
- An unknown id, an unknown state, an unknown key or an empty title refuses the whole call, and the list stays as it was. The message says what was wrong and names the valid ids or states.
- The answer to a good call is `render()`. The answer to a refused one starts with `Error: `.
- `result_tools(Task::Execute)` offers it after `submit_work`. No other task offers it.
- `WithTasks` in `tasks.rs` is a `RoleTools` over another `RoleTools`. It answers `update_tasks` from its list and hands every other call on unchanged. Its list can be read out after the step.

**3. The brief.** `execute_brief` in `execute.rs`. It starts with the sections of `PhaseInHand` (`src/factory/escalation.rs`; make `sections` visible to the module's siblings), and under `## Your task` says, in this order:
- when the phase was tried before (`changed` is not empty, or `gates` is set): that an earlier attempt came back, that its commits are on the branch, and that the newest entry of the Update Log says what is left and comes first;
- the task: do what the phase doc's `## Spec` asks;
- the task list as it is now, in a quoted block, and that `update_tasks` keeps it;
- the gates that the driver runs afterwards, a name and a command each, as the takeover's brief lists them;
- the protected paths and the manifests, each only when there are any, and that a change to one stops the run for a person;
- that the driver writes the Update Log and makes the commit, so the executor does neither;
- that the step ends with `submit_work`.

Before `## Your task` stands the repository's standards doc, its path and its text in a quoted block, when there is one. All texts are given to the function; it reads no file.

**4. The configuration.** `[factory.roles] executor`, a string, by default `factory-executor`: the agent that the executor role runs as. Its description says that no run uses it yet. The agent is seeded like the other two, and `daemoneye setup` lists it. Nothing else reads the key in this phase: not the probe, not the workspace check, not `doctor`.

## Scope

The closed file list:
- `src/factory/tasks.rs`, `tasks_tests.rs` (new), `src/factory/mod.rs`
- `src/factory/execute.rs`, `execute_tests.rs`
- `src/factory/roles.rs`, `roles_tests.rs`, `src/factory/escalation.rs` (visibility only)
- `src/config/factory.rs`, `src/config/seeds.rs`, `src/cli/commands/setup.rs`
- `assets/memory/knowledge/config-reference.md`: generated. The failing test in `src/config/reference.rs` says how to regenerate it.
- `README.md`: a `roles.executor` row after `roles.reviewer` in the `[factory]` table, and the agent's name in the line of the file tree that names `factory-reviewer/`
- this doc's Update Log

Out of scope: running the step, `run_checks`, a limit of turns for the executor, the replies or limits of the role loop, keeping the list on disk.

**Scoping hints.** Start with `tasks.rs`: it needs nothing but this doc, so it can be the first edit. `RoleTools` is in `role_loop.rs`. `takeover_brief` and its tests in `escalation_tests.rs` show the style of a brief and how a `PhaseInHand` is made in a test. All files are far below 800 lines.

## Spec

1. **The task list** — behaviour 1, with its tests.
2. **The tool** — behaviour 2: `update`, `WithTasks`, the entry in `result_tools`.
3. **The brief** — behaviour 3.
4. **The configuration** — behaviour 4, the reference and the README.
5. **The four gates and the Update Log.**

## Tests

Each has to fail without the code it is about. At least:
- `tasks_come_from_the_spec_section`: numbers that repeat, a title without bold, a fenced block with `1. x` in it, and a numbered line after the next `## ` heading, all in one doc.
- `a_doc_without_items_has_one_task`.
- `a_bad_update_changes_nothing`: each of the four refusals beside a good change in the same call.
- `update_tasks_is_answered_from_the_list`: through `WithTasks`, with another call that reaches the inner tools.
- `every_step_tool_is_offered`: `STEP_TOOL_NAMES` are the tools of `result_tools(Task::Execute)` other than `submit_work`.
- `a_first_brief` and `a_brief_after_a_bounce`: the parts above, their order, and what the first one must not say.
- a default and a set `roles.executor`; the seeded agents (`ensure_dirs_seeds_the_agents` grows by one).

## Definition of Done

- [ ] `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass.
- [ ] `git diff --stat HEAD` names only files of the closed list.
- [ ] The Update Log has, for `a_bad_update_changes_nothing` and `a_brief_after_a_bounce`, the failure with the code they guard taken out, copied from the run. It names no test that is not in the tree.

## Update Log

### Update — 2026-12-30 22:36 (progress)

Work has begun: the phase's status is `in-progress`. Starting with `tasks.rs` (behaviour 1),
then `update_tasks` and `WithTasks`, the executor's brief, and the `roles.executor` key.

### Update — 2026-12-31 06:31 (progress)

All four behaviours are in. The gates were run, and the two guarded tests were
re-run with the code they guard taken out, as the Definition of Done asks. Both
falsified; their failures, copied from the run:

`a_bad_update_changes_nothing`, with the refusal in `update_tasks` replaced by
`let _ = apply_update(list, args); list.render()`:

```
thread 'factory::tasks::tests::a_bad_update_changes_nothing' (1202679) panicked at src/factory/tasks_tests.rs:123:32:
an unknown id: the answer refuses: [ ] 1. One
[ ] 2. Two

note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
```

`a_brief_after_a_bounce`, with the earlier-attempt paragraph of
`execute_brief` taken out:

```
thread 'factory::execute::tests::a_brief_after_a_bounce' (1203374) panicked at src/factory/execute_tests.rs:131:10:
the earlier attempt
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
```

Both tests pass again with their code back in place. `cargo fmt --all`,
`cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and
`cargo test` all pass.
