# Phase 12: DaemonEye built by its own factory

**Milestone:** M55 Native executor
**Status:** in-progress
**Depends on:** 11
**Estimated diff:** ~2,500 lines, nearly all removed
**Tags:** language=rust, kind=docs, size=m

Written by the architect. The PE approves the text of the workflow docs.

## Goal

This repository is a project of DaemonEye's factory, its docs say so, and the factory has built one real phase of it.

## Behaviour

**1. Settings.** `.daemoneye/factory.toml`: the `rust` preset, and the protected paths: the four workflow docs, the architecture and `.github`. Git keeps the file and goes on ignoring the rest of `.daemoneye/`.

**2. The gates pass in the factory's sandbox** with no change to the code. A test that needs what a sandbox does not have gets a stand-in for it.

**3. Workflow docs.**
- `REXYMCP.md` becomes `docs/dev/FACTORY.md`: how a milestone is run, what only the PE decides, versioning and release. `CLAUDE.md` reads that.
- `WORKFLOW.md` is written anew, 146 lines for 2,392: layouts, a phase's life, how to write and review a phase. The lessons stay as rules. What was about rexyMCP goes, and so do the stories behind the rules, which the history has.
- `STANDARDS.md` keeps its code and test rules. What told an executor to commit, to run the gates by hand and to write the Update Log goes: the driver does these.
- Two lines of `docs/architecture.md` name the new file and no longer the old tool.

**4. The docs that `factory new` writes** say that the driver writes the Update Log, as the executor's brief does.

**5. One real phase.** The factory fixes issue #44 from a goal: `await_agent_result` waits its full time for a ghost whose runbook names no agent. It runs with the sandbox on, in a daemon with a temporary `HOME`, under a cap of $5. The PE answers its parks.

## Acceptance criteria

- [ ] `factory add` takes this repository and writes nothing new. For the reviewer
- [ ] All four gates are green in a factory sandbox. For the reviewer
- [ ] No doc that is in force names rexyMCP. Check: `! git grep -il rexymcp -- CLAUDE.md docs/dev/STANDARDS.md docs/dev/WORKFLOW.md docs/dev/FACTORY.md .daemoneye`
- [ ] A run fixes issue #44, its reviewer approves it, and the PE accepts the milestone. For the reviewer

## Out of scope

The live close with the sandbox off and in the cloud (phase 13). The old design docs and `docs/dev/TODO.md`.

## Update Log
