# Phase 12: DaemonEye built by its own factory

**Milestone:** M55 Native executor
**Status:** done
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

- [x] `factory add` takes this repository and writes nothing new. For the reviewer
- [x] All four gates are green in a factory sandbox. For the reviewer
- [x] No doc that is in force names rexyMCP. Check: `! git grep -il rexymcp -- CLAUDE.md docs/dev/STANDARDS.md docs/dev/WORKFLOW.md docs/dev/FACTORY.md .daemoneye`
- [x] A run fixes issue #44, its reviewer approves it, and the PE accepts the milestone. For the reviewer

## Out of scope

The live close with the sandbox off and in the cloud (phase 13). The old design docs and `docs/dev/TODO.md`.

## Update Log

### Written by the architect, 2027-01-01

**The gates in a sandbox** needed no change to the product, and three to its tests: a memory budget that two tests shared (`c43f9510`), a marker that a test took for its own while the gate around it had one too (`526598fb`), and a file's time set without the `filetime` crate (`83bb3f10`). The built-in `factory` profile has half of the host's CPUs now and not sbx's default (`d6d2a599`).

**The run** `r20270101-180220-318b` fixed issue #44. Architect gpt-6.2-sol, executor GLM-5.3-Flash with medium thinking and no price, reviewer deepseek-v4.1-flash. It took 10 hours and $2.63 of its $5, one phase, all three assists and three answers of the PE. Its work is in [M55a](../M55a-await-agent-result/README.md).

| Step | Time | Cost | End |
|---|---|---|---|
| Plan, draft | 5 min | $0.48 | approved by the PE |
| Dispatch 1 | 1 h 3 min | | stuck: the fix was there, no test was |
| Dispatch 2 | 2 h 53 min | | blocked by the marker test, whose cause GLM found itself |
| Dispatch 3 and 4 | 47 min | | complete |
| Gates, twice | 40 min | | the first failed on a flaky test |
| Escalations, four | 1 h 1 min | $0.95 | three refined, one asked the PE |
| Review | 2 h 41 min | $1.05 | approved, three minor findings |
| The milestone's end | 1 min | $0.16 | approved by the PE |

A person helped once: the fix of the marker test was put on the run's branch.

**The flaky test** was a defect: an instance lock stayed held while another thread was starting a process, so a shell host that had ended could be read as alive (`51a98d62`).

**What the factory's review missed.** An independent review of the merged work found that a job that is gone was still waited for, that a name no agent can have was still reported, and that `agent create default` no longer worked. The first follows from the plan, which the PE had approved and then changed. All are fixed (`38931f40`, `3d5ab75d`). An older defect is issue #45.

**What the run says of the factory,** for the PE to decide:

- `cargo test` takes 15 minutes and more in the sandbox, and a phase runs it many times.
- The executor is told that it is stuck after 50 replies without a change, and ends at 100. Dispatch 1 ended so, and it was told four times in all.
- The reviewer has 200 turns and nothing that tells it to come to an end. It used 117, and nearly all of the time was thinking.
- The factory makes the milestone's directory from the goal's first words (`scope.rs`), also when the goal names one.

### Review verdict — 2027-01-01

- **Verdict:** approved_first_try
- **Reviewer:** Claude Opus, independent, at `54b2fbad`, by reading. The gates and CI were green at `3d5ab75d`.
- **Found, six minor, and fixed after it:** the `factory` profile's CPUs had no upper bound, which 8 GiB of memory may not stand on a large host (2 to 8 now); a result in another agent's mailbox that cannot be read was called missing; a link to `REXYMCP.md` in the CHANGELOG, an old line in `NEXT.md`, the M55a plan where it says the opposite of what ships, and times in the table above.
- **Not checked:** a host with more than 16 threads.
