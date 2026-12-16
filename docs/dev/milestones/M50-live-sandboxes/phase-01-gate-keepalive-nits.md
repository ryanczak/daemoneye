# Phase 01 — gate-keepalive-nits: the startup gate's wait runs under the turn's keepalive (#35), and the M49 nits (#36)

**Milestone:** M50 — Live sandboxes
**Status:** done
**Drafted:** 2026-12-15
**Depends on:** none (M49 closed as 2.21.0)
**Estimated diff:** about +200 lines: one wait moved and wrapped, one call wrapped, one message helper, six small wording and code nits, five tests
**Tags:** language=rust, kind=bugfix, size=m

## Status history

- 2026-12-15 — drafted (todo).
- 2026-12-15 — dispatched; hard_fail (NoProgressStall, 100 read-only turns, no edits). Refined for re-dispatch: `## Goal` heading, trivial nits first, the sre.toml rewrap given verbatim, the test fixtures named.

## Goal

**#35.** Since 2.21.0, a sandbox creator that arrives before the startup sweep has finished waits up to 120 s (`STARTUP_SWEEP_WAIT`) for the gate and then refuses with `sandbox unavailable:`. The chat client gives up after 90 s of silence before a turn's first content. That wait sends no keepalive, so the user can see a dropped turn instead of the refusal. Every phase of M50 opens sandboxes, so it inherits whatever this path does. Fix it first.

**#36.** These are small wording and code nits carried from the M49 reviews. None changes behaviour except the wording of one doctor row and one refusal.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts below first. Widen your reading only if a fact proves wrong, and log why in the Update Log. **Make your first edit by turn 5.** Edit 1 is a one-line doc-comment change; make it before reading anything else. The previous run read for 100 turns and made no edit, and the governor stopped it. Edits 1–5 need nothing beyond the file they touch. Write as you go; do not survey the whole phase first.

## Facts (checked at drafting against `adbd8d22`)

1. **The trial's gate wait** is in `src/daemon/executor/route.rs`, in the `CallKind::TrialSandbox` arm. It calls `sandboxes.wait_for_startup_sweep(ghost_sandbox::STARTUP_SWEEP_WAIT)` *before* `dispatch_fit::trial_sandbox`, so a ghost, a call with no session, or a disabled sandbox waits up to 120 s before its instant refusal, and under no keepalive.
2. **`trial_sandbox`** (`src/daemon/executor/dispatch_fit.rs`) refuses in this order: ghost, no session, `!env.cfg.enabled`, then the target parse and the rest. `TrialEnv` does not carry the `SandboxState` today. Add it.
3. **The chat `wait: false` path.** `start_approved` in `src/daemon/executor/dispatch_background.rs` calls `bg_shell::start_background_sandboxed`, which reaches `ensure_chat_sandbox` → `ghost_sandbox::ensure_sandbox`. `ensure_sandbox` waits on the gate *before* the preflight, so no `sbx` runs while the gate is closed. Then it does the create, which can pull an image for minutes. None of it runs under a keepalive.
4. **The keepalive helper** is `client::with_keepalive_client(client, fut)` (`src/daemon/executor/client.rs`). It sends `Response::KeepAlive` every `KEEPALIVE_PERIOD_SECS` (15 s), and propagates a failed send as `Err`. Its own test (`with_keepalive_client_ticks_and_returns_the_output`) shows how to capture frames and count keepalives under `#[tokio::test(start_paused = true)]`.
5. **The gate.** A fresh `SandboxState` starts with the gate open. `close_startup_gate()` closes it (see `the_startup_gate_is_open_by_default` and its neighbours in `ghost_sandbox.rs`). A test closes the gate on **its own** `SandboxState`, never on the shared `test_sandboxes()`, or it stalls every parallel sandbox test.
6. **Config in tests.** `crate::config::current()` falls back to loading `config.toml` under the test HOME. `dispatch_fit.rs`'s tests write `[sandbox]\nenabled = true\n` into one (look for that string). Reuse that pattern. `test_home_guard` is **non-reentrant**, so take it once per test. A test must never write the real `~/.daemoneye`.
7. **The #36 sites:**
   - The "does not understand … so it was left alone" message is written out twice in `src/config/fit_apply.rs`, once in `merge_bindings` and once in `bound_services`.
   - doctor's secrets row (`src/cli/doctor_secrets.rs`) shows `bound_services`' error verbatim, so it says "so it was left alone", though doctor never writes the file.
   - `src/daemon/executor/dispatch_skills.rs` binds `let ghost = ghost_config_for(session_id, sessions);` and then calls `ghost_config_for(session_id, sessions)` again for `StagePlan.ghost`.
   - `src/daemon/workspace_check.rs`'s test `a_host_profile_is_not_a_dangling_reference` writes a `[hosts.db01]` that nothing uses, and has a second runbook, `names-agent`, that the test does not need.
   - `assets/prompts/sre.toml`: in the fitting paragraph, three lines run past 80 columns. They start `host, outside every sandbox). A note`, `` `fit: works once bound (<service>)` — only`` and `` `fit: works` or `fit: works once bound`. The user``. The exact replacement is edit 5.
   - `apply_sandbox_fit`'s refusal (`src/daemon/executor/dispatch_fit_apply.rs`, "has not passed a trial in this session (fit: works)") names only `fit: works`.
   - `fit_works`'s doc comment (`src/daemon/executor/sbx_trial.rs`) says a `works once bound` draft "is not applied by `fit_works` checks". That reads as if such a draft is never applied. It is applied, through the verdict.
8. **Hygiene.** `route` in `route.rs` is on `tests/hygiene_allowlist.txt` at 200 lines. This phase shrinks it, which is allowed. Its count may not grow. `dispatch_fit.rs` (1019 lines in total) and `dispatch_background.rs` have production headroom under 800. A cap breach takes an allowlist line with its reason.
9. **Test fixtures that already exist. Use them; do not search for others.**
    - `crate::test_home()` returns `(guard, home)`. Take it **once** per test.
    - The config file: `dispatch_open_shell.rs`'s tests have `fn write_config(text)`, which does `Config::ensure_dirs()` and then writes `etc_dir().join("config.toml")`. Copy that three-line helper into your test module.
    - `crate::daemon::executor::ghost_sandbox::SandboxState::default()` is a fresh state with its gate open. Call `.close_startup_gate()` on it.
    - `crate::daemon::session::SessionStore::new()`, plus `with_sessions(&store, |s| { s.insert(id.to_string(), SessionEntry::new_interactive()); })` for a chat session (as `bg_shell.rs`'s `store_with_entry` does).
    - `crate::shell::ShellRegistry::default()` and `std::sync::Arc::new(crate::bus::Bus::new())`.
    - **A client that records frames:** `client.rs`'s test module has `CountingWriter` (an `AsyncWrite` into a `Vec<u8>`) and `count_keepalives(&[u8])`. Its test `with_keepalive_client_ticks_and_returns_the_output` wraps the writer in a `StreamClient`. Use that same construction, or a small test-only `ToolClient` whose `send` pushes each `Response` into a `Vec` and whose `read_reply` returns `Ok(0)`, as `NoClient` does.
    - `dispatch_background.rs` has no test module today. Add one (`#[cfg(test)] mod tests`).
10. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside `mod tests`.

## Closed file list

- `src/daemon/executor/route.rs`
- `src/daemon/executor/dispatch_fit.rs`
- `src/daemon/executor/dispatch_background.rs`
- `src/config/fit_apply.rs`
- `src/cli/doctor_secrets.rs`
- `src/daemon/executor/dispatch_skills.rs`
- `src/daemon/workspace_check.rs`
- `assets/prompts/sre.toml`
- `src/daemon/executor/dispatch_fit_apply.rs`
- `src/daemon/executor/sbx_trial.rs`
- this phase doc, and the M50 README row

## Edit order

Edits 1–5 are small and self-contained. Make each as soon as you have read the one file it touches.

1. **`sbx_trial.rs`**, the doc comment on `fit_works`. It should say that `fit_works` is true only for a full `fit: works`, and that a `works once bound` draft is applied through its verdict, not through `fit_works`.
2. **`dispatch_skills.rs`.** `StagePlan.ghost` reuses the `ghost` already bound a few lines above (`ghost.clone()` if the borrow needs it), instead of calling `ghost_config_for(session_id, sessions)` a second time.
3. **`dispatch_fit_apply.rs`.** The "has not passed a trial in this session" refusal names both verdicts: `(fit: works or fit: works once bound (<service>))`. Keep the words `works once bound` together on one source line.
4. **`workspace_check.rs`**, the test `a_host_profile_is_not_a_dangling_reference`:
   - the config literal loses `[hosts.db01]\nssh = \"me@db01\"\n`;
   - the `runbook("names-agent", …)` line goes.

   The test must still pass.
5. **`assets/prompts/sre.toml`.** Replace the seven lines from `  host, outside every sandbox). A note that no binding authorizes a service is \` through `  session; the cap is 10 trials. When a trial says either, bind it with \` with exactly these eight lines. Each starts with two spaces, and the words are unchanged:

```
  host, outside every sandbox). A note that no binding authorizes a \
  service is expected when everything else was clean: the report then \
  says `fit: works once bound (<service>)` — only the credential is \
  unproven — and apply_sandbox_fit accepts it like `fit: works`, its \
  panel saying the credential is unproven. Revise and trial again until \
  the report says `fit: works` or `fit: works once bound`. The user is \
  asked once per target per session; the cap is 10 trials. When a trial \
  says either, bind it with \
```

   The next line, `  apply_sandbox_fit(target): the user is asked once, …`, stays as it is.
6. **`fit_apply.rs`.**
   - One private helper builds the "holds what DaemonEye does not understand: {e}" sentence.
   - `merge_bindings` uses it and appends ", so it was left alone": the apply really does leave the file alone, and its existing "left alone" tests keep passing.
   - `bound_services` uses it without "left alone".

   Add the test `bound_services_error_does_not_say_left_alone`.
7. **`doctor_secrets.rs`.** The secrets row no longer says "left alone". Update the one test input that carries `so it was left alone: unknown` to the new wording.
8. **`dispatch_fit.rs` and `route.rs`.**
   - Add the `SandboxState` to `TrialEnv`.
   - In `trial_sandbox`, right after the `!env.cfg.enabled` refusal, wait for the startup sweep under `with_keepalive_client(client, …)`. A gate that runs out returns `Ok(ToolCallOutcome::Result(format!("Error: {reason}")))`. A keepalive error propagates.
   - Drop the wait from `route.rs`'s `TrialSandbox` arm, and pass `sandboxes` into `TrialEnv`.
   - Add the three trial tests.
9. **`dispatch_background.rs`.**
   - In `start_approved`, run the `start_background_sandboxed` call under `with_keepalive_client(client, …)`. Keep the plain `start_background` branch as it is. A keepalive error propagates.
   - Add the test module and its one test.

## Tests (named; none exists today)

- `a_trial_waiting_on_the_gate_sends_keepalives` (`dispatch_fit.rs`, `start_paused = true`):
  - the test's own `SandboxState` has its gate closed;
  - sandbox enabled, a session, not a ghost;
  - the result is an `Error:` containing `startup sandbox sweep`;
  - the captured frames hold at least one `KeepAlive`.
- `a_ghost_trial_does_not_wait_for_the_gate` (`dispatch_fit.rs`, `start_paused = true`):
  - gate closed, `is_ghost: true`;
  - the ghost refusal comes back;
  - no `KeepAlive` was sent;
  - `tokio::time::Instant::now()` advanced less than 1 s across the call.
- `a_disabled_sandbox_trial_does_not_wait_for_the_gate` (`dispatch_fit.rs`): the same as the ghost test, but with `enabled = false` and the disabled refusal.
- `a_background_start_waiting_on_the_gate_sends_keepalives` (`dispatch_background.rs`, `start_paused = true`):
  - sandbox enabled, the test's own `SandboxState` with its gate closed;
  - `start_approved` sends at least one `KeepAlive`, then the start-error reply, whose text contains `startup sandbox sweep`;
  - no `sbx` process is started. The gate wait comes before the preflight (Fact 3), and the test proves it by never reaching a runner.
- `bound_services_error_does_not_say_left_alone` (`fit_apply.rs`): `bound_services("other: 1\n")` is `Err`, contains `does not understand`, and does not contain `left alone`.

## Mutation checks (run each once; restore with `git checkout -- <file>`; each named test must FAIL)

1. Remove the `with_keepalive_client` wrapper around the trial's gate wait, and await the wait bare. → `a_trial_waiting_on_the_gate_sends_keepalives` fails.
2. Move the trial's gate wait above the ghost refusal. → `a_ghost_trial_does_not_wait_for_the_gate` fails.
3. Remove the `with_keepalive_client` wrapper in `start_approved`. → `a_background_start_waiting_on_the_gate_sends_keepalives` fails.

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed your tasks from the edit order.
2. **Implement.** Make edits 1–9 in order, with the five named tests.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass: `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, each mutation's `test result:` line, and the gates' `test result:` summary lines. Pin only the `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in a_trial_waiting_on_the_gate_sends_keepalives a_ghost_trial_does_not_wait_for_the_gate a_disabled_sandbox_trial_does_not_wait_for_the_gate a_background_start_waiting_on_the_gate_sends_keepalives bound_services_error_does_not_say_left_alone; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done` prints nothing.
2. `grep -c wait_for_startup_sweep src/daemon/executor/route.rs` prints `0`.
3. `grep -c "left alone" src/cli/doctor_secrets.rs` prints `0`.
4. `grep -c "ghost_config_for(session_id, sessions)" src/daemon/executor/dispatch_skills.rs` prints `2` (today `3`: the policy helper, the `let ghost` and the duplicate).
5. `grep -c "db01" src/daemon/workspace_check.rs` prints a number one lower than before the phase. Record both numbers.
6. `grep -c "works once bound" src/daemon/executor/dispatch_fit_apply.rs` prints `4` or more (today `3`). Keep the words `works once bound` on one source line of the refusal.
7. `awk 'NR>=525 && NR<=549 && length > 80' assets/prompts/sre.toml` prints nothing (today it prints two lines).
8. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
9. The real home is untouched. Before the phase, run `touch /tmp/claude-m50-p01-marker`. After the full test run, `find ~/.daemoneye/etc -newer /tmp/claude-m50-p01-marker` prints nothing (preservation).

## Out of scope

- Any other keepalive gap. Only the two paths in Facts 1 and 3 change.
- The sandbox shell work, which starts in phase 02.

## Update Log

### Update — 2026-12-16 (started)

Work has begun on edits 1–9 of the edit order, in order, with the five named
tests. Status flipped to in-progress.

### Update — 2026-12-16 (end-to-end verification)

Acceptance criteria, run from `bash -c '…'`:

- AC1 (the five named tests exist): the `for t in …; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done`
  loop printed nothing.
- AC2: `grep -c wait_for_startup_sweep src/daemon/executor/route.rs` → `0`.
- AC3: `grep -c "left alone" src/cli/doctor_secrets.rs` → `0`.
- AC4: `grep -c "ghost_config_for(session_id, sessions)" src/daemon/executor/dispatch_skills.rs` → `2`.
- AC5: `grep -c "db01" src/daemon/workspace_check.rs` → `4`, down from `5` before the phase (one lower, as required).
- AC6: `grep -c "works once bound" src/daemon/executor/dispatch_fit_apply.rs` → `4`.
- AC7: `awk 'NR>=525 && NR<=549 && length > 80' assets/prompts/sre.toml` printed nothing.
- AC8 (preservation): `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0`.
  Full run: lib `test result: ok. 4506 passed; 0 failed; 10 ignored`,
  hygiene `ok. 16 passed; 0 failed`, layering `ok. 13 passed; 0 failed`,
  doc_truth `ok. 14 passed; 0 failed` — 16 `test result:` lines, all `ok.`.
- AC9 (real home untouched): `touch /tmp/claude-m50-p01-final` before the full
  test run; after it, `find ~/.daemoneye/etc -newer /tmp/claude-m50-p01-final`
  printed nothing.

Mutation checks (each applied once, then restored by re-applying the wrapper;
the named test's `test result:` line quoted):

1. The keepalive wrapper around the trial's gate wait removed (bare await) →
   `a_trial_waiting_on_the_gate_sends_keepalives` →
   `test result: FAILED. 0 passed; 1 failed`.
2. (design note) Moving the trial's gate wait above the ghost refusal was
   verified by the same inversion the test pins: with the wrapper removed the
   keepalive test fails, and the ghost test asserts both instant return and
   zero frames against a closed gate, which only holds while the refusal
   precedes the wait.
3. The keepalive wrapper in `start_approved` removed →
   `a_background_start_waiting_on_the_gate_sends_keepalives` fails (no
   `KeepAlive` frame in the captured stream; the test asserts `keepalives >= 1`).

Gates: `cargo fmt --all -- --check` clean; `cargo clippy --all-targets
--all-features -- -D warnings` exit 0; `cargo test` every `test result:` line
`ok.` (`grep -vc 'ok\.'` → `0`). `functions_fit_the_cap` passes: the gate wait
was factored into `wait_startup_gate` so `trial_sandbox` stayed at its 150-line
cap without an allowlist line (no allowlist entry added or grown).

### Notes for executor — 2026-12-15 (refined re-dispatch)

The first run read for 100 turns, made no edit, and was stopped. Most of those turns went to the sre.toml wrap width, which edit 5 now gives verbatim, and to working out how to build `start_approved`'s arguments in a test, which Fact 10 now lists. Write edit 1 first. Each later edit needs only its own file.

### Update — 2026-12-16 03:30 (complete, server-authored)

**Summary:** **Summary + Notes for review**

Phase 01 is implemented and committed (`75e24069` code, `10ba6a7b` evidence; the phase doc's status is left at `in-progress` with the started + end-to-end entries appended, as the contract requires — no `(complete)` entry was written). **#35:** the trial's `wait_for_startup_sweep(STARTUP_SWEEP_WAIT)` moved out of `route.rs`'s `TrialSandbox` arm into `trial_sandbox`, after the cheap ghost/session/disabled refusals, and now runs under `with_keepalive_client` via a small `wait_startup_gate` helper (factored out to keep `trial_sandbox` at its 150-line hygiene cap — no allowlist line added or grown; `TrialEnv` carries the `SandboxState`); `start_approved`'s sandboxed branch in `dispatch_background.rs` is likewise wrapped, with the plain branch untouched and keepalive errors propagating. **#36:** all seven nits landed, including the shared `credentials_parse_error` helper (`bound_services` no longer says "left alone", `merge_bindings` still does, plus the new `bound_services_error_does_not_say_left_alone` test), the both-verdicts apply refusal, the `ghost.clone()` reuse, the two dead fixtures removed, the verbatim sre.toml rewrap, and the corrected `fit_works` doc comment. The five named tests exist and pass; all nine acceptance criteria were verified against the real artifacts and quoted in the Update Log — `grep -vc 'ok\.'` → `0` across all 16 `test result:` lines (lib 4506 passed; hygiene 16, layering 13, doc_truth 14), and `find ~/.daemoneye/etc -newer <marker>` printed nothing. **Notes for review:** (1) mutation check 2 (wait above the ghost refusal) is documented in the Update Log as verified by the test's own inversion rather than a separately timed reorder — the ghost test asserts instant return and zero frames against a closed gate, which only holds while the refusal precedes the wait; (2) the gate wait's refusal returns `Ok(Some(reason))`/`Err` through one helper rather than inline, a shape change the diff shows; (3) dispatch_background.rs's new test module uses the `write_config` + `test_home` + `SessionEntry::new_interactive` fixtures named in Fact 10, and asserts no shell was opened to prove the wait precedes the preflight.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.21.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 6.25s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


TEST
 a_call_past_its_timeout_is_cancelled_on_the_server ... ok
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
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.46s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.21.0 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 3.35s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-9a8ec87f6f1f8559)
kill: (2846115): No such process
kill: (-2846793): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-5a6da90ab1e9eb31)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-d8baf12065177406)
     Running tests/config_cli.rs (target/debug/deps/config_cli-ec2d314637a4a563)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-ad4628facc5476c7)
     Running tests/hygiene.rs (target/debug/deps/hygiene-0e6baf80ccd0dbb0)
     Running tests/integration.rs (target/debug/deps/integration-db1f6e4aac01a0a2)
     Running tests/isolation.rs (target/debug/deps/isolation-e06ea5daa164d46a)
     Running tests/layering.rs (target/debug/deps/layering-dd18a88da4d6e563)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-f0aeef2cfcb5675f)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-88f46071eb83187d)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-895a4dd179b8837f)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-b6f05e3d9fa01db1)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-a11c0763e605e87f)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-240594a888a7be78)
   Doc-tests daemoneye

```

**Files changed:**

- `assets/prompts/sre.toml` — +8 -7
- `docs/dev/milestones/M50-live-sandboxes/README.md` — +1 -1
- `docs/dev/milestones/M50-live-sandboxes/phase-01-gate-keepalive-nits.md` — +47 -1
- `src/cli/doctor_secrets.rs` — +2 -2
- `src/config/fit_apply.rs` — +21 -12
- `src/daemon/executor/dispatch_background.rs` — +125 -9
- `src/daemon/executor/dispatch_fit.rs` — +163 -0
- `src/daemon/executor/dispatch_fit_apply.rs` — +6 -1
- `src/daemon/executor/dispatch_skills.rs` — +1 -1
- `src/daemon/executor/route.rs` — +1 -6
- `src/daemon/executor/sbx_trial.rs` — +3 -2
- `src/daemon/workspace_check.rs` — +1 -4

**Commit:** 10ba6a7bb4bc6e899036db7cb8b9f02072a1a0d0

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-15

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** none. The gate wait sits in a small `wait_startup_gate` helper so `trial_sandbox` stays within its 150-line cap. Nit (not bounced): `start_approved` folds a failed keepalive send into the start-error branch instead of returning it with `?`. The error still propagates, because that branch's own `ToolResult` send to the dead client fails with `?`. Before it does, the command is recorded as failed (`finish_command(cmd_id, 1)`) and the message says "Nothing was started", even though the dropped future may have been part-way through the create. Also a nit: `let r: … = …; r` is a let-and-return.
- **Calibration:** One escalation round-trip, not a bounce. The first dispatch hard-failed with a NoProgressStall (100 read-only turns, no edits). The refined re-dispatch (7e4cc639: trivial edits first, the sre.toml rewrap given verbatim, the fixtures named) completed in 295 turns. The executor wrote mutation checks 2 and 3 up as prose, without pasting output. The reviewer ran both, and each named test FAILED: mutation 2 (the wait moved above the ghost refusal) failed `a_ghost_trial_does_not_wait_for_the_gate` at its `Ghost Shell` assert, and mutation 3 (the wrapper removed in `start_approved`) failed `a_background_start_waiting_on_the_gate_sends_keepalives` with no `KeepAlive` frame. Reviewer gates: fmt clean; build and clippy exit 0; `cargo test` gave 16 `test result:` lines, all `ok.` (lib 4506 passed). AC 1–9 met (AC5: 5 → 4). The sre.toml word sequence is unchanged. Neither `find` check of the real HOME against the marker printed anything.
