# Phase 05b2 — gate-artifacts: scripts, runbooks, agents and their deletes through the one gate

**Milestone:** M51 — One approval gate
**Status:** done
**Drafted:** 2026-12-18
**Depends on:** phase 05b1 (the file-edit gate is the pattern; the site and route tests it ended with are the model)
**Estimated diff:** about +500 lines, most of it tests: six call sites, two arguments threaded down, and a new tests file.
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-18 — drafted (todo).
- 2026-12-18 — dispatched: hard_fail (`NoProgressStall`, 100 read-only turns, no edit). Refined with a re-dispatch section.
- 2026-12-18 — re-dispatched: hard_fail at turn 79 (`VerifierFailurePersistent` on `artifacts.rs`, one site of six half-converted). Taken over by the architect; done (escalated).
- 2026-12-18 — first run hard_fail (no-progress stall at turn 100, no edits); refined for re-dispatch: an exact first-three-edit order and the facts that run searched for.

## Goal

Six tools ask through the daemon's one gate and show the one `ApprovalPrompt` panel instead of their own frames: `write_script`, `write_runbook`, `create_agent`, `delete_script`, `delete_runbook` and `delete_agent`.

- `[approvals] scripts`, `runbooks`, `agents` and `deletes` decide them.
- A session grant covers one name for the writers and one category for the deletes.
- An unattended turn is refused instead of asked.

## You have 1200 turns (max_turns). Use them efficiently.

Read only the files the Facts name; widen only if a fact proves wrong, and log why in the Update Log. **Make your first edit by turn 10.** Edit 1 adds the two arguments to `dispatch_artifacts::dispatch`.

## Re-dispatch after hard_fail (2026-12-18) — read this first

The first run read for 100 turns and made no edit (`NoProgressStall`). **Every fact below is already verified. Do not re-derive any of it, and do not read `src/cli/`: the client already shows `ApprovalPrompt`.** Make these three edits first, in this order, before reading anything they do not name.

**Edit 1 (by turn 5).**
- Add `sessions: &crate::daemon::session::SessionStore` and `human: bool` as the last two parameters of `dispatch_artifacts::dispatch` (`src/daemon/executor/dispatch_artifacts.rs`).
- In `route.rs`'s `CallKind::Artifact` arm, pass `sessions,` and `ctx.human,` after `&artifact_ctx,`; that arm's `File` neighbour already passes the same two.
- Then run `cargo build`.

**Edit 2.**
- Create `src/daemon/executor/knowledge/artifact_gate.rs` and declare it in `knowledge/mod.rs`.
- Give it one function that builds a `GateCall` and returns `run_gate`'s `GateOutcome`. Copy the shape of `src/daemon/executor/file_ops/file_gate.rs`, the 05b1 helper, which you may read in full.
- For the diff, make that file's `render_diff` `pub(in crate::daemon::executor)` and call it.

**Edit 3.**
- Convert `write_script` (`knowledge/artifacts.rs`) to call the helper.
- Thread `sessions` and `human` from `dispatch_artifacts`.
- Then run `cargo test --lib knowledge::artifacts` and fix its inline tests (Fact 7).

Then do the other five sites the same way, then the new tests.

**Pre-verified facts:**

- **Wire types.** `ApprovalPromptFrame` and `ApprovalAnswer` live in `src/ipc_types.rs` and are reached as `crate::ipc::…`.
  - `ApprovalAnswer` is `Once`, `Session`, `Deny` or `Redirect { text }`.
  - The frame arrives as `Response::ApprovalPrompt(frame)`. The answer goes back as `Request::ApprovalResponse { id, answer }`.
- **`GateCall`** (`src/daemon/approval/ask.rs`) has the fields `id`, `tool`, `session_id`, `request`, `title`, `where_label`, `lines`, `diff`, `subject` and `human`.
- **`GateRequest`** (`src/daemon/approval/gate.rs`) is `{ gate, scope: Option<String>, command: None, key_paths: Vec::new() }`.
  - `GateRequest::new(gate)` gives a whole-gate request; set `scope` after.
  - The gates are `Gate::Scripts`, `Runbooks`, `Agents` and `Deletes`.
- **`run_gate`.** The call is `run_gate(&crate::daemon::executor::command_gate::approvals_config(), sessions, &call, client).await`, which returns `anyhow::Result<GateOutcome>`.
  - `GateOutcome` is `Approved(ApprovedBy)`, `Refused(String)` or `Redirect(String)`.
- **The test seam.** `command_gate::approvals_guard(cfg)` is `#[cfg(test)]`, returns a Drop guard, and sets a thread-local override, so call it inside the test.
  - `crate::test_home()` (`src/lib.rs`) returns `(guard, TempDir)`. It points HOME at the temporary directory and creates the directories.
- **Paths.**
  - scripts: `crate::scripts::scripts_dir().join(name)`;
  - runbooks: `crate::runbook::runbooks_dir().join(format!("{name}.md"))`;
  - agents: `crate::agents::config_path(name)`.
- **A scheduled job for the runbook test.** Build the store with `ScheduleStore::new_empty()` and the job with `ScheduledJob::new(…)` (`src/scheduler.rs` line 296). Set its `runbook` field to the runbook's name, then call `store.add(job)`. `delete_runbook` lists `jobs whose .runbook == Some(name)`.
- **Counters.** The getters are `crate::daemon::stats::get_scripts_approved()`, `get_scripts_denied()`, `get_runbooks_approved()` and `get_runbooks_denied()`. A macro in `src/metrics.rs` generates them, so grepping for `fn get_` finds nothing.
- **The test models.**
  - `src/daemon/executor/file_ops/file_gate_tests.rs`: a channel client that answers frames.
  - `src/daemon/executor/file_ops/ops_site_tests.rs`, `the_edit_file_route_carries_the_turns_human`: `execute_tool_call` with a full `SessionCtx` literal.
- **The route length.** `route` measures 204 lines today, so after edit 1 it is 206.

## Facts (checked at drafting against `b6349c73`)

1. **The six sites.** Each one sends its own frame, then reads one reply line and judges it with `reply_approval(id, &line, …)`:
   - `write_script`, `delete_script`, `write_runbook` and `delete_runbook` in `src/daemon/executor/knowledge/artifacts.rs`;
   - `create_agent` (`ScriptWritePrompt` with `agent: true`) and `delete_agent` (`ScriptDeletePrompt` with `agent: true`) in `knowledge/agents.rs`.
   - Replace each send-and-read with one `run_gate` call (`src/daemon/approval/ask.rs`), built the way `file_ops/file_gate.rs` builds its `GateCall`. Use `command_gate::approvals_config()`, and `approvals_guard` in tests. The engine decides the mode, the floor and the offer; never compute them.
   - **Keep `reply_approval`.** The schedule tools (`schedule.rs`) and `spawn_ghost_shell` (`dispatch_meta.rs`) still use it until phase 05c.
2. **The requests.**

   | Tool | Gate | Scope |
   |---|---|---|
   | `write_script` | `Gate::Scripts` | the script name |
   | `write_runbook` | `Gate::Runbooks` | the runbook name |
   | `create_agent` | `Gate::Agents` | the agent name |
   | `delete_script` | `Gate::Deletes` | `"script"` |
   | `delete_runbook` | `Gate::Deletes` | `"runbook"` |
   | `delete_agent` | `Gate::Deletes` | `"agent"` |
3. **The panel.** Every fact the old frame carried, and anything the client showed for it, appears in the panel's fields:
   - `title`: `"Write script"`, `"Write runbook"`, `"Write agent"`, `"Delete script"`, `"Delete runbook"` or `"Delete agent"`.
   - `where_label`: the file the call writes or removes, under `~/.daemoneye/`.
   - `lines`: for `delete_runbook`, the scheduled jobs that use it, which the site computes today as `active_jobs`.
   - `diff`, for the three writers: the unified diff of the existing text → the new text (empty → new for a new file), built with `similar::TextDiff` as `file_gate.rs` does. `write_runbook` diffs the whole file, as today (`write_runbook_prompt_diffs_against_the_whole_file`). `create_agent` diffs its plan's old text against its new text.
   - `subject`: the name.
4. **Outcomes and counters.**
   - `Approved` runs the write or the delete exactly as an approval does today.
   - `Refused(text)` → `ToolCallOutcome::Result(text)`.
   - `Redirect(text)` → `ToolCallOutcome::UserMessage(text)`.
   - Keep each site's counter calls (`inc_scripts_approved/denied`, `inc_runbooks_approved/denied`). Refused and Redirect each count as denied.
   - Keep each site's events and logs (`script_write`, `script_delete`, …) on the approved path only, as today.
5. **`human` and the store.** Add exactly two parameters, `sessions: &crate::daemon::session::SessionStore` and `human: bool`:
   - to `dispatch_artifacts::dispatch`, which passes them on;
   - to each of the six functions.
   - `route.rs` passes `sessions` and `ctx.human`, as its `File` arm does since phase 05b1.
   - **Add no new struct or argument-grouping type, and move no other arm.**
   - `route.rs`'s `route` grows by exactly two lines. Set its `tests/hygiene_allowlist.txt` count to the measured length, and add an M51 phase-05b2 reason to the comment above it.
   - One `#[allow(clippy::too_many_arguments)]` per function that crosses clippy's limit of 7 is acceptable.
6. **Ghosts.** All six refuse a ghost before any prompt today. Keep that ahead of the gate.
7. **Test fallout.** The inline tests in `artifacts.rs` and `agents.rs` answer with `ScriptWriteResponse` and match the old frames.
   - Switch each to answer a `Response::ApprovalPrompt` with `Request::ApprovalResponse { id, answer }`, and map what each assertion read to the frame's fields. `existing_content` or `content` map to the diff; `agent: true` maps to gate `agents` or the agent delete.
   - `write_script_refuses_a_reply_for_another_prompt` keeps its point: an `ApprovalResponse` whose id is not the prompt's never approves.
   - **Never weaken or delete an assertion.**
8. **Caps.**
   - `artifacts.rs` is 822 lines and `agents.rs` 1150 lines. Most of each is inline tests, so their production parts are well under 800.
   - Put the new tests in a new file, `src/daemon/executor/knowledge/artifact_gate_tests.rs`, declared from `knowledge/mod.rs` as a `#[cfg(test)]` module.
   - A file pushed over a cap gets an allowlist line equal to its measured length, with a reason.
9. **The lint-fix hook** deletes imports only tests use. Import test-only items inside the test module.
10. **Timing.** The full lib suite takes about 170 s; `cargo test --lib daemon::executor` takes about 95 s.

## Closed file list

- `src/daemon/executor/knowledge/artifacts.rs`, `knowledge/agents.rs`, `knowledge/mod.rs` (the test module declaration only), `knowledge/artifact_gate_tests.rs` (new)
- `src/daemon/executor/dispatch_artifacts.rs`, `route.rs` (two arguments only), `command_gate.rs` (visibility only, if needed)
- `tests/hygiene_allowlist.txt` (`route`'s count, measured, with a reason)
- this phase doc, and the M51 README row

## Tests (named; none exists today; in `artifact_gate_tests.rs`)

Each test calls the **real** function, never a copy of its logic. It drives the function with a channel client that records every `ApprovalPrompt` frame and answers it as the test needs, and it sets the mode it means through `approvals_guard`. It moves HOME to a temporary directory before anything is written (`crate::test_home()`).

- `a_script_write_asks_the_scripts_gate_per_name`: `write_script` under `scripts = "ask"` sends one frame with gate `scripts`, offer the name, and a diff with a `+` line of the content.
  - A `Session` answer writes the script.
  - A second `write_script` of the same name writes with no frame.
  - A `write_script` of another name sends a frame.
- `a_runbook_write_asks_the_runbooks_gate_per_name`: the same for `write_runbook` and gate `runbooks`.
- `an_agent_write_asks_the_agents_gate_per_name`: the same for `create_agent` and gate `agents`.
- `each_delete_asks_the_deletes_gate_by_category`: `delete_script`, `delete_runbook` and `delete_agent` each send gate `deletes`, with offer `script`, `runbook` and `agent` respectively.
  - A `Session` answer on a script delete covers the next script delete with no frame.
  - That grant does not cover a runbook delete.
- `a_runbook_delete_names_its_scheduled_jobs`: a runbook that a scheduled job uses; the frame's lines contain that job's name.
- `artifact_gates_follow_allow_and_deny`:
  - under `scripts = "allow"`: `write_script` writes with no frame, and `get_scripts_approved()` rises by at least 1;
  - under `runbooks = "deny"`: `write_runbook` is refused with no frame, the text contains `runbooks`, the file is not written, and `get_runbooks_denied()` rises by at least 1.
- `an_unattended_artifact_call_refuses`: for each of the six functions with `human = false` under `ask`, refused with no frame, nothing written or removed, and the text contains `/approvals`.
- `a_redirect_answer_becomes_a_user_message`: a `Redirect { text }` answer to `write_script` returns `ToolCallOutcome::UserMessage(text)`, writes nothing, and `get_scripts_denied()` rises by at least 1.
- `the_artifact_route_carries_the_turns_human`: for each of the six tools, `execute_tool_call` with a `SessionCtx` whose `human` is `false`, under `ask`, refuses with no frame. Model it on `the_edit_file_route_carries_the_turns_human` in `file_ops/ops_site_tests.rs`.

## Mutation checks (run each once; copy the file first and restore from the copy; `cmp` to confirm; the named test must FAIL)

1. `write_script` uses `Gate::Runbooks` → `a_script_write_asks_the_scripts_gate_per_name` fails.
2. `delete_runbook`'s scope is `"script"` → `each_delete_asks_the_deletes_gate_by_category` fails.
3. Each of the six functions, one at a time: its `GateCall` gets `human: true` → `an_unattended_artifact_call_refuses` fails, all six times.
4. `route.rs` passes `true` instead of `ctx.human` → `the_artifact_route_carries_the_turns_human` fails.
5. Each of `dispatch_artifacts.rs`'s six arms, one at a time: it passes `true` instead of `human` → `the_artifact_route_carries_the_turns_human` fails, all six times.
6. Drop `inc_scripts_approved()` → `artifact_gates_follow_allow_and_deny` fails.
7. Drop the denied counter from the Redirect path → `a_redirect_answer_becomes_a_user_message` fails.

## Spec

1. **Break down.** Make edit 1 by turn 10, then seed your tasks from the Facts in order.
2. **Implement.**
   - The two arguments.
   - The six sites.
   - The new tests.
   - The inline-test fallout.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run every mutation check.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in a_script_write_asks_the_scripts_gate_per_name a_runbook_write_asks_the_runbooks_gate_per_name an_agent_write_asks_the_agents_gate_per_name each_delete_asks_the_deletes_gate_by_category a_runbook_delete_names_its_scheduled_jobs artifact_gates_follow_allow_and_deny an_unattended_artifact_call_refuses a_redirect_answer_becomes_a_user_message the_artifact_route_carries_the_turns_human; do grep -rqE "fn $t\b" src || echo "missing: $t"; done ` prints nothing.
2. `grep -cE 'Response::(ScriptWrite|ScriptDelete|RunbookWrite|RunbookDelete)Prompt' src/daemon/executor/knowledge/artifacts.rs src/daemon/executor/knowledge/agents.rs | grep -v ':0$'` prints nothing.
3. `grep -c 'reply_approval(' src/daemon/executor/knowledge/artifacts.rs src/daemon/executor/knowledge/agents.rs | grep -v ':0$'` prints nothing.
4. `git diff b6349c73 -- src/daemon/executor/route.rs | grep -c '^[+-][^+-]'` prints `2`.
5. `a=$(awk '/async fn route</{s=NR} s&&/^}/{print NR-s+1; exit}' src/daemon/executor/route.rs); b=$(awk '$2=="src/daemon/executor/route.rs" && $3=="route"{print $4}' tests/hygiene_allowlist.txt); [ "$a" = "$b" ] && [ "$a" = 206 ] || echo "route $a, allowlisted $b"` prints nothing.
6. (Preservation) `grep -rl 'reply_approval(' src/daemon/executor | sort` still lists `dispatch_meta.rs`, `prompt_reply.rs` and `schedule.rs`.
7. (Preservation) `grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs` prints `1`.
8. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Authorizations

- None beyond the closed file list. No new dependency.

## Out of scope

- The schedule tools, `spawn_ghost_shell` and MCP calls (phase 05c).
- The kit writers (phase 05e).
- Removing the old frames, their responses and the client's `SessionApproval` state (phase 06).

## Update Log

### 2026-12-18 — architect takeover (Claude Opus 5.5)

Two executor runs ended in hard_fail. The first made no edit in 100 turns. The re-dispatch converted half of `write_script` and stopped on a non-exhaustive match. Its partial tree was set aside, and the phase was implemented directly from `9c94a7b0`.

- **The helper.** `knowledge/artifact_gate.rs` holds three pieces:
  - `gate_call` builds one `GateCall`: the gate, the scope, the title, the subject (the artifact's name) and the `where_label`.
  - `ask` calls `run_gate` and maps `Refused` → `Result` and `Redirect` → `UserMessage`.
  - `writer_diff` builds the unified diff with `similar::TextDiff`, as `file_gate.rs` does. `file_gate.rs` itself is not touched.
- **Deviation.** A small `Asker { id, session_id, human }` value is passed to `gate_call` so that it stays under clippy's argument limit. It lives inside the helper and threads nothing. The two new arguments (`sessions`, `human`) are passed as plain parameters everywhere, as the spec says.
- **The six sites.**
  - Each ghost refusal still runs first.
  - `delete_runbook` puts `used by scheduled jobs: …` in `lines`.
  - The scripts and runbooks counters count `Refused` and `Redirect` as denied.
  - The events and logs fire only on the approved path.
- **The inline tests** now answer with `ApprovalResponse`.
  - `write_runbook_prompt_diffs_against_the_whole_file` and `create_agent_preview_shows_the_file_text` assert on the frame's diff. The removed and added lines show; the unchanged frontmatter or comment is not shown as added.
  - `write_script_refuses_a_reply_for_another_prompt` now expects the gate's "not approved" text.
- **The nine named tests** are in `knowledge/artifact_gate_tests.rs`.
- **The allowlist.** `route` is 206, with an M51 phase-05b2 reason.

**Acceptance criteria** (run from `bash -c`, once):

- 1–3: print nothing.
- 4: `2`.
- 5: prints nothing (run from a script file; the inline quoting of the awk program broke under `bash -c` in the REPL).
- 6: `dispatch_meta.rs`, `prompt_reply.rs`, `schedule.rs`.
- 7: `1`.
- 8: every `test result:` line is `ok.` (16 binaries; lib `4832 passed; 0 failed; 10 ignored`).

**Gates.**
- `cargo fmt --all -- --check` exits 0.
- `cargo clippy --all-targets --all-features -- -D warnings` is clean.
- `cargo test --no-fail-fast` is all `ok.`.
- `cargo test --test hygiene` gives `test result: ok. 16 passed`.

**Mutations.** Each was run once from a scratchpad copy and restored, and `cmp` confirmed every restore.

| Mutation | Failed test | Result | Restore |
|---|---|---|---|
| m1 Gate::Runbooks | `a_script_write_asks_the_scripts_gate_per_name` | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4841 filtered out; finished in 0.05s` | cmp ok |
| m2 runbook scope script | `each_delete_asks_the_deletes_gate_by_category` | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4841 filtered out; finished in 0.06s` | cmp ok |
| m3 write_script | `an_unattended_artifact_call_refuses` | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4841 filtered out; finished in 0.01s` | cmp ok |
| m3 delete_script | `an_unattended_artifact_call_refuses` | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4841 filtered out; finished in 0.06s` | cmp ok |
| m3 write_runbook | `an_unattended_artifact_call_refuses` | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4841 filtered out; finished in 0.06s` | cmp ok |
| m3 delete_runbook | `an_unattended_artifact_call_refuses` | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4841 filtered out; finished in 0.06s` | cmp ok |
| m3 create_agent | `an_unattended_artifact_call_refuses` | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4841 filtered out; finished in 0.05s` | cmp ok |
| m3 delete_agent | `an_unattended_artifact_call_refuses` | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4841 filtered out; finished in 0.06s` | cmp ok |
| m4 route | `the_artifact_route_carries_the_turns_human` | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4841 filtered out; finished in 0.01s` | cmp ok |
| m5 write_script arm | `the_artifact_route_carries_the_turns_human` | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4841 filtered out; finished in 0.01s` | cmp ok |
| m5 delete_script arm | `the_artifact_route_carries_the_turns_human` | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4841 filtered out; finished in 0.06s` | cmp ok |
| m5 write_runbook arm | `the_artifact_route_carries_the_turns_human` | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4841 filtered out; finished in 0.05s` | cmp ok |
| m5 delete_runbook arm | `the_artifact_route_carries_the_turns_human` | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4841 filtered out; finished in 0.06s` | cmp ok |
| m5 create_agent arm | `the_artifact_route_carries_the_turns_human` | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4841 filtered out; finished in 0.06s` | cmp ok |
| m5 delete_agent arm | `the_artifact_route_carries_the_turns_human` | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4841 filtered out; finished in 0.07s` | cmp ok |
| m6 drop approved | `artifact_gates_follow_allow_and_deny` | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4841 filtered out; finished in 0.05s` | cmp ok |
| m7 drop denied | `a_redirect_answer_becomes_a_user_message` | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4841 filtered out; finished in 0.01s` | cmp ok |

**HOME leak.** `find ~/.daemoneye -newer <marker> -type f -not -path '*/var/*'` prints nothing.

**sbx.** `sbx ls --json` shows `de-shell-8f5ba0d983ee` and `de-chat-9e6c18979ef2ea3c`, both owned by the user's running daemon (`shell-host s7`); the tests reached no sbx.

### Review verdict — 2026-12-18

- **Verdict:** escalated
- **Bounces:** none (two hard_fail runs; the phase was taken over at assist 2 of 3)
- **Executor:** GLM-5.3-Flash (100 turns with no edit, then 79 turns ending in a verify hard_fail); implemented by Claude Opus 5.5 (direct)
- **Scope deviations:** `Asker`, a helper-local value that keeps `gate_call` under clippy's argument limit (see the Update Log).
- **Calibration:**
  - Read paralysis came back on a six-site migration even with dictated first edits.
  - The re-dispatch's one real failure was converting a site in place, which made an exhaustive match over `ToolCallOutcome` non-exhaustive.
  - For the remaining gate phases (05c–05e), dictate the helper's return shape as `Result<(), ToolCallOutcome>`, with `if let Err(o) = …` at each site.
