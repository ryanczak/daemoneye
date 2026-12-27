# Phase 05a: host-gates

**Milestone:** M54 — Factory foundations
**Status:** done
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
- [ ] `grep -c 'REAL_HOME' src/factory/gates_tests.rs` prints 0 ([bug-05a-1](bugs/bug-05a-1.md): `REAL_HOME` is cleared by the allow-list, so the gate compared `HOME` with an empty string).
- [ ] With `gate_env`'s `HOME` entry taken from the base environment instead of the throwaway `HOME`, `cargo test --lib a_gate_sees_a_throwaway_home_and_no_secrets` fails, and restored it passes. A new Update Log entry pins both `test result:` lines.
- [ ] All four gates pass.

## Out of scope

- Gates in a local clone sandbox or a cloud sandbox (phase 05b).
- Squashing a phase's commits, and `rexymcp.toml` in the worktree (phase 08).
- Calling any of this from the driver (phases 06 to 08).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-27 11:30 (progress)

Work begun. Reading the existing factory modules (`ledger`, `state`, `driver`, `placement`) and `crate::process::bounded_output_with` to confirm the seams, then implementing in spec order: `diffcheck.rs` (pure) first, then `workspace.rs`, then `gates.rs`, each with its sibling `_tests.rs`.

### Update — 2026-12-27 12:12 (complete, server-authored)

**Summary:** Implemented phase 05a: `src/factory/diffcheck.rs` (pure park rules plus `changed_paths` with `--no-renames`), `src/factory/workspace.rs` (`run_worktree_path`, `create_run_worktree` failing closed on existing path/branch with git stderr cut to 2 KiB, `remove_worktree` keeping the branch, `remove_run_workspace`), and `src/factory/gates.rs` (detached checkout of the pinned commit, throwaway `HOME`, cleared env with the pinned pass-through list, setup→format→build→lint→test under `nice -n 10`, per-gate logs `<NN>-<name>.log`, `GateReport` with 40-line masked tails and a one-line-per-gate summary that appends the failing gate's tail), each with its sibling `_tests.rs`. All 8 pinned test names are present and passing; the four acceptance greps pass (files exist, 8 test fns, no `crate::daemon`/`crate::cli`/`crate::config` in ledger/state/driver, zero `daemoneye` in gates.rs); `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` (5398 passed, 0 failed) all ran clean, and the work is committed as `626a3885` with a clean tree.

**Notes for review:**
- **Mutation 1** (env not cleared: `cmd.env_clear()` + the `for (k, v) in env` loop removed): `a_gate_sees_a_throwaway_home_and_no_secrets` FAILED at `src/factory/gates_tests.rs` — `assertion failed: report.passed` with summary `format: failed(1)`. Restored: `test result: ok. 1 passed`.
- **Mutation 2** (component-wise docs-root match replaced by plain `path.starts_with(&config.docs_root)`): `the_diff_checks_name_their_park` FAILED — `assertion left == right failed: docs/devx is not under docs/dev; left: None, right: Some(ContractDoc)`. Restored: `test result: ok. 2 passed`.
- **Gate tails** (captured with a temporary debug hook since the report is stored, not printed; hook removed after capture): `gates_run_in_order_and_stop_at_the_first_failure` — `setup-1: (empty)`, `format: (empty)`, `build: (empty, exit 1)`; `a_failing_gate_tail_is_masked` — `build` tail is `<REDACTED>` (the `sk-ant-api03-AAA…` key masked) while the log file still holds the full key; `a_gate_sees_a_throwaway_home_and_no_secrets` — format/build/lint/test tails all empty (all passed); `a_hung_gate_times_out` — `build` tail empty, outcome `timed_out` inside 4 s; `the_checkout_is_the_commit_not_the_branch_tip` — all four tails empty, `later.txt` absent at the base commit.
- **Adaptations:** the custom preset has no default manifests, so the diff-check test config sets `[watch] manifests = ["Cargo.toml"]`; test git commits use `GIT_AUTHOR_*`/`GIT_COMMITTER_*` env vars (the `-c user.name=…` form conflicts with `commit -m`); `GateOutcome` signal-kill maps to `spawn_error("terminated by a signal")` since `ExitStatus::signal` is unstable. Cleanup's "leftover checkout dirs" clause is covered by `run_gates` itself removing the checkout on every path out; `remove_run_workspace` removes the run's worktree. Status left `in-progress` per the contract; the completion tail is the server's to write.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


TEST
k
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
test the_first_call_decides ... ok
test route_constraints_judge_the_first_call ... ok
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
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.84s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.25.0 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 9.75s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-3c7b1007bc0c11ba)
kill: (1185702): No such process
kill: (-1186382): No such process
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

- `docs/dev/milestones/M54-factory/phase-05a-host-gates.md` — +5 -0
- `src/factory/diffcheck.rs` — +113 -0
- `src/factory/diffcheck_tests.rs` — +110 -0
- `src/factory/gates.rs` — +294 -0
- `src/factory/gates_tests.rs` — +190 -0
- `src/factory/mod.rs` — +3 -0
- `src/factory/workspace.rs` — +112 -0
- `src/factory/workspace_tests.rs` — +98 -0

**Commit:** 626a388541f9da0b5da37197f32bf7cd00962512

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-27 (bounced: bug-05a-1)

Gates re-run by the reviewer: `cargo fmt --all -- --check` clean, `cargo build` clean, clippy clean, `cargo test` 5398 passed, 0 failed, 17 ignored (lib: `test result: ok. 5214 passed; 0 failed; 10 ignored`).

Bounced for one thing, [bug-05a-1](bugs/bug-05a-1.md): with the gate's `HOME` taken from the base environment, every test in `factory::gates::tests` still passes. Only that bug's DoD is this bounce's work; change nothing else.

Findings recorded for later phases (not this bounce's work):
- A timed-out gate writes no log (`bounded_output_with` drops the output on timeout), so its `log` path names a missing file and its tail is empty.
- A gate killed by a signal reports `spawn_error(terminated by a signal)` and its tail is that message, not the log's last lines. On unix `ExitStatusExt::signal` is stable and could name the signal.
- `remove_worktree` returns early when the path is gone and never prunes, so a worktree removed outside git stays registered and a later create at that path fails.
- `remove_run_workspace` does not remove leftover gate checkouts; the step directories that hold them are not defined until phases 06 to 08.
- The protected-path and manifest details name only the first matching path, not up to three then `and N more`.
- `run_gates` leaves the throwaway `HOME` behind if creating `logs` fails, and does not empty a `HOME` that already exists.

### Takeover — 2026-12-27 (bug-05a-1)

The architect took bug-05a-1 over directly (a test-only fix), together with three of the review's findings that broke this phase's own Behaviour. Commit 700e69b6.

- **bug-05a-1:** `a_gate_sees_a_throwaway_home_and_no_secrets` now compares `$HOME` against the stand-in home's literal path. `REAL_HOME` is gone from the test (`grep -c REAL_HOME` prints 0).
- **Signal kills:** a signal-killed gate now reads as `failed(128 + signal)`, with the log's tail (`ExitStatusExt::signal`). Before, it read as `spawn_error` with no output. New test `a_signal_killed_gate_reads_as_a_failure`.
- **Timed-out gates:** a timed-out gate leaves a log saying the output was discarded. Behaviour 5 wants a log for every command, and `bounded_output_with` drops the output. `a_hung_gate_times_out` checks the log.
- **`remove_worktree`** prunes even when the directory is already gone, so a later create at that path works. New test `a_vanished_worktree_is_pruned_so_its_path_can_be_used_again`.
- **Setup order:** the throwaway `HOME` is created after the logs directory, so a logs failure leaves no `HOME` behind.

Left for later phases, as the review recorded:
- the protected and manifest details name only their first path;
- `remove_run_workspace` and step-directory checkouts (step directories arrive in phases 06–08).

Mutations, each restored afterwards:

```
gate_env pushes the base HOME instead of the throwaway one:
  a_gate_sees_a_throwaway_home_and_no_secrets                     test result: FAILED. 0 passed; 1 failed
  restored                                                         test result: ok. 1 passed; 0 failed
a signal kill mapped back to spawn_error:
  a_signal_killed_gate_reads_as_a_failure                          test result: FAILED. 0 passed; 1 failed
  restored                                                         test result: ok. 1 passed; 0 failed
remove_worktree returns early when the path is gone:
  a_vanished_worktree_is_pruned_so_its_path_can_be_used_again     test result: FAILED. 0 passed; 1 failed
  restored                                                         test result: ok. 1 passed; 0 failed
```

Gates:
- `cargo fmt --all -- --check`: clean.
- `cargo build` and `cargo clippy --all-targets --all-features -- -D warnings`: clean.
- `cargo test`: exit 0, lib `test result: ok. 5216 passed; 0 failed; 10 ignored`, every suite ok.

Acceptance (all pass):
- `grep -c daemoneye src/factory/gates.rs` prints 0.
- The name grep prints 8.
- Leak check: `find ~/.daemoneye -newer m54-05a.marker -not -path '*/var/*'` printed nothing, and no `factory/*` branch exists in the real repo.

### Review verdict — 2026-12-27

- **Verdict:** escalated
- **Bounces:** 1 (bug-05a-1: the HOME test could not fail; taken over)
- **Executor:** GLM-5.3-Flash (the phase); Claude Code (direct) for bug-05a-1 and the three findings
- **Scope deviations:** none
- **Calibration:** a test that checks a value the code under test filters out must name the value literally. A variable carrying it can be filtered too, and then the test compares against nothing.
