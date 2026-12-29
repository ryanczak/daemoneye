# Phase 05b2: Sandboxed checks

**Milestone:** M54 Factory foundations
**Status:** done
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
- [x] No sandbox is left after a review, failed gates or a drive's end, nor after a create that fails late (bug-05b2-1).
- [x] Mutations, each red: the release after the review; the release after failed gates; the release at a drive's end; the wait's look at a stop; the memory check of a place; `put_back` on taking over.
- [x] The live check passes on the installed `sbx`.
- [x] No test calls the real `sbx`.
- [x] bug-05b2-1 to 4: `grep -rhoE 'fn (a_create_that_fails_late_leaves_no_sandbox|a_command_cannot_write_its_own_exit_code|a_repository_left_in_the_checkout_is_removed|a_place_given_back_wakes_a_waiting_step|a_place_is_free_only_when_its_sandbox_is_gone|a_sandboxed_review_is_told_where_its_commands_run|the_gates_use_the_repositorys_profile)\b' src | sort -u | wc -l` prints 7 (0 at the bounce), and all seven pass.
- [x] The Update Log pastes the red run that each bug file asks for.
- [x] The four gates pass again after the fixes.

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

### Review verdict — 2026-12-29

- **Verdict:** bounced
- **Bugs:** bug-05b2-1 (major), bug-05b2-2, -3, -4 (minor)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates, each run once (lib `5541 passed; 0 failed; 11 ignored`, every other binary ok, in one `--no-fail-fast` run). No test wrote to the real `~/.daemoneye`, and its `config.toml` is unchanged. The live check was not run again; its result is the architect's.
- **Mutations, in a scratch worktree:** 12. Eight made a named test fail: the six of the table above, the kill at a command's end, and the release after a failed open. Four did not: bug-05b2-4.
- **Read and found right:** a change between the look and the wait is not missed, and a wait does not spin; no lock is held over an await; a run gives its sandbox back before it waits for another, so runs cannot wait for each other; two runs that pass the memory check together end with one of them waiting; a stop reaches the runner after the drive's own flag, so its park is never acted on; the id of a cloud sandbox is under 63 characters; a script's ceiling (30 minutes and 30 s, or 60 minutes and 30 s) is under the two hours of `sbx exec`. With the sandbox off the gates' and the reviewer's paths are as before.
- **Scope deviations:** `CLAUDE.md` has a paragraph on the phase; it is not in the Scope list.
- **Notes, none blocking:**
  1. A process that left the command's group and keeps its stdout holds the call to its limit and 30 s: `setsid sleep 60 & sleep 0.5; echo hi` with a limit of 2 s took 32 s. For a gate that is up to 30 minutes. On the host a reviewer's command does not wait for it. This is note 4 of 05b1's first review, now with an end.
  2. A command whose output is not UTF-8 can be reported as `stopped: over 64 MiB of output` when it was not: each bad byte becomes three before `run_elsewhere` measures. 30,000,000 bytes of `0xff` with exit 0 are 90,000,000 there. Exactly 64 MiB is also called over, which the host does not do.
  3. A sandbox that is lost during a review gives the model an `Error:` for each command. Nothing ends the step as an infra park, so the reviewer may judge the phase without having run anything.
  4. When `sbx rm` fails, `close` logs it, and the place and the memory count as free although the sandbox may still be there. That is how every sandbox is treated, but `rm` has only 10 s.
  5. `factory.md` tells a reviewer that its environment is cleared and that a command may run on a person's machine; in a sandbox neither holds. It does no harm.
- **Calibration:** none

### Update — 2026-12-29 (bug-05b2-1 to 4 fixed)

**Fixed in 450c671c:**
- **bug 1:** `finish_create` (`src/daemon/executor/ghost_sandbox.rs`) removes a factory's sandbox after a create that was tried and failed. A create that was not tried (no profile, no memory) asks `sbx` for nothing: `a_create_that_was_not_tried_removes_nothing`. Other kinds of sandbox behave as before.
- **bug 2:** all that follows the marker must be one number, so a second code is an error. The comment of `exec` says what is still not found out.
- **bug 3:** `git clean` is forced twice.
- **bug 4:** the four tests.

**Red runs**, each mutation made alone and taken back:

| Mutation | Red test | Result |
|---|---|---|
| bug 1: no removal after the failed create | `a_create_that_fails_late_leaves_no_sandbox` | `test result: FAILED. 11 passed; 1 failed` |
| bug 2: only the first line is read | `a_command_cannot_write_its_own_exit_code` | `test result: FAILED. 26 passed; 1 failed` |
| bug 3: one `-f` | `a_repository_left_in_the_checkout_is_removed` | `test result: FAILED. 26 passed; 1 failed` |
| bug 4.1: no `notify_waiters` in `release` | `a_place_given_back_wakes_a_waiting_step` | `test result: FAILED. 11 passed; 1 failed` |
| bug 4.2: the slot removed before `close` | `a_place_is_free_only_when_its_sandbox_is_gone` | `test result: FAILED. 11 passed; 1 failed` |
| bug 4.3: `sandboxed: false` | `a_sandboxed_review_is_told_where_its_commands_run` | `test result: FAILED. 12 passed; 1 failed` |
| bug 4.4: `profile: None` | `the_gates_use_the_repositorys_profile` | `test result: FAILED. 12 passed; 1 failed` |

These undo each fix in the fixed code; they are not runs of the checkout at `22e29052`.

**Gates:** fmt, build and clippy clean; `cargo test --no-fail-fast` in one run, exit 0, library:

```
test result: ok. 5549 passed; 0 failed; 11 ignored; 0 measured; 0 filtered out; finished in 523.49s
```

The live check was run again, since the reading of the exit code is stricter: `test result: ok. 1 passed; 0 failed`.

**Known limit:** a create that `sbx` finishes only after the removal was asked for still leaves its sandbox, to the next startup's sweep or a cloud one's `ttl`. Whether `sbx` does that was not measured.

### Review verdict — 2026-12-29 (second round)

- **Verdict:** escalated
- **Bounces:** 1 (bug-05b2-1 major, bug-05b2-2 to 4 minor). The architect wrote the phase and fixed the bugs in `450c671c`. This second review filed none.
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates, each run once (lib `5549 passed; 0 failed; 11 ignored`, every other binary ok, in one `--no-fail-fast` run). No test wrote to the real `~/.daemoneye`, and its `config.toml` is unchanged. The live check was not run again; its result is the architect's.
- **The new tests against `ghost_sandbox.rs` and `sandbox.rs` of `22e29052`:** `102 passed; 3 failed`: the late create, the forged exit code and the repository left in the checkout, so bugs 1 to 3 are seen on the old code and not on the new.
- **Mutations, in a scratch worktree:** 5, each with a named test red: the four of bug-05b2-4, and a removal after a failed create for every kind of sandbox, which three tests of `ghost_sandbox` refuse. So the other kinds do as before.
- **Read and found right:** the removal in `finish_create` takes no lock that `ensure_sandbox` holds, so it cannot wait for itself; no memory is recorded yet when a create fails; the profile's secrets are removed before it. `is_factory_sandbox` takes the local and the cloud prefix and no other. A forged exit code cannot turn a failure into a 0: the real code is appended to it or is a second word.
- **Scope deviations:** none new.
- **Notes, none blocking:**
  1. A cloud create that finishes after its removal said `not found` is no longer in the ledger, because `not found` counts as removed. The next startup's cloud sweep then does not look for it, and only its `ttl` ends it. Before the fix the ledger kept the name. The Known limit above says the `ttl`; it does not say that the sweep is lost. Not measured with the real `sbx`.
  2. The removal runs under the budget gate, so a failed create can hold other local creates for the time of an `sbx rm` and an `sbx stop` more. The create itself holds it far longer.
  3. The stricter reading makes every command an error if `sbx exec` ever writes a line of its own on stderr after the marker. v0.57.0 does not, by the architect's live check. Look at it at the next sbx upgrade.
  4. Notes 1 to 5 of the first round stay open.
- **Calibration:** none
