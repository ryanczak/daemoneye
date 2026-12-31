# Phase 02: The role

**Milestone:** M55 Native executor
**Status:** done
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

**3. The brief.** `execute_brief` in `execute.rs`. It starts with the repository's standards doc, its path and its text in a quoted block, when there is one. Then come the sections of `PhaseInHand` (`src/factory/escalation.rs`; make `sections` visible to the module's siblings), which end with the heading `## Your task`. Under it the brief says, in this order:
- when the phase was tried before (`changed` is not empty, or `gates` or `executor` is set): that it was, that what was done is on the branch, and that what the newest entry of the Update Log says is left comes first;
- the task: do what the phase doc's `## Spec` asks;
- the task list as it is now, in a quoted block, and that `update_tasks` keeps it;
- the gates that the driver runs afterwards, a name and a command each, as the takeover's brief lists them;
- the protected paths and the manifests, each only when there are any, and that a change to one stops the run for a person;
- that the driver writes the Update Log and makes the commit, so the executor does neither;
- that the step ends with `submit_work`.

All texts are given to the function; it reads no file.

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

- [x] `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass.
- [x] `git diff --stat HEAD` names only files of the closed list.
- [x] The Update Log has, for `a_bad_update_changes_nothing` and `a_brief_after_a_bounce`, the failure with the code they guard taken out, copied from the run. It names no test that is not in the tree.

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

### Update — 2026-12-31 08:12 (complete, server-authored)

**Summary:** Built the executor's role for M55 phase 02: `src/factory/tasks.rs` (new) holds the pure `TaskList` — tasks parsed from a phase doc's `## Spec` section (numbered lines, bold titles, fenced and indented lines skipped, renumbered from 1, one fallback task when none), `render()` in `[ ]/[~]/[x]` form, serde round-trip, and `update_tasks` which applies `{"tasks": [...], "add": [...]}` atomically, refusing an unknown id, state or key, or an empty title, with the valid ids or states named; `WithTasks` wraps another `RoleTools`, answering `update_tasks` from its mutex-kept list and handing every other call through. `result_tools(Task::Execute)` now offers `update_tasks` before `submit_work`; no other task does. `execute_brief` in `execute.rs` starts with `PhaseInHand::sections` (made `pub(super)`), puts the standards doc in a quoted block before `## Your task`, and under it, in order: the earlier-attempt paragraph when `changed` or `gates` is set, the task, the rendered list with the `update_tasks` note, the gates, the protected paths and manifests each only when present, and the driver-does-the-commit-and-log sentence ending in `submit_work`. `roles.executor` defaults to `factory-executor`, is documented in the schema-generated config reference and README, and the agent is seeded and listed by `daemoneye setup`.

**Notes for review:** All four gates pass (`fmt`, `build`, `clippy -D warnings`, `test` — 5814 lib tests plus suites). The DoD's falsification runs are in the phase doc's Update Log: `a_bad_update_changes_nothing` failed with the refusal logic removed, `a_brief_after_a_bounce` failed with the earlier-attempt paragraph removed; both were restored and pass. One adaptation beyond the spec's letter: `WithTasks` keeps its list behind a `std::sync::Mutex` with `unwrap_or_log()` recovery, because `tests/lock_invariant.rs` forbids `.expect()` on lock sites in production paths — the test reads the list through a `MutexGuard`. Phase doc and milestone README both say `in-progress`; the completion bookkeeping is left to the server. Status: all five Spec tasks done, working tree clean, commit `7b180416`.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


TEST
efused_by_name ... ok
test http_an_authorization_header_is_refused_by_name ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
test http_a_call_past_its_timeout_is_timed_out ... ok
test supervisor_connects_every_enabled_server ... ok
test supervisor_catalog_lists_a_connected_servers_tools ... ok
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 6 tests
test prompt_eval_live ... ignored
test the_first_call_decides ... ok
test route_constraints_judge_the_first_call ... ok
test the_report_compares_with_a_baseline ... ok
test load_tools_passes_only_for_an_accepted_group ... ok
test every_case_names_a_real_tool_or_group ... ok

test result: ok. 5 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 2 tests
test a_resize_reaches_the_vm ... ignored
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.08s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.26.1 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 13.94s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-abf579d7ea7257e9)
kill: (1317203): No such process
kill: (-1317886): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-a8b7b2f1ac469e5a)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-d9932560d9346331)
     Running tests/config_cli.rs (target/debug/deps/config_cli-72820ea4fcbce738)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-f99b614500012079)
     Running tests/factory_cli.rs (target/debug/deps/factory_cli-4cb7cc263b37941f)
     Running tests/factory_sandbox_live.rs (target/debug/deps/factory_sandbox_live-67c33aa8e3f7c7ad)
     Running tests/hygiene.rs (target/debug/deps/hygiene-5a852f0eed5c277f)
     Running tests/integration.rs (target/debug/deps/integration-994fd7f77e920730)
     Running tests/isolation.rs (target/debug/deps/isolation-0fd2e86608c8ab41)
     Running tests/layering.rs (target/debug/deps/layering-9bd0156768706818)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-c07f7232367f0990)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-a2e4e46fb7296d1c)
     Running tests/prompt_eval.rs (target/debug/deps/prompt_eval-305fe653643bd3c6)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-4b5b353d20e89984)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-d2eb541eb34bc611)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-a7abb575059059a2)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-21f2def187d8fc95)
   Doc-tests daemoneye

```

**Files changed:**

- `README.md` — +2 -1
- `assets/memory/knowledge/config-reference.md` — +1 -0
- `docs/dev/milestones/M55-native-executor/README.md` — +1 -1
- `docs/dev/milestones/M55-native-executor/phase-02-role.md` — +36 -1
- `src/cli/commands/setup.rs` — +5 -0
- `src/config/factory.rs` — +9 -0
- `src/config/seeds.rs` — +7 -3
- `src/factory/escalation.rs` — +2 -2
- `src/factory/execute.rs` — +70 -0
- `src/factory/execute_tests.rs` — +144 -0
- `src/factory/mod.rs` — +1 -0
- `src/factory/roles.rs` — +15 -2
- `src/factory/tasks.rs` — +350 -0
- `src/factory/tasks_tests.rs` — +355 -0

**Commit:** 7b180416b759e97e9f794c7498f81799b0562dd9

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-31

- **Verdict:** approved_after_1
- **Bounces:** 1, fixed by the architect
- **Bugs filed:** bug-02-1, bug-02-2, bug-02-3
- **Executor:** GLM-5.3-Flash, 246 turns
- **Scope deviations:** none. The doc asked for an order of the brief that could not be had; behaviour 3 above now says what is built.
- **Calibration:** read the function that a brief builds on before giving the order of its parts.
