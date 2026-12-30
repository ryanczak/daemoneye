# Phase 12: Live close and the 2.26.0 release

**Milestone:** M54 Factory foundations
**Status:** todo
**Depends on:** phase-11b
**Executor:** Claude Code (direct): it needs a terminal, paid calls and the PE
**Tags:** kind=release, size=l

## Goal

The factory takes a small Rust project from a goal to the end of a milestone on real models, with the sandbox off and again with it on. Each exit criterion of the milestone is checked or named as not checked. The cost cap gets a default from what the runs cost. Then DaemonEye 2.26.0 is released, with a push only on the PE's word.

## What the PE decided, and what is open

- **Models (PE, 2026-12-30),** each by its entry in the real `config.toml`:

  | Role | Entry | Model |
  |---|---|---|
  | architect | `models.openai` | `gpt-6.2-sol`, on OpenAI's own API |
  | reviewer | `models.deepseek` | `deepseek-v4.1-flash`, on opencode.ai |
  | executor | `models.glm53flash` | `GLM-5.3-Flash`, on the local network |

  Decision 2 of the README named Claude Opus and OpenAI for the first two. The seeded agents still do.
- **Open, before any paid step:** the most that the test may spend. Proposed: $5 a run (`cost_cap_usd`) and $15 for the day (`[budget] max_cost_per_day`). Both are guesses: no factory run has been measured.
- **Open: the price of the executor's model.** `models.glm53flash` has $10 a million tokens in and $50 out, and the model runs on the PE's own machine. With those prices the cap and the measurement count money that nobody pays. Proposed: 0 in the test's own config, and the real one left alone.
- **Not counted by any cap:** cloud sandboxes, which Docker bills. The plan makes at most one at a time, each with a `ttl` of an hour.

## Fixes that come first

Both are in the tree, and are reviewed before step 1.

1. **What did not come back from a takeover** is no longer noted as a file that both sides had. Telling git to ignore a build that is too large is enough again (note 1 of 11b's fourth review).
2. **The workspace check** says that no factory run starts when a factory role names a model that is not there. It is an error with `[factory]` configured, and else a warning.

## Safety

- **A home of its own.** The test's daemon and every CLI call run with `HOME` set to a directory in the scratchpad. A marker file is made first, and at the end nothing under the real `~/.daemoneye/etc` is newer.
- **Keys are named, not copied.** The test's config names the real secrets files by absolute path, since `~` there is the other home. No key is printed or put in a command.
- **The PE's daemon and its sandboxes are left alone.** sbx has one daemon for the user, so the test's daemon would see the PE's `de-*` sandboxes as leftovers and remove them at its start (`de-chat-04b3ddd27bab4664` exists today). An `sbx` wrapper, first on the test's `PATH`:
  - runs the real `sbx` with the real `HOME`;
  - leaves the sandboxes, and the secret scopes, that were there before out of what it lists;
  - refuses every call that names one of them, and every `daemon`, `policy` and `reset` command that changes something.

  The wrapper is tried on its own, with a sandbox made for it, before a daemon uses it.
- **The other direction:** the PE's daemon removes the test's sandboxes if it restarts during the test. Nobody restarts it meanwhile.
- **Only what the test started is stopped,** by its process id.
- **Webhook off,** or on a port of its own.

## Steps

Each is recorded in the Update Log with what was seen. A finding that breaks a step stops it: it is fixed and reviewed, and the step is run again. The spend so far is noted after each.

1. **Setup.** A release build, the home, the config, the wrapper and its trial. `daemoneye doctor` and `factory check` name the three models. Then a check with a wrong key for the reviewer: `factory start` refuses and names the role.
2. **Run A: sandbox off, a new project from the chat.**
   - In the chat: a new project, with a goal of about two small phases (a command line tool that counts words, then an option for it). No path and no run id is typed.
   - The scope park shows in the chat by itself. Its page says what it asks; it is answered from the chat.
   - During an executor's step the daemon is restarted. The run goes on, and the ledger has no finished step twice.
   - The run goes on to the boundary park. `cargo test` passes on its branch.
   - A program that the gates run reports its `HOME`: it is a throwaway one.
3. **Run B: sandbox on, local.** The same project, a second goal that needs a new crate.
   - The dependency parks the run. It is answered from `top`.
   - No command of a role or a gate runs on the host: the wrapper's log has them, and the host's process list has no `cargo` of the test.
   - A command in the executor's and in the checks' sandbox looks for `~/.daemoneye`, the secrets files and the PE's checkout, and finds none.
   - The run goes on to the boundary park.
4. **Run C: sandbox on, the checks in the cloud.** `local = 1`, `cloud = 1`: the executor keeps the local place, so the gates and the reviewer get a cloud one. A third, one-phase goal.
   - The gates and the review pass in a `de-cloud-factory-*` sandbox.
   - An escalation, or a takeover if the run has one, brings its changes back from the cloud. No run can be made to have one: without it, this is named as not checked live.
   - With `cloud = 0` and another project's run at work, a step waits, and `top` says for what.
   - `sbx --cloud ls` has nothing of the test's afterwards.
5. **Parks and views.**
   - A goal that asks the architect to change a protected document parks the run. It is rejected with a note, and the change is undone.
   - A `[[notifications.route]]` sends another factory notice to the chat.
   - `top`, `status` and `/factory` list each project, those that need the person first.
6. **The cost cap.** A table of each run's cost by role, phase and step. The default of `cost_cap_usd` is proposed from it, and the PE sets it. The executor's part is told apart from money that is paid.
7. **Contracts.** `factory_sandbox_live` and `sbx_live`, run again. `sbx_cloud_live` needs the local sbx daemon stopped, so it is run only if the PE stops it. Its egress step is known to fail on this account (#38).
8. **Teardown.** The test's processes, sandboxes, worktrees and home are gone. The PE's sandboxes, daemon and config are as they were.
9. **Release.** `REXYMCP.md` § Versioning:
   - the retrospective, and the PE's sign-off;
   - the version, the CHANGELOG entry (with the approval display that phase 10d3 mended) and the roadmap row;
   - the four gates, the release commit and the tag `v2.26.0`;
   - a credential scan of what is not pushed, then the push of `master` and the tag, each only on the PE's word.

## Acceptance criteria

- [ ] The two fixes are reviewed, and a test fails without each.
- [ ] Runs A and B reach the boundary park, with a person only at the parks.
- [ ] Every exit criterion of the milestone has a line in the Update Log: seen, or not checked and why.
- [ ] The daemon was restarted during a step, and the ledger has no finished step twice.
- [ ] The marker shows no change under the real `~/.daemoneye/etc`, and the PE's sandboxes are the same before and after.
- [ ] The spend stayed within what the PE allowed, and the default of the cost cap is set from the measured runs.
- [ ] The four gates pass on the release commit, and `git tag -l v2.26.0` names the tag.

## Out of scope

- New features. A finding becomes a fix here when it breaks an exit criterion, and else an issue, by the PE's call.
- Changes to the PE's real config and agents.
- An executor in the cloud.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-30 (drafted; the two first fixes made)

- **Fix 1:** `PACK_SCRIPT` notes the files that both sides had, not its own commit, and the way in notes the last commit that arrived. `what_did_not_come_back_can_be_ignored_from_then_on` and `a_file_that_came_back_once_is_known_from_then_on` each fail with their half taken out.
- **Fix 2:** `a_factory_role_without_its_model_has_no_default`.
- **Gates:** format, build and clippy clean; 5952 tests passed, 0 failed, 20 ignored; `cargo test --doc` ok; `factory_sandbox_live` passed in 107 s, `sbx ls` the same before and after.

### Review of the first fixes — 2026-12-30

Both fixes are right at `ec336358`. This is a review of a part: the phase stays open.

- **Fix 1:** after a `dist/` that is too large and an ignore rule for it, the next command's other changes come back, also when it builds `dist/` again. The same holds after the refusal to replace an ignored file. The trials of bugs 11b-2, 6 and 7 end right. The walk against a plain directory, 160 walks, ends as at the fourth review of 11b, with the same four differences (empty directories) and the same four refusals. No name was found that is on one side's list only, in changes that were too large, a command that was killed, or a build that came back once and was then ignored and removed.
- **Fix 2:** an error with `[factory]` configured and a warning else. The texts are true: `agent_model` refuses the start, and a ghost run falls back to the default model.
- **Mutations:** the note of the last commit taken out, the pack's own commit noted again, and the error made a warning: each fails the one test that is for it.
- **Gates:** format, build and clippy clean; `cargo test --doc` ok. The first full run had one failure, `program_status_surface_watch_ignores_a_record_already_blocked_at_the_start`, which waits for a shell host and has nothing to do with these files; other builds ran beside it. It passed five times alone, and a second full run passed: 5952 passed, 0 failed, 20 ignored. No sbx test was run.
- **Notes, not blocking:**
  1. A command that deletes the branch `factory-out` and prunes the checkout's objects stops the later commands of the step, and the model is told. From reading, the next edit mended it before this fix; now `share "$4"` needs the lost commit.
  2. The error's text does not say that the agent's ghost runs use the default model, as the warning's does. The head of `workspace_check.rs` still says that a missing model is always a warning.
