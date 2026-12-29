# Phase 10b1: Project setup

**Milestone:** M54 Factory foundations
**Status:** in-progress
**Depends on:** phase-10a
**Estimated diff:** ~900 lines, half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

One command makes a new project, or makes an existing repository one, with everything a run needs in place and committed (README behaviours 1 and 22).

Phase 10b was split: 10b2 starts a run from a goal.

## Behaviour

1. **`daemoneye factory new <directory> [--name] [--preset] [--yes]`** takes a directory that is not there or is empty. It makes the git repository, `.daemoneye/factory.toml`, a `.gitignore` for the toolchain and the workflow docs, commits them, and registers the project. The preset is Rust unless `--preset` names another. `custom` has no gates of its own, so it is refused.
2. **`daemoneye factory add <repository>`**, with the same options, does this for a git repository. It makes no `.gitignore`. `factory init` is another name for it.
3. **Nothing that is there is overwritten.** A `factory.toml` that is there is kept, and must load; `--preset` is then refused. A file that is there, a link included, is not a missing one.
4. **The workflow docs** are `STANDARDS.md`, `WORKFLOW.md`, `NEXT.md` and `milestones/` under the docs root. The texts fit any toolchain and name the gates by `.daemoneye/factory.toml`. The phase doc layout in them is the one the executor reads its tasks from.
5. **What a run needs is committed,** since it works from the newest commit. Of the files above, each one that the newest commit does not have goes into one commit, on the branch that is checked out. Nothing else goes in, staged or not. The driver's rules for git hold: no hooks, no signing.
6. **One plan is shown first:** the place, the project's name, the `factory.toml` text or that it is kept, the files to be written, and those to be committed. Off a terminal it needs `--yes`. A refusal comes before anything is written: a bad or taken name, an unknown toolchain, a file that git ignores, a directory on the way that is a link.
7. **A setup that breaks off can be finished** with `factory add`: it writes what is missing and commits what is not committed. The error says so.
8. **A start refuses a milestone whose README is not in the newest commit,** and says to commit it.
9. **The hints name the two commands:** the empty overview, and a repository without a configuration.

## Scope

`src/factory/setup.rs` (the plan and its execution; 10c's tools use it too), `src/factory/projects.rs`, `assets/factory/`, `src/cli/commands/factory.rs`, `src/daemon/factory/mod.rs` (behaviour 8), the hints' texts.

## Spec

1. **Plan and execution** — `src/factory/setup.rs`, with the texts under `assets/factory/`.
2. **Commands** — `new` and `add` in place of `init`.
3. **Start** — the milestone must be committed.
4. **Evidence** — gates, mutations, end to end.

## Acceptance criteria

- [ ] The four gates pass.
- [ ] Each behaviour above has a test that fails without it.
- [ ] End to end with the built binary and a temporary home: `new`, `add`, and a start in the new project that gets as far as the architect's step.

## Out of scope

- Starting from a goal (10b2).
- Trying the gates in a throwaway sandbox at setup (README behaviour 1): the first run does that, and `trial_sandbox` is for jobs and runbooks.
- Setup from the chat (10c, as always-asked tools).
- An architecture doc: the architect and the person write it when there is a design.

## Update Log
