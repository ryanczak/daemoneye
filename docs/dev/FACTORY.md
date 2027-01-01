# How DaemonEye is built

DaemonEye builds itself with its own software factory. This file says how, for a person and for whatever agent works in this repository. The factory itself is described in `README.md` § "Software factory".

## Read these first

1. `docs/dev/STANDARDS.md`: what every change is held to.
2. `docs/dev/WORKFLOW.md`: milestones, phase docs and their life.
3. `docs/dev/NEXT.md`: what is active.
4. `docs/architecture.md`: the design.

## The gates

| Gate | Command |
|---|---|
| format | `cargo fmt --all -- --check` |
| build | `cargo build` |
| lint | `cargo clippy --all-targets -- -D warnings` |
| test | `cargo test` |

They come from the `rust` preset, which `.daemoneye/factory.toml` names. The live contracts (sbx, cloud, prompt eval; see `CLAUDE.md`) are no gates: they need a person's machine or cost money, and a person runs them when `CLAUDE.md` says.

## A milestone, from goal to release

1. **Scope.** The principal engineer (PE) and the architect agree on what the milestone does.
2. **Start.** `daemoneye factory start daemoneye --goal "…"`, or with the directory of a milestone whose README is already on master.
3. **Parks.** The run stops with a question when a person has to decide: the milestone's plan, a new dependency, a protected path, the cost cap, a blocker, and the finished milestone. `daemoneye factory show daemoneye` has the question and the evidence. Only the PE answers.
4. **The result** is the branch `factory/<run>`. Look at it, run the live contracts that it touches, and merge it. The factory never merges or pushes.
5. **Close and release,** below.

Small fixes, docs and releases need no run. The PE or an agent makes them directly, and the same standards and gates hold.

An agent that works here never answers a park, and never starts a run that the PE did not ask for.

## What only the PE decides

- a change to `docs/architecture.md`, `STANDARDS.md`, `WORKFLOW.md` or this file: the text is approved before it is committed
- a new dependency, and `unsafe`
- a milestone's scope, its end, and a release
- every push

## Versioning: one minor release for each milestone

A milestone's close bumps the minor version by one and resets the patch. The README of the milestone names its version from the start, as `**Release:** 2.27.0`. A fix released between two closes is a patch release with its own CHANGELOG entry. A major version is the PE's explicit decision.

The release is part of the close, after the retrospective and the PE's sign-off:

1. Bump `version` in `Cargo.toml`, and build so that `Cargo.lock` follows.
2. Add `## [x.y.0] — YYYY-MM-DD — M<n> <title>` to `CHANGELOG.md`, from the milestone's goal and exit criteria.
3. Run the four gates.
4. Commit as `chore: release DaemonEye x.y.0 (M<n>)`, with the PE's git identity.
5. Create the annotated tag `vx.y.0`.
6. Push master and the tag by name, only on the PE's explicit go-ahead and after a scan of the unpushed commits for credentials. Then check that both arrived (`git ls-remote`) and that CI is green.
