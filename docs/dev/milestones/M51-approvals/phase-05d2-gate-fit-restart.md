# Phase 05d2 — gate-fit-restart: `trial_sandbox`, `apply_sandbox_fit` and `restart_daemon` through the one gate

**Milestone:** M51 — One approval gate
**Status:** in-progress
**Drafted:** 2026-12-18
**Depends on:** phase 05d1 (the `artifact_gate` helper and its `Asker`, and the route-test pattern)
**Estimated diff:** about +550 lines, most of it tests. There are three prompt sites, one argument and two struct fields to thread, and three route lines.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-18 — drafted (todo).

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

