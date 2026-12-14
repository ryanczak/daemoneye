# Phase 03 — sandbox-not-started: a script job whose sandbox cannot be had is `not_started` (#29)

**Milestone:** M49 — Sandbox fitting
**Status:** done
**Drafted:** 2026-12-13
**Depends on:** phase 02
**Estimated diff:** about +120 / −15 lines (mostly tests)
**Tags:** language=rust, kind=bugfix, size=s

## Status history

- 2026-12-13 — drafted (todo).
- 2026-12-13 — in-progress; hard_fail (NoProgressStall); architect takeover; done.

## Goal

Issue #29. A scheduled script job can run in the sandbox: its `sandbox` is `inherit` or a profile name, and `[sandbox] enabled` is on. When sbx is unavailable, the job is refused fail-closed, for example with `sandbox unavailable: the sbx daemon is not running`.

Nothing ran, yet the job is recorded as a failed script: `scheduled_job_finished … outcome: failed`.

Since 2.20.0, a job that could not start is recorded `not_started`: a `Warning` notice, the job rescheduled with `not started: <cause>`, and no failed-command count. Today the causes covered are a busy shell, the shell cap and a spawn failure. The sandbox refusal must join them.

**The cause.** `run_script_in_sandbox` in `src/daemon/scheduled.rs` turns two refusals into a `ShellRunOutcome` with `not_started: false`:
- an `ensure_sandbox` error (the sandbox could not be had);
- a `stage_script` error (the script could not be copied in).

Both happen before the script runs.

## Architecture references

- `src/daemon/scheduled.rs`:
  - `run_script_job`, `run_script_in_sandbox`, `run_script_on_host_with`;
  - `script_job_bookkeeping`, whose `outcome.not_started` branch already does everything a not-started job needs;
  - `not_started_notice`.
- `src/daemon/scheduled_tests.rs`: the analogues are `scheduled_spawn_failure_is_not_started` (the outcome, then the bookkeeping, then the finished record) and `scheduled_not_started_publishes_a_warning_with_the_chain` (the notice).
- `src/shell/sbx_backend.rs`: `SbxRunner` (`Arc<dyn Fn(Vec<String>) -> BoxFuture<'static, VmRun>>`), `VmRun { code, stdout, stderr }`, `real_runner`.
- `src/daemon/executor/ghost_sandbox.rs`: `ensure_sandbox(sandboxes, run: &SbxRunner, cfg, kind, id, profile)`. Its preflight runs `sbx version` first and refuses with a `sandbox unavailable: …` reason when that fails.

## Required behaviour

1. **A sandbox refusal is `not_started`.**
   - When `ensure_sandbox` refuses, the job's outcome has `not_started: true` and `exit_code: 1`, and its text is the refusal reason, unchanged.
   - The same holds when `stage_script` refuses.
   - Both build that outcome through one helper, so the two paths cannot drift.
2. **The runner is injectable.**
   - `run_script_in_sandbox` takes the `SbxRunner` as a parameter: either a `_with` variant, as `run_script_on_host_with` takes its spawn, or the parameter itself.
   - Production passes `real_runner(which_sbx…)` exactly as today.
3. **The existing bookkeeping does the rest.** Do not change `script_job_bookkeeping` or `not_started_notice`. Given the outcome, they already:
   - reschedule the job with `not started: <first line>`;
   - publish the `Warning` `not_started` notice, whose body is the whole text, so it carries the sandbox reason;
   - discard the command count;
   - tear the run down.
4. **A script that ran and failed in the sandbox is unchanged.** It stays `failed`, with its real exit code.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any other file.
- `src/daemon/scheduled.rs` and `src/daemon/scheduled_tests.rs`.
- This phase doc, and its row in the milestone README.

**Edit order. Your first file edit is step 1, by turn 10.**
1. Write `scheduled_sandbox_unavailable_is_not_started` in `scheduled_tests.rs` and run it. It must fail, or fail to compile because the runner is not yet a parameter. Paste its result line.
2. The injectable runner and the helper in `scheduled.rs`; the test passes.
3. The second test, then the gates.

**The tests.**
- `scheduled_sandbox_unavailable_is_not_started`. Follow `scheduled_spawn_failure_is_not_started`:
  - Set up a job with a sandbox placement and a `SandboxConfig` with `enabled = true`.
  - Use a fake `SbxRunner` whose every call returns `VmRun { code: None, stdout: "", stderr: "spawn failed" }`, so the preflight refuses.
  - Assert the outcome is `not_started`, with exit code 1 and text starting `sandbox unavailable:`.
  - Feed the outcome to `script_job_bookkeeping` and assert:
    - the job's `last_error` starts `not started: sandbox unavailable:`;
    - `scheduled_finished_record` gives `outcome` `not_started`.
- `scheduled_sandbox_refusal_publishes_the_reason`. The `Warning` `not_started` notice the bookkeeping publishes for that outcome has a body containing `sandbox unavailable:`. Read it the way `scheduled_not_started_publishes_a_warning_with_the_chain` reads its notice.

**Gotchas.**
- **The fake runner must not depend on pinky's real sbx.** Nothing in these tests may call the real `sbx` binary. Use only the injected runner.
- **`test_home_guard()` is not re-entrant.** Take it once per test, as the analogues do.
- **The `clippy --fix` hook** deletes imports only tests use, so put test-only imports inside the test module.
- No new `#[allow]`, and no `unwrap`/`expect` outside tests. Do not use `sed -i`.
- `run_script_job` already carries `#[allow(clippy::too_many_arguments)]`. If your signature change needs the same allow on a new function, log it in the Update Log; it is the file's existing pattern, not a new silencing.

## Acceptance criteria

1. **The new tests exist.** `cargo test` passes, and this loop prints nothing:
   `for t in scheduled_sandbox_unavailable_is_not_started scheduled_sandbox_refusal_publishes_the_reason; do grep -qE "fn $t\\b" src/daemon/scheduled_tests.rs || echo "missing: $t"; done`
2. **No refusal is `not_started: false`.** `grep -c 'not_started: false' src/daemon/scheduled.rs` prints `0`. Today it prints `2`, from these two refusals.
3. **Mutation check.** Make the helper return `not_started: false`. `scheduled_sandbox_unavailable_is_not_started` fails. Restore it. Paste both `test result:` lines as your tool output printed them.
4. **Preservation.**
   - `scheduled_spawn_failure_is_not_started` and `scheduled_not_started_publishes_a_warning_with_the_chain` pass, unchanged.
   - `cargo test --test hygiene --test layering --test doc_truth` passes.
   - `git diff --stat HEAD -- Cargo.toml Cargo.lock` prints nothing.
5. **Evidence.** Paste into the Update Log:
   - the line from edit step 1;
   - the lines from criterion 3;
   - the green lines for criteria 1 and 4.

## Test plan

- Two unit tests, as named above, with a fake `SbxRunner`.
- **At review (the architect):**
  - Confirm in the diff that production still passes `real_runner` and that the bookkeeping is untouched.
  - Run `daemoneye` against a throwaway `HOME` with the sbx daemon stopped and one sandboxed script job, and confirm the job reads `not started: sandbox unavailable: …`. This check is optional: it may be folded into the milestone's live close.

## Authorizations

- The runner parameter, the helper and the two tests.

## Out of scope

- Ghost jobs (`ActionOn::Ghost`), whose sandbox refusals go through the ghost run.
- Chat `wait: false` sandbox refusals.
- Any change to the notice's wording or severity.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–4, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance criteria 1–4 hold.
4. **Evidence** — criterion 5: paste the outputs into the Update Log, then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-14 00:30 (started)

Work on phase 03 has begun: status flipped to `in-progress`, README row updated.

Task breakdown:

1. Edit step 1 — write `scheduled_sandbox_unavailable_is_not_started` in `scheduled_tests.rs`, run it, expect a failure (test or compile), paste the result line.
2. Make the runner injectable in `run_script_in_sandbox` (a `run_script_in_sandbox_with` seam, production still passing `real_runner`), add the shared refusal helper; the new test passes.
3. Write `scheduled_sandbox_refusal_publishes_the_reason`, run the gates (`fmt`, `build`, `clippy`, `test`), then the acceptance-criteria checks (grep loop, `not_started: false` count, mutation check, preservation).
4. Evidence into the Update Log; commit.

### Update — 2026-12-13 (escalation)

**Chosen lever:** session takeover
**Rationale:** The run hard-failed on NoProgressStall after 606 calls (118 of them edits). The design on disk was right: the shared refusal helper, the injected `SbxRunner`, and both tests. Two things this doc did not foresee drove the stall. First, the new seam pushed `scheduled.rs` over the 800-line production cap, at 828; the executor then spent some 300 turns deleting blank lines between functions and rewrapping doc comments to squeeze under the cap. Second, the existing `run_scheduled_job_inner_propagates_watchdog_budget_refusal` reached the watchdog only through a refused sandbox, then counted as a failed run. That test pinned #29 itself and went red. The stalled-on work was the remaining work, so the architect took the phase over (WORKFLOW: prefer takeover when the executor loops with correct code on disk).

### Update — 2026-12-13 (takeover)

- **`scheduled.rs`.** Restored from HEAD, then only the substance was reapplied:
  - `sandbox_refusal_outcome`, through which both refusals now return;
  - the `run: SbxRunner` parameter on `run_script_in_sandbox` itself. That is the spec's "the parameter itself" option, chosen because a `_with` wrapper cost the lines the cap does not have. `run_script_job` builds `real_runner(which_sbx…)` exactly as the function did before;
  - a `use` for `ShellRunOutcome`, which shortened its six existing full paths.

  The executor's cosmetic churn was dropped. That includes its swap of `first_line` for `split_first_line(..).0` inside `script_job_bookkeeping`, which the spec froze. The file is now 794 production lines, so no allowlist entry is needed. `script_job_bookkeeping` and `not_started_notice` are unchanged.
- **Tests.** The executor's two tests were kept unchanged: `scheduled_sandbox_unavailable_is_not_started` and `scheduled_sandbox_refusal_publishes_the_reason`. The test that pinned the bug is now `run_scheduled_job_inner_propagates_the_script_jobs_result`. It asserts that `run_scheduled_job_inner` hands back `run_script_job`'s tuple, which for a refused sandbox is `(None, true)`. Its old purpose, a watchdog budget refusal reaching the caller, is pinned on the bookkeeping by the new `script_job_watchdog_budget_refusal_is_returned`. That test uses a run that happened (exit 0, a runbook, the cap spent) and needs no host or sbx.
- **Real-HOME leak.** An early draft of the executor's test ran at turns 41–44 with the real `HOME`. It wrote `~/.daemoneye/scripts/sbx-job.sh`, which the architect deleted, and upgraded an unmodified stale seeded `etc/prompts/sre.toml` plus its seed record. The seed rule leaves a modified copy alone, and the daemon would make the same upgrade at its next start, so nothing was lost. The final tests use `crate::test_home()`, and a `find -newer` marker taken before the architect's gate runs prints nothing.
- **Note.** The rewritten inner test still went through the real `which_sbx` runner, as its predecessor did. This is fixed in the follow-up below.

### Update — 2026-12-13 (evidence)

Edit step 1. The executor's first run of `scheduled_sandbox_unavailable_is_not_started` failed to compile, because the runner was not yet a parameter. Turn 37 of the session log.

Criterion 3, the mutation (`sandbox_refusal_outcome` returns `not_started: false`), then the restore:

```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4370 filtered out; finished in 0.01s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4370 filtered out; finished in 1.36s
```

Criteria 1, 2 and 4 on the final tree:

```
$ for t in …; do grep -qE "fn $t\b" src/daemon/scheduled_tests.rs || echo "missing: $t"; done
(nothing)
$ grep -c 'not_started: false' src/daemon/scheduled.rs
0
$ git diff --stat HEAD -- Cargo.toml Cargo.lock
(nothing)
cargo fmt --all -- --check                                   → clean
cargo build                                                  → Finished
cargo clippy --all-targets --all-features -- -D warnings     → Finished
cargo test (lib)  test result: ok. 4361 passed; 0 failed; 10 ignored
cargo test (hygiene) test result: ok. 16 passed; 0 failed
every other test binary: ok, 0 failed
```

`scheduled_spawn_failure_is_not_started` and `scheduled_not_started_publishes_a_warning_with_the_chain` pass unchanged; `cargo test --lib scheduled` gives 40 passed.

The architect's Test plan items:
- Production still passes `real_runner(which_sbx…)`; the call is now in `run_script_job`.
- The bookkeeping is untouched.
- The live throwaway-HOME check is folded into the milestone's live close.

### Update — 2026-12-13 (follow-up: tests reached the real sbx)

Found while drafting phase 04: 52 `sbx daemon start` processes, reparented to init and holding 8.5 GiB RSS. 51 had a deleted temp test `HOME`; one had the real `HOME` and was started at 16:22:35 by this phase's early real-HOME test. All were started by `cargo test` runs this session, from 15:38 on, which is just after phase 01's v0.56 upgrade.

**The cause.** `teardown_job_run` ran `sbx rm -f` / `sbx stop` through the real runner. On v0.56, under a fresh `HOME`, those calls start a daemon for that HOME which never exits.
- Before this phase only `run_scheduled_job_inner_propagates_watchdog_budget_refusal` reached it, so each run leaked one daemon.
- This phase's two new tests passed `ScriptPlacement::Sandbox` to the bookkeeping, which made it three.
- A logging `sbx` shim placed first on `PATH` measured eight real sbx calls per lib run.

**The fix.**
- `SandboxState` gains `sbx_runner`, an override that production leaves `None`, like `secret_runner`, and a `sbx_runner()` accessor. `run_script_job` and `teardown_job_run` take their runner from it.
- The three tests set a failing fake: the two new tests on a `SandboxState` of their own (`fake_sbx_sandboxes`), the inner test on `state.sandboxes`.
- With the shim, the lib suite now makes 0 sbx calls.
- The only calls left in the whole suite are 2 from `tests/isolation.rs`, whose real daemon binary probes `sbx version` and `sbx daemon status` at startup. Against a stopped daemon that is read-only and starts nothing.

**Cleanup.**
- The 51 stranded temp-HOME daemons were ended by PID. sbx itself reported them stopped, because their sockets went with their deleted HOMEs.
- The real-HOME daemon was stopped with `sbx daemon stop`, as found.
- The `/tmp/.tmp*` HOMEs they recreated are small (360–440 KiB each) and were left in place.
