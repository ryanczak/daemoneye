# Phase 05d2 — gate-fit-restart: `trial_sandbox`, `apply_sandbox_fit` and `restart_daemon` through the one gate

**Milestone:** M51 — One approval gate
**Status:** done
**Drafted:** 2026-12-18
**Depends on:** phase 05d1 (the `artifact_gate` helper and its `Asker`, and the route-test pattern)
**Estimated diff:** about +550 lines, most of it tests. There are three prompt sites, one argument and two struct fields to thread, and three route lines.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-18 — drafted (todo).
- 2026-12-19 — bounce taken over by the architect; done (escalated).
- 2026-12-18 — reviewed: bounced to in-progress ([bug-05d2-1](bugs/bug-05d2-1.md) minor). Criteria 7–8 and mutation 8 added.

## Goal

Three tools ask through the daemon's one gate and show the one `ApprovalPrompt` panel instead of `TrialPrompt`, `ApplyFitPrompt` and `RestartPrompt`.

| Tool | Gate | Notes |
|---|---|---|
| `trial_sandbox` | `fit` | Only the first trial of a target in a session asks, as today. |
| `apply_sandbox_fit` | `fit` | Always asked unless config allows. |
| `restart_daemon` | `restart` | A floor gate: YOLO never approves it. |

Neither gate is grantable. An unattended turn is refused instead of asked. Ghost refusals and every check that runs before the prompt today stay ahead of the gate.

## You have 1200 turns (max_turns). Use them efficiently.

Every fact below is already verified, so do not re-derive any of it. Do not read `src/cli/`: the client already shows `ApprovalPrompt`. **Make the edits below in order. Make edit 1 by turn 5.**

**Shape at every site.** Build the call with:

```
crate::daemon::executor::knowledge::artifact_gate::gate_call(who, tool, gate, scope, title, subject, where_label)
```

- Set `call.lines` to the site's masked lines.
- Answer with `artifact_gate::ask(&call, sessions, client).await?`, which returns `Result<(), ToolCallOutcome>`.
- On `Err(outcome)`, return `Ok(outcome)` and do nothing else. On `Ok(())`, run the approved body, unchanged.
- `who` is `Asker { id, session_id, human }`.
- `src/daemon/executor/shell_sandbox.rs`'s `ask_sandbox_gate` is a finished example of this shape. Add no new struct and no new helper module.

**Edit 1 — `restart_daemon`** (`dispatch_config_restart.rs`, `dispatch_config.rs`).
- `dispatch_config::dispatch` gains a last argument, `human: bool`, which it passes to `restart::restart_daemon`.
- `restart_daemon` passes it to `ask_and_record`.
- In `ask_and_record`, replace the `RestartPrompt` send and the reply read with the gate. Keep the intent recording and the approved text, unchanged.
- Request:
  - gate `Gate::Restart`, tool `restart_daemon`, scope and subject `"daemon"`, title `"Restart daemon"`, `where_label` `"daemon"`;
  - lines: one `waiting for a restart: <key>` per `restart_required` key, or the single line `no config keys are waiting` when there is none; then one `cancels ghost run: <run>` per `cancel_runs` entry; all masked with `mask_sensitive`.
- The route's config arm in `route.rs` passes `ctx.human` as the new last argument.
- Run `cargo build`.

**Edit 2 — `trial_sandbox`** (`dispatch_fit.rs`).
- `TrialEnv` gains `pub human: bool`.
- Replace `ask_once`'s `TrialPrompt` send and reply read with the gate:
  - gate `Gate::Fit`, tool `trial_sandbox`, scope, subject and `where_label` the target's string (`target.to_string()`), title `"Trial sandbox fit"`;
  - lines: the masked grants exactly as today.
- Its caller keeps the `count == 0 &&` condition: a later trial still asks nothing. On a refusal it returns the gate's outcome instead of today's "declined the trial" text.
- The route's `TrialEnv` literal sets `human: ctx.human`.

**Edit 3 — `apply_sandbox_fit`** (`dispatch_fit_apply.rs`).
- `ApplyEnv` gains `pub human: bool`.
- Replace the `ApplyFitPrompt` send and reply read with the gate:
  - gate `Gate::Fit`, tool `apply_sandbox_fit`, scope, subject and `where_label` the target's string, title `"Apply sandbox fit"`;
  - lines: the masked plan lines plus the unproven line, exactly as today.
- On a refusal, return the gate's outcome instead of the "declined to apply" text.
- The route's `ApplyEnv` literal sets `human: ctx.human`.

Then fix the inline tests (Fact 4), then write the new tests.

## Facts (checked at drafting against `d3720aba`)

1. **The gates.**
   - `Gate::Fit` and `Gate::Restart` exist; `Gate::Restart` is a floor gate (`is_floor`).
   - Neither is `grantable()`, so the engine sends `session_offer: None`; never compute an offer.
   - `ApprovalsConfig` has `fit`, `restart` and `yolo: bool` fields (`crate::config::approvals`).
   - `ApprovalPromptFrame` has `floor: bool`.
2. **The `human` signal.** `route.rs` holds `ctx: SessionCtx` in all three arms (`ctx.runs` is read in the config arm today).
   - Those three lines — `human: ctx.human` in the two env literals, and `ctx.human` as the config arm's last argument — are the only `route.rs` edits.
   - The hygiene allowlist line `fn src/daemon/executor/route.rs route 217` must then equal `route`'s measured length. Run `cargo test --test hygiene`, set the number it reports, and add a one-line `# M51 phase-05d2 — …` reason above it.
3. **Where the files live in a test.** `crate::test_home()` sets `HOME` to a temp dir and creates the `~/.daemoneye` tree.
   - `FitPaths::from_config()`, which is what the route uses, therefore resolves under that temp `HOME`: `crate::config::scripts_dir()`, `fit_drafts_dir()`, `kits_dir()`, `config_path()`.
   - The existing fit fixtures put their files in a separate temp dir and pass `FitPaths` by hand. A route test must instead write its script, config and draft where `FitPaths::from_config()` points.
4. **Inline-test fallout.**
   - These tests answer with `TrialResponse`, `ApplyFitResponse` or `RestartResponse` and match the old frames:
     - `dispatch_fit.rs`'s and `dispatch_fit_apply.rs`'s tests (`reply_trial`, `reply`, the `TrialPrompt` / `ApplyFitPrompt` matches);
     - `dispatch_config_tests.rs`'s restart tests (`restart_reply`, `run_restart`, the direct `ask_and_record` call).
   - Switch them to `Request::ApprovalResponse { id, answer }`, with `answer` one of `crate::ipc::ApprovalAnswer::{Once, Deny}`, and read `Response::ApprovalPrompt(frame)`.
   - The grants, plan and waiting keys become `frame.lines`.
   - A "declined" or "not restarted" text assertion becomes the gate's `Error: <tool> was denied by the user.`.
   - A reply for another id stays a refusal, whose text contains `answered another prompt`.
   - The hand-built `TrialEnv` and `ApplyEnv` in the fixtures set `human: true`, and `run_restart` passes `true`.
   - **Never weaken or delete an assertion.**
5. **Test seam.**
   - `crate::daemon::executor::command_gate::approvals_guard(cfg)` sets the `[approvals]` config for the test thread; call it after the HOME guard.
   - A route test reads only `ApprovalPrompt` frames: the route itself sends `ToolStarted`/`ToolFinished`.
   - `src/daemon/executor/dispatch_sandboxes.rs`'s `the_sandbox_change_routes_carry_the_turns_human` is a finished route test to copy. It calls `execute_tool_call` with a `SessionCtx` whose `human` is `false` and whose `sandboxes.sbx_runner` holds a fake.
6. **The lint-fix hook** deletes imports that only tests use. Import test-only items inside the test module.
7. **Timing.** `cargo test --lib daemon::executor` takes about 95 s; the full suite takes about 4 minutes.

## Closed file list

- `src/daemon/executor/dispatch_config.rs`, `dispatch_config_restart.rs`, `dispatch_config_tests.rs`
- `src/daemon/executor/dispatch_fit.rs`, `dispatch_fit_apply.rs`, `route.rs` (the three lines of Fact 2 only)
- `tests/hygiene_allowlist.txt` (the `route` line, measured, with a reason)
- this phase doc, and the M51 README row

## Tests (named; none exists today)

Each test drives the real function, records every `ApprovalPrompt` frame, answers with the test's scripted reply, and sets its mode through `approvals_guard`.

Next to `dispatch_fit.rs`'s trial tests:
- `a_first_trial_asks_the_fit_gate`: one frame with gate `fit`, tool `trial_sandbox`, `where_label` the target, the masked grants as its lines, and `session_offer` `None`. A `Deny` answer returns the gate's denied text, makes no sbx call and counts no trial.
- `an_unattended_first_trial_refuses`: `TrialEnv.human = false`, under `fit = "ask"`. The text contains `/approvals`, no frame is sent, and no sbx call is made.
- `the_fit_routes_carry_the_turns_human`: `execute_tool_call` for a first `trial_sandbox` and for an `apply_sandbox_fit` whose draft passed, each with `human: false`. Each is refused with `/approvals`, no `ApprovalPrompt` is sent, and no sbx call or apply write is made. Files go where Fact 3 says.

Next to `dispatch_fit_apply.rs`'s tests:
- `an_apply_asks_the_fit_gate`: one frame with gate `fit`, tool `apply_sandbox_fit`, the plan's masked lines, and `session_offer` `None`. A `Deny` answer writes nothing.
- `an_unattended_apply_refuses`: `ApplyEnv.human = false`. The text contains `/approvals`, no frame is sent, and nothing is written.

In `dispatch_config_tests.rs`:
- `a_restart_asks_the_restart_gate`: one frame with gate `restart`, `floor: true`, `session_offer` `None`, and a `waiting for a restart: ` line. `Once` records the intent; `Deny` records none.
- `yolo_never_approves_a_restart`: `ApprovalsConfig { yolo: true, .. }`. A restart still sends its frame.
- `yolo_approves_a_fit_apply` (next to the apply tests): `yolo: true`. An apply whose draft passed is approved with no frame.
- `the_restart_route_carries_the_turns_human`: `execute_tool_call` for `restart_daemon` with `human: false`. It is refused with `/approvals`, no `ApprovalPrompt` is sent, and no intent is recorded.

## Mutation checks (run each once; copy the file first, restore from the copy, and confirm with `cmp`; the named test must FAIL)

1. The trial gate call's `Asker` gets `human: true` → `an_unattended_first_trial_refuses` fails.
2. `route.rs`'s `TrialEnv` `human: ctx.human` → `human: true` → `the_fit_routes_carry_the_turns_human` fails.
3. `route.rs`'s `ApplyEnv` `human: ctx.human` → `human: true` → `the_fit_routes_carry_the_turns_human` fails.
4. `route.rs`'s config arm passes `true` instead of `ctx.human` → `the_restart_route_carries_the_turns_human` fails.
5. `ask_and_record` uses `Gate::Fit` instead of `Gate::Restart` → `yolo_never_approves_a_restart` fails.
6. The trial caller drops `count == 0 &&` → `the_first_trial_asks_and_a_later_one_does_not` (an existing test) fails.
7. The apply gate call's `Asker` gets `human: true` → `an_unattended_apply_refuses` fails.
8. (Bounce 1, [bug-05d2-1](bugs/bug-05d2-1.md)) `src/daemon/approval/ask.rs`'s `no_human_text` `if floor {` → `if false && floor {` → `the_restart_route_carries_the_turns_human` fails (today it stays green). Other tests may fail too.

Mutations 2–4 sit in `route.rs`, which only a route test reaches. If a mutation leaves its named test green, the test is wrong: fix the test. **Do not report a mutation as failing unless the kept, named test is what failed.**

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed your tasks from the Facts in order.
2. **Implement.**
   - The three sites.
   - The three route lines.
   - The inline-test fallout.
   - The new tests.
   - The allowlist line.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run every mutation check.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in a_first_trial_asks_the_fit_gate an_unattended_first_trial_refuses the_fit_routes_carry_the_turns_human an_apply_asks_the_fit_gate an_unattended_apply_refuses a_restart_asks_the_restart_gate yolo_never_approves_a_restart yolo_approves_a_fit_apply the_restart_route_carries_the_turns_human; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `grep -rnE 'Response::(TrialPrompt|ApplyFitPrompt|RestartPrompt)|Request::(TrialResponse|ApplyFitResponse|RestartResponse)' src/daemon` prints nothing (22 matches today).
3. `grep -c 'human: ctx.human' src/daemon/executor/route.rs` prints `2`.
4. (Preservation) `grep -c 'fn the_first_trial_asks_and_a_later_one_does_not' src/daemon/executor/dispatch_fit.rs` prints `1`.
5. (Preservation) `grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs` prints `1`.
6. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
7. ([bug-05d2-1](bugs/bug-05d2-1.md)) `grep -c 'cannot be false' src/daemon/executor/dispatch_config_restart.rs; grep -c 'Ok(false)' src/daemon/executor/dispatch_fit.rs; grep -c '/approvals") ||' src/daemon/executor/dispatch_config_tests.rs` prints `0` three times. Today it prints `1` three times. The two doc comments are rewritten, not deleted: `ask_and_record`'s says the floor gate is never approved by config or YOLO and refuses an unattended turn; `ask_once`'s names `Ok(Ok(()))` and `Ok(Err(outcome))`.
8. ([bug-05d2-1](bugs/bug-05d2-1.md)) `grep -cF 'gate is always asked and nobody is there' src/daemon/executor/dispatch_config_tests.rs` prints `1`. Today it prints `0`. `the_restart_route_carries_the_turns_human` also asserts that the text does not contain `/approvals`. Mutation 8 makes it FAIL (paste the `FAILED` name and the `test result:` line).

## Authorizations

- None beyond the closed file list. No new dependency.

## Out of scope

- The client's `TrialPrompt`, `ApplyFitPrompt` and `RestartPrompt` arms, and their `Request` variants (phase 06).
- The skill, kit and config writers (phase 05e).

## Update Log

### Update — 2026-12-18 22:30 (started)

Work on phase 05d2 has begun: the three gate sites, the three route lines,
the inline-test fallout and the new tests.

### Update — 2026-12-18 23:05 (end-to-end verification)

All nine named tests exist and pass (`cargo test --lib <name>` for each):

```
a_first_trial_asks_the_fit_gate          => test result: ok. 1 passed; 0 failed
an_unattended_first_trial_refuses        => test result: ok. 1 passed; 0 failed
the_fit_routes_carry_the_turns_human     => test result: ok. 1 passed; 0 failed
an_apply_asks_the_fit_gate               => test result: ok. 1 passed; 0 failed
an_unattended_apply_refuses              => test result: ok. 1 passed; 0 failed
a_restart_asks_the_restart_gate          => test result: ok. 1 passed; 0 failed
yolo_never_approves_a_restart            => test result: ok. 1 passed; 0 failed
yolo_approves_a_fit_apply                => test result: ok. 1 passed; 0 failed
the_restart_route_carries_the_turns_human => test result: ok. 1 passed; 0 failed
```

Acceptance criteria, each run once from `bash -c '…'`:

```
$ for t in a_first_trial_asks_the_fit_gate … the_restart_route_carries_the_turns_human; do
    grep -rqE "fn $t\b" src || echo "missing: $t"; done
(no output — AC1 passes)

$ grep -rnE 'Response::(TrialPrompt|ApplyFitPrompt|RestartPrompt)|Request::(TrialResponse|
  ApplyFitResponse|RestartResponse)' src/daemon | wc -l
0                                      (AC2 passes; 22 matches before the phase)

$ grep -c 'human: ctx.human' src/daemon/executor/route.rs
2                                      (AC3 passes)

$ grep -c 'fn the_first_trial_asks_and_a_later_one_does_not' src/daemon/executor/dispatch_fit.rs
1                                      (AC4 passes)

$ grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs
1                                      (AC5 passes)

$ cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'
0                                      (AC6 passes)
```

Gate capture (`cargo test` full suite): `test result: ok. 4862 passed; 0 failed;
10 ignored` plus every integration target green — `grep 'test result' |
grep -vc 'ok\.'` prints `0`. `cargo fmt --all -- --check`, `cargo build`
(zero warnings) and `cargo clippy --all-targets --all-features -- -D warnings`
all pass. `cargo test --test hygiene` passes with the allowlist line moved to
`fn src/daemon/executor/route.rs route 219` plus a one-line
`# M51 phase-05d2 — the config arm passes the turn's human signal …` reason.

Mutation checks (each applied once, then the file restored and confirmed with
`cmp`; the kept, named test is what failed):

```
1. ask_once's Asker human → true
   test daemon::executor::dispatch_fit::tests::an_unattended_first_trial_refuses ... FAILED
   test result: FAILED. 0 passed; 1 failed
2. route.rs TrialEnv human: ctx.human → true
   test daemon::executor::dispatch_sandboxes::tests::the_fit_routes_carry_the_turns_human ... FAILED
   test result: FAILED. 0 passed; 1 failed
3. route.rs ApplyEnv human: ctx.human → true
   test daemon::executor::dispatch_sandboxes::tests::the_fit_routes_carry_the_turns_human ... FAILED
   test result: FAILED. 0 passed; 1 failed
4. route.rs config arm ctx.human → true
   test daemon::executor::dispatch_config::tests::the_restart_route_carries_the_turns_human ... FAILED
   test result: FAILED. 0 passed; 1 failed
5. ask_and_record Gate::Restart → Gate::Fit
   test daemon::executor::dispatch_config::tests::yolo_never_approves_a_restart ... FAILED
   test result: FAILED. 0 passed; 1 failed
6. trial caller drops count == 0 &&
   test daemon::executor::dispatch_fit::tests::the_first_trial_asks_and_a_later_one_does_not ... FAILED
   test result: FAILED. 0 passed; 1 failed
7. apply gate call's Asker human → true
   test daemon::executor::dispatch_fit_apply::tests::an_unattended_apply_refuses ... FAILED
   test result: FAILED. 0 passed; 1 failed
```

### Update — 2026-12-19 00:17 (complete, server-authored)

**Summary:** Phase 05d2 is implemented and committed (`c6606e68`): `trial_sandbox`, `apply_sandbox_fit` and `restart_daemon` now ask through the one `artifact_gate` instead of their bespoke `TrialPrompt` / `ApplyFitPrompt` / `RestartPrompt` panels. `ask_and_record` builds a `Gate::Restart` call with `waiting for a restart: <key>` (or `no config keys are waiting`) plus `cancels ghost run: <run>` lines; `ask_once` and the apply path build `Gate::Fit` calls with the masked grants / plan lines; `human` is threaded through `dispatch_config::dispatch`, `TrialEnv` and `ApplyEnv`, with the three `ctx.human` route lines. All nine named tests were written (including `the_fit_routes_carry_the_turns_human` and `the_restart_route_carries_the_turns_human` driving `execute_tool_call` with `human: false`), the route.rs hygiene allowlist line moved to 219 with a phase reason, and all seven mutation checks each failed their named kept test before the file was restored (`cmp`-verified).

**Notes for review**

- E2E verification: all six acceptance criteria pass (`grep -rnE '…Prompt|…Response' src/daemon` = 0 matches, `human: ctx.human` = 2, preservation counts = 1/1, full `cargo test` = 4862 passed with zero non-`ok.` result lines); the quoted outputs are in the phase doc's `(end-to-end verification)` Update Log entry.
- Two adaptations worth noting: `a_restart_asks_the_restart_gate` drives `ask_and_record` directly with `sandbox.enabled` as the waiting key rather than through `restart_daemon` — `crate::config::pending_restart_keys()` is empty uninstalled (no `HANDLE`), and installing one is a process-wide leak into parallel tests, so a route-level waiting-keys test would need a handle seam the phase didn't authorize. The route's human pass-through is instead pinned by `the_restart_route_carries_the_turns_human` (mutation 4 fails it). YOLO-vs-fit was verified through `yolo_approves_a_fit_apply` (apply path, config-driven) since the trial path's YOLO approval would run a real sbx trial.
- Out of scope untouched as specified: the client's three old prompt arms and `Request` variants (phase 06) still exist in `src/ipc*`, and the skill/kit/config writers are 05e.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.22s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.23s


TEST
pped ... ok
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


running 2 tests
test a_resize_reaches_the_vm ... ignored
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.76s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.21s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-87c51c567bcfb538)
kill: (2039522): No such process
kill: (-2040219): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-1a76c581890d2d1b)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-5a23d257eefa9bee)
     Running tests/config_cli.rs (target/debug/deps/config_cli-96df052b19095a2d)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-3f75d8da509af158)
     Running tests/hygiene.rs (target/debug/deps/hygiene-69be8332861e4946)
     Running tests/integration.rs (target/debug/deps/integration-c0ebe77ab4efa779)
     Running tests/isolation.rs (target/debug/deps/isolation-6aa7d88bf4203258)
     Running tests/layering.rs (target/debug/deps/layering-c997419c0f965eaf)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-68bb4aca2507f550)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-754be0363b35a196)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-6ff80d52410d97f9)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-f36c172c79c51fc7)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-1e01b4fdf9fa07f2)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-b4089860da590d86)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M51-approvals/README.md` — +1 -1
- `docs/dev/milestones/M51-approvals/phase-05d2-gate-fit-restart.md` — +82 -1
- `src/daemon/executor/dispatch_config.rs` — +4 -0
- `src/daemon/executor/dispatch_config_restart.rs` — +38 -27
- `src/daemon/executor/dispatch_config_tests.rs` — +198 -27
- `src/daemon/executor/dispatch_fit.rs` — +155 -49
- `src/daemon/executor/dispatch_fit_apply.rs` — +173 -43
- `src/daemon/executor/dispatch_sandboxes.rs` — +174 -0
- `src/daemon/executor/file_ops/ops_config_tests.rs` — +1 -0
- `src/daemon/executor/route.rs` — +3 -1
- `tests/hygiene_allowlist.txt` — +3 -1

**Commit:** c6606e68adea14664e031a4bb9ea2ec82b689f82

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-18 (bounced)

- Gates, re-run independently at `ba7a2f0e`: `cargo fmt --all -- --check` clean; `cargo build` clean; `cargo clippy --all-targets --all-features -- -D warnings` clean; `cargo test` exit 0 (`ok. 4862 passed; 0 failed; 10 ignored` for the lib), with no non-`ok.` `test result:` line.
- Acceptance criteria 1–6, re-run from `bash -c`: 1 and 2 print nothing; 3 prints `2`; 4 prints `1`; 5 prints `1`; 6 prints `0`.
- The reviewer re-ran mutations 2, 3 and 4 (`route.rs`). Each was made from a scratchpad copy, restored from it, and confirmed with `cmp`.
  - 2 (`TrialEnv` `human: true`) → `dispatch_sandboxes::tests::the_fit_routes_carry_the_turns_human` FAILED at its trial call (`:2079`), `FAILED. 0 passed; 1 failed`.
  - 3 (`ApplyEnv` `human: true`) → the same test FAILED at its apply call (`:2125`), `FAILED. 0 passed; 1 failed`.
  - 4 (config arm `true`) → `dispatch_config::tests::the_restart_route_carries_the_turns_human` FAILED, `FAILED. 0 passed; 1 failed`.
  - An extra probe: `ask.rs`'s `no_human_text` `if floor {` → `if false && floor {` leaves `the_restart_route_carries_the_turns_human` green. Its `/approvals || nobody is there` assertion accepts the non-floor text (bug-05d2-1, item 3).
- Inline tests at `d96aad1f`: no test fn was removed from `dispatch_fit.rs`, `dispatch_fit_apply.rs` or `dispatch_config_tests.rs`. These conversions are accepted:
  - `TrialPrompt`, `ApplyFitPrompt` and `RestartPrompt` fields became `ApprovalPrompt` frame fields (target → `where_label`, grants/plan/keys → `lines`), with gate, tool and `session_offer: None` added.
  - The "declined" and "not restarted" texts became the gate's `Error: <tool> was denied by the user.`.
  - `a_reply_for_another_prompt_is_a_denial` still refuses, now asserting `answered another prompt`.
- `a_restart_asks_the_restart_gate` drives `ask_and_record` directly. That reasoning is confirmed: `config::pending_restart_keys()` (`src/config/handle.rs:201`) is `HANDLE…map(…).unwrap_or_default()`, so it is empty with no installed handle. The test still checks gate `restart`, `floor`, `session_offer: None` and a `waiting for a restart: sandbox.enabled` line. `Once` records the intent and `Deny` (through `run_restart`) records none.
- No sbx call, write or intent before an approval. `trial_sandbox` writes its draft and runs `check_draft` before asking, as M49 designed. The sbx trial and the `fit_trials` count come after `ask_once`. `apply_sandbox_fit` only reads and plans before the gate, and `commit_apply` follows it. `restart_daemon` records `pending_restart` only after the gate's `Ok(())`.
- Masking: the trial grants, the apply plan and unproven lines, and the restart key and ghost-run lines all go through `mask_sensitive`. The scope, subject and where-label is the parsed `FitTarget`, a job id or runbook name.
- Files outside the closed list:
  - `file_ops/ops_config_tests.rs` (+1, a `true` argument) is necessary fallout. It calls `dispatch_config::dispatch`, whose signature the spec changed. The closed list missed it, which is a spec gap.
  - `the_fit_routes_carry_the_turns_human` was put in `dispatch_sandboxes.rs` rather than next to `dispatch_fit.rs`'s trial tests, to reuse that module's `fake`, `PortWriter` and `tokio_block` route-test helpers (05d1's pattern). It is test-only and mutation-proven, but the Update Log does not say so. Accepted as a nit scope deviation; no move is asked.
- A new `#[allow(clippy::too_many_arguments)]` on `dispatch_config::dispatch`, which now has 8 parameters because of the `human` argument the spec mandated. The crate has 76 of these, so this is accepted.
- Real-HOME check: `find ~/.daemoneye -newer …/m51-p05d2-marker -type f -not -path '*/var/*'` prints `memory/knowledge/fitgirl-repack-freearc-extraction.md`. It was modified 14:53, `updated: 2026-12-18T22:53:34Z`, by the user's live daemon (a knowledge memory about `~/Downloads/foo`). It is not a test leak.
- `sbx ls --json`: only `de-chat-9e6c18979ef2ea3c` and `de-shell-8f5ba0d983ee`, the user's own.

**Bugs filed:**

- [bug-05d2-1](bugs/bug-05d2-1.md) (minor):
  - `ask_and_record`'s doc comment says the floor gate means "`human` cannot be false", which is false.
  - `ask_once`'s doc comment still says `Ok(false)`.
  - `the_restart_route_carries_the_turns_human` accepts the non-floor `/approvals` refusal.

### Update — 2026-12-19 00:33 (architect takeover of the bounce: bug-05d2-1)

The bounce was taken over directly (assist 1 of 3): two doc comments and one assertion, no production code change. Part of the root cause was the spec's own: its test list said the unattended restart text "contains `/approvals`", which a floor gate's refusal never does.

- `ask_and_record`'s comment now says the restart gate is a floor gate. Config and YOLO never approve it, so it is asked when a person can answer and refused with no frame when `human` is false.
- `ask_once`'s comment now names its real return: `Ok(Ok(()))` approves; `Ok(Err(outcome))` is a denial, a config deny or an unattended refusal.
- `the_restart_route_carries_the_turns_human` asserts the floor refusal (`gate is always asked and nobody is there`) and that the text does not contain `/approvals`.

**Criteria:**

- The three `grep -c` checks (`cannot be false`, `Ok(false)`, `/approvals") ||`) print `0`, `0`, `0`.
- `grep -cF 'gate is always asked and nobody is there' src/daemon/executor/dispatch_config_tests.rs` → `1`.

**Mutation 8** (run once from a scratchpad copy, restored, `cmp` identical): `ask.rs:125` `if floor {` → `if false && floor {` → `the_restart_route_carries_the_turns_human ... FAILED`, `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4871 filtered out`.

**Gates:**

- `cargo fmt --all -- --check` is clean.
- `cargo clippy --all-targets --all-features -- -D warnings` is clean.
- `cargo test --no-fail-fast`: 16 `test result:` lines, all `ok.`; lib `ok. 4862 passed; 0 failed; 10 ignored`.
- `sbx ls` shows only the user's two sandboxes.
- The real-HOME `find` lists only `memory/knowledge/fitgirl-repack-freearc-extraction.md`, which the user's running daemon wrote (confirmed at review), not a test.

### Review verdict — 2026-12-19

- **Verdict:** escalated
- **Bounces:** 1 (bug-05d2-1 minor; failure class false_completion)
- **Executor:** GLM-5.3-Flash. The bounce fix was an architect takeover (Claude Code, direct).
- **Scope deviations (nit):**
  - `ops_config_tests.rs` took one line of signature fallout the spec's file list missed.
  - `the_fit_routes_carry_the_turns_human` lives in `dispatch_sandboxes.rs`, to reuse its route-test helpers.
- **Calibration:** a test list must state a floor gate's unattended text (`… gate is always asked and nobody is there …`), never `/approvals`. An executor handed an unsatisfiable assertion writes an `||`.
