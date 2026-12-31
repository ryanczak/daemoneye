# Phase 10: The comparison

**Milestone:** M55 Native executor
**Status:** in-progress
**Depends on:** 05, 06, 07, 08
**Estimated diff:** ~150 lines, and what the runs show
**Tags:** language=rust, kind=test, size=m

Written by the architect. The executors run the phases below, not this one.

## Goal

rexyMCP goes only when the native executor is at least as good. Six phases that this project has built are built again by each, and the results are read from the ledgers.

## The six phases

Chosen before the first run, from the roughly 120 dispatched since M50. Three were approved at the first try, one was sent back, and two ended as hard failures.

| Phase | Kind, size | Starts at | rexyMCP at that time |
|---|---|---|---|
| M54 02d repo-config | feature, m | `b4e78fcf` | 52 turns, approved |
| M52 11d localhost-shell | fix, m | `da34b878` | 221 turns, approved |
| M52 03c2 tail-removal | refactor, s | `f8fb7771` | 129 turns, approved |
| M54 05a host-gates | feature, m | `afdd6f6c` | 157 turns, sent back |
| M54 04 driver | feature, m | `f07a97dd` | 221 turns, hard failure |
| M52 02c sudo-reuse | bugfix, m | `1e4ff14c` | 108 turns, hard failure |

## Behaviour

**1. The same for both.** `tests/factory_compare_live.rs` (on demand) runs the factory's own dispatch, gates and review on one phase, from its doc as it was. Nothing goes back to an architect: a failed dispatch or a red gate ends the run.

**2. The same model.** GLM-5.3-Flash with `reasoning_effort = "medium"`. The factory's `rexymcp.toml` now says that too; it left it out, so an executor of a factory run never thought. rexyMCP also gets the settings that this project has tuned for it, from its own `rexymcp.toml`.

The reviewer of both is deepseek-v4.1-flash, the one of M54's live runs.

**3. Nobody can look it up.** Each clone has the history up to the start and nothing after it. The runs have processes, a home and a `/tmp` of their own, and do not see this repository.

**4. The start is checked.** The gates of each start commit run once with no change. A test that fails there does not count against an executor.

## To pass

Set before the runs, as the milestone's README has it:

- green gates in at least as many of the six as rexyMCP
- approved at the first review in at least as many

A difference of one is a reason to read the runs, not proof. Turns and times are reported and not required.

## Out of scope

The sandbox and the cloud (phase 13).

## Acceptance criteria

- [ ] The twelve runs are in the Update Log, with how each that failed did so. For the reviewer
- [ ] What they show is fixed, or listed with the reason why not. For the reviewer
- [ ] `rexymcp.toml` has the thinking level. Check: test `the_thinking_level_reaches_rexymcp`

## Update Log
