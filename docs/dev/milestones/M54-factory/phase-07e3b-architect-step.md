# Phase 07e3b: the architect's step in the daemon

**Milestone:** M54 — Factory foundations
**Status:** done
**Depends on:** 07e3a
**Estimated diff:** ~800 lines, about two thirds tests
**Tags:** language=rust, kind=feature, size=m

## Goal

Join the pieces of phases 07a to 07e3a into a runner that does a draft step for real: the architect agent works in the run's worktree, and what it leaves is committed, proposed to a person, or undone. The runner is not installed in the daemon yet: 07e3c adds the reviewer and installs it. So nothing here can start a model call outside a test.

## Behaviour

### The runner (new `src/daemon/factory/role_runner.rs`)

`pub struct RoleRunner` implements `StepRunner`. It holds the ledger root, the daemon's `Arc<ConfigHandle>` and `Arc<SpendLedger>`, the person's home, the base environment for commands, and two seams a test replaces: how an agent is loaded by name (`crate::agents::load_agent`), and how a model client is made from a `ModelEntry` (`crate::ai::make_client`).

- `run` does a `Draft` step as below. Every other kind goes to `UnavailableRunner`, as today.
- `reconcile` returns the step's `result.json` when there is one, for any kind. Otherwise it returns `None` and the step runs again.
- **All git and file work runs in `tokio::task::spawn_blocking`**: a git call here can take minutes. A task that panics is a park, not a panic of the run.

### Setting up a draft

In this order. Any failure parks on `Blocker` with a detail that names what is wrong, before any model call. It is not `Infra`, since that retries by itself and these repeat until a person acts.

1. The repo config: `load_factory_repo` on the run's repo, not on the worktree, which a role can write.
2. The agent named by `config.factory.roles.architect`. It must name a `model`, and that exact name must be in `config.models`. `resolve_model` is not used for this: it falls back to another model. An API key that resolves to nothing is refused too.
3. The step's directory (`StepDir::open` on the run's directory) and the worktree (`StepTree::open` on `run_worktree_path`).
4. **The undo.** When `state.undo_to` is set, `restore(branch, undo_to)`, **once for each rejected change**: `undo_to` outlives a park, and a commit a person makes after the undo must stay. The rejected changes are the `Proposed` outcomes of the state, since approving one replaces it. The run's directory keeps the steps whose changes are undone in `undone.json`, written after the restore, so an undo that failed or was cut off runs again. Then `begin(branch)` gives the start commit. A step that runs again after a crash has its `start.json`, and `begin` puts the worktree back.
5. The brief: `architect_brief` with the milestone directory, its `README.md` read from the worktree under the rules of the role's own `read_file` (inside the checkout, a regular file, at most 8 MiB), `phase_lines(state)`, the step's phase number and the note. The README and the note are masked. It is written with `write_brief`.
6. The step's own home, `<step dir>/home-<n>`, made new with `make_step_home`. One that a crash left is removed first, or passed over when it cannot be. It is removed again when the step ends.

### Running it

`run_role_step` with:
- the system prompt from `role_system_prompt` with the agent's prompt, and the tools from `role_tool_names` with the agent's `tools` policy;
- `HostTools` in the worktree with the docs scope of the repo config;
- `max_turns`: `config.factory.max_step_turns`, or the agent's `max_turns` when that is lower;
- `cost_left_usd` from `pub(crate) fn cost_left(cap: Option<f64>, approvals: u32, spent: f64) -> Option<f64>`: `cap × (1 + approvals) − spent`, never below 0, and `None` without a cap;
- the run's id for the cost records.

### Ending it

- **`Drafted` or `MilestoneComplete`:** `commit` everything the step left. `changed_files(start)` then gives the paths, and `diffcheck::check` with `StepKind::Draft` decides:
  - nothing crossed: the outcome is `architect_outcome`'s;
  - a boundary crossed: `step_outcome::proposed` around that outcome, with the gate and detail of the check and the start commit. The commit stays on the branch.
- **`Drafted` with a doc that is not among the changed paths** (never written, unchanged, or ignored by git) is a `Blocker` park that names the doc, and the worktree is restored.
- **Any other end:** `restore(branch, start)`, and the outcome is `step_outcome`'s. What the step wrote is kept as a patch in its directory.
- **When `commit` fails**, the worktree is restored and the step parks on `Blocker` with git's reason.
- **When `restore` fails**, the step parks on `Blocker`, whatever the outcome was, and the detail gives both.
- The commit message is one line: `docs: draft phase <phase id>`, or `docs: close the milestone`.
- The outcome and the step's cost go into `result.json` last, and then into the report. The cost is reported for a park as well. A `result.json` that cannot be written is logged and does not change the outcome.
- Details built here go through the same masking as a park's.

### A milestone's name (`src/daemon/factory/mod.rs`)

`start` also refuses a milestone path that holds a control character or U+2028 or U+2029: it stands in the brief outside every quoted block. It keeps the path as git names it, without `./`, a doubled slash or one at the end. A submitted doc is kept the same way.

**Known limit.** A crash after the commit and before `result.json` runs the step again. The commit is then kept as a patch, and the first try's cost is not counted.

## Scope

**Scoping hints.** The closed file list:
- `src/daemon/factory/role_runner.rs`, `src/daemon/factory/role_runner_tests.rs` (both new);
- `src/daemon/factory/mod.rs` (the `pub mod` line and the check in `start`), `src/daemon/factory/mod_tests.rs`;
- after the bounce: `src/factory/roles.rs` (`tidy_path`), `src/factory/role_tools.rs` (`read_checkout_file`) and `src/factory/step_dir.rs` (`undone.json`);
- `src/factory/step_outcome.rs` (a `pub fn` that builds a `Blocker` park with a safe detail, if you need one);
- this phase doc.

If you need another file, write why in the Update Log before you edit it.

**File caps.** 800 production lines per file and 150 per function. Keep setup, run and ending in functions of their own.

Make your first edit by turn 10: create `role_runner.rs` with the struct, `cost_left` and an `impl StepRunner` that passes every kind to `UnavailableRunner`. Then work in this order, with `cargo build` after each step:
1. the setup and the whole path of a clean draft, with `a_draft_is_committed_and_reported`;
2. the endings, with their tests;
3. the refusals of the setup, the undo and `reconcile`, with their tests;
4. the check in `start`.

You have 1200 turns; use them efficiently. When a test fails for a reason you cannot name after three tries, write what you saw in the Update Log and go on to the next item.

**Facts, so you need not look them up.**
- `crate::process::off_runtime` has a short timeout meant for tmux: do not use it here.
- `StepTree` borrows its `StepDir` and `HostTools` takes owned values. Open both inside each `spawn_blocking` closure: opening them again is cheap and safe.
- `make_client(provider, key, model, base_url, max_tokens)`: `src/daemon/briefing.rs` shows the arguments taken from a `ModelEntry`. `resolve_api_key()` returns an empty string when there is no key, and a dummy for local providers. In tests give the model a literal `api_key`; for the one without a key use `{ env = "…" }` with a name nobody sets.
- `RoleCost` needs the `ModelEntry`, the `SpendLedger`, the `Config` and the run id. `state.facts` has the run id, repo, milestone and branch; a state without facts is a `Blocker` park.
- `run_worktree_path(workspace_root, repo, run)` with `config.factory.workspace_root_against(home)` is what `start` in `mod.rs` uses.
- On a normal run the state was folded before the step's intent, after a crash it was folded after it. So take the phase and the id from the `StepRef` and the note from the `note` argument, never from `state.phase` or `state.step_note`.
- `undo_to` stays set until a step finishes, so the undo can already be done when the step runs: a `restore` with nothing to change writes no patch and is no error.
- `docs.root` and `watch.protected` are `docs_root` and `protected` in `RepoConfig`.
- **Tests.** `mod.rs` has `test_support::repo`, a repo with a commit, a `factory.toml` and a milestone README; `create_run_worktree` makes its worktree. Set `user.name` and `user.email` in that repo's own config, since `commit` uses the person's identity. `role_loop_tests.rs` has `ScriptedClient` and `mcp_call`, private to that file: copy what you need. Build `RunState` by folding a ledger or from `RunState::default()` with `facts` set. A command call is scripted as `AiEvent::ToolCall`, an `edit_file` as `AiEvent::Tool` with `CallKind::File`.
- Tests load the agent and the client through the seams. No test reads the real `HOME`, contacts a provider, or changes the process environment. Give `base_env` a `PATH` and a `HOME` in a temp directory.
- `log_event` panics in a unit test on a `spawn_blocking` thread. Call nothing that logs an event there.
- `emit_cost` runs on the test's own thread. If it needs the home guard, take `test_home_guard` once: it is not re-entrant.
- Production code has no `unwrap`, `expect` or `panic!`. Take a mutex with `unwrap_or_log`.
- **The lint_fix hook** deletes test-only imports from production files after each write. Keep test imports in the test files.
- Never start, stop or restart the daemon. Nothing here needs it.

## Spec

1. **Break down** the work into the four steps above.
2. **Implement** it. The tests have fixed names, in `role_runner_tests.rs` unless said otherwise:
   - `a_draft_is_committed_and_reported`: the client writes the phase doc with `edit_file` and submits it. The outcome is `Drafted`; the branch has one new commit with only that file; `brief.md` holds the README's text and the person's note; `result.json` equals the report; the step's `home` is gone. The client was offered exactly the architect's tools and `submit_phase_doc`.
   - `a_draft_that_leaves_the_docs_is_proposed`: a command also writes `src/x.rs`. The outcome is `Proposed` on `ContractDoc` around the `Drafted`, `start` is the commit from before, and the branch holds the change. The same with a change to the protected `docs/dev/STANDARDS.md` and no file outside the docs.
   - `a_step_with_no_result_leaves_no_change`: a step that writes a file, commits it with git and then submits `blocked` parks on `Blocker` with the blocker. The branch and the worktree are at the start commit, and `dropped-1.patch` holds the file.
   - `a_submitted_doc_must_be_in_the_commit`: a submitted doc that was never written, and one that a `.gitignore` written by the step ignores, each park on `Blocker` naming the doc, with the worktree restored.
   - `a_rejected_change_is_undone_first`: the branch holds a commit after `undo_to`. The next draft starts from `undo_to`: its commit's parent is that commit, and the step's directory has a patch with the rejected change.
   - `a_step_that_cannot_start_parks_for_a_person`: an agent that does not load, one without a model, one whose model is not configured, a model with no key, a milestone with no README and a worktree with an untracked file. Each parks on `Blocker` with a detail naming the thing, and the client was never called.
   - `a_finished_step_is_not_run_again`: after a draft, `reconcile` returns the same report. For a step with a `start.json` and leftover files but no `result.json` it returns `None`, and `run` then drafts from the same start commit.
   - `the_cost_left_is_what_the_cap_allows`: no cap gives `None`; a cap of 10 with 4 spent gives 6; with one approval 16; over the cap 0.
   - `the_other_steps_still_wait_for_their_runner`: `Dispatch`, `Gates`, `Review` and `Escalate` park as `UnavailableRunner` does.
   - `a_milestone_name_holds_one_line` in `mod_tests.rs`: `start` refuses a name with a line break, and one with U+2028, and writes nothing.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: write your own `### Update — <date> (end-to-end verification)` entry in the Update Log. The completion entry the server adds does not replace it. Paste the output of three production mutations, pinning only the panic line and the `test result:` line of each:
   - the boundary check skipped, which fails `a_draft_that_leaves_the_docs_is_proposed`;
   - no `restore` after an end without a result, which fails `a_step_with_no_result_leaves_no_change`;
   - the undo skipped, which fails `a_rejected_change_is_undone_first`.

   Restore each and paste the test passing. Capture the output with a redirect and paste from the file. Then give the four gate tails.

## Acceptance criteria

- [x] `grep -rhoE 'fn (a_draft_is_committed_and_reported|a_draft_that_leaves_the_docs_is_proposed|a_step_with_no_result_leaves_no_change|a_submitted_doc_must_be_in_the_commit|a_rejected_change_is_undone_first|a_step_that_cannot_start_parks_for_a_person|a_finished_step_is_not_run_again|the_cost_left_is_what_the_cap_allows|the_other_steps_still_wait_for_their_runner|a_milestone_name_holds_one_line)\b' src/daemon/factory | sort -u | wc -l` prints 10.
- [x] `grep -c 'pub struct RoleRunner' src/daemon/factory/role_runner.rs` prints 1, and `grep -c 'spawn_blocking' src/daemon/factory/role_runner.rs` prints at least 1.
- [x] `grep -cE 'resolve_model\(|off_runtime|\.unwrap\(\)|\.expect\(|panic!\(' src/daemon/factory/role_runner.rs` prints 0.
- [x] `grep -c 'UnavailableRunner' src/daemon/factory/mod.rs` prints 1: the runner is not installed yet.
- [x] `git diff 06123ab0 -- tests/layering_allowlist.txt Cargo.toml src/factory/state.rs src/factory/driver.rs src/factory/step_git.rs src/factory/role_loop.rs src/daemon/state.rs` prints nothing.
- [x] `grep -c '^### Update .*(end-to-end verification)' docs/dev/milestones/M54-factory/phase-07e3b-architect-step.md` prints 1.
- [x] All four gates pass.
- [x] bug-07e3b-1: `grep -cE 'fn a_milestone_can_be_given_with_a_dot\b' src/daemon/factory/role_runner_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e3b-2: `grep -cE 'fn a_readme_outside_the_worktree_is_not_read\b' src/daemon/factory/role_runner_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e3b-3: `grep -cE 'fn a_persons_commit_after_the_undo_stays\b' src/daemon/factory/role_runner_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e3b-4: `grep -cE 'fn a_brief_holds_no_secret\b' src/daemon/factory/role_runner_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e3b-5: `grep -cE 'fn a_brief_says_where_the_run_is\b' src/daemon/factory/role_runner_tests.rs` prints 1 (0 at the bounce), and it passes. The Update Log pastes the six mutations of the bug doc, each failing a test.

## Out of scope

- The reviewer's step and installing the runner (07e3c).
- The architect's session across steps (07e4): each draft starts a new conversation.
- The executor, the gates in the runner, escalation and takeover (08a, 08b).
- The small calls that prove a key works (09).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-28 (architect takeover)

The executor's run ended after 100 read-only turns with no file changed. The
phase joins about a dozen modules, so the architect wrote it directly.

Beyond the spec: `step_outcome::blocked`, one place for the parks the driver
raises itself, and four more tests (a finished milestone, work that cannot be
committed, the cost cap reaching the loop, the turn limit). A home left by a
crash that cannot be removed is passed over for a new one.

### Update — 2026-12-28 (end-to-end verification)

**Mutations**, each run with `cargo test --lib daemon::factory::role_runner`.
All ten are caught.

The boundary check skipped:

```
thread 'daemon::factory::role_runner::tests::a_draft_that_leaves_the_docs_is_proposed' (2222221) panicked at src/daemon/factory/role_runner_tests.rs:355:13:
test result: FAILED. 12 passed; 1 failed; 0 ignored; 0 measured; 5400 filtered out; finished in 10.12s
```

No restore after a step that is not kept:

```
thread 'daemon::factory::role_runner::tests::a_step_with_no_result_leaves_no_change' (2225292) panicked at src/daemon/factory/role_runner_tests.rs:215:9:
thread 'daemon::factory::role_runner::tests::a_submitted_doc_must_be_in_the_commit' (2225293) panicked at src/daemon/factory/role_runner_tests.rs:215:9:
thread 'daemon::factory::role_runner::tests::work_that_cannot_be_committed_is_undone' (2225297) panicked at src/daemon/factory/role_runner_tests.rs:216:9:
test result: FAILED. 10 passed; 3 failed; 0 ignored; 0 measured; 5400 filtered out; finished in 6.96s
```

The undo of a rejected change skipped:

```
thread 'daemon::factory::role_runner::tests::a_rejected_change_is_undone_first' (2227541) panicked at src/daemon/factory/role_runner_tests.rs:459:5:
test result: FAILED. 12 passed; 1 failed; 0 ignored; 0 measured; 5400 filtered out; finished in 10.19s
```

The undo repeated although the step had started:

```
thread 'daemon::factory::role_runner::tests::a_finished_step_is_not_run_again' (2230598) panicked at src/daemon/factory/role_runner_tests.rs:532:5:
test result: FAILED. 12 passed; 1 failed; 0 ignored; 0 measured; 5400 filtered out; finished in 9.89s
```

The submitted doc not looked for in the commit:

```
thread 'daemon::factory::role_runner::tests::a_submitted_doc_must_be_in_the_commit' (2236689) panicked at src/daemon/factory/role_runner_tests.rs:291:18:
test result: FAILED. 12 passed; 1 failed; 0 ignored; 0 measured; 5400 filtered out; finished in 8.16s
```

The other five: a symbolic link taken for the doc, the agent's turns above the
configured limit, the run's cost not passed to the loop, `result.json` not
written, the step's home left behind.

**Gates:** `cargo fmt --all -- --check`, `cargo build` and
`cargo clippy --all-targets --all-features -- -D warnings` exit 0.
`cargo test` exits 0:

```
test result: ok. 5403 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 322.62s
```

### Update — 2026-12-28 (bounce verification)

The five bugs are fixed by the architect. The undo sentence of the spec was
wrong and is changed above, with three files added to the scope; the
`git diff` criterion still holds. Two tests go beyond the bug docs:
`an_undo_that_failed_is_tried_again` and, in `mod_tests.rs`,
`a_milestone_is_kept_as_git_names_it`.

**Mutations**, each run with `cargo test --lib daemon::factory::role_runner`
(20 tests). The six of bug-07e3b-5:

```
the README read from the person's checkout
thread 'daemon::factory::role_runner::tests::a_brief_says_where_the_run_is' (2401820) panicked at src/daemon/factory/role_runner_tests.rs:756:5:
test result: FAILED. 17 passed; 3 failed; 0 ignored; 0 measured; 5401 filtered out; finished in 17.01s

the phase number taken from the state
thread 'daemon::factory::role_runner::tests::a_brief_says_where_the_run_is' (2406644) panicked at src/daemon/factory/role_runner_tests.rs:757:5:
test result: FAILED. 19 passed; 1 failed; 0 ignored; 0 measured; 5401 filtered out; finished in 17.25s

no phase lines
thread 'daemon::factory::role_runner::tests::a_brief_says_where_the_run_is' (2411546) panicked at src/daemon/factory/role_runner_tests.rs:758:5:
test result: FAILED. 19 passed; 1 failed; 0 ignored; 0 measured; 5401 filtered out; finished in 17.40s

the agent's tool policy ignored
thread 'daemon::factory::role_runner::tests::a_step_keeps_to_its_agent_and_its_docs' (2416460) panicked at src/daemon/factory/role_runner_tests.rs:797:5:
test result: FAILED. 19 passed; 1 failed; 0 ignored; 0 measured; 5401 filtered out; finished in 17.41s

the protected paths not in the docs scope
thread 'daemon::factory::role_runner::tests::a_step_keeps_to_its_agent_and_its_docs' (2421358) panicked at src/daemon/factory/role_runner_tests.rs:795:5:
test result: FAILED. 19 passed; 1 failed; 0 ignored; 0 measured; 5401 filtered out; finished in 17.55s

another run id on the cost records
thread 'daemon::factory::role_runner::tests::a_step_keeps_to_its_agent_and_its_docs' (2426261) panicked at src/daemon/factory/role_runner_tests.rs:810:5:
test result: FAILED. 19 passed; 1 failed; 0 ignored; 0 measured; 5401 filtered out; finished in 17.46s
```

Six more, all caught: the undo done again by each step and one undo counting
for all (`a_persons_commit_after_the_undo_stays`), the undo kept before it is
done (`an_undo_that_failed_is_tried_again`), the README and the note unmasked
(`a_brief_holds_no_secret`), the README read through a link
(`a_readme_outside_the_worktree_is_not_read`).

**Gates:** `cargo fmt --all -- --check`, `cargo build` and
`cargo clippy --all-targets --all-features -- -D warnings` exit 0.
`cargo test` exits 0:

```
test result: ok. 5411 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 341.20s
```

### Review verdict — 2026-12-28

- **Verdict:** escalated
- **Bounces:** 1 (bug-07e3b-1 to bug-07e3b-5). The executor's run stalled with no edit and the architect took the phase over, the fixes included. This second review filed none.
- **Executor:** GLM-5.3-Flash; finished by Claude Code (direct)
- **Verified at review:** the four gates, each run once (lib `5411 passed; 0 failed; 10 ignored`), every criterion above and every bug's definition of done. No test wrote to the real `~/.daemoneye`.
- **Probes, in a scratch worktree:** each case of the first review again, on the new code. Through `drive`: two rejected changes, each followed by a person's commit, and both commits stay; a reject and an approval with cost-cap parks between them; a reject at the cap's own park. With the run's state extended by hand: a rejected change of a later phase. A crash at each point of the undo, and a torn `undone.json`, which parks and names the file. A README that is a pipe or over 8 MiB parks. Ten odd submitted paths are all refused as they should be.
- **Scope deviations:** none beyond those the Update Log names.
- **Notes, none blocking. 07e3c should take the first:**
  1. **No test holds the filter in `undo_rejected`.** With every outcome counted, not only the `Proposed` ones, all 232 tests of `factory::` stay green, and bug-07e3b-3 is back: the park of the step that did the undo makes the next step undo again, and the person's commit is lost. `a_persons_commit_after_the_undo_stays` misses it because its state never gets that park. The code is right; the test should add the parked outcome, or go through `drive`.
  2. A torn `undone.json` parks each draft until a person removes the file, and removing it does the undo once more. The write is atomic, so this takes a damaged disk. No test holds the park.
  3. A README over 8 MiB parks with `read_file`'s advice to use `run_terminal_command`, which says nothing to a person.
  4. A step that commits a file outside the docs and removes it again is not proposed. 07e3c takes this.
- **Calibration:** a test that builds a run's state by hand can leave out what the driver would have recorded. A rule over several steps wants one test through `drive`.
