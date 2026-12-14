# Phase 08b2 — runbook-tool: `trial_sandbox` trials a runbook

**Milestone:** M49 — Sandbox fitting
**Status:** done
**Drafted:** 2026-12-14
**Depends on:** phase 07b2 (the `trial_sandbox` tool) and phase 08b1 (`run_runbook_trial` and the installed trial-ghost runner)
**Estimated diff:** about +250 lines in `dispatch_fit.rs` (about two-thirds tests), two lines in `route.rs`, text in `defs.rs`, `CLAUDE.md`, `assets/prompts/sre.toml`
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-14 — drafted (todo).
- 2026-12-14 — review (executor complete, `bbe8024f`).
- 2026-12-14 — done (approved first try).

## Goal

Phase 08b1 built `run_runbook_trial`: a runbook's ghost runs in the trial sandbox, and its needs land in the report. The daemon installs the runner that starts the ghost on `SandboxState` at startup. Nothing calls either yet. `trial_sandbox` still refuses every `runbook:<name>` target with "runbook trials are not available yet".

This phase makes `trial_sandbox` accept `runbook:<name>`:

- the runbook must exist;
- the daemon's trial-ghost runner must be installed;
- otherwise the tool runs exactly as for a job: draft, check, ask once per target, cap, report;
- in place of `run_trial` it calls `run_runbook_trial`.

The tool's description, its `CLAUDE.md` row and its `sre.toml` bullet say so.

## Architecture references (facts, so you need not re-read the tree)

- **The tool** (`src/daemon/executor/dispatch_fit.rs`, 07b2).
  - Line 1's module comment says "a runbook target waits for phase 08".
  - `FitPaths { drafts, kits, scripts, home }` and `FitPaths::from_config()` are at lines 24–40.
  - `TrialEnv<'a> { is_ghost, session_id, sessions, schedule_store, run, cfg, paths }` is at line 51.
  - `trial_sandbox` (line 63) runs these steps, in order:
    1. refuses ghosts, then a missing session, then a disabled sandbox;
    2. calls `FitTarget::parse`;
    3. calls `resolve_job(&target, env.schedule_store, &env.paths.scripts) -> Result<String, String>` (line 177). It returns the script name, or the refusal text. Its first statement refuses every non-`Job` target with `"Error: trial_sandbox trials a scheduled script job (job:<id>); runbook trials are not available yet."`;
    4. checks the per-target cap;
    5. calls `write_draft` and `check_draft`;
    6. calls `ask_once` (only when the count is 0), then bumps the count;
    7. calls `run_trial(env.run, env.cfg, &TrialInput { … })`;
    8. logs the `fit_trial` event with `session`, `target`, `sandbox`, `exit_code`, `timed_out`, `refused`, `blocked` and `fit_works`;
    9. returns `"Trial {n} of {TRIAL_CAP_PER_TARGET} for {target} (draft {draft_name}).\n{report.render()}"`, masked.
- **The runbook engine** (`src/daemon/executor/sbx_trial.rs`, 08b1).
  - `pub struct RunbookTrialInput<'a> { pub draft: &'a FitDraft, pub trial_id: &'a str, pub runbook: &'a str, pub kits_dir: &'a Path, pub home: &'a Path }` is at line 410.
  - `pub async fn run_runbook_trial(run: &SbxRunner, cfg: &SandboxConfig, input: &RunbookTrialInput<'_>, ghost: &TrialGhostRunner) -> TrialReport` is at line 423.
  - The engine's sbx calls, in order: kit validate, the preflight (`version`, `daemon status`, `ls`), create, the startup-log `exec`, the policy log, rm. There is no `cp` and no script `exec`.
  - `TrialReport.needs: Vec<String>` exists. `render()` prints `needs (refused in the trial): a, b` when it is non-empty, and `fit_works()` requires it to be empty.
- **The runner** (`src/daemon/executor/fit_trial_ghost.rs`, 08b1).
  - `TrialGhostStart { runbook, sandbox, message }` and `TrialGhostOutcome { completed, final_text, error, needs }` (`Default`).
  - `pub type TrialGhostRunner = Arc<dyn Fn(TrialGhostStart) -> BoxFuture<'static, TrialGhostOutcome> + Send + Sync>`.
  - `SandboxState::trial_ghost_runner(&self) -> Option<TrialGhostRunner>` (`ghost_sandbox.rs:45`) is `Some` only in a running daemon (`startup.rs:568`), and `None` in tests and CLI processes.
- **The draft name** of a runbook target is `fit-rb-<slug>`. `FitTarget::Runbook("disk-check").draft_name()` is `fit-rb-disk-check` (`src/config/fit_drafts.rs:68–86`), and a draft profile's `mixins` must include it.
- **Runbooks on disk** are `<runbooks dir>/<name>.md`. `crate::config::runbooks_dir()` (`src/config/load.rs:608`) is the production directory. `FitTarget::parse` has already refused a name with `/`, NUL, `.` or `..`.
- **The route arm** (`src/daemon/executor/route.rs:131–158`) builds `FitPaths::from_config()`, `sandboxes.sbx_runner()` and the config's `sandbox`, then calls `dispatch_fit::trial_sandbox`. `route` is allowlisted at 174 lines (`tests/hygiene_allowlist.txt:50`).
- **The tests** (`dispatch_fit.rs`, from line 260).
  - `fit_paths()` (line 307) builds a temp `FitPaths` with `scripts/check.sh`.
  - `fixture()` (line 338) gives a `Fixture` holding `paths`, `sessions` (with `chat-1`), `schedule_store` (one script job), `run`, `calls` and `canned`.
  - `push_full_trial` (line 375) shows the canned order for a job, and how to call `push_ready` without holding the queue lock.
  - `run_call` (line 404) calls `trial_sandbox` for the job target with a reply line. `reply(id, approved)` (line 295) builds that reply line.
  - `TrialEnv` is built literally in three places: `trial_sandbox_refuses_a_ghost_without_a_trace` (line 447), the loop in `trial_sandbox_refuses_a_disabled_sandbox_and_a_bad_target` (line 484) and `run_call`.
  - The bad-target loop's runbook case (line 506) is `("runbook:x", "runbook trials are not available")`.
- **The docs.**
  - `CLAUDE.md:245`, the `trial_sandbox` row, ends "Runbook targets are refused (phase 08). Refused to ghosts".
  - `assets/prompts/sre.toml:522–531` holds the `fit` group bullet.
  - The tool's `ToolDef` is at `src/ai/tools/defs.rs:1633–1667`.

## Required behaviour

1. **Paths and environment** (`dispatch_fit.rs`).
   - `FitPaths` gains `pub runbooks: PathBuf`, set to `crate::config::runbooks_dir()` in `from_config()`.
   - `TrialEnv` gains `pub ghost: Option<&'a TrialGhostRunner>`, with a doc comment: the daemon's trial-ghost runner, which a runbook trial needs; `None` outside a running daemon.
   - Update the module comment: a runbook target runs its ghost in the trial sandbox (08b2).

2. **Resolve either target.** Replace `resolve_job` with a resolver that returns what to trial:
   - **`job:<id>`**: the script name, with the job refusals exactly as today.
   - **`runbook:<name>`**, refused in this order:
     - `<paths.runbooks>/<name>.md` is not a file: `"Error: no runbook {name} in {dir}."`, where `dir` is `paths.runbooks.display()`;
     - `env.ghost` is `None`: `"Error: a runbook trial needs the running daemon; no trial ran."`

   The resolver runs where `resolve_job` runs today: before the cap, the draft write and the prompt. So a refused runbook writes no draft, sends no frame and makes no sbx call.

3. **Run the right trial.** The cap, the draft, `check_draft`, `ask_once` and the count are shared and unchanged. After the count:
   - a job runs `run_trial` exactly as today;
   - a runbook runs `run_runbook_trial(env.run, env.cfg, &RunbookTrialInput { draft: &draft, trial_id: &trial_id, runbook: <name>, kits_dir: &env.paths.kits, home: &env.paths.home }, <the runner>)`.

   The `fit_trial` event gains `"needs": report.needs.len()`. The result text is unchanged: `Trial {n} of 10 for {target} (draft {name}).` followed by the render.

4. **The route arm** (`route.rs`). Pass `runbooks` through `FitPaths::from_config()`, and `ghost:` the result of `sandboxes.trial_ghost_runner()` (`.as_ref()` of a local, or of a temporary the call statement keeps alive). If `route` grows past 174 lines, set its allowlist line to the count the gate reports, with the reason `M49 phase-08b2 — runbook trials`.

5. **The words.**
   - **`defs.rs`, the `trial_sandbox` description.** It now covers a runbook too. It must contain these substrings:
     - `scheduled script job or a runbook`;
     - `fit-rb-<name>`;
     - `the runbook's ghost runs in the trial sandbox`;
     - `refused and reported as needs`.

     It keeps `fit-job-<id>` and the cap of 10.
   - **The `target` parameter's description** must contain `runbook:<name>`.
   - **`CLAUDE.md:245`.** Replace "Runbook targets are refused (phase 08)." with: "A `runbook:<name>` target (draft kit `fit-rb-<name>`) runs the runbook's ghost in the trial sandbox, up to 12 turns: a call it makes outside the sandbox (the daemon host, another host, an MCP server, an approval-gated write) is refused and reported as a need, and `fit: works` also needs no needs."
   - **`sre.toml`, the `fit` bullet.** It says the target may be a runbook (`runbook:<name>`, kit `fit-rb-<name>`), whose ghost runs in the sandbox. It says the report's `needs (refused in the trial):` line names what the ghost was refused: a need the sandbox cannot grant means the runbook needs `profile: host` or a change, not a wider draft.

6. **Nothing else changes.** No new IPC type, config key, tool or `PROTOCOL_VERSION` change. No change to `sbx_trial.rs`, `fit_trial_ghost.rs`, `fit_ghost.rs`, `ghost_sandbox.rs` or `startup.rs`. The tool counts stay 61 / 33 / 28.

**Tests** (in `dispatch_fit.rs`'s tests; never `from_config()`, never a real runner).
- **Setup.**
  - `fit_paths()` also creates `runbooks/` under the temp dir and sets `runbooks`.
  - The three literal `TrialEnv`s pass `ghost: None`.
  - A fake runner pushes each `(start.runbook, start.sandbox)` into an `Arc<Mutex<Vec<(String, String)>>>` and returns a fixed `TrialGhostOutcome`.
- **Change the bad-target loop's runbook case** to `("runbook:x", "no runbook x")`. The loop's other assertions stay as they are: no frame, and no sbx call.
- **`trial_sandbox_runs_a_runbook_trial_through_the_ghost_runner`.**
  - Write `runbooks/disk-check.md`. The target is `runbook:disk-check`, and the profile is `network = { proxy = {} }\nmixins = ["fit-rb-disk-check"]\n`.
  - Queue: the kit validate answer, `push_ready`, the create, the startup log, a policy log blocking nothing, and the rm.
  - Reply approved. The fake returns `completed: true`, `final_text: "checked the disk"` and `needs: ["read_file /etc/app.conf"]`.
  - Assert:
    - the text contains `Trial 1 of 10 for runbook:disk-check`, `needs (refused in the trial): read_file /etc/app.conf` and `fit: not yet`;
    - the ghost was called once, with runbook `disk-check` and a sandbox starting `de-fit-`;
    - the verbs contain `create` and `rm` and no `cp`;
    - one `TrialPrompt` frame was sent;
    - the session's count for `runbook:disk-check` is 1.
- **`a_runbook_trial_without_the_daemon_runner_is_refused`.**
  - Write `runbooks/disk-check.md`, and pass `ghost: None`.
  - The text contains `needs the running daemon`.
  - There is no frame, no sbx call and no draft directory, and the count is unset.
- **`a_job_trial_never_calls_the_ghost_runner`.** Run the full job trial (`push_full_trial`) with `ghost: Some(&fake)`. The fake's call list stays empty, and the text contains `fit: works`.

**Gotchas.**
- **Caps.**
  - `dispatch_fit.rs` is about 245 production lines and about 430 test lines, so it has room.
  - `route` is allowlisted (see 4).
  - Any other gate that names a file or function over its cap gets one allowlist line with the count it reports and the reason `M49 phase-08b2 — runbook trials`. Never squeeze blank lines or comments to fit.
- **No `#[allow]`.** No new `pub(crate)` item without a caller.
- **A hang is a lock.** If a test hangs, a `timeout` kill means a hang, not a slow test. Never hold the fake's queue lock while calling `test_support::push_ready`.
- **Real `HOME` and real sbx.** Tests use the temp `FitPaths`, the fake sbx runner and the fake ghost. The architect runs a leak check and a shim check at review.
- **The `clippy --fix` hook** deletes imports only tests use, so put test-only imports inside the test module. Do not use `sed -i`.

## Acceptance criteria

Today criterion 1 prints three `missing:` lines, criterion 2 prints `1`, criterion 3 prints `0`, and criterion 4 prints `1`.

1. **The tests exist.** `cargo test` passes, and this loop prints nothing:
   `for t in trial_sandbox_runs_a_runbook_trial_through_the_ghost_runner a_runbook_trial_without_the_daemon_runner_is_refused a_job_trial_never_calls_the_ghost_runner; do grep -rqE "fn $t\\b" src/ || echo "missing: $t"; done`
2. **The old refusal is gone.** `grep -rc 'runbook trials are not available' src/ | grep -v ':0$' | wc -l` prints `0`.
3. **The route passes the runner.** `grep -c 'trial_ghost_runner()' src/daemon/executor/route.rs` prints `1`.
4. **The docs say so.** `grep -c 'Runbook targets are refused' CLAUDE.md` prints `0`, and `grep -c 'fit-rb-<name>' CLAUDE.md assets/prompts/sre.toml src/ai/tools/defs.rs` prints a count of at least 1 on each of the three lines.
5. **Mutation checks, run once each.** Paste the `test result:` lines. Restore each file with `git checkout -- <file>`, never from a backup copy, so commit your work first.
   - Call `run_trial` for a runbook target too. `trial_sandbox_runs_a_runbook_trial_through_the_ghost_runner` fails.
   - Drop the `env.ghost` `None` check. `a_runbook_trial_without_the_daemon_runner_is_refused` fails.
   - Drop the runbook-file check. The bad-target loop (`trial_sandbox_refuses_a_disabled_sandbox_and_a_bad_target`) fails.
6. **Preservation.**
   - `git diff --stat 6141ca68 -- src/ipc.rs src/ipc_types.rs src/cli/ src/config/ src/daemon/executor/sbx_trial.rs src/daemon/executor/fit_trial_ghost.rs src/daemon/executor/fit_ghost.rs src/daemon/executor/ghost_sandbox.rs src/daemon/startup.rs Cargo.toml Cargo.lock` prints nothing.
   - `cargo test --test hygiene --test layering --test doc_truth` passes.
7. **No silencer.** `git diff 6141ca68 -- src/ | grep -c '^+.*#\[allow'` prints `0`.
8. **Evidence.** Paste into the Update Log each `test result:` line exactly as the command prints it: the lines from criterion 5, and the green lines for criteria 1 and 6. Use no `...` elisions and add no lines of your own.

## Scope

In scope:
- `FitPaths.runbooks`, `TrialEnv.ghost`, the resolver, the runbook branch and the event field;
- the route arm;
- the tool description, the `CLAUDE.md` row and the `sre.toml` bullet;
- the tests.

Out of scope:
- writing the fit into a profile or a runbook's `profile:` key, and the credential binding. Those are phase 09. A trial only reports, including sbx's `no binding authorizes` note.
- `profile: host` runbooks. Those are an open PE question.

## Instructions

Read the scoping hints above first, and widen your reading only if a hint proves wrong; log why in the Update Log. The closed file list is:
- `src/daemon/executor/dispatch_fit.rs`;
- `src/daemon/executor/route.rs`;
- `src/ai/tools/defs.rs`;
- `CLAUDE.md`;
- `assets/prompts/sre.toml`;
- `tests/hygiene_allowlist.txt`;
- this doc and the milestone README's row.

**Edit order.** Make your first edit by turn 10.
1. Add `FitPaths.runbooks` and `TrialEnv.ghost`, and update `from_config`, the route arm and the three test `TrialEnv`s and `fit_paths()`. Build, then run `cargo test --lib dispatch_fit`: all green.
2. Write the two runbook tests and change the bad-target case. Run them and see them fail.
3. Replace `resolve_job` with the resolver and add the runbook branch and the event field. Run `cargo test --lib dispatch_fit`: all green.
4. Add `a_job_trial_never_calls_the_ghost_runner`.
5. Change the words in `defs.rs`, `CLAUDE.md` and `sre.toml`.
6. Run the four gates, then the hygiene fix-ups, then criterion 5.

You have up to 1200 turns, so use them efficiently.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–6, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance criteria 1–7 hold.
4. **Evidence** — criterion 8: paste the outputs into the Update Log, then set Status to `review` here and in the milestone README.

## Update Log

### Update — 2026-12-14 17:00 (progress)

Task breakdown for this phase:
1. `FitPaths.runbooks` + `TrialEnv.ghost`, `from_config`, the route arm, the three literal test `TrialEnv`s and `fit_paths()` — build, `cargo test --lib dispatch_fit` green.
2. The two runbook tests and the changed bad-target case — see them fail.
3. Replace `resolve_job` with the resolver, add the runbook branch and the `needs` event field — green.
4. `a_job_trial_never_calls_the_ghost_runner`.
5. The words in `defs.rs`, `CLAUDE.md`, `sre.toml`.
6. The four gates, the hygiene fix-ups, criterion 5 (mutation checks), then the evidence entries.

<!-- entries appended below this line -->

### Update — 2026-12-14 17:43 (complete, server-authored)

**Summary:** Phase 08b2 complete. All work is committed (`bbe8024f`) and the working tree is clean.

**Summary:** `trial_sandbox` now accepts `runbook:<name>`. `FitPaths` gained `runbooks` (from `crate::config::runbooks_dir()`), `TrialEnv` gained `ghost: Option<&TrialGhostRunner>` (wired from `sandboxes.trial_ghost_runner()` in the route arm), and `resolve_job` was replaced by `resolve_target`, which refuses a missing runbook file (`Error: no runbook {name} in {dir}.`) before a missing daemon runner (`Error: a runbook trial needs the running daemon; no trial ran.`), in that order, before the cap/draft/prompt — so a refused runbook writes no draft, sends no frame, makes no sbx call. A resolved runbook runs `run_runbook_trial` in place of `run_trial`; the `fit_trial` event gained `"needs": report.needs.len()`. The tool description in `defs.rs`, the `CLAUDE.md` row and the `sre.toml` fit bullet all name the runbook case (`fit-rb-<name>`, ghost in the sandbox, needs reporting). Three new tests cover the ghost path, the no-runner refusal, and job trials never calling the ghost; the bad-target loop's runbook case now expects `"no runbook x"`. The route allowlist line moved to 176 with the `M49 phase-08b2 — runbook trials` reason.

**Notes for review:**
- **Mutation checks (criterion 5), run once each, then restored via `git checkout`:** calling `run_trial` for a runbook target made `trial_sandbox_runs_a_runbook_trial_through_the_ghost_runner` fail (`test result: FAILED. 0 passed; 1 failed`); dropping the `env.ghost` `None` check made `a_runbook_trial_without_the_daemon_runner_is_refused` fail (`FAILED. 0 passed; 1 failed`); dropping the runbook-file check made `trial_sandbox_refuses_a_disabled_sandbox_and_a_bad_target` fail (`FAILED. 0 passed; 1 failed`). All restored; the file matches HEAD.
- **Criterion greps:** the tests-exist loop prints nothing; `runbook trials are not available` count is 0; `trial_ghost_runner()` appears exactly 1× in `route.rs`; `Runbook targets are refused` is 0 in `CLAUDE.md`; `fit-rb-<name>` appears 1× in each of `CLAUDE.md`, `sre.toml`, `defs.rs`; the preservation diff-stat over `6141ca68` prints nothing; no new `#[allow` lines.
- **Gates:** `cargo fmt --all`, `cargo build` (zero warnings), `cargo clippy --all-targets --all-features -- -D warnings`, and the full `cargo test` all pass — lib `test result: ok. 4442 passed; 0 failed; 10 ignored`, hygiene/layering/doc_truth all green.
- One incidental fix during the run: the canned-queue lock in the new runbook test is now scoped in a block (clippy `await_holding_lock`); behavior unchanged, and the queue lock is never held across `push_ready`.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.23s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


TEST
 ok
test a_non_text_block_is_named_not_dropped ... ok
test a_call_past_its_timeout_is_cancelled_on_the_server ... ok
test a_cancel_signal_cancels_the_call ... ok
test a_run_cancel_cancels_an_in_flight_mcp_call ... ok
test the_server_sees_only_the_allowed_environment ... ok
test roots_list_answers_from_config ... ok
test close_leaves_no_process ... ok
test a_server_that_exits_at_once_is_a_connect_error ... ok
test an_unreachable_http_server_is_a_connect_error ... ok
test http_connects_lists_and_calls ... ok
test http_sends_the_bearer_token_from_the_environment ... ok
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

running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test gate_catches_a_multi_line_write ... ok
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.40s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-0e36f5998d8cdd7e)
kill: (1470812): No such process
kill: (-1471502): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-0079646fae3c3e8d)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-ae0cc3ee389208ab)
     Running tests/config_cli.rs (target/debug/deps/config_cli-0877d604e5414e2e)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-7f708cbf8d7d6c58)
     Running tests/hygiene.rs (target/debug/deps/hygiene-06a1b4777a488eb4)
     Running tests/integration.rs (target/debug/deps/integration-ba6e6ae9d0066c76)
     Running tests/isolation.rs (target/debug/deps/isolation-01f22c17fbe8caaf)
     Running tests/layering.rs (target/debug/deps/layering-6ef2fb41de485501)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-c453a9950a51c26e)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-578f401994b1c648)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-35736a58feb0abee)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-a2e48419c8314727)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-7e3bd7f7a6ff746d)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-239034f17280cac9)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +1 -1
- `assets/prompts/sre.toml` — +14 -9
- `docs/dev/milestones/M49-sandbox-fitting/README.md` — +1 -1
- `docs/dev/milestones/M49-sandbox-fitting/phase-08b2-runbook-tool.md` — +13 -1
- `src/ai/tools/defs.rs` — +18 -14
- `src/daemon/executor/dispatch_fit.rs` — +295 -55
- `src/daemon/executor/route.rs` — +2 -0
- `tests/hygiene_allowlist.txt` — +2 -1

**Commit:** bbe8024fd178dce865b103d0c5a11a000479dda2

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-14

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** none in files: the closed file list was held (six source and doc files plus this doc and the README row). Two small departures from the doc's wording, accepted without a bounce. (1) `run_call` passes `ghost: Some(&self.ghost)` rather than `None`. `a_job_trial_never_calls_the_ghost_runner` needs that, because the spec runs the full job trial with `ghost: Some(&fake)`; the other two literal `TrialEnv`s pass `None`. (2) **Wording nit:** Required behaviour 5 asks the `defs.rs` description to contain `the runbook's ghost runs in the trial sandbox`, but it reads `a runbook's ghost runs in the trial sandbox`. The meaning is the same. The other three required substrings, `fit-job-<id>`, the cap of 10 and the `target` parameter's `runbook:<name>` are all present.
- **Calibration:** evidence. Criterion 8 asked for every `test result:` line to be pasted exactly as printed. The server-authored entry paraphrases the three mutation reds as `FAILED. 0 passed; 1 failed`, and it pastes neither the hygiene/layering/doc_truth green lines nor a criterion-1 green line. So the reviewer re-ran everything independently:
  - Four gates are green: fmt, build, clippy `-D warnings` and `cargo test`. All 16 result lines are `ok.`; lib is `4442 passed; 0 failed; 10 ignored`. A first full run had one unrelated load flake, `file_ops::ops::config_tests::an_unanswered_root_edit_leaves_the_file_unedited` ("shell s6 never became ready … within 15s"). It passed alone and on the full re-run.
  - Criteria 1–4, 6 and 7 print exactly what the doc expects: nothing, `0`, `1`, `0` with `:1` on each of the three files, an empty preservation diff-stat, and `0`.
  - All three mutations go red (`test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4451 filtered out`), and each was restored with `git checkout`. `run_trial` for a runbook target fails the runbook trial test at the ghost-call assertion. Dropping the `env.ghost` check runs past resolution into the prompt. Dropping the file check makes the bad-target loop see `needs the running daemon` instead of `no runbook x`.
  - `hygiene`, `layering` and `doc_truth` pass. The allowlist diff is the one `route` line, moved from 174 to 176 with the `M49 phase-08b2` reason.
  - The sre.toml bullet parses as TOML into the intended sentence (`needs (refused in the trial):` joined across the continuation). The `CLAUDE.md` row matches the doc's sentence word for word.
  - There is no production `unwrap`/`expect`/`panic!` and no `#[allow]`. The real-`HOME` leak check prints nothing. Under the logging `sbx` shim, the lib suite wrote 0 log lines, and there are 0 `sbx daemon start` processes.
