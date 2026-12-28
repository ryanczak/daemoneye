# Bug 1 on phase-07e3b: a milestone given as `./…` can never be drafted

**Severity:** major
**Status:** fixed (e3b14ba4, takeover)
**Filed:** 2026-12-28

## What's wrong

`start` takes the milestone `./docs/dev/milestones/M1`: it refuses only an absolute path, a `..` and a control character, and it keeps the text as it was given (measured: `Ok`, with `./milestones/MX` in the run's facts). No draft of such a run can succeed. Measured with the phase's own fixture, the doc written each time:

| Submitted path | Outcome |
|---|---|
| `./docs/dev/milestones/M1/phase-01.md` | `Blocker`: "the step submitted ./docs/dev/milestones/M1/phase-01.md, but its commit has no such change: the file was not written, is as before, or is ignored by git" |
| `docs/dev/milestones/M1/phase-01.md`, twice | `Blocker`: "bad `path` …: it must sit directly inside \"./docs/dev/milestones/M1\"" |

The step's work is undone, each approval pays for the same step again, and the first detail is false: the file was written and committed. The milestone of a run cannot be changed, so only a new run helps, and nothing says so.

`docs//dev/milestones/M1/` works.

## What should happen

Phase doc, § Ending it: a doc that is among the changed paths is `Drafted`. A milestone that `start` accepts can be drafted.

## Root cause

`commit_draft` (`src/daemon/factory/role_runner.rs`) compares `Path::new(c) == Path::new(doc)`. That comparison drops `//` and an inner `.`, but keeps a leading `./`. Git's names never have one, while `check_doc_path` (`src/factory/roles.rs`) demands it when the milestone has it.

## Constraints on the fix

- A run whose ledger already holds a `./` milestone must not fail with a false detail. The runner is not installed, so such runs exist only as parked ones.
- Paths that leave the repository stay refused.

## Definition of done

- [ ] `a_milestone_can_be_given_with_a_dot` in `src/daemon/factory/role_runner_tests.rs` passes: with `./docs/dev/milestones/M1` as `start` hands it to a run, a written and submitted doc is `Drafted`. It fails on `fa32bc9c`.
