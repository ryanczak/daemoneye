# Phase 05a: host-gates

**Milestone:** M54 — Factory foundations
**Status:** in-progress
**Depends on:** 02d, 04
**Estimated diff:** ~550 lines, more than half tests
**Tags:** language=rust, kind=feature, size=m

## Goal

Add the factory's host-side workspace and its gate runner, for the sandbox-off mode. This phase has four pieces:
- **The run's worktree.** A git worktree on the branch `factory/<run>` under `[factory] workspace_root`, made from the run's base commit.
- **The gate runner.** It runs the repo's setup and four gates (format, build, lint, test, from `.daemoneye/factory.toml`) against one commit, in a fresh detached checkout of that commit, with a throwaway `HOME`, at lower CPU priority. A model never reports gate results (decision 10).
- **The diff checks.** Pure rules over a commit range's changed paths. Each names a park when a step crossed a boundary:
  - a dependency manifest changed;
  - a protected path changed;
  - an architect step touched anything outside the docs;
  - a reviewer step touched anything at all.
- **Cleanup**, which removes a run's worktrees.

The sandboxed gates (a local clone sandbox, a cloud sandbox over a git bundle) come in phase 05b. This phase is the host path only.

## Behaviour

### The worktree (`src/factory/workspace.rs`)

- `run_worktree_path(workspace_root, repo, run)` is `<workspace_root>/<repo-name>/<run>`, where the repo name is the repo directory's last component.
- **`create_run_worktree(repo, path, branch, base)`** runs `git -C <repo> worktree add -b <branch> <path> <base>`, failing closed:
  - it refuses if `path` already exists, or the branch already exists, naming which;
  - any git failure is an error carrying git's stderr, cut to 2 KiB.
- **`remove_worktree(repo, path)`** runs `git worktree remove --force <path>`, then `git worktree prune`. A path that is already gone is not an error. The branch is kept, because its commits are the run's output.
- **Git runs through `std::process::Command`** with the env var `GIT_TERMINAL_PROMPT=0`. Use `crate::process::bounded_output_with` with a 120 s timeout. Never use a shell for git.

### The gate runner (`src/factory/gates.rs`)

`run_gates(repo, commit, config: &RepoConfig, work: &Path, opts: &GateOptions) -> Result<GateReport, String>`:

1. **Checkout.** `git -C <repo> worktree add --detach <work>/checkout <commit>`. The checkout is removed (`remove_worktree`) on every path out, success or failure. The `Err` case is only for a checkout that cannot be made; a failing gate is a report, not an error.
2. **Throwaway `HOME`:** `<work>/home`, created empty and removed on every path out.
3. **Environment.** Each command runs with a cleared environment. The **base environment** is the daemon's own (`std::env::vars()`), or `GateOptions.base_env` when a test sets it. The command's environment holds:
   - `PATH`, `LANG`, `TERM` and `TZ`, taken from the base environment when set;
   - `HOME`, set to the throwaway one;
   - **the toolchain caches**, so a gate can build without the real `HOME`. `RUSTUP_HOME`, `CARGO_HOME`, `GOPATH`, `GOMODCACHE` and `npm_config_cache` are each passed through from the base environment when set. Otherwise `RUSTUP_HOME` and `CARGO_HOME` default to `.rustup` and `.cargo` under the base environment's `HOME`, but only when those directories exist. Nothing else is passed, and `~/.daemoneye` is never named.
   - `GateOptions.extra_env`, added last.
4. **Order.** Each `setup` command runs in order, then `format`, `build`, `lint`, `test`.
   - Each runs as `nice -n 10 sh -c <command>` with the checkout as its working directory, under `GateOptions.timeout` (default 30 minutes).
   - The first failure stops the run: a non-zero exit, a timeout, or a spawn error. A timeout kills the command's process group, which `bounded_output_with` does.
5. **Logs.** Each command's combined stdout and stderr goes to `<work>/logs/<NN>-<name>.log` (`00-setup-1.log` … `04-test.log`), complete, and is never placed in the report.
6. **The report.** `GateReport { passed: bool, gates: Vec<GateRun> }`, where `GateRun` holds:
   - `name`;
   - `command`;
   - `outcome`: `passed`, `failed(code)`, `timed_out` or `spawn_error(msg)`;
   - `duration`;
   - `log` (the path);
   - `tail`: the log's last 40 lines, masked with `crate::ai::filter::mask_sensitive`.

   `GateReport::summary()` is one line per gate, `<name>: <outcome>`, then the failing gate's tail. The driver stores that summary in the `gates` outcome.

### The diff checks (`src/factory/diffcheck.rs`)

- **`changed_paths(repo, from, to)`** returns `git diff --name-only <from> <to>` as repo-relative paths. Renames count as both names (`--no-renames`).
- **`check(step: StepKind, paths: &[String], config: &RepoConfig) -> Option<(ParkGate, String)>`** is pure. The first rule that matches decides:
  1. **`review`:** any path gives `(blocker, "the reviewer changed <n> file(s): <first three>")`.
  2. **`draft` or `escalate`:** a path outside `config.docs_root` (a prefix match on whole path components, so `docs/devx/a` is outside `docs/dev`) gives `(contract_doc, …)`, naming the paths. The architecture doc counts as outside unless it lies under the docs root.
  3. **Any kind:** a path equal to a `config.protected` entry gives `(contract_doc, …)`.
  4. **Any kind:** a path whose file name equals a `config.manifests` entry gives `(dependency, …)`, naming the manifest. A manifest is matched at any depth, so a nested `Cargo.toml` counts.
  5. Otherwise `None`.
- **Details** name at most the first three paths, then `and <n> more`.

### Cleanup

`remove_run_workspace(repo, workspace_root, run)` removes the run's worktree, through `remove_worktree`, and any leftover `checkout` directories the run's step dirs hold.

## Scope

**Scoping hints.** The closed file list is:
- `src/factory/workspace.rs`, `src/factory/gates.rs` and `src/factory/diffcheck.rs` (new), with sibling `_tests.rs` files;
- `src/factory/mod.rs`;
- this phase doc.

**Layering.** These three files may use `crate::config` (for `RepoConfig`), `crate::process` and `crate::ai::filter`. They must not use `crate::daemon` or `crate::cli`. `ledger.rs`, `state.rs` and `driver.rs` still use no `crate::config`.

Make your first edit by turn 10: `diffcheck.rs` with `check` and `the_diff_checks_name_their_park`. It is pure, so start there. Then `workspace.rs`, then `gates.rs`. You have 1200 turns.

**Facts, so you need not look them up.**
- `RepoConfig` (from `crate::config`) has the fields `preset`, `setup: Vec<String>`, `format`, `build`, `lint`, `test`, `docs_root`, `docs_architecture`, `protected: Vec<String>`, `manifests: Vec<String>`, `sandbox_profile` and `project_id`. Build one in tests through `crate::config::resolve_factory_repo` from a small TOML text, with `preset = "custom"` and four `[gates]` commands.
- `crate::process::bounded_output_with(&mut Command, Duration) -> io::Result<Output>` puts the child in its own process group and kills the group at the timeout. Read its body to see how a timeout is reported.
- `crate::ai::filter::mask_sensitive(&str) -> String` is the masking filter.
- `StepKind` and `ParkGate` are in `crate::factory`.
- **Tests use real `git`** in a `tempfile::tempdir()`:
  - run `git init -q`;
  - commit with `-c user.name=t -c user.email=t@example.invalid` (or `GIT_AUTHOR_*` and `GIT_COMMITTER_*` env vars) so the real git config is never needed;
  - point every `git` at the temp repo with `-C`.
- **Gate commands in tests** are tiny shell commands, for example `true`, `false`, `echo $HOME > home.txt`, `test -z "$OPENAI_API_KEY"`, and `sleep 5` with a 1 s timeout. Never run cargo in a test.
- **Masking test:** a gate that prints `sk-ant-api03-` followed by 40 `A`s, then fails. Its tail must not contain the key.
- **The lint_fix hook** deletes test-only imports from production files after each write. Keep test imports in the test files.

## Spec

1. **Break down** the work: the diff checks, the worktree, the gate runner (checkout, `HOME`, env, order, logs, report), cleanup, the tests.
2. **Implement** it. Tests have fixed names:
   - `the_diff_checks_name_their_park`:
     - a review step with one changed file gives `blocker`;
     - a draft step touching `src/x.rs` gives `contract_doc`;
     - a draft step touching only `docs/dev/p.md` gives `None`;
     - `docs/devx/a.md` is outside `docs/dev`;
     - a dispatch touching `crates/a/Cargo.toml` gives `dependency`;
     - a dispatch touching `docs/dev/STANDARDS.md` (protected) gives `contract_doc`;
     - a dispatch touching only `src/lib.rs` gives `None`;
     - five offending paths name three and `and 2 more`.
   - `changed_paths_lists_both_names_of_a_rename`: a real repo with a rename between two commits lists the old and the new path.
   - `a_run_worktree_is_made_on_its_branch_and_removed`:
     - the worktree exists at the path, `git -C <path> rev-parse --abbrev-ref HEAD` prints the branch, and `HEAD` is the base;
     - a second create on the same path is refused;
     - after removal the path is gone and the branch still exists.
   - `gates_run_in_order_and_stop_at_the_first_failure`: with setup `echo s > s.txt`, format `true`, build `false`, lint `true` and test `true`:
     - the report is not passed;
     - the gates run are setup, format and build, with build `failed(1)`;
     - lint and test do not run;
     - the logs exist for the three that ran;
     - the checkout and the throwaway `HOME` are gone afterwards.
   - `a_gate_sees_a_throwaway_home_and_no_secrets`:
     - `GateOptions.base_env` holds the real `PATH`, `HOME=<a temp dir standing for the real home>` and `OPENAI_API_KEY=sk-test`;
     - the gates `test -z "$OPENAI_API_KEY"`, `test "$HOME" != "<that temp dir>"`, `test -d "$HOME"` and `true` all pass, so `GateReport.passed` is true;
     - never call `std::env::set_var`.
   - `a_hung_gate_times_out`: `sleep 5` as the build gate with `timeout = 1s` gives `timed_out` within 4 s.
   - `a_failing_gate_tail_is_masked`: the key above does not appear in the report's tail or summary, while the log file holds the full output.
   - `the_checkout_is_the_commit_not_the_branch_tip`: gates run against an older commit see that commit's files. For example, a file added in a later commit is absent, checked with a gate `test ! -e later.txt`.
3. **DoD**: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
4. **Evidence**: in the Update Log, give two production mutations with their failing output, pinning only the `test result:` lines:
   - the environment not cleared (the daemon's env inherited), which fails `a_gate_sees_a_throwaway_home_and_no_secrets`;
   - the component-wise docs-root match replaced by a plain `starts_with`, which fails `the_diff_checks_name_their_park`.

   Restore each and show the test passing. Then give the four gate tails.

## Acceptance criteria

- [ ] `test -f src/factory/gates.rs && test -f src/factory/workspace.rs && test -f src/factory/diffcheck.rs` succeeds.
- [ ] `grep -rhoE 'fn (the_diff_checks_name_their_park|changed_paths_lists_both_names_of_a_rename|a_run_worktree_is_made_on_its_branch_and_removed|gates_run_in_order_and_stop_at_the_first_failure|a_gate_sees_a_throwaway_home_and_no_secrets|a_hung_gate_times_out|a_failing_gate_tail_is_masked|the_checkout_is_the_commit_not_the_branch_tip)\b' src/factory | sort -u | wc -l` prints 8.
- [ ] `grep -nE 'crate::(daemon|cli)' src/factory/*.rs` prints nothing, and `grep -nE 'crate::config' src/factory/ledger.rs src/factory/state.rs src/factory/driver.rs` prints nothing.
- [ ] `grep -c 'daemoneye' src/factory/gates.rs` prints 0. The gate runner never names DaemonEye's own directory.
- [ ] All four gates pass.

## Out of scope

- Gates in a local clone sandbox or a cloud sandbox (phase 05b).
- Squashing a phase's commits, and `rexymcp.toml` in the worktree (phase 08).
- Calling any of this from the driver (phases 06 to 08).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-27 11:30 (progress)

Work begun. Reading the existing factory modules (`ledger`, `state`, `driver`, `placement`) and `crate::process::bounded_output_with` to confirm the seams, then implementing in spec order: `diffcheck.rs` (pure) first, then `workspace.rs`, then `gates.rs`, each with its sibling `_tests.rs`.

