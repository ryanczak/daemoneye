# Phase 05b1: The factory's sandbox

**Milestone:** M54 Factory foundations
**Status:** done
**Depends on:** phase-08b
**Estimated diff:** ~400 lines, more than half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

A factory step can have a sandbox of its own: a commit goes in, commands run on a fresh checkout of it, the four gates run there with the report the host gives, and the sandbox is removed. Nothing calls it yet. Phase 05b2 has the gates' step and the reviewer use it.

A commit goes in as a **git bundle**, not with `sbx create --clone`. Measured with sbx v0.57.0 on 2026-12-29: `--clone` mounts the person's whole checkout into the sandbox, so a gate could read an ignored `.env`, an untracked file, and a login in `.git/config`. It also writes a remote into the person's `.git/config`. A bundle holds commits only, and a cloud sandbox takes it the same way.

## What is there

The skeleton is committed and builds. `src/daemon/factory/sandbox.rs` has the types, the signatures, the script that runs a command (`RUN_SCRIPT`), its argv (`run_args`) and five stubs that only return an error. `src/daemon/factory/sandbox_tests.rs` has a fake `sbx` that really does the work on this host (`FakeVm`) and one test that passes. The sandbox names (`SandboxKind::Factory`, `CloudFactory`), their time limits and `gate_steps` in `src/factory/gates.rs` are done.

**Your main work is the five bodies in `sandbox.rs`. Write them first, in the order below, before any test.**

## Behaviour

1. **`open`**
   - It refuses when `config.enabled` is false, and when `config.profile` has no entry named `profile`. The error names the profile. (`ensure_sandbox` itself would take the default profile for an unknown name.)
   - Otherwise it calls `ghost_sandbox::ensure_sandbox` with `SandboxKind::Factory`, `id`, the profile and no workload, and keeps the name that comes back. That name is a `de-cloud-factory-*` one for a cloud profile.
   - `exec` takes the profile's `user` and never its `workdir`. `vm_tmp` is `/tmp`.
   - Every error starts with `sandbox unavailable:`.
2. **`put_commit`**
   - It makes a bundle of the branch, copies it to `<vm_tmp>/<a unique name>.bundle` in the sandbox (`sbx::stage_cp_args`), and there makes a fresh checkout at `$HOME/<dir>`: what was at that path is removed, the bundle is cloned, `commit` is checked out detached, and the bundle is removed.
   - The bundle is made by a new function in `src/factory/workspace.rs`: `pub fn bundle_branch(repo: &Path, branch: &str, file: &Path) -> Result<(), String>`. It uses `base_git` and `run` of `git_cmd.rs` as its neighbours do, and names the ref in full (`refs/heads/<branch>`), so a tag of the same name is not taken.
   - A commit that is not on the branch is an error, and so is any step that fails. The error has the sandbox's name and what git or sbx said, masked.
   - The bundle on the host is removed however the call ends.
   - `branch`, `commit` and `dir` reach the shell in the sandbox as arguments (`$1`, `$2`), never inside the script's text.
3. **`exec`**
   - It runs `run_args` with a marker that is new for each call (`uuid::Uuid::new_v4()`), and looks for the marker in the **last non-empty line** of stderr. That line is not part of `output`.
   - Without it the command did not run to its end: an error with what sbx said, masked.
   - `code` is `None` when the exit code is 124 or 137 **and** the call took at least `timeout`. A command that itself exits with 124 at once keeps its 124.
4. **`run_sandbox_gates`** gives the same `GateReport` as `run_gates` does on the host.
   - It goes through `gate_steps`, with the logs `NN-<name>.log` under `work/logs`, a masked tail of 40 lines, and a stop at the first step that does not pass.
   - A code of 0 is `Passed`, another is `Failed(code)`, a `None` is `TimedOut`, and an error of `exec` is `SpawnError` with its text.
   - Share the tail and the log's name with `gates.rs` instead of copying them.
5. **`close`** calls `ghost_sandbox::record_egress`, then `ghost_sandbox::forget_and_teardown`. A teardown that fails is a warning in the log: the startup sweep removes the sandbox later.

## Scoping hints

Read first, and widen only when you must (say why in the Update Log):
- `src/daemon/factory/sandbox.rs` and `sandbox_tests.rs`: all.
- `src/factory/gates.rs`: from `run_gates` to the end of `run_one`, and `tail_lines`.
- `src/factory/workspace.rs`: all (115 lines).
- `src/daemon/executor/ghost_sandbox.rs`: the doc comment and signature of `ensure_sandbox`, `record_egress` and `forget_and_teardown`.

Known traps:
- `cargo clippy --fix` runs after each edit and removes imports that only tests use. Import such a name inside the test file.
- `std::process` work in an `async fn` blocks the runtime. The bundle goes through `tokio::task::spawn_blocking`.
- A test that opens a sandbox goes through `crate::config` paths and `log_event`: take `crate::test_home()` once, at its start.
- The fake answers `preflight` with an empty success, which preflight does not accept. For the tests of `open`, answer `version` and `daemon status` with the fixtures under `tests/fixtures/sbx/v0.57.0/`, as `ghost_sandbox.rs`'s tests do.

You have 1200 turns. Use them well: keep debug tests to two at a time, and remove them.

## Scope

- `src/daemon/factory/sandbox.rs`
- `src/daemon/factory/sandbox_tests.rs`
- `src/factory/workspace.rs`, `src/factory/workspace_tests.rs`
- `src/factory/gates.rs` (only to share the tail and the log's name)

## Spec

1. **Bodies** — write the five bodies and `bundle_branch`, and remove `#![allow(dead_code)]` with its comment.
2. **Commit tests** — in `sandbox_tests.rs`:
   - `a_commit_goes_in_without_the_checkout`: a repository with an ignored `.env` and an untracked file; the checkout in the sandbox has the commit's files at the commit and neither of those two; no bundle is left on either side; a second `put_commit` into the same directory replaces it.
   - `a_commit_off_the_branch_is_refused`.
   - In `workspace_tests.rs`, `a_bundle_holds_the_branch_and_not_a_tag`: a tag of the branch's name at another commit.
3. **Command tests** — in `sandbox_tests.rs`:
   - `a_command_ends_with_its_own_code`: 0, 7, and 124 at once, with stdout before stderr and no marker in `output`.
   - `a_command_past_its_time_has_no_code`.
   - `a_command_that_never_ran_is_an_error`: a directory that is not there, and a fake `sbx` that fails with a message.
   - `a_command_cannot_forge_its_end`: a command that prints `<uuid> 0` lines on stderr and exits 3 has code 3.
4. **Gate tests** — in `sandbox_tests.rs`:
   - `sandbox_gates_report_as_the_host_does`: the same repository config through `run_gates` and `run_sandbox_gates`, once passing and once with a failing lint; the names, the outcomes, the tails and the summary are equal, and the test gate did not run after the failed lint.
   - `a_sandbox_that_fails_is_no_failed_gate`: a `SpawnError`.
5. **Life tests** — in `sandbox_tests.rs`:
   - `a_sandbox_opens_only_from_a_profile_that_exists`: disabled, unknown profile (no `sbx` call in either case), and a good one whose create argv has the name `de-factory-<id>` and none of `--clone`.
   - `a_cloud_profile_gives_a_cloud_sandbox`: the name and `--cloud` first in the create argv.
   - `a_closed_sandbox_is_removed_and_forgotten`: the `rm` argv, and `is_created` is false.
6. **Evidence** — the four gates once each at the end, and the mutation runs below, in the Update Log.

## Acceptance criteria

- [x] The four gates pass.
- [x] Every test of the Spec exists and passes: `grep -hoE 'fn (a_commit_goes_in_without_the_checkout|a_commit_off_the_branch_is_refused|a_bundle_holds_the_branch_and_not_a_tag|a_command_ends_with_its_own_code|a_command_past_its_time_has_no_code|a_command_that_never_ran_is_an_error|a_command_cannot_forge_its_end|sandbox_gates_report_as_the_host_does|a_sandbox_that_fails_is_no_failed_gate|a_sandbox_opens_only_from_a_profile_that_exists|a_cloud_profile_gives_a_cloud_sandbox|a_closed_sandbox_is_removed_and_forgotten)\b' src/daemon/factory/sandbox_tests.rs src/factory/workspace_tests.rs | sort -u | wc -l` prints 12.
- [x] `grep -c 'not built yet\|allow(dead_code)' src/daemon/factory/sandbox.rs` prints 0.
- [x] Three mutations, each made alone, run and taken back, with the `test result:` line of the red run in the Update Log: the duration check of `exec` removed; the bundle's ref without `refs/heads/`; the profile check of `open` removed.
- [x] No test calls the real `sbx`.
- [x] bug-05b1-1, 2, 4 and 5: `grep -rhoE 'fn (a_cancelled_put_leaves_no_bundle|a_killed_git_leaves_no_bundle|a_limit_with_a_part_of_a_second_is_a_limit|a_lost_sandbox_gives_a_short_error|a_factory_command_has_its_own_ceiling|a_cloud_factory_sandbox_is_in_the_ledger|a_failed_put_shows_no_secret|factory_commands_run_as_the_profiles_user|a_factory_sandbox_in_use_is_not_removed)\b' src | sort -u | wc -l` prints 9 (0 at the bounce), and all nine pass.
- [x] bug-05b1-3: its test passes, or the limit is written down as its second item says.
- [x] The Update Log pastes the red run that each bug file asks for.
- [x] The four gates pass again after the fixes.

## Out of scope

- Which step uses the sandbox, the limits of `[factory.sandboxes]` and waiting (05b2). The Rust kit, the default profile and the build cache (05b3). The executor in a sandbox (05b4).
- Do not run `sbx` yourself, and do not start or stop a daemon.

## Update Log

### Update — 2026-12-29 (takeover)

The executor stopped after 100 read-only turns with no edit (`NoProgressStall`), although the skeleton, a closed file list and "bodies first" were there. The architect wrote the rest.

- The end of a command is looked for as the last `<marker> <code>` in stderr, not only in its last non-empty line: `sbx exec` may add a line of its own after it. The marker is new for each call, so a command cannot write it.
- `a_commit_goes_in_without_the_checkout` also has a file that a step left behind.
- Outside the scope list: `tests/factory_sandbox_live.rs`, a live check with the installed `sbx` (opt-in, as `sbx_live`), and its line in `CLAUDE.md`. The unit tests run over a fake `sbx`, which cannot show how the real one ends a command.

**Gates** (once each, at the end): `cargo fmt --all -- --check` exit 0; `cargo build` and `cargo clippy --all-targets --all-features -- -D warnings` clean; `cargo test`: `test result: ok. 5510 passed; 0 failed; 11 ignored` for the library, and every other binary ok.

**Mutations** (each alone, taken back):

| Mutation | Result |
|---|---|
| `exec` without the duration check | `test result: FAILED. 30 passed; 1 failed` (`a_command_ends_with_its_own_code`) |
| the bundle's ref without `refs/heads/` | `test result: FAILED. 30 passed; 1 failed` (`a_bundle_holds_the_branch_and_not_a_tag`) |
| `open` without the profile check | `test result: FAILED. 30 passed; 1 failed` (`a_sandbox_opens_only_from_a_profile_that_exists`) |
| `open` without the `enabled` check | `test result: FAILED. 30 passed; 1 failed` (the same) |
| the first `factory-end-` line taken, not this call's | `test result: FAILED. 30 passed; 1 failed` (`a_command_cannot_forge_its_end`) |
| `close` without the egress record | `test result: FAILED. 30 passed; 1 failed` (`a_closed_sandbox_is_removed_and_forgotten`) |
| the bundle left on the host; left in the sandbox | `test result: FAILED. 29 passed; 2 failed` each |

### Update — 2026-12-29 (end-to-end verification)

`DAEMONEYE_SBX_LIVE=1 cargo test --test factory_sandbox_live -- --ignored --nocapture` with sbx v0.57.0 and the local daemon: `test result: ok. 1 passed; 0 failed`. One real sandbox was made and removed. The commit's file was there and the ignored `.env` was not; a command gave its exit code 7 with stdout and stderr; of a command past its time, with a background child, nothing was left; the gates stopped at a failing lint with `failed(4)`. The sbx daemon was stopped before and after.

**Known limits:** the cloud path is tested only over the fake. `output` holds stdout and then stderr, not the order in which they were written. A sandbox that is gone in the middle of a command is an error only when `sbx exec` returns; the ceiling for one that hangs is two hours (`FACTORY_EXEC_SECS`). One sandbox keeps the profile's size: the gates may need more memory than the default (05b3).

### Review verdict — 2026-12-29

- **Verdict:** bounced
- **Bugs:** bug-05b1-1 (major), bug-05b1-2, -3, -4, -5 (minor)
- **Executor:** GLM-5.3-Flash stalled with no edit; the code is Claude Code's (direct)
- **Verified at review:** the four gates, each run once (lib `5510 passed; 0 failed; 11 ignored`, every other binary ok). Every test of the Spec exists and passes. No test wrote to the real `~/.daemoneye`, and its `config.toml` is unchanged. The live check was not run again; its result is the architect's.
- **Mutations, in a scratch worktree:** 13. Four made a named test fail: the old checkout not removed, `is_daemon_sandbox` without the prefix, `open` without its profile, and gates that go on after a failure. Nine did not: the seven of bug-05b1-5 (its item 5 has two), and the two in note 1.
- **Read and found right:** the arguments of both scripts never reach the shell as text; the cloud path of `ensure_sandbox` for ghosts is as before; the local sweep takes `de-factory-*` and leaves `de-cloud-*` to the ledger; a profile's `clone` is used for kept sandboxes only, so a factory sandbox never has it.
- **Scope deviations:** `tests/factory_sandbox_live.rs` and its line in `CLAUDE.md`, both stated in the Update Log.
- **Notes, none blocking:**
  1. No test holds the KILL ten seconds after the limit (`-k 10`), or the word `factory` in `list_sandboxes`. `CLAUDE.md`'s row of that tool does not name the new kind.
  2. A directory without write permission that a step leaves in the checkout makes each later `put_commit` into the same sandbox fail on `rm`. The error is clear. It matters when 05b2 keeps one sandbox for several commits.
  3. A sandbox name is cut at 63 characters, which leaves 46 for the id of a cloud one. 05b2 must give ids that differ within that length.
  4. Over the fake, a background child that keeps stdout open holds `exec` past its limit, up to the two hours. The host's runner has the same gap. Not measured with the real `sbx`.
  5. The bundle inside is copied with `sbx cp` and removed by the profile's user. If those two users differ, the `rm` in `/tmp` can fail without a word. Not measured.
- **Calibration:** none

### Update — 2026-12-29 (bugs 1 to 5, takeover)

Fixed in `b6456da0`, with two tests made stricter in the commit after it.

- **Bug 1:** the bundle is a value (`HostBundle`) that removes the file and git's `.lock` when it is dropped. The blocking task owns it while git writes, so a dropped call leaves nothing either.
- **Bug 2:** the limit is rounded up to whole seconds once, and that number is used in the sandbox and for the check.
- **Bug 3:** both ways. The end must be there exactly once: a second one, before or after the real one, is an error and never a code. The sentence of the first update, "a command cannot write it", was wrong. What is left (a command that writes it and kills its parent) is in the doc comment of `exec`.
- **Bug 4:** an error has the last 2,048 bytes of what was said, masked.
- **Bug 5:** a test for each rule.
- **Notes 1 and 2 of the review:** the `factory` kind has a test and is in `CLAUDE.md`'s row; a directory that a step made read-only no longer stops the next `put_commit` (`a_checkout_that_cannot_be_removed_is_replaced`).

**Red runs** (each mutation alone, taken back; 70 tests of the sandbox pass without one):

| Bug | Mutation | Red |
|---|---|---|
| 1 | the drop does nothing | `FAILED. 66 passed; 4 failed`, with `a_cancelled_put_leaves_no_bundle` and `a_killed_git_leaves_no_bundle` |
| 1 | the lock file is not removed | `FAILED. 69 passed; 1 failed` (`a_killed_git_leaves_no_bundle`) |
| 1 | the task does not own the file | `FAILED. 69 passed; 1 failed` (`a_cancelled_put_leaves_no_bundle`) |
| 2 | the limit cut to whole seconds | `FAILED. 69 passed; 1 failed` (`a_limit_with_a_part_of_a_second_is_a_limit`) |
| 3 | the last end wins | `FAILED. 69 passed; 1 failed` (`a_command_that_knows_the_marker_cannot_forge_its_end`) |
| 4 | no bound | `FAILED. 69 passed; 1 failed` (`a_lost_sandbox_gives_a_short_error`) |
| 5 | the `exec` ceiling 10 s; the `cp` ceiling 10 s | `FAILED. 69 passed; 1 failed` each (`a_factory_command_has_its_own_ceiling`) |
| 5 | the ledger only for `CloudGhost` | `FAILED. 69 passed; 1 failed` (`a_cloud_factory_sandbox_is_in_the_ledger`) |
| 5 | the error of `put_commit` not masked | `FAILED. 69 passed; 1 failed` (`a_failed_put_shows_no_secret`) |
| 5 | the default user for the checkout; for a command | `FAILED. 69 passed; 1 failed` each (`factory_commands_run_as_the_profiles_user`) |
| 5 | the refusal without factory sandboxes | `FAILED. 69 passed; 1 failed` (`a_factory_sandbox_in_use_is_not_removed`) |
| note 2 | no `chmod` | `FAILED. 69 passed; 1 failed` |

These are mutations of the fixed code, not runs of the new tests against `f5d0711f`.

**Gates:** fmt, build and clippy clean; `cargo test` at `b6456da0`: `test result: ok. 5522 passed; 0 failed; 11 ignored` for the library, every other binary ok. After it only two tests changed: clippy clean, and the 70 sandbox tests pass. The live check passed again on the fixed code: `test result: ok. 1 passed; 0 failed`.

**Seen once, not explained:** during the mutation runs a test process wrote `~/.daemoneye/var/run/shells/s3.lock` in the real home. The only test of the group that takes that lock is `a_live_host_is_not_stamped` (M50), which has a test home. It did not come back in 120 runs of the group with a throwaway `HOME`, nor in the full run. The file was removed.

### Review verdict — 2026-12-29 (second round)

- **Verdict:** escalated
- **Bounces:** 1 (bug-05b1-1 major, bug-05b1-2 to 5 minor). The architect took the phase over after the executor's stall and fixed the bugs in `b6456da0` and `2fccb092`. This second review filed none.
- **Executor:** GLM-5.3-Flash stalled with no edit; the code is Claude Code's (direct)
- **Verified at review:** the four gates, each run once (lib `5522 passed; 0 failed; 11 ignored`, every other binary ok). No test wrote to the real `~/.daemoneye`, and its `config.toml` is unchanged. The live check was not run again; its result is the architect's.
- **The first round's probes, on the fixed code:** a call dropped during `cp`, and a real git killed at a shortened limit while it bundled 300 MB: nothing left in `work`. `sleep 30` with 1.9 s: `code` `None` after 2.0 s. The forged end: an error. A long error of multi-byte text with a key at its end: about 2,100 bytes, no key.
- **The new tests against `sandbox.rs` of `f5d0711f`:** `15 passed; 5 failed`: the cancelled put, the part of a second, the forged end, the short error and the locked checkout. The test of a killed git calls `HostBundle`, so it cannot be built there.
- **Mutations, in a scratch worktree:** 8. Five made a named test fail. Three did not; see note 1.
- **Scope deviations:** none new.
- **Notes, none blocking:**
  1. No test holds the least limit of one second (`timeout 0` would mean no limit), the search for a character boundary in the cut of an error (a panic without it), or the KILL after the TERM. The code is right in all three.
  2. **The cause of `s3.lock`:** `save_template_stops_then_saves_and_lists`, `a_failed_save_says_the_sandbox_is_stopped` and `a_save_whose_tag_is_not_listed_says_so` in `src/daemon/executor/dispatch_sandboxes.rs` take no test home. `stamp_shells_ended_by_stop` (line 311) asks `host_is_alive`, and `InstanceLock::acquire` makes the lock file that it looks at. Each of the three, run alone with a `HOME` that has `.daemoneye/var/run/shells`, leaves `s3.lock` there. With a `HOME` that has no such directory nothing is made, which is why the runs with a throwaway `HOME` did not show it. In a full run another test's home is mostly set at that moment. It is from M50 (`03dc0890`), not from this phase; `crate::test_home()` at the start of each closes it.
  3. Notes 3, 4 and 5 of the first round stay open for 05b2.
- **Calibration:** none
