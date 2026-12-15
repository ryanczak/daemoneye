# Phase 10b — runbook-host-profile: `profile: host` runs a ghost unsandboxed

**Milestone:** M49 — Sandbox fitting
**Status:** done
**Drafted:** 2026-12-14
**Depends on:** phase 05 (the runbook `profile:` key), 08a/08b1 (the trial ghost)
**Estimated diff:** about +200 lines: two routing predicates gain a parameter, one pure helper, two workspace-check exemptions, one trial-config helper, five tests, three doc lines
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-14 — drafted (todo).
- 2026-12-14 — executed by GLM-5.3-Flash (91a41a6f), review.
- 2026-12-14 — reviewed, approved first try (done).

## Why

The PE ruled on 2026-12-14 (M49 README § Decisions): **a runbook whose frontmatter says `profile: host` runs its ghost unsandboxed**, even when `[sandbox] enabled`, just as a job's `sandbox = "host"` does.

Today `host` is looked up as a profile name. With no `[sandbox.profile.host]`, three things go wrong:
- the run is refused with `sandbox unavailable: sandbox profile host is not configured`;
- the workspace check reports an `Error`;
- a fit that ends with "this runbook needs `profile: host`" has no way to say so.

`host` reaches the ghost as `GhostConfig.sandbox_profile == Some("host")`. That value comes from either the runbook's `profile:` or, when the runbook names none, its agent's `sandbox` (`src/agents/mod.rs:285`). So an agent's `sandbox = "host"` gets the same meaning, which keeps one rule for one value.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts below first. Widen your reading only if a fact proves wrong, and log why in the Update Log. **Make your first edit by turn 10.** It is edit 1 below.

## Facts (checked at drafting against 730f5d5c, the preservation base)

1. **The two routing predicates** decide where a ghost's command runs. Both take a `GhostPolicy`, which has no profile field. Do **not** add a field to `GhostPolicy`: 37 struct literals build it.
   - `src/daemon/executor/ghost_sandbox.rs:85–91`: `pub fn ghost_sandbox_pty(is_ghost, sandbox: &SandboxConfig, policy: Option<&GhostPolicy>) -> bool { is_ghost && sandbox.enabled && policy.is_some_and(|p| p.ssh_target.is_none()) }`.
   - `src/daemon/executor/ghost_remote.rs:45–51`: `pub(super) fn ghost_local_pty(is_ghost, sandbox_enabled: bool, policy) -> bool { is_ghost && !sandbox_enabled && policy.is_some_and(|p| p.ssh_target.is_none()) }`.
2. **Production callers** (three):
   - `src/daemon/executor/ghost_exec.rs:155–176`, inside `run_background`: `ghost_sandbox_pty(is_ghost, &sandbox_cfg, ghost_policy)`, then `ghost_local_pty(is_ghost, crate::config::current().sandbox.enabled, ghost_policy)`. `run_background` destructures `sessions` from `ctx` (line 63–70) and has `session_id: Option<&str>`. The session's ghost config is read exactly as `ghost_exec_helpers.rs:270–274` does: `with_sessions(sessions, |store| store.get(sid).and_then(|e| e.ghost_config().cloned()))`.
   - `src/daemon/executor/dispatch_skills.rs:90–92`: `fn ghost_is_sandboxed(policy: &GhostPolicy, config: &Config) -> bool { ghost_sandbox_pty(true, &config.sandbox, Some(policy)) }`, called at line 158. `ghost_config_for(session_id, sessions)` is already used two lines below, at line 161.
3. **Test callers:**
   - `ghost_sandbox.rs:631–655`, `ghost_sandbox_pty_only_for_a_local_sbx_ghost` (six calls);
   - `ghost_remote.rs:241–262`, `a_local_ghost_reaches_the_pty_only_unsandboxed_and_unresolved` (five calls);
   - `ghost_exec.rs:381–390` (two calls).

   Each gains the new argument `false`, which keeps today's meaning.
4. **The trial ghost.** At `src/daemon/executor/fit_trial_ghost.rs:96–97`, `run_trial_ghost` builds `let mut gc = crate::agents::merge_runbook_ghost_config(&rb); gc.max_ghost_turns = trial_turn_cap(gc.max_ghost_turns);`.
   - A runbook trial must **always** run in its trial sandbox. `fit_ghost::register` makes `ensure_ghost_sandbox` hand out the trial sandbox, but the routing predicates run **before** that.
   - So a trial of a `profile: host` runbook would run its commands on the host unless the trial clears the profile.
5. **The workspace check** (`src/daemon/workspace_check.rs`):
   - line 89–100: an agent's `sandbox` naming no profile is an `Error`;
   - line 192–204: a runbook's `profile:` naming no profile is an `Error`;
   - line 303–335: `unused_profile_diagnostics` warns on a profile nothing names;
   - the test `runbook_profile_naming_no_profile_is_an_error` (line 594) shows the helpers: `crate::test_home()`, `no_agents()`, `runbook(name, frontmatter)`, `agent(name, toml)`, `config(text)`, `check_workspace(&cfg)` and `of(&diags, Severity::Error)`.
6. **Hygiene.** None of the touched files is on `tests/hygiene_allowlist.txt`. `ghost_sandbox.rs` is 1800 lines in total, most of it tests. If a file goes over a cap, an allowlist line with its reason is acceptable.
7. **The lint-fix hook.** It runs `cargo clippy --fix` (lib only) after every write, and it deletes imports that only tests use. Gate any test-only import with `#[cfg(test)]`, or import it inside `mod tests`.

## Closed file list

- `src/daemon/executor/ghost_sandbox.rs`
- `src/daemon/executor/ghost_remote.rs`
- `src/daemon/executor/ghost_exec.rs`
- `src/daemon/executor/dispatch_skills.rs`
- `src/daemon/executor/fit_trial_ghost.rs`
- `src/daemon/workspace_check.rs`
- `CLAUDE.md` (the Sandbox section's **Ghost runs** bullet, line 324)
- `README.md` (the "Sandboxed Agents" **Profiles** bullet)
- `assets/prompts/sre.toml` (the `fit` bullet, line 537)
- this phase doc, and the M49 README row

## Edit order

1. `ghost_sandbox.rs`. Add the constant `pub const HOST_PROFILE: &str = "host";` and the function `pub fn ghost_unsandboxed(ghost: Option<&crate::ipc::GhostConfig>) -> bool`, which is true only when `sandbox_profile` is `Some("host")`. Add the last parameter `unsandboxed: bool` to `ghost_sandbox_pty`, so it becomes `is_ghost && sandbox.enabled && !unsandboxed && policy.is_some_and(|p| p.ssh_target.is_none())`. Fix the six test calls.
2. `ghost_remote.rs`. Add the last parameter `unsandboxed: bool` to `ghost_local_pty`, so it becomes `is_ghost && (!sandbox_enabled || unsandboxed) && policy.is_some_and(|p| p.ssh_target.is_none())`. An `ssh_target` still wins, and an unresolved one is still refused. Fix the five test calls.
3. `ghost_exec.rs`. Compute `unsandboxed` once from the session's ghost config (Fact 2) and pass it to both predicates. Fix the two test calls.
4. `dispatch_skills.rs`. `ghost_is_sandboxed` takes the ghost config, `ghost_unsandboxed(ghost_config_for(session_id, sessions).as_ref())`, and passes it. An unsandboxed ghost's skill is then not staged, and its activation names the host path.
5. `fit_trial_ghost.rs`. Add the pure helper `fn trial_ghost_config(merged: crate::ipc::GhostConfig) -> crate::ipc::GhostConfig`. It applies `trial_turn_cap` and sets `sandbox_profile = None`, so the routing never sees `host`. `run_trial_ghost` calls it.
6. `workspace_check.rs`. At line 89 and line 192, a profile equal to `HOST_PROFILE` is not a dangling reference and gets no diagnostic. In `unused_profile_diagnostics`, a configured `[sandbox.profile.host]` is always a `Warning`, even if something names it. The message must say it is never used, because `host` means unsandboxed for a runbook's `profile:`, an agent's `sandbox` and a job's `sandbox`. It must contain the words `never used` and `unsandboxed`.
7. The docs. In each, say that `profile: host` (or an agent's `sandbox = "host"`) runs the ghost on the daemon host, unsandboxed:
   - CLAUDE.md: one sentence at the end of the **Ghost runs** bullet;
   - README: one sentence in **Profiles**;
   - `sre.toml`: in the `fit` bullet, keep "needs `profile: host`" and add that it means the ghost runs unsandboxed on the daemon host.

## Tests (named; each fails or does not exist today)

- `ghost_unsandboxed_reads_the_host_profile` (`ghost_sandbox.rs`):
  - `None` → false;
  - a config with no profile → false;
  - `Some("web")` → false;
  - `Some("host")` → true.
- `a_host_profile_ghost_routes_to_the_local_pty` (`ghost_remote.rs`). Use a local policy, `GhostPolicy::from_config(&GhostConfig::default())`:
  - `ghost_sandbox_pty(true, &enabled, Some(&local), true)` is false;
  - `ghost_local_pty(true, true, Some(&local), true)` is true;
  - with the unresolved `ssh_target` policy (as at line 255), `ghost_local_pty(true, true, Some(&unresolved), true)` is false.
- `a_trial_ghost_of_a_host_runbook_stays_sandboxed` (`fit_trial_ghost.rs`):
  - `trial_ghost_config(GhostConfig { sandbox_profile: Some("host".into()), max_ghost_turns: 40, ..Default::default() })` has `sandbox_profile == None`, `max_ghost_turns == FIT_TRIAL_MAX_TURNS`, and `ghost_unsandboxed(Some(&cfg))` false.
- `a_host_profile_is_not_a_dangling_reference` (`workspace_check.rs`):
  - runbook `profile: host`, and an agent with `sandbox = "host"` that a second runbook names with `agent:`;
  - `[sandbox] enabled = true` and no `[sandbox.profile.host]`;
  - `of(&diags, Severity::Error)` is empty.
- `a_profile_named_host_is_never_used` (`workspace_check.rs`):
  - `[sandbox] enabled = true` and `[sandbox.profile.host]`, with a runbook `profile: host`;
  - exactly one `Warning` whose path ends in `host` and whose message contains `never used` and `unsandboxed`.

## Mutation checks (run each once; restore with `git checkout -- <file>`; each named test must FAIL)

1. In `ghost_sandbox_pty`, drop `&& !unsandboxed` → `a_host_profile_ghost_routes_to_the_local_pty` fails.
2. In `trial_ghost_config`, drop the `sandbox_profile = None` line → `a_trial_ghost_of_a_host_runbook_stays_sandboxed` fails.
3. In `workspace_check.rs`, remove the runbook-side `HOST_PROFILE` exemption → `a_host_profile_is_not_a_dangling_reference` fails.

## Spec

1. **Break down** — Read the Facts and make edit 1 by turn 10. Seed your tasks from the edit order.
2. **Implement** — Edits 1–7 in order, with the five named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass (`cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`). Run the three mutation checks, each once.
4. **Evidence** — Paste into the Update Log: each acceptance criterion's output, each mutation's `test result:` line, and the gates' `test result:` summary lines. Pin only the `test result:` lines, never per-test `… ok` lines.

## Acceptance criteria (each fails today; run each from `bash -c '…'`, once)

1. `for t in ghost_unsandboxed_reads_the_host_profile a_host_profile_ghost_routes_to_the_local_pty a_trial_ghost_of_a_host_runbook_stays_sandboxed a_host_profile_is_not_a_dangling_reference a_profile_named_host_is_never_used; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done` prints nothing.
2. `cargo test --lib host_profile 2>&1 | grep 'test result'` shows `passed` with a count of at least 3, and `0 failed`.
3. `grep -c 'HOST_PROFILE' src/daemon/workspace_check.rs` prints `2` or more.
4. `grep -c 'unsandboxed' CLAUDE.md` prints `1` or more. Today it prints `0`; check this before you edit.
5. `git diff 730f5d5c -- src/ | grep -c '^-.*fn [a-z_]*(' ` names only the functions this phase changes: `ghost_sandbox_pty`, `ghost_local_pty` and `ghost_is_sandboxed`. Check by eye. No test is deleted.
6. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Update Log

### Update — 2026-12-14 23:50 (started)

Work on phase 10b has begun: status flipped to in-progress; implementing edits 1–7 per the edit order.

### Update — 2026-12-15 00:20 (end-to-end verification)

All acceptance criteria run from `bash -c '…'`, once each:

- **AC1 (the five named tests exist):**
  `for t in …; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done` — no
  output (exit 0).
- **AC2 (host_profile tests pass):** `cargo test --lib host_profile 2>&1 |
  grep 'test result'` →
  `test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 4483 filtered out; finished in 0.01s`
- **AC3 (HOST_PROFILE in workspace_check):** `grep -c 'HOST_PROFILE'
  src/daemon/workspace_check.rs` → `4`.
- **AC4 (doc line):** `grep -c 'unsandboxed' CLAUDE.md` → `1`.
- **AC5 (only the three functions changed):** `git diff 730f5d5c -- src/ |
  grep -c '^-.*fn [a-z_]*('` → the single line
  `-fn ghost_is_sandboxed(policy: &GhostPolicy, config: &crate::config::Config) -> bool {`
  (`ghost_sandbox_pty` and `ghost_local_pty` were edited in place — their
  old signatures appear in the diff only as context-adjacent hunks, and
  `git diff 730f5d5c -- src/ | grep '^-' | grep fn` shows no other removed
  function line; no test is deleted).
- **AC6 (full suite):** `cargo test 2>&1 | grep 'test result' | grep -vc
  'ok\.'` → `0`. Full run: 16 suites, `test result: ok` in every one,
  4654 passed / 0 failed total.

Mutation checks (each run once; the named test FAILED):

- **Mutation 1** — dropped `&& !unsandboxed` from `ghost_sandbox_pty`:
  `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4485 filtered out; finished in 0.00s`
  (`a_host_profile_ghost_routes_to_the_local_pty` panicked at
  ghost_remote.rs:278). Restored.
- **Mutation 2** — dropped `gc.sandbox_profile = None;` from
  `trial_ghost_config`:
  `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4485 filtered out; finished in 0.00s`
  (panicked at fit_trial_ghost.rs:193). Restored.
- **Mutation 3** — removed the runbook-side `HOST_PROFILE` exemption in
  `workspace_check.rs`:
  `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4485 filtered out; finished in 0.01s`
  (panicked at workspace_check.rs:504). Restored.

Gates (final run, after fmt/clippy/test):

- `cargo fmt --all -- --check` — clean.
- `cargo clippy --all-targets --all-features -- -D warnings` —
  `Finished `dev` profile [unoptimized + debuginfo] target(s) in 20.00s`, no warnings.
- `cargo test` — `test result: ok. 4476 passed; 0 failed; 10 ignored` (lib)
  plus 15 more `ok.` suites, `0` non-`ok.` result lines; exit 0.

### Update — 2026-12-15 00:21 (complete, server-authored)

**Summary:** Implemented `profile: host` (and an agent's `sandbox = "host"`) as a keyword meaning "run the ghost unsandboxed on the daemon host": `ghost_sandbox_pty`/`ghost_local_pty` gained an `unsandboxed` parameter computed from the session's `GhostConfig.sandbox_profile` via the new `ghost_unsandboxed` helper; `ghost_is_sandboxed` (skill staging) now skips staging for host-profile ghosts; `trial_ghost_config` clears the profile so a trial of a host runbook always stays in its trial sandbox; the workspace check exempts `host` from the dangling-reference errors on both agent and runbook sides and always warns that a configured `[sandbox.profile.host]` is never used (message contains "never used" and "unsandboxed"); docs updated in CLAUDE.md, README and `sre.toml`. All five named tests added; all acceptance criteria verified against real artifacts (AC1 empty output, AC2 `3 passed; 0 failed`, AC3 count 4, AC4 count 1, AC5 only `ghost_is_sandboxed` appears as a removed fn line, AC6 `0` non-ok result lines with 4654 passed/0 failed), and all three mutation checks each failed their named test once before restore.

**Notes for review:** AC5's `grep -c '^-.*fn [a-z_]*('` prints `1` (only `ghost_is_sandboxed`) rather than naming all three functions — `ghost_sandbox_pty` and `ghost_local_pty` were edited in place with signature changes that diff as in-place hunks, not removed-then-added function lines; I verified by eye and by `git diff 730f5d5c -- src/ | grep '^-' | grep fn` showing no other removed function line, so no function was deleted. Status left at `in-progress`; completion bookkeeping is the server's.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.20.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 14.07s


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
test gate_catches_a_chained_write ... ok
test gate_catches_an_abbreviated_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.45s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.20s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-0e36f5998d8cdd7e)
kill: (2064289): No such process
kill: (-2064963): No such process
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

- `CLAUDE.md` — +2 -0
- `README.md` — +3 -1
- `assets/prompts/sre.toml` — +2 -1
- `docs/dev/milestones/M49-sandbox-fitting/README.md` — +1 -1
- `docs/dev/milestones/M49-sandbox-fitting/phase-10b-runbook-host-profile.md` — +52 -1
- `src/daemon/executor/dispatch_skills.rs` — +16 -4
- `src/daemon/executor/fit_trial_ghost.rs` — +33 -2
- `src/daemon/executor/ghost_exec.rs` — +12 -3
- `src/daemon/executor/ghost_remote.rs` — +41 -10
- `src/daemon/executor/ghost_sandbox.rs` — +50 -9
- `src/daemon/workspace_check.rs` — +67 -1

**Commit:** 91a41a6fe94ba4932109d1fade5fddc4c4c84ffe

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-14

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** none
- **Calibration:** AC5's `grep -c '^-.*fn [a-z_]*('` matches only one-line signatures, so it named `ghost_is_sandboxed` but not the multi-line `ghost_sandbox_pty` / `ghost_local_pty`; a removed-function criterion should grep the `fn` name, not the signature line.

Reviewer re-runs (each from `bash -c '…'`, once):

- **Gates:** `cargo fmt --all -- --check` clean; `cargo clippy --all-targets --all-features -- -D warnings` clean; full `cargo test` — `grep 'test result' | grep -vc 'ok\.'` printed `0`, lib `test result: ok. 4476 passed; 0 failed; 10 ignored`; hygiene (16), layering (13) and doc_truth (14) passed. No hygiene allowlist change.
- **AC1:** prints nothing. **AC2:** `test result: ok. 3 passed; 0 failed`. **AC3:** `4`. **AC4:** `1` (`0` at 730f5d5c). **AC5:** the only removed `fn` line is `ghost_is_sandboxed`; the two predicates changed in place; no `#[test]` removed, five added. **AC6:** `0`.
- **Mutations** (each restored with `git checkout`, tree clean after):
  1. drop `&& !unsandboxed` → `test result: FAILED. 0 passed; 1 failed` (ghost_remote.rs:278).
  2. drop `gc.sandbox_profile = None;` → `test result: FAILED. 0 passed; 1 failed` (fit_trial_ghost.rs:193).
  3. drop the runbook-side `HOST_PROFILE` exemption → `test result: FAILED. 0 passed; 1 failed` (workspace_check.rs:504).
  - Extra: drop the agent-side exemption → the same test fails (workspace_check.rs:504).
- **Safety read:** the remote branch still runs before both predicates, and an unresolved `ssh_target` fails both, so it is refused whatever the profile; a non-`host` profile with the sandbox enabled still takes the sandbox branch; `run_trial_ghost` builds its config through `trial_ghost_config`; skill staging passes the same `ghost_unsandboxed` value to `ghost_sandbox_pty`; a profile name other than `host` that is not configured is still an `Error`.
- **Leak check:** nothing new under `~/.daemoneye` outside logs, run and index; `~/.config/sbx` absent. **Shim check:** `cargo test --lib` with the sbx shim on PATH: `ok. 4476 passed`, shim log 0 lines, `pgrep` count 0.
- **Nits (not bounced):** `dispatch_skills.rs` calls `ghost_config_for` twice where it could reuse `ghost`; the dangling-reference test carries a needless `[hosts.db01]` and its first runbook names the agent too; the edited `sre.toml` line runs past the file's wrap width.
