# Phase 05b2: Sandboxed checks

**Milestone:** M54 Factory foundations
**Status:** review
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

- [x] The four gates pass.
- [x] With `local = 0` and `cloud = 1` the sandbox is a cloud one; with both limits reached a step waits (`local_places_go_first_then_cloud_then_a_step_waits`).
- [x] The reviewer's command runs in the sandbox that the gates ran in and sees their build (`a_reviewers_commands_run_where_the_gates_ran`).
- [x] No sandbox is left after a review, failed gates or a drive's end.
- [x] Mutations, each red: the release after the review; the release after failed gates; the release at a drive's end; the wait's look at a stop; the memory check of a place; `put_back` on taking over.
- [x] The live check passes on the installed `sbx`.
- [x] No test calls the real `sbx`.

## Out of scope

- The default `factory` profile, the Rust kit and the build cache (05b3): until then a run with the sandbox on needs a `[sandbox.profile.factory]`, and parks naming it when there is none.
- The executor in a sandbox (05b4). A waiting step's line in `top` (10d); it is in the daemon's log.

## Update Log

### Update — 2026-12-29 (implementation, architect)

**Summary:** `CheckSandboxes` (`src/daemon/factory/pool.rs`) places, waits, keeps one sandbox a run and removes it. The gates' step and the review take theirs from it when `[sandbox] enabled`. The reviewer's commands go through a new seam, `CommandPlace`, since `src/factory` may not name `crate::daemon`. `RUN_SCRIPT` changed: one stream for stdout and stderr, a 64 MiB cap, and the command's process group killed at its end.

**Gates:** fmt, build and clippy clean. `cargo test`, library:

```
test result: ok. 5541 passed; 0 failed; 11 ignored; 0 measured; 0 filtered out; finished in 521.04s
```

That run stopped at `lock_invariant`, which read the test-only `sandbox_fake.rs` as production code. After the one-line fix, the factory's library tests (358) and every other test binary passed, run with `--no-fail-fast`; the whole suite was not run again in one go.

**Mutations**, each red, then taken back:

| Mutation | Red test |
|---|---|
| no release after the review | `a_reviewers_commands_run_where_the_gates_ran` |
| no release after failed gates | `sandboxed_gates_keep_their_sandbox_only_when_they_pass` |
| no release at a drive's end | `a_stop_ends_a_steps_wait_and_the_drives_end_releases` |
| a wait that does not look at a stop | `a_stopped_run_waits_no_more` |
| a place without the memory check | `a_step_waits_for_memory` |
| no `put_back` on taking over | `a_commit_keeps_its_sandbox_and_another_gets_its_own`, `a_sandbox_that_is_gone_is_replaced` |

The stop and memory mutations did not fail at first (one hung, one passed); both tests were tightened.

**Known limits**
- A process that leaves its command's process group (`setsid`) is not killed at the command's end; it goes with the sandbox.
- The cloud path is tested over the fake only.
- A shutdown leaves the sandbox to the next startup's sweep.

### Update — 2026-12-29 (end-to-end verification)

`DAEMONEYE_SBX_LIVE=1 cargo test --test factory_sandbox_live -- --ignored --nocapture` against sbx v0.57.0, with the new assertions (a finished command's background child is gone, 64 MiB of `yes`, `put_back`):

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 15.78s
```

The sandbox was removed, and the sbx daemon was started for the check and stopped after it.
