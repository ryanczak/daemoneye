# Phase 07e2: step records and the step's git

**Milestone:** M54 — Factory foundations
**Status:** done
**Depends on:** 07e1
**Estimated diff:** ~800 lines, more than half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

07e3 runs the architect and the reviewer in the daemon. Every step it runs must be safe to run twice, must lose nobody's work, and must end in a ledger outcome. This phase builds those pieces in `src/factory`, with no model call and no daemon code.

## Behaviour

### The step's directory (`src/factory/step_dir.rs`, new)

Each step has `<run dir>/steps/<step id>/`, outside the repository, mode 0700.

- `StepDir::open(run_dir: &Path, step: &str) -> io::Result<StepDir>` creates it, or opens it again. A step id that is empty or holds a character outside `[a-z0-9-]` is an error.
- It holds `brief.md` (the text the role was given), `start.json` (the commit the step started from), `result.json` (a `StepRecord { outcome: OutcomeResult, cost_usd: f64 }`) and the `dropped-<n>.patch` files below. It has a write and a read for each of the first three.
- Each write goes to a temporary file in the same directory and is renamed into place. Reading a file that is not there gives `None`. Reading one that does not parse is an error naming the path.

### The step's git (`src/factory/step_git.rs`, new)

*Rewritten at the takeover, after bug-07e2-1 to bug-07e2-8.* A role can write the worktree, the repository's config, hooks, index, refs and the worktree's `.git` file. The driver therefore asks none of them what changed.

- `StepTree::open(repo, worktree, dir: &StepDir)` finds the worktree from the repository's side (`<common>/worktrees/*/gitdir`). A path that does not lead to a worktree of `repo` is an error.
- **The driver's own git directory** is `<step dir>/git`: its own index, config and copy of `info/exclude` (taken when the step begins), and the repository's object store. Files are compared only through it. No filter, hook, diff program or fetch runs, and no index flag or setting hides a file, nor does a submodule's `ignore` in `.gitmodules`. The person's own ignore file still counts: `core.excludesFile` in their global or the system config, includes followed. The same key in the repository's config does not count, since a role can write it, nor does a relative path. An empty setting means no file, not git's default one.
- The repository's git is used only to read and move the run branch, to refresh the worktree's index and to make the commit with the person's identity. It gets explicit directories and full ref names, and no part of the daemon's environment but `PATH`, `HOME` and a few names like them. `src/factory/git_cmd.rs` holds what runs git and reads its answers.

The operations:

- `begin(branch) -> Result<String, String>` returns the commit the step starts from.
  - The first time: `HEAD` must be on `branch`, and the files and the index must equal it (an untracked file counts, an ignored one does not). Otherwise it is an error that names the branch or up to three of the files, and nothing is changed: a person may have edited the worktree while the run was parked. When it is clean, the commit goes into `start.json`.
  - When `start.json` is already there, the step was cut off by a crash: `restore` to that commit.
- `restore(branch, start) -> Result<(), String>` puts the worktree back on `branch` at `start`, with no tracked change and no untracked file. Files that `start` ignores stay, since they are build caches, unless one stands where `start` has a file.
  - **Only the ignore files of `start` count** (with the person's own and `info/exclude` as the step began), not those the step wrote or changed. A cache that ignores itself (`venv/`, `.pytest_cache/`) and that `start` does not ignore goes into the patch and is removed: a source file hidden the same way would otherwise be built by the step that runs again. `src/factory/ignore_rules.rs` reads each `.gitignore` of `start` as if it stood at the top, with each line cut as git cuts it.
  - Nothing is lost. Each state that differs from `start` is first written as a `dropped-<n>.patch`, with `<n>` the first free number from 1: the files, with all that is in the way of one of `start`'s, then the branch's commit and `HEAD`'s when they hold something else. Each patch applies on its own with `git apply` in a checkout of `start`, and is checked to give exactly that state before anything is reset. A deleted file is absent again.
  - If a patch cannot be written, or a commit that `HEAD` or the branch names cannot be read, nothing is reset, and the error ends with "nothing was reset". A `HEAD` or branch that names no commit is no obstacle. A `HEAD` file that git cannot parse (empty, or garbage) is refused in the same way: a person has to put it right. A failure after the patches are written is an error that names the step's directory and the file.
  - The files are put back in up to two passes. A change of attributes can hide a difference until the `.gitattributes` of `start` is back, so the second pass writes a patch of what is then on disk before it changes it.
  - It also clears the locks and the half-done merge, rebase or bisect of a step that was cut off, and puts a changed `.git` file right, never through a link. The reftable format has one lock for all refs in the repository, the person's too: it is removed once it is 10 seconds old, and waited for until then. It does not put the repository's config back.
- `commit(branch, start, message) -> Result<String, String>` commits everything the step left (tracked and untracked, not ignored) and returns the branch's new `HEAD`. With nothing to commit it returns the current `HEAD`. It is an error, and nothing is committed, when `HEAD` is not on `branch`, `start` is not an ancestor of it, or a merge, pick or rebase is unfinished. The author is the person's own git identity; without one, the error is git's.
- `changed_files(start) -> Result<Vec<String>, String>` gives the tracked files that differ from `start`: in `HEAD`, in the index or in the tree. Untracked files are left out: a reviewer's build may leave some. A rename counts as both names, and each name is the one on disk.

**A git repository inside the worktree** (a clone, a worktree, a filled submodule, or anything named `.git` in a directory with tracked files): `begin`, `restore` and `commit` refuse, name it, and change nothing. A tree holds only its commit id, so its files cannot be kept with the run's. A submodule nobody filled is no obstacle, nor is a link to a repository: to git a link is one file. One under an ignored directory is left alone.

**Filters**: none runs. A repository that stores files through one (Git LFS) is refused at `begin` with a message that says so.

**Line endings**: only the `.gitattributes` files of the repository count. A checkout made under `core.autocrlf` or an attributes file outside the repository is refused at `begin`, and the message names the setting.

**Safeguards no test holds**, since nothing was found that gets past the rest without them: `core.fsmonitor=false`, `commit.gpgsign=false`, `GIT_NO_REPLACE_OBJECTS`, and the empty global config and attributes file of the driver's directory.

**Known limits.** A patch that crosses a link that leads to itself applies only with `git apply --cached`. Only each state is kept, not every commit in between; those stay in git's reflog. A line-ending or encoding rule in `.gitattributes` applies to a patch as it does to a commit. A file that does not fit its `working-tree-encoding` stops a `restore` before anything is reset, and the error names it. A worktree with a sparse checkout is refused as not clean. A pipe, or a directory the daemon may not read, is not seen. Where a directory's name holds a line break, the rules of its ignore file also count in a directory whose name differs only in having a tab or a vertical tab there. `commit` goes by the ignore files as they are, so what the step hides is not in the commit.

### From a step's end to an outcome (`src/factory/step_outcome.rs`, new)

`step_outcome(end: &StepEnd, commit: Option<String>) -> OutcomeResult`:

| `StepEnd` | Outcome |
|---|---|
| `Architect`, `Review` | `architect_outcome`, `review_outcome` |
| `InvalidResult`, `NoResult`, `Rejected` | park `Blocker`: trying again gives the same |
| `TurnBudget`, `CostCap` | park `Budget` |
| `Quota`, `DailyCap` | park `Quota`, which resumes by itself |
| `Infra` | park `Infra`, which resumes by itself |

Each park's detail is one sentence that says what happened. It is stripped of control characters except `\n` first, then masked with `crate::ai::filter::mask_sensitive`, then cut to 2,000 bytes on a character boundary. This includes the `blocker` of both roles.

### A cap reached inside a step (`src/factory/state.rs`)

A step that ends with `CostCap` parks `Budget`, and its cost puts the run over its cap. `next_action` then parks for the cap with a `resume` that is itself a park, so a person has to approve twice. When the action the cap's park would resume is a park with gate `Budget`, take that park's own `resume` instead. A park with any other gate stays as it is: the person must still see it.

### The registry logins (`src/factory/gates.rs`)

The review of 07e1 found that `no_registry_login` skips a registry whose name has a letter outside ASCII. Take every name an environment variable can hold (no `=` or NUL), and uppercase it with `to_uppercase`, as cargo does.

## Scope

**Scoping hints.** The closed file list:
- new: `src/factory/step_dir.rs`, `src/factory/step_git.rs`, `src/factory/step_outcome.rs`, each with its `_tests.rs`;
- `src/factory/mod.rs`: the three `pub mod` lines;
- `src/factory/state.rs`, `src/factory/state_tests.rs`;
- `src/factory/gates.rs`, `src/factory/gates_tests.rs`;
- `src/factory/role_tools_tests.rs`;
- this phase doc.

If you need another file, write why in the Update Log before you edit it.

**File caps.** 800 production lines per file and 150 per function. `state.rs` has 532 and `gates.rs` 409. No file here comes near a cap.

You have 1200 turns; use them efficiently. When a test fails for a reason you cannot name after three tries, write what you saw in the Update Log and go on to the next item.

**State at the second dispatch.** The first run stalled while it studied how cargo reads its config. The architect finished the small items; they are in the tree, committed and passing. Do not touch or probe them again, and do not run `cargo owner`:
- the registry names in `gates.rs`, with `every_registry_name_gets_no_login` and `a_role_command_gets_no_registry_login`;
- the cap's resume in `state.rs`, with `a_cap_reached_inside_a_step_parks_once`;
- the fourth mutation of the evidence (`&self.home` for `&self.root`), pasted below by the architect.

What is left is the three new files with their eight tests. **Create `src/factory/step_dir.rs` by turn 10**: the facts below are enough to write it. Then work in this order: `step_dir.rs`, `step_git.rs`, `step_outcome.rs`, the gates, the evidence with its first three mutations. Put probe files under `/tmp`, never in the repository.

**Facts, so you need not look them up.**
- `crate::process::bounded_output_with(&mut Command, Duration) -> io::Result<Output>` runs a command with a time limit. `workspace.rs` and `diffcheck.rs` show the pattern: `git -C <dir> …`, 120 seconds, stderr cut to 2,048 bytes.
- `git apply` needs a patch made with `--binary` to bring back a binary file. `git add -A` followed by `git diff --cached --binary <start>` covers commits, tracked changes and untracked files at once.
- `git diff` runs a person's external diff or textconv when they have set one: give `--no-ext-diff --no-textconv`. A person's `diff.noprefix` would also break the patch: give `-c diff.noprefix=false -c diff.mnemonicPrefix=false`.
- `git clean -ffd` removes untracked files, nested repositories included, and keeps ignored ones.
- A role may have moved `HEAD` to another branch or detached it. `git symbolic-ref HEAD refs/heads/<branch>` puts it back without touching the tree, and `git reset --hard <start>` then moves the branch and the tree together.
- `OutcomeResult` already derives `Serialize` and `Deserialize` (`ledger.rs`). `StepEnd` is in `role_loop.rs`.
- Step ids look like `p01-draft-1` (`next_step_id` in `state.rs`).
- `gates_tests.rs` has `repo_with_commits`, `git` and `loopback_registry`; `a_checkout_under_the_persons_home_gets_no_token` shows how to run the real cargo against the loopback registry, with a control that shows the secret going out. The helpers are private to that file; copy what a new test file needs.
- **Commits in tests:** `commit_step` uses the person's identity, which a test must not depend on. Set `user.name` and `user.email` in the test repository's own config with `git config`. Never change the process environment or a global git config.
- `src/factory` must not name `crate::daemon`.
- **The lint_fix hook** deletes test-only imports from production files after each write. Keep test imports in the test files.
- Never start, stop or restart the daemon. Nothing here needs it, and no test contacts anything but loopback.

## Spec

1. **Break down** the work that is left: the step's directory, its git, its outcome.
2. **Implement** it. The tests have fixed names:
   - `a_step_directory_keeps_its_records`: each record reads back as written after a second `open`; a missing one is `None`; a damaged `result.json` is an error naming its path; the directory's mode is 0700; `../x`, `` and `P01` are refused as ids.
   - `a_step_starts_only_on_a_clean_run_branch`: a clean tree gives `HEAD` and writes `start.json`; a changed file, an untracked file, another branch and a detached `HEAD` are each refused, with the file or branch in the error, the tree as it was and no `start.json`; an ignored file is no obstacle.
   - `a_rerun_step_starts_where_the_first_did`: after `begin_step`, a commit, a tracked change and an untracked file, a second `begin_step` returns the first commit and the tree equals it.
   - `a_restored_tree_keeps_what_it_dropped`: a commit, a change, a deletion, an untracked text file and an untracked binary file are gone after `restore_step`, an ignored file is still there, and `git apply` of the patch in a fresh checkout of `start` gives all five back byte for byte. A second restore with new changes writes `dropped-2.patch`; one with no change writes nothing. It also works when `HEAD` was detached.
   - `a_step_commit_runs_no_hook`: with `pre-commit`, `commit-msg` and `post-commit` hooks that each write a file, and `commit.gpgsign = true` in the repository's config, `commit_step` commits a changed and an untracked file, no hook ran, the author is the repository's own identity, and an ignored file is not in the commit. A second call returns the same commit.
   - `a_step_commit_refuses_a_moved_branch`: with `HEAD` on another branch, and with the branch reset to before `start`, it is an error and no branch moved.
   - `changed_files_ignores_untracked_ones`: a committed change, an uncommitted one and both names of a rename are listed; an untracked file is not.
   - `every_step_end_has_an_outcome`: each row of the table, with a secret in `Rejected`, in `Infra` and in both blockers that is masked in the detail, and a detail of 5,000 bytes of `é` cut to at most 2,000 bytes.
   - `a_cap_reached_inside_a_step_parks_once` in `state_tests.rs`: from a ledger whose last outcome is a `Budget` park that took the run over its cap, the action is a cap park whose `resume` is the step itself, and one approval makes that step the next action. With a `ContractDoc` park in its place, the resume is still that park.
   - `every_registry_name_gets_no_login` in `gates_tests.rs`: `no_registry_login` covers a name with a letter outside ASCII, a mixed-case one, one only in `.cargo/config`, and one reached through a symlink to the checkout; and through `gate_env` an extra with the same name wins.
   - `a_role_command_gets_no_registry_login` in `role_tools_tests.rs`: `run_terminal_command` with `env` in a checkout whose parent has a `.cargo/config.toml` naming a registry shows that registry's token variable set and empty. The step's `home` lies outside that parent.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: write your own `### Update — <date> (end-to-end verification)` entry in the Update Log. The completion entry the server adds does not replace it. Paste the output of four production mutations, pinning only the panic line and the `test result:` line of each:
   - `restore_step` without the untracked files in the patch, which fails `a_restored_tree_keeps_what_it_dropped`;
   - the hooks setting left out, which fails `a_step_commit_runs_no_hook`;
   - `begin_step` taking a dirty tree, which fails `a_step_starts_only_on_a_clean_run_branch`;
   - `run_command` in `role_tools.rs` passing `&self.home` for `&self.root` to `gate_env`, which fails `a_role_command_gets_no_registry_login`.

   Restore each and paste the test passing. Capture the output with a redirect and paste from the file. Then give the four gate tails.

## Acceptance criteria

- [x] `grep -rhoE 'fn (a_step_directory_keeps_its_records|a_step_starts_only_on_a_clean_run_branch|a_rerun_step_starts_where_the_first_did|a_restored_tree_keeps_what_it_dropped|a_step_commit_runs_no_hook|a_step_commit_refuses_a_moved_branch|changed_files_ignores_untracked_ones|every_step_end_has_an_outcome|a_cap_reached_inside_a_step_parks_once|every_registry_name_gets_no_login|a_role_command_gets_no_registry_login)\b' src/factory | sort -u | wc -l` prints 11.
- [x] `ls src/factory/step_dir.rs src/factory/step_git.rs src/factory/step_outcome.rs | wc -l` prints 3.
- [x] `grep -c 'hooksPath=/dev/null' src/factory/git_cmd.rs` prints at least 1 (the line moved there from `step_git.rs` in the fourth round).
- [x] `grep -nE '\.(expect|unwrap)\(|panic!\(' src/factory/step_dir.rs src/factory/step_git.rs src/factory/step_outcome.rs` prints nothing.
- [x] `git diff 7c6b43f8 -- tests Cargo.toml src/daemon src/factory/driver.rs src/factory/ledger.rs src/factory/role_tools.rs` prints nothing.
- [x] `grep -c '^### Update .*(end-to-end verification)' docs/dev/milestones/M54-factory/phase-07e2-step-records.md` prints 1.
- [x] All four gates pass.
- [x] bug-07e2-1: `grep -cE 'fn (a_restore_keeps_what_new_ignore_rules_hide)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e2-2: `grep -cE 'fn (a_restore_keeps_a_nested_repository)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes. The architect settles the rule in § The step's git before the dispatch.
- [x] bug-07e2-3: `grep -cE 'fn (a_restore_keeps_commits_head_is_not_on)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e2-4: `grep -cE 'fn (a_dropped_patch_applies_under_any_git_config)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e2-5: `grep -cE 'fn (changed_files_lists_both_names_of_a_rename|changed_files_gives_usable_paths|changed_files_lists_a_commit_the_tree_undid)\b' src/factory/step_git_tests.rs` prints 3 (0 at the bounce), and they pass.
- [x] bug-07e2-6: `grep -cE 'fn (a_step_runs_no_filter|a_step_never_fetches)\b' src/factory/step_git_tests.rs` prints 2 (0 at the bounce), and they pass. The architect settles the rule for filters in § The step's git before the dispatch.
- [x] bug-07e2-7: `grep -cE 'fn (a_restore_never_leaves_the_worktree|a_step_commit_is_not_misled_by_a_tag)\b' src/factory/step_git_tests.rs` prints 2 (0 at the bounce), and they pass.
- [x] bug-07e2-8: `grep -cE 'fn (a_hidden_untracked_file_stops_a_step|flagged_files_are_seen)\b' src/factory/step_git_tests.rs` prints 2 (0 at the bounce), and they pass.
- [x] bug-07e2-9: `grep -cE 'fn (architect|reviewer)_blocked' src/factory/step_outcome.rs` prints 0 (2 at the bounce), and `grep -c '^### Update .*(bounce verification)' docs/dev/milestones/M54-factory/phase-07e2-step-records.md` prints 1 (0 at the bounce). That entry pastes the mutations of the bug doc failing. The rest is in the bug doc.
- [x] bug-07e2-10: `grep -cE 'fn (a_restore_keeps_an_ignored_file_in_the_way)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e2-11: `grep -cE 'fn (a_restore_sees_past_the_steps_own_ignore_files)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes. The architect settles in § The step's git whether a self-ignored cache may stay.
- [x] bug-07e2-12: `grep -cE 'fn (a_restore_cut_off_in_the_patch_check_runs_again)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e2-13: `grep -cE 'fn (a_step_works_with_the_reftable_format)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes. Or, by a settled rule, `begin` refuses the format.
- [x] bug-07e2-14: `grep -cE 'fn (a_restore_replaces_a_linked_git_file)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e2-15: `grep -cE 'fn (a_line_ending_setting_does_not_stop_a_step_unexplained)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes. The architect settles the rule in § The step's git.
- [x] bug-07e2-16: `grep -c 'restore_step' src/factory/step_dir.rs` prints 0 (1 at the bounce), and `grep -c '^### Update .*(second bounce verification)' docs/dev/milestones/M54-factory/phase-07e2-step-records.md` prints 1 (0 at the bounce). That entry pastes the mutations of the bug doc failing. The rest is in the bug doc.
- [x] bug-07e2-17: `grep -cE 'fn (odd_ignore_lines_mean_the_same_at_the_top)\b' src/factory/ignore_rules_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e2-17: `grep -cE 'fn (a_restore_is_not_misled_by_an_odd_ignore_line)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e2-18: `grep -cE 'fn (a_restore_stops_when_git_cannot_read_a_commit)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e2-19: `grep -cE 'fn (a_repository_made_in_a_tracked_directory_is_refused)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes. The architect settles in § The step's git whether it is refused or a known limit.
- [x] bug-07e2-20: `grep -cE 'fn (a_restore_undoes_a_change_of_attributes_at_once|a_failed_reset_names_the_steps_directory)\b' src/factory/step_git_tests.rs` prints 2 (0 at the bounce), and they pass.
- [x] bug-07e2-21: `grep -cE 'fn (a_restore_clears_the_locks_of_the_reftable_format)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes. Or the known limits name the case.
- [x] bug-07e2-22: `grep -cE 'fn (an_included_config_names_the_persons_ignore_file)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes. Or the known limits name the cases.
- [x] bug-07e2-23: `grep -c '^### Update .*(third bounce verification)' docs/dev/milestones/M54-factory/phase-07e2-step-records.md` prints 1 (0 at the bounce). That entry pastes the four mutations of the bug doc failing.
- [x] bug-07e2-24: `grep -cE 'fn (a_link_to_a_repository_is_no_repository)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e2-25: `grep -cE 'fn (no_ignore_file_of_the_person_means_none)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes.
- [x] bug-07e2-26: `grep -cE 'fn (a_restore_stops_when_git_cannot_read_head)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes. The Update Log pastes the mutation of the bug doc failing it.
- [x] bug-07e2-27: `grep -cE 'fn (a_submodule_setting_hides_no_change)\b' src/factory/step_git_tests.rs` prints 1 (0 at the bounce), and it passes. The check of a patch has a test, or stands under "Safeguards no test holds".

## Out of scope

- Running a role step, the briefs' contents, and anything in `src/daemon` (07e3).
- What approving a `ContractDoc` or `Dependency` park does to the commit behind it (07e3).
- The architect's session (07e4).

## Update Log

<!-- entries appended below this line -->
### Update — 2026-12-27 22:40 (started)

Work begun on phase 07e2: the registry-name fix in `gates.rs`, the cap-park
resume fix in `state.rs`, then the three new modules `step_dir.rs`,
`step_git.rs` and `step_outcome.rs`, each with its tests.

### Update — 2026-12-27 (architect, before the second dispatch)

The small items are finished and committed. Their mutations, each restored afterwards:

```
home for root
thread 'factory::role_tools::tests::a_role_command_gets_no_registry_login' (1183589) panicked at src/factory/role_tools_tests.rs:921:5:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5319 filtered out; finished in 0.06s

ascii names only
thread 'factory::gates::tests::every_registry_name_gets_no_login' (1183900) panicked at src/factory/gates_tests.rs:613:9:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5319 filtered out; finished in 0.00s

cap resume not unwrapped
thread 'factory::state::tests::a_cap_reached_inside_a_step_parks_once' (1184218) panicked at src/factory/state_tests.rs:102:18:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5319 filtered out; finished in 0.00s
```

### Update — 2026-12-28 (end-to-end verification)

The three new modules are in place: `step_dir.rs` (the step's directory with
`brief.md`, `start.json`, `result.json`, atomic writes, mode 0700),
`step_git.rs` (`begin_step`, `restore_step`, `commit_step`, `changed_files`,
every git call carrying `-c core.hooksPath=/dev/null -c core.fsmonitor=false
-c commit.gpgsign=false` and `GIT_TERMINAL_PROMPT=0`, bounded at 120 s) and
`step_outcome.rs` (the `StepEnd` → `OutcomeResult` table, details masked,
control-stripped and cut to 2,000 bytes).

Four production mutations, each pasted from a redirected run, each restored
afterwards:

```
mutation 1 — restore_step leaves the untracked files out of the patch
            (`git add -A` → `git add -u` in drop_patch)
thread 'factory::step_git::tests::a_restored_tree_keeps_what_it_dropped' (1218281) panicked at src/factory/step_git_tests.rs:302:5:
dropped-2.patch is there
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5332 filtered out; finished in 0.19s

restored:
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5332 filtered out; finished in 0.30s

mutation 2 — the hooks setting left out of every git call
thread 'factory::step_git::tests::a_step_commit_runs_no_hook' (1219046) panicked at src/factory/step_git_tests.rs:332:83:
commit: "git commit failed: "
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5332 filtered out; finished in 0.12s

restored:
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5332 filtered out; finished in 0.20s

mutation 3 — begin_step takes a dirty tree (`if false && !dirty.is_empty()`)
thread 'factory::step_git::tests::a_step_starts_only_on_a_clean_run_branch' (1219793) panicked at src/factory/step_git_tests.rs:117:60:
changed file refused: "5da43266b9a1e4e01d1dd8f0d55a3a48628b0e0d"
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5332 filtered out; finished in 0.11s

restored:
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5332 filtered out; finished in 0.33s

mutation 4 — run_command passes &self.home for &self.root to gate_env
thread 'factory::role_tools::tests::a_role_command_gets_no_registry_login' (1220611) panicked at src/factory/role_tools_tests.rs:921:5:
the command's registry token is set empty: exit 1
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5332 filtered out; finished in 0.06s

restored:
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5332 filtered out; finished in 0.06s
```

The four gate tails (each run clean, captured by redirect):

```
cargo fmt --all -- --check   → rc=0 (no output)
cargo build                  → Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.23s
cargo clippy --all-targets --all-features -- -D warnings
                             → Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s
cargo test                   → rc=0; 17 suites, all
                               `test result: ok.`, the lib suite
                               `ok. 5323 passed; 0 failed; 10 ignored`
```

Acceptance greps: the 11 fixed test names appear once each (`wc -l` = 11); the
three new module files list 3; `grep -c 'hooksPath=/dev/null'
src/factory/step_git.rs` prints 2; the panic-grep over the three new modules
prints nothing; `git diff 7c6b43f8 -- tests Cargo.toml src/daemon
src/factory/driver.rs src/factory/ledger.rs src/factory/role_tools.rs` is
empty.

### Update — 2026-12-28 08:25 (complete, server-authored)

**Summary:** **Summary + Notes for review**

Built the three new modules of phase 07e2: `src/factory/step_dir.rs` (the step's directory with atomic `brief.md`/`start.json`/`result.json` writes, `None` on a missing file, errors naming the path on a damaged one, mode 0700, `[a-z0-9-]` id validation, and `dropped-<n>.patch` numbering), `src/factory/step_git.rs` (`begin_step` refusing a dirty tree or a moved/detached HEAD, `restore_step` writing the whole difference as a binary patch before resetting, `commit_step` refusing a non-ancestor start and running no hook, `changed_files` ignoring untracked files — every git call bounded at 120 s with the hooks/fsmonitor/gpgsign `-c` settings and `GIT_TERMINAL_PROMPT=0`), and `src/factory/step_outcome.rs` (the full `StepEnd` → `OutcomeResult` table, every park detail masked, control-stripped and cut to 2,000 bytes on a character boundary). The small items the architect had already committed (registry names, cap resume) were left untouched. All four gates pass (`cargo test`: 5,323 lib tests plus all integration suites, zero failures), all acceptance greps verified, the four evidence mutations were run, captured by redirect, and restored, and the end-to-end verification entry is in the phase doc's Update Log. One commit, working tree clean.

**Notes for review:** three adaptations worth knowing. (1) The no-hook test needed `core.hooksPath=.githooks` set in the test repo's own config — the spec's hooks only run if git is pointed at them; with that, the mutation of the hooks setting genuinely fails the test. (2) The spec's "git apply brings it back" for the deleted file reads as the *dropped state* coming back in a checkout of `start` — a deletion is reproduced as a deletion, so the test asserts the deleted file is absent in the checkout; if the intent was that the file itself returns, that's a spec ambiguity to resolve in review. (3) `step_outcome` maps blocked architect/review results through the masking path explicitly (the upstream `architect_outcome`/`review_outcome` do not mask), so `Masked…` detail applies uniformly; `DailyCap` maps to the `Quota` gate as the table's "resumes by itself" row implies — the spec's table omits that row, and I took the self-resuming gate as the intent.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


TEST
est http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_sends_the_static_headers ... ok
test http_a_bad_or_reserved_header_is_refused_by_name ... ok
test http_an_authorization_header_is_refused_by_name ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
test http_a_call_past_its_timeout_is_timed_out ... ok
test supervisor_connects_every_enabled_server ... ok
test supervisor_catalog_lists_a_connected_servers_tools ... ok
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 6 tests
test prompt_eval_live ... ignored
test route_constraints_judge_the_first_call ... ok
test the_first_call_decides ... ok
test the_report_compares_with_a_baseline ... ok
test load_tools_passes_only_for_an_accepted_group ... ok
test every_case_names_a_real_tool_or_group ... ok

test result: ok. 5 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 2 tests
test a_resize_reaches_the_vm ... ignored
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.87s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-3c7b1007bc0c11ba)
kill: (1300681): No such process
kill: (-1301353): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-96637e594ee9d315)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-3f33b4506b7845b3)
     Running tests/config_cli.rs (target/debug/deps/config_cli-ea372f20b9643f55)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-301651d38a447d98)
     Running tests/hygiene.rs (target/debug/deps/hygiene-ad3ee0504063145c)
     Running tests/integration.rs (target/debug/deps/integration-99b3ee85a71f1520)
     Running tests/isolation.rs (target/debug/deps/isolation-e93bb47c15da6cfb)
     Running tests/layering.rs (target/debug/deps/layering-fb7d8700321308b0)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-5642605bfd90a871)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-669249bc0b95c15e)
     Running tests/prompt_eval.rs (target/debug/deps/prompt_eval-2c37c0e540853b66)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-b748ce201a49960b)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-922b5ab611791dd9)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-1b5c93861339116c)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-018cf2534ef21825)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M54-factory/phase-07e2-step-records.md` — +67 -0
- `src/factory/mod.rs` — +3 -0
- `src/factory/step_dir.rs` — +143 -0
- `src/factory/step_dir_tests.rs` — +119 -0
- `src/factory/step_git.rs` — +237 -0
- `src/factory/step_git_tests.rs` — +418 -0
- `src/factory/step_outcome.rs` — +73 -0
- `src/factory/step_outcome_tests.rs` — +183 -0

**Commit:** 0d40639e43b19790235fd89361ff6a23aae34b17

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Update — 2026-12-28 (bounce verification)

Taken over by the architect and fixed in `6bd77c2e`. The step's git was written again around a git directory of the driver's own (§ The step's git). The lock test of `src/instance.rs` failed once in the full suite: a child that another test forks holds the lock's descriptor until it execs. The test now waits for it (separate commit).

The new test file against the bounced `step_git.rs` (`2972af1e`), without the three checks that name new internals:

```
test factory::step_git::tests::a_hidden_untracked_file_stops_a_step ... FAILED
test factory::step_git::tests::a_file_stored_through_a_filter_is_named_as_one ... FAILED
test factory::step_git::tests::a_step_never_fetches ... FAILED
test factory::step_git::tests::a_restore_keeps_a_nested_repository ... FAILED
test factory::step_git::tests::a_restore_keeps_commits_head_is_not_on ... FAILED
test factory::step_git::tests::a_restore_keeps_what_new_ignore_rules_hide ... FAILED
test factory::step_git::tests::a_restore_never_leaves_the_worktree ... FAILED
test factory::step_git::tests::a_step_commit_is_not_misled_by_a_tag ... FAILED
test factory::step_git::tests::changed_files_gives_usable_paths ... FAILED
test factory::step_git::tests::a_dropped_patch_applies_under_any_git_config ... FAILED
test factory::step_git::tests::a_restored_tree_keeps_what_it_dropped ... FAILED
test factory::step_git::tests::a_step_cut_off_inside_git_starts_again ... FAILED
test factory::step_git::tests::changed_files_lists_a_commit_the_tree_undid ... FAILED
test factory::step_git::tests::changed_files_lists_both_names_of_a_rename ... FAILED
test factory::step_git::tests::flagged_files_are_seen ... FAILED
test factory::step_git::tests::a_step_runs_no_filter ... FAILED
test result: FAILED. 7 passed; 16 failed; 0 ignored; 0 measured; 5327 filtered out; finished in 0.39s
```

Mutations of the new code, each restored afterwards. Line numbers are those of the file when it ran:

```
hooks setting left out
thread 'factory::step_git::tests::a_step_commit_runs_no_hook' (1381386) panicked at src/factory/step_git_tests.rs:450:5:
test result: FAILED. 32 passed; 1 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 4.26s

begin takes a dirty tree
thread 'factory::step_git::tests::a_file_stored_through_a_filter_is_named_as_one' (1387691) panicked at src/factory/step_git_tests.rs:765:51:
thread 'factory::step_git::tests::a_hidden_untracked_file_stops_a_step' (1387692) panicked at src/factory/step_git_tests.rs:907:51:
thread 'factory::step_git::tests::a_step_runs_no_filter' (1388522) panicked at src/factory/step_git_tests.rs:711:45:
thread 'factory::step_git::tests::a_step_starts_only_on_a_clean_run_branch' (1388526) panicked at src/factory/step_git_tests.rs:218:60:
thread 'factory::step_git::tests::flagged_files_are_seen' (1389428) panicked at src/factory/step_git_tests.rs:921:55:
test result: FAILED. 28 passed; 5 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 4.34s

untracked files out of the restore
thread 'factory::step_git::tests::a_restore_keeps_what_new_ignore_rules_hide' (1392704) panicked at src/factory/step_git_tests.rs:561:13:
thread 'factory::step_git::tests::a_restore_never_leaves_the_worktree' (1392706) panicked at src/factory/step_git_tests.rs:866:9:
thread 'factory::step_git::tests::a_restore_keeps_a_nested_repository' (1392697) panicked at src/factory/step_git_tests.rs:593:9:
thread 'factory::step_git::tests::a_dropped_patch_applies_under_any_git_config' (1392691) panicked at src/factory/step_git_tests.rs:670:9:
thread 'factory::step_git::tests::a_restored_tree_keeps_what_it_dropped' (1392709) panicked at src/factory/step_git_tests.rs:382:51:
thread 'factory::step_git::tests::a_restore_keeps_commits_head_is_not_on' (1392699) panicked at src/factory/step_git_tests.rs:637:9:
thread 'factory::step_git::tests::a_submodule_nobody_filled_is_no_obstacle' (1393847) panicked at src/factory/step_git_tests.rs:618:5:
test result: FAILED. 26 passed; 7 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 3.30s

branch state not saved
thread 'factory::step_git::tests::a_restore_keeps_commits_head_is_not_on' (1396998) panicked at src/factory/step_git_tests.rs:637:9:
test result: FAILED. 32 passed; 1 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 4.18s

no second round
thread 'factory::step_git::tests::a_restore_keeps_what_new_ignore_rules_hide' (1403096) panicked at src/factory/step_git_tests.rs:554:55:
test result: FAILED. 32 passed; 1 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 4.25s

nested repositories accepted
thread 'factory::step_git::tests::a_restore_keeps_a_nested_repository' (1409214) panicked at src/factory/step_git_tests.rs:587:9:
test result: FAILED. 32 passed; 1 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 4.27s

patch not checked, and written with no context
thread 'factory::step_git::tests::a_dropped_patch_applies_under_any_git_config' (1415354) panicked at src/factory/step_git_tests.rs:666:55:
test result: FAILED. 32 passed; 1 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 3.02s

failed patch write ignored
thread 'factory::step_git::tests::a_step_never_fetches' (1420635) panicked at src/factory/step_git_tests.rs:789:5:
thread 'factory::step_git::tests::a_patch_that_cannot_be_written_resets_nothing' (1420608) panicked at src/factory/step_git_tests.rs:690:19:
test result: FAILED. 31 passed; 2 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 4.29s

HEAD not repaired
thread 'factory::step_git::tests::a_restore_keeps_commits_head_is_not_on' (1426999) panicked at src/factory/step_git_tests.rs:121:5:
thread 'factory::step_git::tests::a_restored_tree_keeps_what_it_dropped' (1427004) panicked at src/factory/step_git_tests.rs:121:5:
test result: FAILED. 31 passed; 2 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 4.14s

ref written through a symbolic branch
thread 'factory::step_git::tests::a_restore_never_leaves_the_worktree' (1433101) panicked at src/factory/step_git_tests.rs:860:9:
test result: FAILED. 32 passed; 1 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 4.26s

person's config read by the driver's directory
thread 'factory::step_git::tests::a_step_cut_off_inside_git_starts_again' (1445594) panicked at src/factory/step_git_tests.rs:1014:51:
thread 'factory::step_git::tests::a_restore_keeps_what_new_ignore_rules_hide' (1445582) panicked at src/factory/step_git_tests.rs:561:13:
thread 'factory::step_git::tests::changed_files_lists_both_names_of_a_rename' (1447087) panicked at src/factory/step_git_tests.rs:955:9:
thread 'factory::step_git::tests::a_step_runs_no_filter' (1446481) panicked at src/factory/step_git_tests.rs:722:9:
thread 'factory::step_git::tests::a_dropped_patch_applies_under_any_git_config' (1445573) panicked at src/factory/step_git_tests.rs:672:9:
test result: FAILED. 28 passed; 5 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 3.82s

index left out of changed_files
thread 'factory::step_git::tests::changed_files_lists_both_names_of_a_rename' (1465426) panicked at src/factory/step_git_tests.rs:955:9:
test result: FAILED. 32 passed; 1 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 4.23s

ancestor check gone
thread 'factory::step_git::tests::a_step_commit_is_not_misled_by_a_tag' (1470063) panicked at src/factory/step_git_tests.rs:898:5:
thread 'factory::step_git::tests::a_step_commit_refuses_a_moved_branch' (1470064) panicked at src/factory/step_git_tests.rs:492:5:
test result: FAILED. 31 passed; 2 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 4.26s

locks left
thread 'factory::step_git::tests::a_step_cut_off_inside_git_starts_again' (1476422) panicked at src/factory/step_git_tests.rs:1014:51:
test result: FAILED. 32 passed; 1 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 4.29s

environment passed on
thread 'factory::step_git::tests::the_steps_git_gets_no_secret_from_the_daemon' (1491327) panicked at src/factory/step_git_tests.rs:1038:5:
test result: FAILED. 32 passed; 1 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 4.27s

unfinished merge accepted
thread 'factory::step_git::tests::a_step_cut_off_inside_git_starts_again' (1495504) panicked at src/factory/step_git_tests.rs:1007:59:
test result: FAILED. 32 passed; 1 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 4.28s

lazy fetch allowed (own and shared)
thread 'factory::step_git::tests::a_step_never_fetches' (1508904) panicked at src/factory/step_git_tests.rs:795:5:
test result: FAILED. 32 passed; 1 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 4.24s

renames detected
thread 'factory::step_git::tests::changed_files_lists_a_commit_the_tree_undid' (1516801) panicked at src/factory/step_git_tests.rs:993:9:
test result: FAILED. 32 passed; 1 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 4.28s

commit state left out of changed_files
thread 'factory::step_git::tests::changed_files_lists_a_commit_the_tree_undid' (1523244) panicked at src/factory/step_git_tests.rs:993:9:
test result: FAILED. 32 passed; 1 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 4.28s

control characters left in
thread 'factory::step_outcome::tests::a_control_character_does_not_hide_a_secret' (1530454) panicked at src/factory/step_outcome_tests.rs:178:5:
test result: FAILED. 32 passed; 1 failed; 0 ignored; 0 measured; 5320 filtered out; finished in 4.27s
```

The four gates, each run on its own:

```
cargo fmt --all -- --check                                  exit 0
cargo build                                                 exit 0
cargo clippy --all-targets --all-features -- -D warnings    exit 0
cargo test                                                  exit 0
test result: ok. 5343 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 279.00s
```

### Update — 2026-12-28 (second bounce verification)

Taken over by the architect and fixed in `09d747b1`. `restore` now takes one picture of everything it would remove or replace, by the ignore rules of `start`, so the repeated rounds are gone.

The new tests against `6bd77c2e`:

```
test factory::step_git::tests::a_line_ending_setting_does_not_stop_a_step_unexplained ... FAILED
test factory::step_git::tests::a_restore_cut_off_in_the_patch_check_runs_again ... FAILED
test factory::step_git::tests::a_restore_ends_a_bisect ... FAILED
test factory::step_git::tests::a_staged_change_stops_a_step ... FAILED
test factory::step_git::tests::a_restore_goes_by_the_ignore_rules_of_start ... FAILED
test factory::step_git::tests::a_restore_keeps_an_ignored_file_in_the_way ... FAILED
test factory::step_git::tests::a_restore_sees_past_the_steps_own_ignore_files ... FAILED
test factory::step_git::tests::a_restore_replaces_a_linked_git_file ... FAILED
test factory::step_git::tests::a_step_works_with_the_reftable_format ... FAILED
test result: FAILED. 28 passed; 9 failed; 0 ignored; 0 measured; 5328 filtered out; finished in 4.18s
```

Mutations, each restored afterwards. The last two passed at first; the tests were made stricter and they were run again:

```
.git file not written again
thread 'factory::step_git::tests::a_restore_replaces_a_linked_git_file' (1817766) panicked at src/factory/step_git_tests.rs:1229:9:
thread 'factory::step_git::tests::a_restore_never_leaves_the_worktree' (1816799) panicked at src/factory/step_git_tests.rs:878:13:
test result: FAILED. 36 passed; 2 failed; 0 ignored; 0 measured; 5329 filtered out; finished in 5.41s

HEAD's commit not saved
thread 'factory::step_git::tests::a_restore_keeps_a_commit_only_head_has' (1827298) panicked at src/factory/step_git_tests.rs:1269:5:
test result: FAILED. 37 passed; 1 failed; 0 ignored; 0 measured; 5329 filtered out; finished in 5.30s

person's ignore file not passed on
thread 'factory::step_git::tests::the_persons_own_ignore_file_counts' (1844807) panicked at src/factory/step_git_tests.rs:1298:24:
test result: FAILED. 37 passed; 1 failed; 0 ignored; 0 measured; 5329 filtered out; finished in 5.42s

object format not written
thread 'factory::step_git::tests::a_step_works_in_a_sha256_repository' (1852021) panicked at src/factory/step_git_tests.rs:1186:53:
test result: FAILED. 37 passed; 1 failed; 0 ignored; 0 measured; 5329 filtered out; finished in 5.39s

files in the way not looked for
thread 'factory::step_git::tests::a_restore_keeps_an_ignored_file_in_the_way' (1859115) panicked at src/factory/step_git_tests.rs:1101:9:
test result: FAILED. 37 passed; 1 failed; 0 ignored; 0 measured; 5329 filtered out; finished in 5.42s

the step's own ignore files used
thread 'factory::step_git::tests::a_restore_keeps_what_new_ignore_rules_hide' (1880070) panicked at src/factory/step_git_tests.rs:559:55:
thread 'factory::step_git::tests::a_restore_goes_by_the_ignore_rules_of_start' (1880057) panicked at src/factory/step_git_tests.rs:1163:5:
thread 'factory::step_git::tests::a_restore_keeps_an_ignored_file_in_the_way' (1880066) panicked at src/factory/step_git_tests.rs:1101:9:
thread 'factory::step_git::tests::a_restore_sees_past_the_steps_own_ignore_files' (1881072) panicked at src/factory/step_git_tests.rs:1138:55:
test result: FAILED. 34 passed; 4 failed; 0 ignored; 0 measured; 5329 filtered out; finished in 4.89s

ignore rules of start left out
thread 'factory::step_git::tests::a_restore_goes_by_the_ignore_rules_of_start' (1888993) panicked at src/factory/step_git_tests.rs:1163:5:
thread 'factory::step_git::tests::a_restore_keeps_an_ignored_file_in_the_way' (1888996) panicked at src/factory/step_git_tests.rs:1103:9:
thread 'factory::step_git::tests::a_restored_tree_keeps_what_it_dropped' (1890203) panicked at src/factory/step_git_tests.rs:342:5:
test result: FAILED. 35 passed; 3 failed; 0 ignored; 0 measured; 5329 filtered out; finished in 5.19s

index locks left
thread 'factory::step_git::tests::a_restore_cut_off_in_the_patch_check_runs_again' (1909383) panicked at src/factory/step_git_tests.rs:1175:51:
test result: FAILED. 37 passed; 1 failed; 0 ignored; 0 measured; 5329 filtered out; finished in 5.47s

a plain file above the path is an error
thread 'factory::step_git::tests::a_step_works_with_the_reftable_format' (1923907) panicked at src/factory/step_git_tests.rs:1193:51:
test result: FAILED. 37 passed; 1 failed; 0 ignored; 0 measured; 5329 filtered out; finished in 5.40s

.git written through a link
thread 'factory::step_git::tests::a_restore_replaces_a_linked_git_file' (1931662) panicked at src/factory/step_git_tests.rs:1227:9:
test result: FAILED. 37 passed; 1 failed; 0 ignored; 0 measured; 5329 filtered out; finished in 5.42s

line endings not explained
thread 'factory::step_git::tests::a_line_ending_setting_does_not_stop_a_step_unexplained' (1941292) panicked at src/factory/step_git_tests.rs:1249:5:
test result: FAILED. 37 passed; 1 failed; 0 ignored; 0 measured; 5329 filtered out; finished in 5.43s

staged change not seen at begin
thread 'factory::step_git::tests::a_staged_change_stops_a_step' (1953669) panicked at src/factory/step_git_tests.rs:1309:51:
test result: FAILED. 37 passed; 1 failed; 0 ignored; 0 measured; 5329 filtered out; finished in 5.32s

bisect left
thread 'factory::step_git::tests::a_restore_ends_a_bisect' (1962574) panicked at src/factory/step_git_tests.rs:1323:9:
test result: FAILED. 37 passed; 1 failed; 0 ignored; 0 measured; 5329 filtered out; finished in 5.43s

nested repository found and kept quiet
thread 'factory::step_git::tests::a_restore_keeps_a_nested_repository' (1973327) panicked at src/factory/step_git_tests.rs:591:65:
test result: FAILED. 37 passed; 1 failed; 0 ignored; 0 measured; 5329 filtered out; finished in 5.41s

a rule without a slash tied to its directory
thread 'factory::ignore_rules::tests::the_rules_mean_the_same_at_the_top' (1983797) panicked at src/factory/ignore_rules_tests.rs:90:5:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5366 filtered out; finished in 0.01s

only a directory in the way seen
thread 'factory::step_git::tests::a_restore_keeps_an_ignored_file_in_the_way' (1995683) panicked at src/factory/step_git_tests.rs:1104:9:
test result: FAILED. 37 passed; 1 failed; 0 ignored; 0 measured; 5329 filtered out; finished in 5.41s

own exclude file left out
thread 'factory::step_git::tests::a_restore_goes_by_the_ignore_rules_of_start' (2006610) panicked at src/factory/step_git_tests.rs:1170:5:
test result: FAILED. 37 passed; 1 failed; 0 ignored; 0 measured; 5329 filtered out; finished in 5.39s
```

A random test that is not in the tree made 480 worktrees out of files, links, directories, ignore files, deletions, commits and detached heads, then restored each. No file was lost, each tree equalled `start`, and nothing was refused. With the search for files in the way taken out, it failed at once.

The four gates, each run on its own:

```
cargo fmt --all -- --check                                  exit 0
cargo build                                                 exit 0
cargo clippy --all-targets --all-features -- -D warnings    exit 0
cargo test                                                  exit 0
test result: ok. 5357 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 292.98s
```

### Update — 2026-12-28 (third bounce verification)

The architect fixed bug-07e2-17 to bug-07e2-23 in `d6be6962`. The PE allowed one assist more than the budget of three. `step_git.rs` was at its cap, so the git command helpers moved to `src/factory/git_cmd.rs` (165 lines); `step_git.rs` has 762.

What the fixes settle, beyond the bug docs:
- **Bug 17.** Each line loses one `\r`, all from a NUL byte on, and the spaces at its end that no backslash keeps, as in git's own reader. What is then empty, or only `!` or a slash, gives no rule. A line break in a directory's name is written as a class of three control characters.
- **Bug 19.** Anything named `.git` beside tracked files is refused, a repository or not: git skips it in silence either way.
- **Bug 21.** The shared lock of the reftable format can be the person's own git at work. It is removed only when it is 10 seconds old.
- **Found by a new test:** a branch file left empty by a power loss made each `restore` fail. It is removed now, and the branch written again.

**Mutations**, each run alone against the tests of its file. The four of bug-07e2-23:

```
in_the_way stops at the first directory above the file
a_restore_keeps_an_ignored_file_in_the_way
test result: FAILED. 49 passed; 1 failed; 0 ignored; 0 measured; 5331 filtered out; finished in 6.49s

the order by depth in ignore_rules turned round
a_deeper_ignore_file_wins_in_a_restore
test result: FAILED. 49 passed; 1 failed; 0 ignored; 0 measured; 5331 filtered out; finished in 6.47s

refuse_nested left out of all_files (both calls)
a_repository_made_in_a_tracked_directory_is_refused
a_submodule_the_step_filled_stops_a_restore
test result: FAILED. 48 passed; 2 failed; 0 ignored; 0 measured; 5331 filtered out; finished in 6.08s

the check for files that could not be put back left out
a_file_that_cannot_be_put_back_is_an_error
test result: FAILED. 49 passed; 1 failed; 0 ignored; 0 measured; 5331 filtered out; finished in 6.49s
```

The others, each caught by the test named:

| Mutation | Fails |
|---|---|
| spaces at the end kept; one `\r` lost; an empty rule kept; the text after a NUL kept | `odd_ignore_lines_mean_the_same_at_the_top` |
| `ignore_rules.rs` of `09d747b1` | that test, `a_line_break_in_a_directory_name_is_no_new_rule`, `a_restore_is_not_misled_by_an_odd_ignore_line` |
| a commit that cannot be read counts as none | `a_restore_stops_when_git_cannot_read_a_commit` |
| no look for a `.git` above a file; no look beside `start`'s files | `a_repository_made_in_a_tracked_directory_is_refused` |
| one pass; the second pass writes no patch | `a_restore_undoes_a_change_of_attributes_at_once` |
| the step's directory not named | `a_failed_reset_names_the_steps_directory`, `a_file_that_cannot_be_put_back_is_an_error` |
| the shared lock kept; the worktree's lock kept; a fresh shared lock removed | `a_restore_clears_the_locks_of_the_reftable_format` |
| the repository's own `core.excludesFile` counts; a relative path counts | `an_included_config_names_the_persons_ignore_file` |
| a broken branch file kept | `a_head_with_no_commit_is_no_obstacle` |
| `fileMode = false` | `a_changed_mode_is_a_change` |
| a link counts as an ignore file | `a_deeper_ignore_file_wins_in_a_restore` |

**Random tests**, not in the tree. 28,000 sets of ignore files made of blanks, slashes, `\r`, NUL, backslashes, wildcards and `!`, at five places, hid the same files as git does. 360 random restores with such rules lost no file, and kept each file that `start` ignores and that is in nobody's way.

The four gates, each run on its own:

```
cargo fmt --all --check                                     exit 0
cargo build                                                 exit 0
cargo clippy --all-targets --all-features -- -D warnings    exit 0
cargo test                                                  exit 0
test result: ok. 5371 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 301.45s
```

### Update — 2026-12-28 (fourth bounce verification)

The architect fixed bug-07e2-24 to bug-07e2-26 in `d0cc5d54`.

- **Bug 24.** A name that is a link, or lies below one, is not looked into. The same fault in the check for a filled submodule (a link in its place) is fixed too.
- **Bug 25.** `core.excludesFile` is always set for the driver's git, to `/dev/null` when there is no file.
- **Bug 26.** The missing test is there. Of its two details, the order of the ignore files is tested now. The check in `on_branch` for a run branch that is only another name could never fire: `git symbolic-ref HEAD` follows such a branch to its end, so the comparison before it refuses first. The check is removed and the refusal is tested.

**Mutations**, each run alone against the tests of `step_git.rs`. The one of bug-07e2-26, `_ => Err(failed(args, &out))` as `_ => Ok(None)` in `answer`:

```
a_restore_stops_when_git_cannot_read_head
test result: FAILED. 54 passed; 1 failed; 0 ignored; 0 measured; 5331 filtered out; finished in 6.40s
```

| Mutation | Fails |
|---|---|
| a `.git` seen through a link counts; a submodule filled through a link counts; only the last part of the name checked for a link | `a_link_to_a_repository_is_no_repository` |
| nothing set when the person has no ignore file | `no_ignore_file_of_the_person_means_none` |
| the order of the ignore files turned round | `the_repositorys_ignore_files_win_over_the_persons` |
| the branch `HEAD` is on not compared | `a_branch_that_is_another_name_stops_a_step` and three more |

**Random tests**, not in the tree. The earlier ones made only links that led nowhere, which is why they missed bug 24. 360 more restores with links to directories of the worktree, to the worktree itself and to themselves lost no file, and none was refused. They showed the known limit about a link that leads to itself; their patches were applied through the index.

The four gates, each run on its own:

```
cargo fmt --all --check                                     exit 0
cargo build                                                 exit 0
cargo clippy --all-targets --all-features -- -D warnings    exit 0
cargo test                                                  exit 0
test result: ok. 5376 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 301.97s
```

### Update — 2026-12-28 (fifth bounce verification)

The architect fixed bug-07e2-27 in `ac6d8229`. Both `diff-tree` calls override the `ignore` of a submodule, as `diff-index` did. The check of a patch is a function of its own, `check_patch`, and has a test.

The other file of the worktree whose rules git applies is `.gitattributes`. Its `working-tree-encoding` was tried with four rules: a file that does not fit stops `restore` with nothing reset and the file named. That is a known limit now.

**Mutations**, each run alone against the tests of `step_git.rs`:

| Mutation | Fails |
|---|---|
| the override left out of `names_of`; left out of `write_checked` | `a_submodule_setting_hides_no_change` |
| the comparison left out of `check_patch`; `check_patch` not called | `a_patch_that_does_not_give_the_files_back_is_refused` |

The four gates, each run on its own:

```
cargo fmt --all --check                                     exit 0
cargo build                                                 exit 0
cargo clippy --all-targets --all-features -- -D warnings    exit 0
cargo test                                                  exit 0
test result: ok. 5378 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 304.59s
```

### Review verdict — 2026-12-28

- **Verdict:** escalated
- **Bounces:** 5 (bug-07e2-1 to bug-07e2-27). Taken over by the architect. This sixth review filed none.
- **Executor:** GLM-5.3-Flash; fixes by Claude Code (direct)
- **Verified at review:** the four gates, each run once (lib `5378 passed; 0 failed; 10 ignored`), and every criterion above. No test wrote to the real `~/.daemoneye`, `~/.cargo` or `~/.config`.
- **Bug 27, measured** with git 2.53.0 through the real `StepTree`: 10 changes around an unfilled submodule (removed, replaced by a file or a link, moved, its id staged, its removal committed, and more), each with 7 states of `.gitmodules` (none, plain, `ignore = all` in `start` or from the step, and one git cannot parse). The answers with `ignore = all` in `start` equal those without it. 60 random restores lost no file and none was refused.
- **Mutations:** 15 of the reviewer's own, 14 caught. Both overrides and both halves of the patch check of `ac6d8229` are among the caught ones.
- **Scope deviations:** none beyond those the Update Log names (`git_cmd.rs`, `ignore_rules.rs`).
- **Notes, none blocking. 07e3 can take the first:**
  1. **One line has no test.** `--ignore-submodules=none` in `index_names` can be left out with all 65 tests of the step files green. The code is right. Without the line, and with `ignore = all` in `.gitmodules`, a staged change of a submodule's id is missing from `changed_files` and `begin` takes it for clean. The test is `a_submodule_setting_hides_no_change` with `git update-index --cacheinfo` and no commit.
  2. A plain file that a step puts into an unfilled submodule's directory makes `restore` refuse. That is the settled rule for a filled submodule, but the message calls it a git repository.
  3. A change that is only staged, and not in the files, is undone by `restore` without a patch. The states it keeps are the files, the branch's commit and `HEAD`'s.
- **Calibration:** when a setting is overridden at several call sites, the test covers each site: files, index and commits.
