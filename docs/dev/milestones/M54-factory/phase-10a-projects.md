# Phase 10a: Projects

**Milestone:** M54 Factory foundations
**Status:** in-progress
**Depends on:** phase-09
**Estimated diff:** ~1000 lines, half tests
**Tags:** language=rust, kind=feature, size=l

Architect-written: it is wiring between the registry, the run control, IPC and two front ends (PE, 2026-12-28). The review is independent.

## Goal

A person works with a project by its name, and one view shows every project by what it needs. Behaviours 21 and 24 of the milestone.

## Behaviour

1. **The registry** is `var/factory/projects.json`: a name, the repository's real path and when it was added. A repository is in it once and a name is in it once.
2. **A name** is 1 to 40 characters of `a-z 0-9 . _ -` and starts with a letter or a digit. It is never a `/factory` subcommand's word nor the shape of a run id. The default comes from the directory's name, with a number after it when that is taken.
3. **A repository is registered** by `factory init` (`--name` chooses the name) and by its first run.
4. **Two processes can write the registry at once** and lose nothing. A registry that cannot be read is an error that names the file, and is never written over.
5. **Every factory command takes the project's name** where it took a path or a run id, which still work: `start`, `check`, `status`, `answer`, `stop`. For `answer` and `stop` the name means the project's unfinished run. A path that looks like a project's name is written `./name`.
6. **A milestone** can be its directory's name, or the name's part before the first `-` (`M2` for `M2-chat`) when only one has it.
7. **The overview**, the same in `/factory` and `daemoneye factory status`, has each registered project under one of four headings:
   - NEEDS YOU: a park that only a person ends, with its detail and how to answer;
   - WORKING: milestone, phase, step, how long the step has run, cost;
   - WAITING: queued for a slot, or a park that resumes itself, with when;
   - IDLE: no run, or how the last one ended. A repository that is gone says so.
8. **A run's summary** has the project, the step and when it began.
9. **A notice names the project** in place of the run id. The run id stays in the labels.
10. **Two starts at one instant** for a repository: one is refused.
11. **A start whose client has gone** before its models have answered starts nothing.

## Scope

- `src/factory/projects.rs` (new), `src/factory/state.rs` (two times in the fold)
- `src/daemon/factory/mod.rs`, `control.rs`, `notices.rs`; `src/daemon/server/factory.rs`, `mod.rs`
- `src/ipc.rs`, `src/ipc_types.rs`
- `src/cli/commands/factory.rs`, `factory_run.rs`, `factory_overview.rs` (new), `slash_factory.rs`; `src/slash_commands.rs`

## Spec

1. **The registry** — names, registration, the lock.
2. **The run control** — names for runs, milestones, the start's lock, a client that has gone.
3. **The overview** — the request, the groups, the render.
4. **The commands** — command line and chat.
5. **Evidence** — tests, mutations, the four gates.

## Acceptance criteria

- [ ] The four gates pass.
- [ ] Each behaviour above has a test that fails without it.
- [ ] End to end with the built binary, a temporary home and a provider double: init, start by name, overview, answer by name.

## Out of scope

- `factory new` and `factory add`, seeding docs, a run from a goal (10b); removing or renaming a project; `top` and the detail views (10d).

## Update Log
