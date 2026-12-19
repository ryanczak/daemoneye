# Phase 05e1 — gate-skills-kits: the skill and kit writers through the one gate

**Milestone:** M51 — One approval gate
**Status:** done
**Drafted:** 2026-12-19
**Depends on:** phase 05d2 (the `artifact_gate` helper, its `Asker`, and the route-test pattern)
**Estimated diff:** about +450 lines, most of it tests. Six prompt sites, one argument pair threaded through the skill route, and one pair through the two kit writers.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-19 — drafted (todo).
- 2026-12-19 — started: edit 1 (ask_counted) underway; will thread the two argument pairs through the six writers next.
- 2026-12-19 — executor hard_fail (NoProgressStall at turn 456); architect takeover finished the phase (done).

## Goal

Six writers ask through the daemon's one gate and show the one `ApprovalPrompt` panel instead of `EditFilePrompt`:

- `install_skill`, `update_skill`, `remove_skill` and `write_skill` use the `skills` gate.
- `write_kit` and `delete_kit` use the `kits` gate.

Neither gate is grantable. An unattended turn is refused instead of asked. Every refusal that today comes before the prompt stays ahead of the gate, including the ghost refusals, the audit, the plan and sbx's kit validation.

## You have 1200 turns (max_turns). Use them efficiently.

Every fact below is already verified, so do not re-derive any of it. Do not read `src/cli/`: the client already shows `ApprovalPrompt`. **Make the edits below in order. Make edit 1 by turn 5.**

**Edit 1 — one counted ask** (`src/daemon/executor/knowledge/artifact_gate.rs`).
- Widen `writer_diff` to `pub(in crate::daemon::executor)`.
- Add `pub(in crate::daemon::executor) async fn ask_counted<C: ToolClient>(call: &GateCall, sessions: &SessionStore, client: &mut C) -> anyhow::Result<Result<(), ToolCallOutcome>>`. It calls `ask` and bumps the counters on the result:
  - `crate::daemon::stats::inc_file_edits_approved()` on `Ok(())`;
  - `inc_file_edits_denied()` on `Err(_)`.

  These are the counters `await_edit_file_response` bumps today (see `file_ops/file_gate.rs`'s `ask_file_gate` for the same mapping).
- Run `cargo build`.

**Edit 2 — the four skill writers** (`dispatch_skills_write.rs`).
- `dispatch_skill_call_write` gains two last arguments, `sessions: &SessionStore` and `human: bool`, and passes both to each of the four writers.
- `route.rs`'s skill-writer arm passes `sessions, ctx.human`.
- In each writer, replace the `EditFilePrompt` send and the `await_edit_file_response` call with:
  1. `let mut call = artifact_gate::gate_call(Asker { id, session_id, human }, tool, Gate::Skills, scope, title, scope, where_label);`
  2. `call.diff = artifact_gate::writer_diff(&where_label, old, new);`
  3. `if let Err(outcome) = artifact_gate::ask_counted(&call, sessions, client).await? { return Ok(outcome); }`

**Edit 3 — the two kit writers** (`knowledge/kit_writes.rs`, `dispatch_artifacts.rs`).
- `write_kit` and `delete_kit` each gain `sessions: &SessionStore, human: bool` before `client`. `dispatch_artifacts` already holds both and passes them.
- Replace their prompts the same way, with `Gate::Kits`. `artifact_ctx.session_id` is the session.

Then fix the inline tests (Fact 4), then write the new tests.

## Facts (checked at drafting against `b0f76956`)

1. **The requests.** `where_label` is the `path` string each site sends in its `EditFilePrompt` today. `old` and `new` are that prompt's `existing_content` and `new_content`, both already masked; `None` counts as `""`.

   | Site | Tool | Scope and subject | Title | `old` → `new` |
   |---|---|---|---|---|
   | `install_skill` | `install_skill` | the selected skill name | `"Install skill"` | `None` → the plan + `SKILL.md` |
   | `update_skill` | `update_skill` | the skill name | `"Update skill"` | the old `SKILL.md` → the plan + new `SKILL.md` |
   | `remove_skill` | `remove_skill` | the skill name | `"Remove skill"` | the old `SKILL.md` (or today's "already gone" note) → `""` |
   | `write_skill` | `write_skill` | the skill name | `"Write skill file"` | the existing file → the new content |
   | `write_kit` | `write_kit` | the kit name | `"Write kit"` | the existing `kit.yaml` → the new content |
   | `delete_kit` | `delete_kit` | the kit name | `"Delete kit"` | the existing `kit.yaml` → `""` |

2. **The gates.**
   - `Gate::Skills` (`"skills"`) and `Gate::Kits` (`"kits"`) exist. Neither is `grantable()` nor a floor gate; YOLO approves both.
   - `ApprovalsConfig` has `skills`, `kits` and `yolo` fields (`crate::config::approvals`).
3. **Outcomes.**
   - On `Err(outcome)`, return `Ok(outcome)` and do nothing else. No install commit, no write, no removal and no event happen before an approval.
   - The gate's `Error: <tool> was denied by the user.` replaces today's "User denied execution".
   - `await_edit_file_response` keeps its other callers (`dispatch_config.rs`, phase 05e2). Do not delete it.
4. **Inline-test fallout.**
   - `dispatch_skills_write_tests.rs` and `knowledge/kit_writes_tests.rs` answer with `Request::EditFileResponse` and match `Response::EditFilePrompt`. Switch them to `Request::ApprovalResponse { id, answer }`, with `answer` one of `crate::ipc::ApprovalAnswer::{Once, Deny, Redirect { text }}`, and read `Response::ApprovalPrompt(frame)`.
   - The panel's `existing_content` / `new_content` assertions become assertions on `frame.diff` (`-` / `+` lines), and `path` becomes `frame.where_label`.
   - **Every negative "no `EditFilePrompt`" assertion must become "no `ApprovalPrompt`".** A negative on the old frame passes trivially once no site sends it.
   - The existing harnesses (`run_writer`, `run_writer_id`, the kit tests' calls) pass `sessions` and `human: true`.
   - **Never weaken or delete an assertion.**
5. **Test seam.**
   - `crate::daemon::executor::command_gate::approvals_guard(cfg)` sets the `[approvals]` config for the test thread; call it after the HOME guard.
   - `crate::test_home()` sets `HOME` to a temp dir, so `crate::config::skills_dir()` and `kits_dir()` resolve under it.
   - A route test reads only `ApprovalPrompt` frames: the route itself sends `ToolStarted`/`ToolFinished`.
   - `src/daemon/executor/dispatch_sandboxes.rs`'s `the_sandbox_change_routes_carry_the_turns_human` is a finished route test to copy.
   - `write_kit`'s `dispatch_artifacts` arm builds a real sbx runner, so no route test may drive `write_kit`. Drive `delete_kit` (no sbx call) for the kit route.
6. **The lint-fix hook** deletes imports that only tests use. Import test-only items inside the test module.
7. **Caps.** `dispatch_skills_write_tests.rs` has 993 lines (cap 2000). `kit_writes_tests.rs` has 273. `route.rs`'s allowlist line (`fn src/daemon/executor/route.rs route 219`) must equal `route`'s measured length after edit 2: run `cargo test --test hygiene`, set the number it reports, and add a one-line `# M51 phase-05e1 — …` reason.
8. **Timing.** `cargo test --lib daemon::executor` takes about 95 s; the full suite takes about 4 minutes.

## Closed file list

- `src/daemon/executor/knowledge/artifact_gate.rs`, `dispatch_skills_write.rs`, `dispatch_skills_write_tests.rs`, `knowledge/kit_writes.rs`, `knowledge/kit_writes_tests.rs`, `dispatch_artifacts.rs`
- `route.rs` (the skill-writer arm's one call only)
- `tests/hygiene_allowlist.txt` (the `route` line, measured, with a reason)
- Any other test module that fails to compile because a signature changed: the fallout only, named in the Update Log
- this phase doc, and the M51 README row

## Tests (named; none exists today)

Each test drives the real function, records every `ApprovalPrompt` frame, answers with the test's scripted reply, and sets its mode through `approvals_guard`.

In `dispatch_skills_write_tests.rs`:
- `the_skill_writers_ask_the_skills_gate`: `write_skill` for a new authored skill sends one frame. Its gate is `skills`, its tool `write_skill`, `session_offer` is `None`, and `frame.diff` holds a `+` line of the new `SKILL.md`. A `Deny` answer writes nothing and returns the gate's denied text. `remove_skill` for an installed skill sends one frame with tool `remove_skill`.
- `an_unattended_skill_writer_refuses`: `install_skill`, `update_skill`, `remove_skill` and `write_skill`, each with `human = false` under `skills = "ask"`. Each text contains `/approvals`, no frame is sent, and nothing is installed, replaced, removed or written.
- `the_skill_writer_route_carries_the_turns_human`: `execute_tool_call` for `write_skill` (a new authored skill) with `human: false`. It is refused with `/approvals`, no `ApprovalPrompt` is sent, and nothing is written.
- `yolo_approves_a_skill_write`: `ApprovalsConfig { yolo: true, .. }`. `write_skill` for a new skill sends no frame and writes the file.

In `knowledge/kit_writes_tests.rs`:
- `the_kit_writers_ask_the_kits_gate`: `write_kit` (the fake runner validates) and `delete_kit` each send one frame with gate `kits` and their own tool, `session_offer` `None`, and a `frame.diff` naming the kit's content. A `Deny` answer writes or deletes nothing.
- `an_unattended_kit_writer_refuses`: `write_kit` and `delete_kit` with `human = false`. Each is refused with `/approvals`, no frame is sent, and the kit is unchanged.
- `the_kit_delete_route_carries_the_turns_human`: `execute_tool_call` for `delete_kit` on a kit written into `crate::config::kits_dir()`, with `human: false`. It is refused with `/approvals`, no `ApprovalPrompt` is sent, and the kit's directory still exists.

## Mutation checks (run each once; copy the file first, restore from the copy, and confirm with `cmp`; the named, kept test must FAIL)

1. `install_skill`'s `Asker` gets `human: true` → `an_unattended_skill_writer_refuses` fails.
2. `remove_skill`'s `Asker` gets `human: true` → `an_unattended_skill_writer_refuses` fails.
3. `route.rs`'s skill-writer arm passes `true` instead of `ctx.human` → `the_skill_writer_route_carries_the_turns_human` fails.
4. `dispatch_artifacts`'s `DeleteKit` arm passes `true` instead of `human` → `the_kit_delete_route_carries_the_turns_human` fails.
5. `write_kit` uses `Gate::Skills` instead of `Gate::Kits` → `the_kit_writers_ask_the_kits_gate` fails.
6. `ask_counted` returns `Ok(Ok(()))` without asking → `the_skill_writers_ask_the_skills_gate` fails.

If a mutation leaves its named test green, the test is wrong: fix the test. **Do not report a mutation as failing unless the kept, named test is what failed.** A throwaway test does not count.

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed your tasks from the Facts in order.
2. **Implement.**
   - `ask_counted`.
   - The six sites.
   - The two argument pairs.
   - The route call.
   - The inline-test fallout.
   - The new tests.
   - The allowlist line.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run every mutation check.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in the_skill_writers_ask_the_skills_gate an_unattended_skill_writer_refuses the_skill_writer_route_carries_the_turns_human yolo_approves_a_skill_write the_kit_writers_ask_the_kits_gate an_unattended_kit_writer_refuses the_kit_delete_route_carries_the_turns_human; do grep -rqE "fn $t\b" src || echo "missing: $t"; done` prints nothing.
2. `grep -cE 'EditFilePrompt|await_edit_file_response' src/daemon/executor/dispatch_skills_write.rs src/daemon/executor/knowledge/kit_writes.rs` prints `…:0` for both files (`9` and `5` today).
3. `grep -rn 'EditFilePrompt' src/daemon/executor/dispatch_skills_write_tests.rs src/daemon/executor/knowledge/kit_writes_tests.rs` prints nothing.
4. (Preservation) `grep -c 'await_edit_file_response' src/daemon/executor/dispatch_config.rs` prints at least `1`.
5. (Preservation) `grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs` prints `1`.
6. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- None beyond the closed file list. No new dependency.

## Out of scope

- `set_config`, `unset_config`, `set_config_secret` and the `approvals.*` floor (phase 05e2).
- The client's `EditFilePrompt` arm (phase 06).

## Update Log

### 2026-12-19 — executor run 866f0d07 (GLM-5.3-Flash): hard_fail

The governor ended the run at turn 456 on `NoProgressStall` (100 read-only turns in a row). By then the executor had done this:

- Made the six production sites, `ask_counted`, the two argument pairs and the route call.
- Converted the inline tests.
- Written the four skill-gate tests.

It wrote none of the three kit tests.

The stall started when `the_skill_writers_ask_the_skills_gate` hung. The test took `crate::test_home()` and then `home_with_source()`, which takes the non-reentrant HOME guard a second time, so it deadlocked. The executor spent its last ~100 turns on `strace` (futex, fsync) instead of on the test body.

### 2026-12-19 — architect takeover (Claude Opus 5.5)

**Fixed:**
- `the_skill_writers_ask_the_skills_gate` now takes one HOME guard, from `home_with_source`. Its second call answers with its own id (`run_writer_id(…, "c2", …)`).
- `an_unattended_skill_writer_refuses`: the update case sets `force: true` in its literal instead of indexing in a loop, which clippy's `needless_range_loop` flagged.
- `write_skill` lost a dead `_operation` binding.
- `install_skill` now uses the imported `artifact_gate` path, like the other sites.
- `update_skill`, `write_skill` and `write_kit` carry `#[allow(clippy::too_many_arguments)]`, the crate's convention (76 uses). The `sessions` and `human` pair took them past 7 arguments.
- The module docs of `dispatch_skills_write.rs` and `write_kit` now name the `skills` / `kits` gate instead of the always-asked file-edit panel.

**Added** to `knowledge/kit_writes_tests.rs`:
- `the_kit_writers_ask_the_kits_gate`
- `an_unattended_kit_writer_refuses`
- `the_kit_delete_route_carries_the_turns_human`, which drives `execute_tool_call` for `delete_kit` with `human: false` on a kit in `kits_dir()`.

**Acceptance criteria:**
1. Prints nothing.
2. `dispatch_skills_write.rs:0`, `kit_writes.rs:0`.
3. Prints nothing.
4. `2`.
5. `1`.
6. `0`: 16 `test result:` lines, all ok; lib `test result: ok. 4869 passed; 0 failed; 10 ignored`.

**Mutations.** Each file was copied, mutated, tested with `cargo test --lib -- <test>`, restored and checked with `cmp`:

1. `install_skill` `human: true`: `an_unattended_skill_writer_refuses ... FAILED`, `test result: FAILED. 0 passed; 1 failed`.
2. `remove_skill` `human: true`: `an_unattended_skill_writer_refuses ... FAILED`, `test result: FAILED. 0 passed; 1 failed`.
3. The route skill arm passes `true`: `the_skill_writer_route_carries_the_turns_human ... FAILED`, `test result: FAILED. 0 passed; 1 failed`.
4. `dispatch_artifacts` `DeleteKit` passes `true`: `the_kit_delete_route_carries_the_turns_human ... FAILED`, `test result: FAILED. 0 passed; 1 failed`.
5. `write_kit` uses `Gate::Skills`: `the_kit_writers_ask_the_kits_gate ... FAILED`, `test result: FAILED. 0 passed; 1 failed`.
6. `ask_counted` returns `Ok(Ok(()))` without asking: `the_skill_writers_ask_the_skills_gate ... FAILED`, `test result: FAILED. 0 passed; 1 failed`.

Mutations 1 and 2 were run again after the test change and failed again.

**Gates:**
- `cargo fmt --all -- --check`: exit 0.
- `cargo clippy --all-targets --all-features -- -D warnings`: clean.
- `cargo test --no-fail-fast`: exit 0.
- Hygiene: green. The `route` allowlist line stays at 219, because the call kept its one line.
- HOME-leak check: `find ~/.daemoneye -newer <marker> -type f -not -path '*/var/*'` prints nothing.

### Review verdict — 2026-12-19

- **Verdict:** escalated
- **Bounces:** none (hard_fail → session takeover)
- **Executor:** GLM-5.3-Flash, then Claude Code (direct takeover)
- **Scope deviations:** none
- **Calibration:**
  - A hung test reads to GLM as an infrastructure mystery, not as its own test body. Future specs that add a test taking the HOME guard should say: "take `test_home()` once per test. Helpers such as `home_with_source` take it themselves. A test that does not return within 60 s is a deadlock in the test, not a slow test."
  - Name the `too_many_arguments` allow when a spec adds parameters to a writer that already takes 6.
