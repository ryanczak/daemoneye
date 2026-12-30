# Phase 11b: The architect's commands in a sandbox

**Milestone:** M54 Factory foundations
**Status:** review
**Depends on:** phase-11
**Estimated diff:** ~350 lines of code, ~450 of tests
**Tags:** kind=feature, size=m

## Goal

With the sandbox on, no command of a factory run runs on the host. The review of phase 11 found that the architect's did: an escalation runs the gate that failed, and a takeover runs them all, on code that the executor wrote. Approved by the PE 2026-12-30.

## Behaviour

1. **With `[sandbox] enabled`,** the commands of every architect step (scope, draft, escalate, takeover) run in a factory sandbox, local or cloud, by the same rule as the gates (`[factory.sandboxes]`, the memory budget, waiting). It is opened before the model is called, so one that cannot be had parks the run as it does for a review. It is removed when the step ends.
2. **What the step edits is there when a command starts:** the sandbox's checkout is made the same as the worktree, new and deleted files included, ignored ones not. `HEAD` there is the step's start commit, so `git diff` and `git status` say what they would say in the worktree. A file that is the same is not written again, so a build stays warm.
3. **What a command changes comes back in a takeover alone,** through a git bundle that is only read as data, as the executor's work does (`StepTree::take`). In the other steps it is dropped before the next command: they write docs, with `edit_file`.
4. **When the changes do not come back,** the result says so beside the command's output, and the next command starts from the worktree again.
5. **The step's prompt says which of the two holds.** With the sandbox off nothing changes.
6. **The diff checks at the end of a step are the same:** a protected path or a manifest that a command changed parks the run.
7. **The docs say what holds then:** the README, `docs/security.md`, CLAUDE.md, and the two sentences of § 2.9 of `docs/architecture.md`.

## Spec

1. **The worktree's state as a commit** — `step_git/take.rs`: a commit of the files now on top of the step's start, in the driver's own git directory and on no branch of the repository, and a bundle of it.
2. **The place** — `src/daemon/factory/work_box.rs`: a `CommandPlace` that brings in, runs and brings out.
3. **Wiring** — `role_runner.rs` opens the sandbox for each role step; `role_prompt.rs` has the two texts.
4. **Docs** — behaviour 7.
5. **Evidence** — the gates, and `tests/factory_sandbox_live.rs` with a real local sandbox.

## Acceptance criteria

- [x] The four gates pass.
- [x] A test for each of behaviours 1 to 6 runs the real scripts through the fake `sbx`, and fails when its behaviour is taken out.
- [x] With the sandbox on, no architect step starts a command on the host.
- [x] The live factory sandbox contract passes, with an edit in and a change out through a real sandbox.
- [x] The texts of behaviour 7 agree with the code.

## Out of scope

- The architect's `read_file` and `edit_file`, which stay on the host, held to the worktree.
- `daemoneye factory answer` from a shell (documented in phase 11).

## Update Log

### Update — 2026-12-30 (written by the architect, no dispatch)

- **Done:** `src/daemon/factory/work_box.rs` (the place that follows the worktree), `StepTree::files_now` / `give` / `taken`, one way out of a sandbox shared with the executor's (`bring_out`), the sandbox for every role step in `role_runner.rs`, the two prompt texts, and the docs with § 2.9.
- **Decided on the way:** the architect has a build cache of its own (`…/architect`). With the checks' it could change what its own takeover is judged with, and the executor's can be emptied while a sandbox that rests still has it.
- **Gates:** format, build and clippy clean; every test binary passed: 5939 passed, 0 failed, 20 ignored; `cargo test --doc` ok.
- **Mutations:** 16 faults, each alone. 15 make a test fail. The one that does not makes the sandbox's own index anew each time, which gives the same files and only reads them again.
- **Live:** `tests/factory_sandbox_live.rs` passed on the installed sbx. An edit in, a command and its changes out took 2.5 s; a command that changed nothing 0.9 s. The sandboxes before and after are the same.
- **Known:** each architect step now opens a sandbox (about 40 s for the built-in profile), also one that runs no command. A sandbox that is lost in the middle of a step is an error to the model, as it is for the reviewer.
