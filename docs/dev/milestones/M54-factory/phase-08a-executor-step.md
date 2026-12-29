# Phase 08a: the executor's step and the gates' step, on the host

**Milestone:** M54 — Factory foundations
**Status:** done
**Depends on:** 05a, 07e3c
**Estimated diff:** ~1000 lines, about two thirds tests
**Tags:** language=rust, kind=feature, size=m

## Goal

A dispatch step runs the rexyMCP executor on the phase doc, and a gates step runs the gate runner of 05a. With both, a run on the host goes from a draft through the executor, the gates and the review to the next draft, without a person. Only an escalation still waits, for 08b.

The architect writes this phase directly, without a dispatch (PE, 2026-12-28). It gets the same gates and an independent review.

The executor inside a sandbox moves to 05b, beside the sandbox gates, so the host path works end to end first.

## Behaviour

### Setting up a dispatch

As for the other steps, any failure here parks on `Blocker`: it repeats until a person acts.

1. The repo config from the person's repository, and the phase doc of `current_draft`, which must be a plain file in the run worktree.
2. `rexymcp` is found on the daemon's `PATH`.
3. **The executor's config** is `<step dir>/rexymcp.toml`, mode 0600, never in the worktree:
   - with `[factory.roles] executor_model`, it is `generate_rexymcp_toml`'s text and the model's API key, when there is one;
   - without, the person's own `<repo>/rexymcp.toml` is used where it stands. When there is none, the step parks and says to set `executor_model`.

   The key is in that file and not in the environment, because rexyMCP hands its whole environment to the repository's own gate commands. The file is removed when the step ends.
4. `begin` on the run worktree. The first dispatch's `start.json` is where the review's diff begins.
5. The step's home, as for the roles, with two additions, because rexyMCP passes only `PATH`, `HOME` and a few harmless names to the executor's commands: `.rustup` leads to the person's toolchains, and a `.gitconfig` names a placeholder author. The executor's own commits are squashed, so that author never reaches the branch.

### Running it

- The driver starts `rexymcp serve --config <file>` over stdio with DaemonEye's MCP client, in the worktree, with the environment of a gate.
- It calls `execute_phase` when the branch still stands where the phase's first dispatch began, and otherwise `continue_phase` with guidance. The guidance says why the phase came back: the last gates' failure, or the review at the end of the phase doc. It holds nothing rexyMCP would read as a task.
- It polls `get_run_status` until the run ends. No call blocks for the whole run. A failed poll is tried again, five times in a row at most; a closed connection ends the step at once.
- **Cost.** rexyMCP's session log holds the run's token totals. At each poll the driver prices them by the model's entry. When they pass what the run's cost cap leaves, it stops the run through `stop_phase`. When the step ends, the totals are one `ai_cost` event, under the name `factory-executor`. The daily cap is checked before the run starts, as for a role.
- The connection is closed on every way out.

### Ending it

| rexyMCP's answer | Outcome |
|---|---|
| `complete` | `Dispatched(Complete)` |
| `hard_fail` | `Dispatched(HardFail)`, but an `Infra` park when the blocker is the model's endpoint (`BackendError`) |
| `budget_exceeded` | `Dispatched(BudgetExceeded)` |
| `cancelled` | `Dispatched(Cancelled)`; `BudgetExceeded` when the driver stopped it for its cost, `HardFail` when it made no progress |
| the run failed or is unknown, or the connection broke | an `Infra` park |

- **What the executor left is always kept**, whatever the end was: one commit on the step's start, `feat: phase <id>` when it was complete and `wip: phase <id>` otherwise. The next dispatch goes on from it, and 08b's architect can see it.
- The boundary check applies to every end. A changed manifest or protected path makes the outcome a proposal for a person.
- Work that cannot be committed because the executor switched the branch is undone, with a patch, and the step parks on `Blocker`.
- A repository inside the worktree can be neither committed nor put in a patch, so nothing is undone and nothing of it is lost. The step parks on `Blocker`, and the run keeps in `unsettled.json` which commit it has to go back to. Every later step undoes to that commit first, with a patch, and parks again while the repository is there. So nothing that was not checked stays on the branch.
- Before anything can end a step (the daily cap, a missing `rexymcp`, a config it cannot read), a step that an earlier try had begun is put back to its start, with a patch, and the earlier try's key file is removed. This holds for every kind of step. A step that never began leaves the worktree as it is.
- A run with nothing new in its session log for 40 minutes is stopped, and ends as `Dispatched(HardFail)`. When it does not end within two minutes of the stop, the connection is closed, which ends rexyMCP and its commands. `executor.json` then says why.
- rexyMCP's `.rexymcp/` directory is moved from the worktree into the step's directory before the commit, so the log is kept and never committed. A repository that has `.rexymcp` in git is refused at the setup.
- rexyMCP's whole result is kept as `executor.json` in the step's directory, for 08b.

### The gates' step

- The commit is the run worktree's, by `begin`. The gates run in a fresh checkout of it, with the repo config from the person's repository.
- The outcome is `Gates { passed, summary }`, where the summary begins with the commit. A gate that could not be started at all is an `Infra` park: the code is not to blame.
- Each try has its own `<step dir>/gates-<n>`, so a crash neither blocks the next try nor loses the logs. The checkout a crash left is removed.

**Known limits.**
- A person's stop waits for a dispatch or a gate to end, as for every step. `rexymcp stop --repo <worktree>` ends the executor between two turns or while the model answers, and the run then parks. It does not end a gate that rexyMCP is running: the 40 minutes without progress do.
- A single command or gate of the executor's that takes longer than 40 minutes is taken for one that hangs.
- A daemon restart ends the executor. The step runs again from its start, with the earlier work in a patch, and the cost of the cut-off run is not counted.
- The executor can write its own session log, so the token totals are only as honest as it is. rexyMCP's turn budget holds either way.
- Without `executor_model` there is no price, and the step costs nothing on the record.
- The repo config's `setup` commands run for the gates only.
- On the host the executor runs as the person. What it can read, it can read; the sandbox is 05b's.

## Scope

- `src/factory/executor.rs` (new): the pure parts. `src/factory/`: `mod.rs`, `gates.rs`, `step_dir.rs`, `step_git/look.rs`.
- `src/config/factory_rexymcp.rs`: the generated config gets `max_context_pct`. The live check found that rexyMCP refuses one without it.
- `src/daemon/factory/role_runner.rs`, `role_runner/dispatch.rs` (new), `role_runner/gates.rs` (new), `role_runner/review.rs` (`phase_base` shared), and tests.

## Spec

1. **The pure parts:** the poll's answer, the end of a run, the guidance, the token totals, the config with its key.
2. **The gates' step.**
3. **The dispatch step:** the setup, the connection behind a seam, the poll loop, the ending.
4. **Tests**, with a scripted executor in place of rexyMCP:
   - `an_executors_work_is_one_commit`
   - `an_executor_that_fails_leaves_its_work`
   - `a_dead_endpoint_is_an_infra_park`
   - `a_lost_connection_is_an_infra_park`
   - `a_second_dispatch_is_told_why`
   - `an_executor_past_the_cost_cap_is_stopped`
   - `an_executor_that_changes_a_manifest_waits_for_a_person`
   - `a_dispatch_that_cannot_start_parks_for_a_person`
   - `the_executors_key_is_in_its_config_only`
   - `gates_run_on_the_branchs_commit`
   - `gates_that_were_cut_off_run_again`
   - `a_run_goes_from_a_draft_to_the_end_of_the_milestone`: the driver over all of it
5. **A live check**, `the_real_rexymcp_runs_a_phase`: ignored by default, the installed `rexymcp` against a scripted model endpoint on the loopback. It bills nothing.

## Acceptance criteria

- [x] The four gates pass.
- [x] Every test of the Spec exists and passes, and each fails when its rule is taken out.
- [x] The live check passes with the installed `rexymcp`.
- [x] No test reads or writes the real home, and none starts a real model call.
- [x] bug-08a-1 to bug-08a-5: `grep -hoE 'fn (a_cut_off_dispatch_that_cannot_start_is_put_back|a_dispatch_that_cannot_start_leaves_no_key|a_repository_left_by_the_executor_hides_no_change|an_executor_that_makes_no_progress_is_ended|failed_polls_count_only_in_a_row)\b' src/daemon/factory/role_runner/dispatch_tests.rs | sort -u | wc -l` prints 5 (0 at the bounce), and all five pass.
- [x] bug-08a-5: `an_executor_that_changes_a_manifest_waits_for_a_person` fails with the first mutation of the bug doc, and the Update Log pastes that run.
- [x] bug-08a-3 and bug-08a-4: § Ending it and § Known limits say what the code does.
- [x] The four gates and the live check pass again after the fixes.

## Out of scope

- Escalations and takeovers (08b). The executor in a sandbox (05b). Stopping a step in flight (10a).

## Update Log

### Update — 2026-12-28 (ready for review, written by the architect)

**Summary:** The `RoleRunner` runs a dispatch over rexyMCP and the gates by itself. A test drives a whole milestone on the host: a draft, an executor whose first try the gates refuse, a second try, a review, and the end.

**Commits:** 3aca8a4f, 8a1b561a, 412c950e.

**Found by the live check:** rexyMCP refuses a config without `[budget] max_context_pct`, so no config from 02e could have started a run. It is 70 now, the value rexyMCP's own `init` writes.

**Beyond the Spec's test list:** `an_executor_that_does_not_stop_is_left`, `the_daily_cap_starts_no_executor`, `a_dispatch_whose_work_cannot_be_kept_is_undone`, `a_dispatch_that_was_cut_off_runs_again`, `a_log_that_was_left_is_set_aside`, `gates_with_no_clean_worktree_park_for_a_person`, `a_gate_that_cannot_be_started_is_an_infra_park`, `an_executors_home_leads_to_the_toolchains`, `a_kept_change_of_a_step_the_endpoint_ended_runs_on`.

**Gates:** format, build and lint exit 0. Test:

```
test result: ok. 5468 passed; 0 failed; 11 ignored; 0 measured; 0 filtered out; finished in 422.49s
```

**Mutations:** 14 rules taken out one at a time. 13 made a named test fail. The other, the limit on a run that ignores its stop, made its test run forever. One more, the log set aside before the start, was caught only after `a_log_that_was_left_is_set_aside` was added; the 14 count it.

**Live check (end-to-end verification):** `the_real_rexymcp_runs_a_phase` against the installed rexymcp 0.9.1, with a scripted model on the loopback: `execute_phase`, then `continue_phase`.

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5478 filtered out; finished in 1.09s
```

### Review verdict — 2026-12-28

- **Verdict:** bounced
- **Bugs:** bug-08a-1 to bug-08a-4 (major), bug-08a-5 (minor)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates, each run once (lib `5468 passed; 0 failed; 11 ignored`), and the live check against rexymcp 0.9.1 (`1 passed; 0 failed`). Every test of the Spec exists and passes. No test wrote to the real `~/.daemoneye`, and its `config.toml` is unchanged.
- **Mutations, in a scratch worktree:** 16. 13 made a named test fail. Three did not: the two of bug-08a-5, and the one in note 1.
- **Read against rexyMCP's source and found right:** the states of `get_run_status`, the shape of `BackendError`, the `metrics` record (running totals, with the cached tokens apart as DaemonEye prices them), no `REXYMCP_*` variable and no key in the environment. An approved proposal around an infra park goes on to the next dispatch. A dropped connection ends `rexymcp serve` and the gate it was running.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. No test holds `.or(usage)` in `drive`, which keeps the last totals when the log cannot be read at a later poll. The code is right.
  2. A gates try that a crash cut off keeps its `gates-<n>/home`: `fresh_work` removes only the checkout.
  3. A step's home with a read-only directory in it, such as Go's module cache, stays, with a warning in the log.
  4. When the step's directory cannot be opened at the end, `end_dispatch` parks without putting the worktree back. The park says that the work was not kept, but not that it is still there.
  5. A wrong API key or model name is an infra park, as the table says, so it retries itself for ever, in the end once an hour. Phase 09's probes should catch most of these before a run starts.
- **Calibration:** a step that can be run again has two starts, and a check placed before the undo is a way out that skips it. A spec that says "at every end" wants a test for each end, the ones in the setup included.

### Update — 2026-12-28 (bug-08a-1..5 fixed by the architect, assist 1)

**Commit:** 07d099ac.

- **Bugs 1 to 3:** `recover` runs before every step of a role. It removes a key file an earlier try left and puts the worktree back, to the step's own start or to the one in `unsettled.json`. This covers the draft, the review and the gates too.
- **Bug 4:** the poll loop watches the size of the session log. A failed `stop_phase` is no longer tried for ever: the two minutes begin with the first try.
- **Bug 5:** both rules have a test.
- **Minor note 2:** a cut-off gates try no longer leaves its `gates-<n>/home`.

**The new tests on the code of 3aca8a4f** (red):

```
test daemon::factory::role_runner::tests::a_cut_off_draft_that_cannot_start_is_put_back ... FAILED
test daemon::factory::role_runner::tests::executor::a_cut_off_dispatch_that_cannot_start_is_put_back ... FAILED
test daemon::factory::role_runner::tests::executor::a_dispatch_that_cannot_start_leaves_no_key ... FAILED
test daemon::factory::role_runner::tests::executor::a_repository_left_by_the_executor_hides_no_change ... FAILED
test daemon::factory::role_runner::tests::executor::an_executor_that_makes_no_progress_is_ended ... FAILED
test result: FAILED. 53 passed; 5 failed; 1 ignored; 0 measured; 5426 filtered out; finished in 65.99s
error: test failed, to rerun pass `--lib`
```

**The two mutations of bug 5** (red):

```
infra end not checked:
test daemon::factory::role_runner::tests::executor::an_executor_that_changes_a_manifest_waits_for_a_person ... FAILED
test result: FAILED. 29 passed; 1 failed; 1 ignored; 0 measured; 5454 filtered out; finished in 26.97s
failed polls not in a row:
test daemon::factory::role_runner::tests::executor::failed_polls_count_only_in_a_row ... FAILED
test result: FAILED. 29 passed; 1 failed; 1 ignored; 0 measured; 5454 filtered out; finished in 27.27s
```

Five more rules taken out one at a time each made a test fail: the log as the sign of progress, the mark in `unsettled.json`, its removal, the key file, the log set aside.

**Gates:** format, build and lint exit 0. Test:

```
test result: ok. 5474 passed; 0 failed; 11 ignored; 0 measured; 0 filtered out; finished in 442.51s
```

**Live check (end-to-end verification):**

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5484 filtered out; finished in 1.10s
```

The end of a hung gate was tested with a scripted executor only, not with the real rexymcp.

### Review verdict — 2026-12-28 (second round)

- **Verdict:** escalated
- **Bounces:** 1 (bug-08a-1 to bug-08a-5, four of them major). The architect wrote the phase directly and fixed the bugs in `07d099ac`. This second review filed none.
- **Executor:** Claude Code (direct)
- **Verified at review:** the four gates, each run once (lib `5474 passed; 0 failed; 11 ignored`), the live check (`1 passed; 0 failed`), every criterion above and every bug's definition of done. No test wrote to the real `~/.daemoneye`, and its `config.toml` is unchanged.
- **A hung gate with the real rexymcp 0.9.1:** `test = "sleep 98765"`, with the two waits cut to 15 and 5 seconds in a scratch worktree. The step ended as `HardFail` after 47 seconds with `one.txt` committed on the start as `wip: phase 01`, a clean worktree and no key file. The `sleep` and `rexymcp serve` were gone when the step returned. Four gates of 10 seconds each, 40 in all, completed under the same 15 seconds: rexyMCP writes a line in its log before each gate, so the 40 minutes are for one gate and not for the four.
- **More probes:** the mark in `unsettled.json` before a gates, a review, a draft and a dispatch step; a rejected change below unsettled work; a rejected change whose redraft leaves a repository; a crash between the undo and the removal of the mark; a torn mark. Each ends at the right commit with the work in a patch, or parks and names the file. A person's commit and loose file stay when no try began. A log that shrinks or is replaced counts as progress. One that is missing, a pipe or unchanged does not.
- **Mutations of the new code:** 10. Eight made a named test fail, and two did not (notes 1 and 2).
- **Scope deviations:** none.
- **Notes, none blocking. 08b should take the first and the third:**
  1. **No test holds `recover` before a gates or a review step.** With `recover` for drafts and dispatches only, all 58 tests of `role_runner` pass. The code is right.
  2. No test holds `forget_key` after a failed setup, which is for a key file written half way.
  3. `recover` skips `Escalate`, which has no runner yet. Once 08b gives it one that writes in the worktree, it needs the same undo.
  4. **A run that is stopped gets no undo.** A person can stop a run at a "could not be put back" park, and what was not checked stays on its branch; the park does not say so. A cut-off run that waits in the queue after a restart can be stopped too. It then finishes without its rerun, and the key file stays in the step's directory.
  5. When `unsettled.json` cannot be written, the park still says that the next step undoes. Only the log has the error. A panic in the step's last file work leaves no mark either.
  6. A run whose log is gone or cannot be read is ended after 40 minutes, also when it works. rexyMCP refuses its executor `git clean`, so this takes an odd command.
- **Calibration:** an undo that belongs to the next step needs an answer for the run that has no next step.
