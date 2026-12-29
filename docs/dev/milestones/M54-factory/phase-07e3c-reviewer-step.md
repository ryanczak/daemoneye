# Phase 07e3c: the reviewer's step, and the runner in the daemon

**Milestone:** M54 — Factory foundations
**Status:** done
**Depends on:** 07e3b
**Estimated diff:** ~900 lines, about two thirds tests
**Tags:** language=rust, kind=feature, size=m

## Goal

The `RoleRunner` does a review step for real: the reviewer agent works in a fresh checkout of the run branch's commit, and its review goes into the phase doc as a commit of the driver's. The daemon then uses the `RoleRunner`, so a run drafts for real and parks at the dispatch until 08a.

This phase joins about ten modules, so the architect writes it directly, without a dispatch (PE, 2026-12-28). It gets the same gates and an independent review.

## Behaviour

### Setting up a review

As for a draft, any failure parks on `Blocker` before the model is called.

1. The repo config from the person's repository, and the agent of `config.factory.roles.reviewer` with its exact model, as in 07e3b.
2. From the record: `current_draft` (the phase doc) and `last_gates`. Without either there is nothing to review.
3. The diff's base: the commit in `start.json` of the phase's first dispatch step that has one. 08a must write it. A dispatch that parked before it began has none and is passed over; one that cannot be read parks. So a second round shows the whole phase, not only the last fix. The brief names the base.
4. `begin` on the run worktree gives the commit under review.
5. The brief: the phase doc, the commit, the diff and the gate results. The doc and the diff are masked, and the gates' summary already is. No transcript.
   - The diff comes from the driver's own git directory. No attribute, diff program or setting that a role wrote can hide a change in it.
   - The phase doc must be a plain file, with no link on the way to it.
6. The step's home, and `<step dir>/checkout`: a detached worktree at the commit. One that a crash left is removed first.

### Running it

As for a draft, with the reviewer's tools, the checkout as the root and no docs scope. The reviewer can build and test there. What it leaves untracked does not count.

### Ending it

- The run worktree is put back at the commit, whatever the end was. The reviewer has no business there.
- A commit counts as a change also when no file differs, and so does a moved branch or `HEAD`.
- **`Reviewed`, and the reviewer changed something** (a tracked file or a commit in its checkout, or anything in the run worktree): a `Blocker` park naming it. The review is not kept.
- **`Reviewed`:** the driver appends `review_log_entry`, masked, to the phase doc in the run worktree and commits it as `docs: review phase <id>: approved` or `bounced`. The outcome carries that commit. When it cannot be written, the step parks on `Blocker` with the verdict and the reason, and the worktree is restored.
- **Any other end** is `step_outcome`'s, with nothing committed.
- The checkout and the home are removed, then `result.json` and the cost are as in 07e3b.

### One commit for a step (`src/factory/step_git.rs`)

`commit` makes one commit on `start`, whatever the step committed by itself. A file a step committed and then removed would otherwise stay in the branch's history, where the boundary check does not see it. When the files end as they were at `start`, the branch goes back to `start`.

### The driver's other git calls

`src/factory/workspace.rs` and `src/factory/gates.rs` run git with the daemon's whole environment and with the repository's hooks, which a role can write. Both go through `git_cmd` from now on: no hook runs, and no secret of the daemon's is in the environment. The gates and the review make their checkout with one function, and remove it with one: also when a killed git left it locked, and without a prune, which would forget a person's own worktrees that are away. `diffcheck::changed_paths`, which nothing uses, is removed.

### The daemon

`DaemonState::new` builds its `FactoryRuns` with the `RoleRunner`. The test constructors keep `UnavailableRunner`.

**Known limits.**
- A filter that the repository's config names (Git LFS) still runs when a checkout is made, with the cleared environment.
- A crash after the review's commit and before `result.json` runs the review again. The first entry is then dropped and kept as a patch.

## Scope

- `src/daemon/factory/role_runner.rs`, `role_runner/review.rs` (new), `role_runner_tests.rs`, `mod.rs`, `mod_tests.rs`; `src/daemon/state.rs` (the one line).
- `src/factory/`: `step_git.rs`, `step_dir.rs`, `role_tools.rs`, `state.rs` (a public step id only), `workspace.rs`, `gates.rs`, `diffcheck.rs`, and their tests.
- `src/factory/checkout_file.rs` (new): the functions that read and write a checkout's files, moved out of `role_tools.rs`, which was over the 800-line cap.
- From 07e3b's review: a test that holds the filter in `undo_rejected`, and one that a torn `undone.json` parks.

## Spec

1. **One commit for a step**, and the driver's other git calls, with their tests.
2. **The review step**: the setup, the run shared with the draft, the ending.
3. **The runner in the daemon.**
4. **Tests**, in `role_runner_tests.rs` unless said otherwise:
   - `a_review_is_written_into_the_phase_doc`
   - `a_reviewer_that_changes_a_file_is_parked`
   - `a_review_without_a_verdict_leaves_nothing`
   - `a_review_that_cannot_start_parks_for_a_person`
   - `a_review_that_was_cut_off_runs_again`
   - `a_review_sees_the_whole_diff_and_no_secret`
   - `a_torn_undo_record_parks_for_a_person`
   - `the_daemon_runs_the_role_steps` in `mod_tests.rs`
   - `a_step_leaves_one_commit` in `step_git_tests.rs`
   - `a_checkout_runs_no_hook` in `workspace_tests.rs`
5. **Evidence:** mutations of each rule under § Ending it, of the diff's base and of the one commit, then the four gates.

## Acceptance criteria

- [x] `grep -rhoE 'fn (a_review_is_written_into_the_phase_doc|a_reviewer_that_changes_a_file_is_parked|a_review_without_a_verdict_leaves_nothing|a_review_that_cannot_start_parks_for_a_person|a_review_that_was_cut_off_runs_again|a_review_sees_the_whole_diff_and_no_secret|a_torn_undo_record_parks_for_a_person|the_daemon_runs_the_role_steps|a_step_leaves_one_commit|a_checkout_runs_no_hook)\b' src | sort -u | wc -l` prints 10.
- [x] `grep -c 'FactoryRuns::default()' src/daemon/state.rs` prints 1 (2 before): only the tests' constructor has the unavailable runner.
- [x] `grep -rn 'Command::new("git")' src/factory --include=*.rs | grep -v _tests.rs | wc -l` prints 1: the one in `git_cmd.rs`.
- [x] `grep -rc 'changed_paths' src/factory/diffcheck.rs` prints 0.
- [x] `git diff a85e18ae -- tests/layering_allowlist.txt tests/hygiene_allowlist.txt Cargo.toml` prints nothing.
- [x] `grep -c '^### Update .*(end-to-end verification)' docs/dev/milestones/M54-factory/phase-07e3c-reviewer-step.md` prints 1.
- [x] All four gates pass.
- [x] bug-07e3c-1: `grep -cE 'fn a_review_finds_the_first_dispatch_that_started\b' src/daemon/factory/role_runner_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e3c-2: `grep -rn 'env::vars()' src --include=*.rs | wc -l` prints 0 (2 at the bounce), and `an_odd_environment_does_not_stop_the_runner` passes.
- [x] bug-07e3c-3: `grep -cE 'fn a_locked_checkout_is_removed\b' src/factory/workspace_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e3c-4: `grep -cE 'fn removing_a_checkout_leaves_other_worktrees\b' src/factory/workspace_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e3c-5: `grep -cE 'fn a_reviewer_that_moves_a_commit_is_parked\b' src/daemon/factory/role_runner_tests.rs` prints 1 (0 at the bounce), and it passes. Or § Ending it names files only, with the reason.
- [x] bug-07e3c-6: `a_review_without_a_verdict_leaves_nothing` fails with the mutation of the bug doc, and the Update Log pastes that run.
- [x] All four gates pass again after the fixes.

## Out of scope

- The dispatch, the gates in the runner, escalation and takeover (08a, 08b).
- The architect's session across steps (07e4).
- The small calls that prove a key works (09).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-28 (end-to-end verification)

Written by the architect, without a dispatch.

- `commit` no longer gives the same commit when it is called twice for a step; it makes the same files into one commit after `start` again. Nothing calls it twice. `a_step_commit_runs_no_hook` is changed to say so.
- Not covered by a test: the park for a review that cannot be written into the phase doc. The setup checks the doc and the worktree is restored first, so only a failing disk or git leads there.

**Mutations**, each run with `cargo test --lib factory::` (241 tests). All 14 are caught.

```
the reviewer's changes in its checkout not looked at
thread 'daemon::factory::role_runner::tests::a_reviewer_that_changes_a_file_is_parked' (2899625) panicked at src/daemon/factory/role_runner_tests.rs:317:18:
test result: FAILED. 240 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 32.24s

its changes in the run's worktree not looked at
thread 'daemon::factory::role_runner::tests::a_reviewer_that_changes_a_file_is_parked' (2925934) panicked at src/daemon/factory/role_runner_tests.rs:317:18:
test result: FAILED. 240 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 34.15s

the review not written and committed
thread 'daemon::factory::role_runner::tests::a_review_is_written_into_the_phase_doc' (2952737) panicked at src/daemon/factory/role_runner_tests.rs:911:9:
test result: FAILED. 239 passed; 2 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 32.14s

the diff taken from the second dispatch
thread 'daemon::factory::role_runner::tests::a_review_sees_the_whole_diff_and_no_secret' (2872909) panicked at src/daemon/factory/role_runner_tests.rs:961:9:
test result: FAILED. 239 passed; 2 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 33.75s

the step's own commits kept
thread 'factory::step_git::tests::a_step_leaves_one_commit' (3101706) panicked at src/factory/step_git_tests.rs:1861:5:
test result: FAILED. 239 passed; 2 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 33.85s

git with the repository's hooks for a checkout
thread 'factory::workspace::tests::a_checkout_runs_no_hook' (3135016) panicked at src/factory/workspace_tests.rs:142:5:
test result: FAILED. 240 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 33.65s
```

The other eight: the filter in `undo_rejected` (07e3b's note), attributes
obeyed in the diff, the diff, the phase doc and the written review unmasked,
the checkout left behind, a link taken for the phase doc, a broken checkout not
removed.

**Gates:** `cargo fmt --all -- --check`, `cargo build` and
`cargo clippy --all-targets --all-features -- -D warnings` exit 0.
`cargo test` exits 0:

```
test result: ok. 5420 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 354.66s
```

### Update — 2026-12-28 (the six bugs fixed)

Fixed by the architect in `58551abe`.

1. `phase_base` takes the first dispatch of the phase that kept a start.
2. `text_env` leaves out a variable that is not UTF-8. The gates' runner had the same call.
3. `remove_checkout` forces git to forget the entry also when it is locked.
4. No `git worktree prune` is left. `remove_worktree` removes the one entry.
5. `StepTree::stands_at` compares the branch, the commit's id and the files, for the run's worktree and for the checkout.
6. `a_review_without_a_verdict_leaves_nothing` also changes the run's worktree.

From the notes: the brief now names the diff's base. `src/factory/step_git/look.rs` is new and holds what only reads a worktree.

**Mutations**, each run with `cargo test --lib factory::` (246 tests):

```
1 the base only from the first dispatch
thread 'daemon::factory::role_runner::tests::a_review_finds_the_first_dispatch_that_started' (3607917) panicked at src/daemon/factory/role_runner_tests.rs:1113:5:
test result: FAILED. 245 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 41.19s

3 a locked entry not forced
thread 'factory::workspace::tests::a_locked_checkout_is_removed' (3662288) panicked at src/factory/workspace_tests.rs:195:43:
test result: FAILED. 245 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 42.55s

3b the entry left when the directory is gone
thread 'daemon::factory::role_runner::tests::a_review_that_was_cut_off_runs_again' (3665664) panicked at src/daemon/factory/role_runner_tests.rs:1097:5:
thread 'daemon::factory::role_runner::tests::a_review_without_a_verdict_leaves_nothing' (3665665) panicked at src/daemon/factory/role_runner_tests.rs:867:9:
test result: FAILED. 244 passed; 2 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 41.10s

4 a prune after a removal
thread 'factory::workspace::tests::removing_a_checkout_leaves_other_worktrees' (3720155) panicked at src/factory/workspace_tests.rs:231:5:
test result: FAILED. 245 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 42.38s

5 the commit of the worktree not compared
thread 'daemon::factory::role_runner::tests::a_reviewer_that_moves_a_commit_is_parked' (3723840) panicked at src/daemon/factory/role_runner_tests.rs:317:18:
test result: FAILED. 245 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 38.78s

5b the run worktree not looked at
thread 'daemon::factory::role_runner::tests::a_reviewer_that_moves_a_commit_is_parked' (3751780) panicked at src/daemon/factory/role_runner_tests.rs:317:18:
test result: FAILED. 245 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 41.64s

5c the checkout's commit not looked at
thread 'daemon::factory::role_runner::tests::a_reviewer_that_moves_a_commit_is_parked' (3780524) panicked at src/daemon/factory/role_runner_tests.rs:317:18:
test result: FAILED. 245 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 39.32s

6 the run worktree put back only after a finished review
thread 'daemon::factory::role_runner::tests::a_review_without_a_verdict_leaves_nothing' (3808427) panicked at src/daemon/factory/role_runner_tests.rs:859:9:
test result: FAILED. 245 passed; 1 failed; 0 ignored; 0 measured; 5189 filtered out; finished in 42.13s
```

**Gates:** `cargo fmt --all -- --check`, `cargo build` and
`cargo clippy --all-targets --all-features -- -D warnings` exit 0.
`cargo test` exits 0:

```
test result: ok. 5425 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 360.64s
```

### Review verdict — 2026-12-28

- **Verdict:** escalated
- **Bounces:** 1 (bug-07e3c-1 to bug-07e3c-6, three of them major). The architect wrote the phase directly and fixed the bugs in `58551abe`. This second review filed none.
- **Executor:** Claude Code (direct)
- **Verified at review:** the four gates, each run once (lib `5425 passed; 0 failed; 10 ignored`), every criterion above and every bug's definition of done. Each bug's test fails on the old code or on a mutation that brings it back. No test wrote to the real `~/.daemoneye`.
- **Probes, in a scratch worktree:** 30 things a reviewer can do to its checkout, the run's worktree, the branch and a person's own worktree; the person's unsaved file stayed each time. A `git worktree add` killed halfway, then a rerun. A crash after the review's commit, and one with the entry half written and the checkout dirty; both end with one entry. A runs' root behind a link with a locked checkout that is gone, a path with a line break, a parent directory that is gone. A submodule the reviewer filled in, a sparse checkout. The runner is built with a variable that is not UTF-8.
- **Scope deviations:** `src/factory/step_git/look.rs` is new and not in § Scope; the Update Log names it.
- **Notes, none blocking. 07e4 should take the first:**
  1. **No test holds the branch in `stands_at`.** Without that comparison all 246 tests of `factory::` pass. The code is right: a run worktree put on another branch at the same commit, or detached, parks.
  2. A reviewer that deletes the run worktree's `.git` file, or leaves a `MERGE_HEAD` there, is not parked. Both are put right before the review is committed.
  3. When the run's worktree cannot be looked at, the park says that the reviewer moved it, and git's error is lost.
  4. `git worktree list -z` needs git 2.36, from memory and not tried. On an older git every review would park. Nothing states the oldest git the factory supports.
  5. A checkout the reviewer moved with `git worktree move` parks, and stays at its new place with its entry. One with a read-only directory in it stays too, with a warning in the log.
  6. A person's commit between the gates and the review is reviewed beside gate results of the commit before it. 08a could keep the commit in the gates' outcome.
  7. A person's sparse run worktree is refused as not clean. That is older than this phase.
- **Calibration:** a step's number counts its tries, not its successes. A spec that names "the first" step of a kind has to say what a try that parked counts for.
