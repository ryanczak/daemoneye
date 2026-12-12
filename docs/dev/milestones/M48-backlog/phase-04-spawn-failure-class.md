# Phase 04 — spawn-failure-class: a job that never started is not a failed script

**Milestone:** M48 — Issue backlog
**Status:** todo
**Drafted:** 2026-12-12
**Depends on:** phase 03 (done)
**Estimated diff:** about +350 / −60 lines (half of it tests)
**Tags:** language=rust, kind=bugfix, size=m

## Status history

- 2026-12-12 — drafted (todo).

## Goal

GitHub issue #22, second half (M48 decision 2). Phase 03 stopped a
replaced binary from breaking shell-host spawns. A spawn can still fail
for other reasons, such as ENOENT or a full process table. When it does,
three things go wrong today:

1. `RefusedBeforeWrite` is a unit struct that marks three unrelated
   conditions: the busy-shell refusal, the per-owner shell cap and a
   shell spawn failure. It only selects the "Nothing was written" wording.
   It cannot say which cause it was.
2. A scheduled script job whose shell never started is recorded as a
   failed script:
   - run status `hard_fail` with `failure_class: other`;
   - an `Error` notice of kind `script` with exit 1;
   - a bump of `commands_sched_failed`;
   - a failed run in the away digest.

   When the job is a dead-man check, a failure to *run* the watchdog is
   reported as a failure *of* the watchdog.
3. The notice's body is the script output block, so the real cause is
   buried.

The PE's decision: split the type into its three causes, keeping the
shared "nothing was written" wording. A scheduled job that never started
gets its own failure class, `not_started`, at `Warning`. It is kept out
of the job-health accounting, and its notice body carries the whole
error chain.

## Architecture references

- `src/daemon/executor/shell_exec.rs`: `RefusedBeforeWrite`, `pre_write`
  (it wraps every shell-resolution failure), and the busy-probe refusal.
- `src/shell/registry.rs`: `check_owner_cap`, which raises the cap
  refusal as a plain `bail!` string today.
- `src/daemon/executor/mod.rs`: `shell_run_error_text`, which keys on
  `RefusedBeforeWrite` in the error chain, and its F3/F7/F10 tests.
- `src/daemon/executor/ghost_remote.rs`: `run_ghost_remote`. Its only
  production caller is the scheduled host run. It renders the error to
  text, so the type is lost.
- `src/daemon/executor/ghost_sandbox.rs`: `run_ghost_in_sandbox`, the
  same shape, also called from `ghost_exec_helpers.rs` (a ghost's
  sandboxed commands).
- `src/daemon/scheduled.rs` and its tests in `scheduled_tests.rs`:
  `run_script_job`, `run_script_on_host_with`, `run_script_in_sandbox`,
  `script_job_notice`, `scheduled_finished_record`,
  `scheduled_terminal_state`, and `run_scheduled_job`, which owns the
  run's `RunLogGuard`.
- `src/daemon/run/record.rs`: `FailureClass`, `FAILURE_CLASSES` and
  `failure_class()`. Also `src/daemon/run/guard.rs`: `RunLogGuard`,
  whose drop writes the `run` record.
- `src/metrics.rs`: `start_command` / `finish_command` and the in-flight
  record that picks the `sched_failed` counter.
- `src/daemon/away_digest.rs`: how the digest counts script runs from
  notices (kinds `script` and `failure`).

## Required behaviour

1. **Three causes, one wording.**
   - `RefusedBeforeWrite` carries its cause: busy, cap or spawn failure.
     An enum keeps the name; any shape that names the cause will do.
   - The busy-probe refusal is *busy*.
   - The cap refusal from `check_owner_cap` becomes a typed error, so
     `pre_write` can tell it apart; it is *cap*.
   - Every other shell-resolution failure that `pre_write` wraps is
     *spawn failure*.
   - `shell_run_error_text` gives all three the same text as today
     ("…Nothing was written, so it is safe to act on the message
     above."), so the existing F3/F7/F10 tests keep passing. They only
     change to build the new variants.
2. **The scheduled run knows it never started.**
   - The scheduled host run and the sandboxed run report whether the
     command never started: a `RefusedBeforeWrite` of any cause in the
     error chain.
   - That fact is decided from the **typed** error chain, never by
     matching the rendered text.
   - The ghost callers of `run_ghost_in_sandbox` and `run_ghost_remote`
     keep today's `(text, exit_code)` behaviour. A sibling function, or
     a richer return the ghost caller maps back, will both do.
3. **A not-started script job.** When the run never started:
   - **Notice.** One `Scheduler` notice at `Warning` (not `Error`), with
     kind `not_started` and a `script` label. The title is
     `` `<script>` did not start `` and the body is the whole error text,
     chain included. No kind-`script` notice and no `exit_code` label.
   - **Counter.** `commands_sched_failed` is not bumped. The in-flight
     command record is consumed without counting, and the recent-commands
     ring shows `not started`.
   - **Store.** The job is rescheduled as usual (`mark_done` with
     `success = false`). Its `last_error` begins `not started: ` and
     carries the first line of the cause.
   - **Event.** `scheduled_job_finished` carries `outcome: "not_started"`.
   - **Run record.** It has `failure_class: "not_started"` and
     `is_model_attributable: false`.
   - **Away digest.** It does not count the run as a failed script run.
     Kind `not_started` is not one of its kinds, so this needs no
     change there. Check it, and do not edit the digest.
4. **`FailureClass::NotStarted`.**
   - Wire name `not_started`. It is added to `FAILURE_CLASSES` and
     `as_str`, and it is not model-attributable.
   - How the scheduled run's record gets it is the executor's choice.
     For example, the guard can carry an explicit class that overrides
     the one derived from the state, or the run can end in a state that
     maps to it.
   - A scheduled run that did start and exited non-zero keeps today's
     `other`.
5. **Unchanged.**
   - A script that started and failed still gets an `Error`
     kind-`script` notice and a `sched_failed` bump.
   - A sandbox that cannot be created, or a script that cannot be
     staged, still fails the job as today. Neither is a
     `RefusedBeforeWrite`.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `src/daemon/executor/shell_exec.rs` and `src/shell/registry.rs`.
- `src/daemon/executor/mod.rs`: **its tests only** (see Gotchas).
- `src/daemon/executor/ghost_remote.rs`,
  `src/daemon/executor/ghost_sandbox.rs`, and
  `src/daemon/executor/ghost_exec_helpers.rs` only if its call has to
  follow a signature change.
- `src/daemon/scheduled.rs` and `src/daemon/scheduled_tests.rs`.
- `src/daemon/run/record.rs` and `src/daemon/run/guard.rs`, plus any test
  that pins the class list's length.
- `src/metrics.rs`, and `src/daemon/stats.rs` if a re-export needs a
  line.
- This phase doc, and its row in the milestone README.

No other doc changes; `CLAUDE.md` and `architecture.md` are phase 12's.

**Edit order.** Make the first file edit by turn 25.
1. `record.rs`: `NotStarted`, with a test of its wire name and
   attribution. Paste one red `test result:` line.
2. The cause split: `registry.rs` (typed cap error), then
   `shell_exec.rs`, then the `mod.rs` tests. Run `cargo build` and
   `cargo test --lib nothing_was_written` after it.
3. The not-started fact through `ghost_remote.rs` / `ghost_sandbox.rs`.
4. `metrics.rs`, then `scheduled.rs` and its tests, then the guard.

**Gotchas.**
- **`src/daemon/executor/mod.rs` is at exactly 800 production lines**,
  the hygiene cap. Do not add a production line there. Its tests below
  `#[cfg(test)]` may change. `shell_run_error_text` keeps working
  through `c.is::<RefusedBeforeWrite>()` whatever the type's shape. Do
  not add an allowlist entry anywhere.
- **`spawn_detached` cannot run under a test binary.** The scheduled
  tests drive `run_script_on_host_with` with a spawn closure. A closure
  that returns `Err` is a spawn failure, and that is how to test the
  not-started path.
- **`crate::test_home()`** is not re-entrant: take it once per test.
  `log_event` panics in a test without it. Read the events back with
  `crate::events::for_each_event_between(None, None, &mut |v| …)`.
- **Bus tests.** Register a queued consumer after `rt.enter` and before
  the publish, or read the notice journal. Pin no future timestamp.
- **Layering.** `shell` (L4) cannot import `daemon`, so the cap error
  type lives in `shell`. Run `cargo test --test layering` after step 2.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `#[cfg(test)]` items.
- **Editing.** Do not use `sed -i`; the executor refuses it. Edit with
  `patch` against a unique `old` text.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in not_started_class_has_its_wire_name_and_is_not_attributable refused_before_write_names_its_cause cap_refusal_is_typed spawn_failure_keeps_the_nothing_written_wording scheduled_spawn_failure_is_not_started scheduled_not_started_publishes_a_warning_with_the_chain scheduled_not_started_does_not_count_as_sched_failed scheduled_script_that_exits_non_zero_is_still_a_failure; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - `scheduled_spawn_failure_is_not_started` drives the scheduled host
     run with a spawn closure returning `Err` (an ENOENT-like
     `std::io::Error`). It asserts that the job's `last_error` starts
     `not started: ` and that the `scheduled_job_finished` event says
     `not_started`.
   - `scheduled_not_started_publishes_a_warning_with_the_chain` asserts
     severity `Warning`, kind `not_started`, and a body that contains
     the spawn error's own text.
   - `scheduled_script_that_exits_non_zero_is_still_a_failure` is the
     negative case: a script that ran and exited 1 still gets an
     `Error` kind-`script` notice.
2. **Mutation check.** Make the not-started test match nothing, so that
   every scheduled run counts as started.
   `scheduled_spawn_failure_is_not_started` then fails. Restore it, and
   paste both `test result:` lines.
3. **Preservation:**
   - `git diff --stat 6536b4d3 -- Cargo.toml Cargo.lock tests/`
     prints nothing.
   - `cargo test --test hygiene --test layering --test doc_truth`
     passes.
   - The existing `shell_run_error_text` tests pass, with their
     expected strings unchanged:
     `git diff 6536b4d3 -- src/daemon/executor/mod.rs | grep -E '^-.*Nothing was written'`
     prints nothing.
4. **Evidence:** paste into the Update Log:
   - the red line from step 1 of the edit order;
   - the lines from criterion 2;
   - the green lines for criteria 1 and 3.

## Test plan

- Unit tests for the class (`record.rs`) and the cause split
  (`shell_exec.rs`, `registry.rs`), covering criterion 1.
- Scheduled-run tests through the `run_script_on_host_with` seam, with
  a failing spawn closure, against the test HOME and its event log and
  bus (criteria 1 and 2).
- The real replaced-binary run is phase 12's live check.

## Authorizations

- A new `FailureClass` wire value, `not_started`. Readers that don't
  know it already treat a class as a string.
- A new notice kind, `not_started`.
- No IPC protocol change, no new dependency, no new config key.

## Out of scope

- Retrying a failed spawn (issue #22's fix 4).
- Showing `failure_class` in `daemoneye notices`.
- Sandbox-create or staging failures as `not_started`.
- Ghost runs and chat commands. They keep today's wording, which
  already names the cause through the chain.

## Spec

1. **Break down** — read the files named in Architecture references,
   and record a task list in the Update Log.
2. **Implement** — Required behaviours 1–5, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–3 hold.
4. **Evidence** — criterion 4: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log
