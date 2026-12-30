# Proposed change to `docs/architecture.md` (M54)

`docs/architecture.md` is a contract document: it changes only with the PE's approval. This is the exact text proposed. The PE approved it on 2026-12-30, and it is applied.

## 1. New section, after § 2.8

### 2.9 The software factory

A factory run builds a milestone of a repository: an architect plans it and designs each phase, an executor writes the code, the daemon runs the gates, and a reviewer judges the commit. The result is a branch, `factory/<run>`, that a person merges. The factory never merges or pushes.

- **The loop is code, not a coordinating model.** `next_action` (`src/factory/state.rs`) is a pure function of the run's record: scope, draft, dispatch, gates, review, and escalate or takeover for a phase that came back.
- **One append-only record per run,** `var/factory/<run>/ledger.jsonl`. The driver writes an intent before each step and an outcome after it. The state is a fold of the records, so a daemon restart folds again and goes on. A step may run twice, and finds what it already did in its own directory.
- **Roles share nothing in memory.** The architect and the reviewer are named agents. Each step starts from a brief that the driver builds and ends through a result tool. The architect's earlier steps are read back from their transcripts. The reviewer always starts fresh, and is not given the executor's transcript. The executor is rexyMCP, over MCP.
- **The driver checks, and takes no model's word.** It runs the gates itself. It compares files through a git directory of its own, which nothing in the repository can influence. An architect's step that leaves the docs, a changed contract document and a changed dependency manifest each park the run.
- **A park is a record, not a waiting task.** A parked run holds no task, shell or sandbox. Only a person answers it: from the command line, the chat's `/factory`, or `top`. No tool of a model can. A provider's limit and a broken connection are the exception; they resume by themselves.
- **Where steps run.** The model calls of the roles are made on the host. With `[sandbox] enabled`, commands run in `de-factory-*` sandboxes under limits of the factory's own (`[factory.sandboxes]`). A commit goes in and comes out as a git bundle; the repository is never mounted. The gates and the reviewer share one sandbox for each commit, local or cloud. The executor has another, always local. With the sandbox off, commands run on the host in a checkout of the run, with a throwaway `HOME` and a cleared environment, which is no isolation.
- **Escalation.** For a phase that came back, the architect refines it, takes the code over, or asks the person. A takeover passes the same gates and the same reviewer.
- **Models are proven first.** Each role's model answers one small call before a run starts. No role falls back to another model.

The pure part is `src/factory/`; the tasks, sandboxes and model calls are `src/daemon/factory/`.

## 2. § 4 Non-goals: one item added

- **No merge and no push by the factory.** A run ends with a branch. What reaches the main branch is a person's decision.

And one item made true again. "No long-running agents that own infrastructure" ends with "They are instantiated per ghost/session and exit when the work does." It becomes "They are instantiated per ghost, session or factory step, and exit when the work does."

## 3. The introduction

"it edits files, schedules jobs, and delegates to autonomous "ghost shells."" becomes "it edits files, schedules jobs, delegates to autonomous "ghost shells", and runs a software factory that builds a milestone and stops for a person at its gates."

## 4. § 5 Since 2.0: the table and what is next

The table stops at M51. Two rows are added now, and M54's at its release:

| 2.24.0 | 2026-12-25 | M52 UX and quality of life |
| 2.25.0 | 2026-12-26 | M53 Hand-off |

**Next** becomes:

- **M54 Factory foundations** (2.26.0, in progress): the software factory (§ 2.9).
- **DaemonEye as an MCP server** follows M54.
