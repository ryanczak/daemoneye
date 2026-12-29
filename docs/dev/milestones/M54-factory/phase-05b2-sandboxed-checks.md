# Phase 05b2: Sandboxed checks

**Milestone:** M54 Factory foundations
**Status:** in-progress
**Depends on:** phase-05b1
**Estimated diff:** ~700 lines, more than half tests
**Tags:** language=rust, kind=feature, size=m

Architect-written: this phase wires existing parts together, so there is no dispatch (PE, 2026-12-28). The review is independent.

## Goal

With `[sandbox] enabled`, a run's gates and its reviewer's commands run in a sandbox, not on the person's machine. Each commit under review has one sandbox, and `[factory.sandboxes]` says how many there are. With the sandbox off nothing changes.

## Behaviour

1. **One sandbox for a commit.** The gates' step makes it. When the gates pass it is kept, and the reviewer's `run_terminal_command` works in its checkout. It is removed after the review, after gates that did not pass, when the run's drive ends (a park, a stop, a finish), and before the run takes one for another commit. No two runs share one.
2. **The place.** A run takes a local place while the factory holds fewer than `local` and `[sandbox] max_memory` has room; else a cloud place while it holds fewer than `cloud`; else its step waits. A waiting step looks again when a place is given back, and every 5 seconds, since a chat's or a ghost's sandbox gives its memory back without telling the factory. It reads the configuration again each time.
3. **A stop ends a wait.** `FactoryRuns::stop_run` tells the runner, whose step then ends with an infra park that the drive does not act on. A shutdown does not wait for the step; the next startup's sweep removes the sandbox, and the ledger's open step runs again.
4. **The checkout is put back** to the commit when the reviewer takes it over. Files that git ignores stay: they are the build's. A kept sandbox that no longer answers is replaced. After a restart the reviewer gets a new sandbox, without the gates' build.
5. **What only a person can put right parks as a blocker**, not as a retried infra park: both limits 0, a profile that is not there, a local profile that is a cloud one or the other way round, and a local sandbox larger than the whole budget with no cloud to go to. A sandbox that does not start or a commit that does not get in is an infra park.
6. **The repository's `sandbox_profile`** stands for `local_profile`, or for `cloud_profile` when it is a cloud profile.
7. **The reviewer** still reads files in its host checkout with `read_file`. Its prompt says that commands run elsewhere, and that `read_file` does not see what they write. A result reads the same as a host command's: first line, 60,000-byte cut, masking.
8. **A command** (changes to 05b1's script): stdout and stderr come in the order they were written; the first 64 MiB are kept, and a command that writes more is ended; what it started is killed when it ends, not only when its time is up.

## Scope

- `src/daemon/factory/pool.rs` (new), `pool_tests.rs`, `sandbox_fake.rs` (the fake `sbx`, moved out of `sandbox_tests.rs`)
- `src/daemon/factory/sandbox.rs`, `mod.rs`, `role_runner.rs`, `role_runner/gates.rs`, and their tests
- `src/factory/role_tools.rs`, `role_prompt.rs`, `driver.rs`, and their tests
- `src/daemon/state.rs`, `src/config/factory.rs` (one warning's text), `tests/factory_sandbox_live.rs`

## Spec

1. **Pool** — `CheckSandboxes`: places, waiting, one sandbox a run, release.
2. **Steps** — the gates' step and the review use it when `[sandbox] enabled`.
3. **Seams** — `CommandPlace` in `role_tools.rs`; `StepRunner::stopping` and `release`.
4. **Evidence** — tests, mutations, the live check, the four gates.

## Acceptance criteria

- [ ] The four gates pass.
- [ ] With `local = 0` and `cloud = 1` the sandbox is a cloud one; with both limits reached a step waits (`local_places_go_first_then_cloud_then_a_step_waits`).
- [ ] The reviewer's command runs in the sandbox that the gates ran in and sees their build (`a_reviewers_commands_run_where_the_gates_ran`).
- [ ] No sandbox is left after a review, failed gates or a drive's end.
- [ ] Mutations, each red: the release after the review; the release after failed gates; the release at a drive's end; the wait's look at a stop; the memory check of a place; `put_back` on taking over.
- [ ] The live check passes on the installed `sbx`.
- [ ] No test calls the real `sbx`.

## Out of scope

- The default `factory` profile, the Rust kit and the build cache (05b3): until then a run with the sandbox on needs a `[sandbox.profile.factory]`, and parks naming it when there is none.
- The executor in a sandbox (05b4). A waiting step's line in `top` (10d); it is in the daemon's log.

## Update Log
