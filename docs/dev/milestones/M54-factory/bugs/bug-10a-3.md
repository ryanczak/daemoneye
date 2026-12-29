# Bug 3 on phase-10a: four of the phase's rules have no test

**Severity:** minor
**Status:** fixed (f7bc1557, takeover)
**Filed:** 2026-12-29

## What's wrong

The second acceptance criterion says that each behaviour has a test that fails without it. Each of these changes, made alone in a scratch worktree of `5588ff96`, leaves the 469 library tests of `factory` green, and changes 1 and 4 leave `tests/factory_cli.rs` green too:

1. `run_init` (`src/cli/commands/factory.rs`) registers nothing: `projects::register` replaced by `projects::project_for`. No test calls `run_init` or runs `factory init`, so `--name` has none either. Behaviour 3.
2. `run_called` (`src/daemon/factory/control.rs`) does not look at the repository: a project's name takes the first unfinished run of **any** project, so an answer or a stop reaches another project's run. `a_projects_name_stands_for_its_unfinished_run` has a second project, but its run is the newer one, and the scan gives the oldest first. Behaviour 5.
3. `step_begins` (`src/factory/state.rs`) keeps the time of the run's first step for each later one. The one test of the time has a run with one step. Behaviours 7 and 8.
4. `project_or_repo` (`src/cli/commands/factory_run.rs`) lets a directory of that name win over the project. Behaviour 5: a path that looks like a project's name is written `./name`.

The code is right in all four today.

## What should happen

A rule of the phase doc has a test that fails without it (`STANDARDS.md` § 3 and the phase's own criterion).

## Root cause

`run_init` was changed without a test. In the other three the fixture has only the case in which the wrong rule gives the right answer.

## Definition of done

- [x] `factory_init_registers_the_project` in `tests/factory_cli.rs` passes: the real binary with a temporary home registers the repository under `--name`, and under its directory's name without it; a refused name writes neither `factory.toml` nor the registry. It fails with change 1.
- [x] `a_name_reaches_only_its_own_projects_run` passes: with an older unfinished run of another project, an answer and a stop by name reach the named project's run, and the other's ledger does not change. It fails with change 2.
- [x] `the_time_shown_is_the_newest_steps` passes: after a second step begins, the time is the second's. It fails with change 3.
- [x] `a_projects_name_wins_over_a_directory` passes: with a directory of the project's name in the current directory, the name stays a name and `./name` is the path. It fails with change 4.
- [x] The four red runs are in the Update Log.
