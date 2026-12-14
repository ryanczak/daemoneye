# Phase 08a — trial-ghost: a ghost that runs inside the trial sandbox and records what it cannot do

**Milestone:** M49 — Sandbox fitting
**Status:** done
**Drafted:** 2026-12-14
**Depends on:** phase 07a (the trial engine makes the `de-fit-*` sandbox) and phase 07b2 (`trial_sandbox`)
**Estimated diff:** about +450 lines: one new executor file, one hook in `ghost_sandbox.rs`, one gate in `executor/mod.rs`, one caller adjusted in `ghost.rs` (about two thirds tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-14 — drafted (todo).

## Goal

The milestone's runbook fit runs a ghost under a draft and reports what it needed (README, "Full runbook fitting"). The PE ruled on 2026-12-13 that "the runbook-trial ghost is sandbox only":
- its commands run in the draft sandbox;
- it is refused, and the refusal recorded as a **need**, for `[hosts.*]` commands, MCP calls, broker-native tools, every approval-gated write and nested spawns.

Phase 08b makes `trial_sandbox` accept a `runbook:<name>` target. It builds the `de-fit-*` sandbox, starts the trial ghost, waits for it, then reads the policy log and tears the sandbox down. This phase builds what 08b needs from the ghost side:

1. **A registry of trial ghosts.** It maps a ghost session id to the trial sandbox it must use and the needs it has hit.
2. **The route.** A registered ghost's sandboxed commands, script staging and skill staging all go into that sandbox. `ensure_ghost_sandbox` returns the registered name and never creates a sandbox. The ghost's own exit leaves that sandbox alone, because the engine reads its policy log and tears it down.
3. **The gate.** A registered ghost's call that would act outside the sandbox is refused and recorded as a need. The ghost gets a plain sentence and carries on.

Nothing registers a ghost yet: 08b does. This phase is tested through the registry directly.

## Architecture references (facts, so you need not re-read the tree)

- **`SandboxState`** (`src/daemon/executor/ghost_sandbox.rs:18–33`) is `#[derive(Default)]` and holds `created`, `last_used`, `lifecycle`, `secret_runner` and `sbx_runner`, each behind a `std::sync::Mutex` (`lifecycle` is a tokio mutex). The daemon owns one as `DaemonState.sandboxes`; `SessionCtx.sandboxes` (`src/daemon/executor/mod.rs:64`) carries it to the executor. Tests share `test_sandboxes()` (line 55), but a test of this phase builds its own `SandboxState::default()` so no other test sees its entries.
- **Lock style:** every `std::sync::Mutex` lock is `.lock().unwrap_or_log()` (`use crate::util::UnpoisonExt;`). Never `.unwrap()` in production code.
- **`ensure_ghost_sandbox(sandboxes, run, cfg, session, ghost) -> Result<String, String>`** (`ghost_sandbox.rs:216`) is the one place a ghost gets its sandbox name. Every sandboxed ghost command reaches it:
  - foreground and background both go through `run_ghost_sandbox_branch` (`src/daemon/executor/ghost_exec_helpers.rs:255`, the call at line 277), which stages a script with `stage_script(&run, &sandbox, …)` into the name it returned;
  - skill staging calls it at `src/daemon/executor/dispatch_skills.rs:316`.
- **`teardown_ghost_sandbox(sandboxes, run, session) -> Teardown`** (`ghost_sandbox.rs:279`) tears down `run_sandbox_name(sandboxes, session)`. Its one production caller is `teardown_ghost_resources` in `src/daemon/ghost.rs:616`, at line 639. That caller logs `ghost_sandbox_teardown` with `format!("{outcome:?}")`. Two tests call it, at `ghost_sandbox.rs:1089` and `:1145`, and compare the result with `assert_eq!`.
- **`run_sandbox_name`** (`ghost_sandbox.rs:292`) gives a ghost's `de-ghost-<id>` (or `de-cloud-<id>`) name. **Leave it unchanged.** A trial ghost's own name is never created, so the ghost exit's egress read (`record_ghost_sandbox_egress`, `ghost.rs:580`, which returns early when `is_created` is false) already skips it.
- **`execute_tool_call`** (`src/daemon/executor/mod.rs:420`) is the one entry for every tool call, chat and ghost alike:
  - it destructures `session_id` and `sessions` from `ctx` (line 429); `SessionCtx` is `Copy`, so `ctx.sandboxes` is still usable after that;
  - `route::load_snapshot` gives `snap`, whose `ghost_policy: Option<GhostPolicy>` is `Some` for a ghost (`src/daemon/executor/route.rs:39–54`);
  - the agent tool-policy refusal follows (lines 437–455): it sends `Response::ToolResult { tool_call_id: call.id().to_string(), output: msg.clone() }` and returns `Ok(ToolCallOutcome::Result(msg))`. **Put the new gate directly after that block, in the same shape.**
- **`GhostPolicy`** (`src/daemon/policy.rs:10`) has `pub ssh_target: Option<String>`. A ghost with an `ssh_target` runs its commands on that host, not in a sandbox (`ghost_sandbox_pty`, `ghost_sandbox.rs:67`).
- **The call shapes** (`src/ai/types/pending.rs`):
  - `PendingCall { id, thought_signature, kind: CallKind }`;
  - `call.tool_name()` gives the tool name; `call.wire_name()` gives the same name except for an MCP call, where it is `mcp__<server>__<tool>`;
  - `run_terminal_command` is `CallKind::Foreground { host: Option<String>, … }` (line 383) or `CallKind::Background { host: Option<String>, … }` (line 393); both have `tool_name()` `run_terminal_command`;
  - `read_file` is `CallKind::File(FileCall::ReadFile { path, host, … })`, and `edit_file` is `CallKind::File(FileCall::EditFile { path, … })`.
- **The executor's modules** are declared at the top of `src/daemon/executor/mod.rs`, in order (`mod dispatch_fit;` at line 9, `mod ghost_exec;` at line 22). That file is allowlisted at `file src/daemon/executor/mod.rs 803` (`tests/hygiene_allowlist.txt`, near line 42).
- **A test that drives `execute_tool_call`:** `send_input_refuses_an_unparseable_shell_id_before_the_prompt` (`src/daemon/executor/dispatch_send_input.rs:200–260`). It builds a `SessionCtx` by hand from `SessionStore::new()`, `crate::shell::registry()`, `crate::bus::global()`, a `SandboxState`, `crate::mcp::McpSupervisor::new()` and `crate::daemon::run::RunRegistry::default()`. It reads the frames from a `tokio::io::duplex` pair. Copy it, passing **your own** `SandboxState` with the trial ghost registered.
- **Events:** `crate::daemon::utils::log_event(name, serde_json::json!({…}))`. A test that reaches `log_event` must first take `let (_home, _dir) = crate::test_home();`, or it panics.

## Required behaviour

1. **The registry** (`src/daemon/executor/fit_ghost.rs`, new; `mod fit_ghost;` in `executor/mod.rs`, in order among the module lines).
   - `pub(crate) struct FitGhost { pub sandbox: String, pub needs: Vec<String> }`, deriving `Debug, Clone, PartialEq`.
   - A new field on `SandboxState`: `pub(super) fit_ghosts: std::sync::Mutex<std::collections::HashMap<String, FitGhost>>`, keyed by the ghost's session id, with a doc comment: the trial ghosts (M49 08a), their trial sandbox and the needs they hit. `Default` still derives.
   - `pub(crate) const MAX_NEEDS: usize = 50;`
   - `pub(crate) fn register(sandboxes: &SandboxState, session: &str, sandbox: &str)` inserts `FitGhost { sandbox, needs: vec![] }`, replacing any entry for that session.
   - `pub(crate) fn sandbox_of(sandboxes: &SandboxState, session: &str) -> Option<String>` gives the registered sandbox.
   - `pub(crate) fn take(sandboxes: &SandboxState, session: &str) -> Option<FitGhost>` removes the entry and returns it. Phase 08b calls it when the ghost ends.

2. **What a trial ghost may do** (`fit_ghost.rs`): `pub(super) fn need_of(call: &PendingCall, ssh_target: Option<&str>) -> Option<String>`. `None` means the call runs as usual; `Some(need)` names what was refused.
   - `run_terminal_command` (`Foreground` or `Background`):
     - with a `host` that is `Some` and not `"local"` → `Some(format!("run_terminal_command host {host}"))`;
     - else, with `ssh_target` `Some(t)` → `Some(format!("run_terminal_command host {t}"))`;
     - else `None`. The command runs in the trial sandbox.
   - `read_file` → `Some(format!("read_file {path}"))`. `edit_file` → `Some(format!("edit_file {path}"))`. Both run on the daemon host, outside the sandbox, and a path the target reads is what a mount grants.
   - These tool names → `None`. Each acts on the ghost's own sandbox shells or on the conversation: `read_shell`, `read_shell_screen`, `watch_shell`, `find_in_shells`, `list_shells`, `get_shell_context`, `send_input`, `load_tools`, `recall_context`, `activate_skill`. Hold them in one `const TRIAL_ALLOWED: &[&str]`.
   - Every other call → `Some(call.wire_name().to_string())`. That covers MCP calls (`mcp__<server>__<tool>`), nested spawns, memory and artifact tools, `open_shell`, the config tools and every approval-gated write.

3. **The gate** (`fit_ghost.rs` plus one call site in `execute_tool_call`).
   - `pub(super) fn refusal(sandboxes: &SandboxState, session_id: Option<&str>, call: &PendingCall, ssh_target: Option<&str>) -> Option<String>`:
     1. If `session_id` is `None` or names no registered trial ghost → `None`. Chat sessions and ordinary ghosts are never touched.
     2. If `need_of(call, ssh_target)` is `None` → `None`.
     3. Otherwise record the need in that entry's `needs`. Do not add it again if it is already there, and stop adding once `needs.len() == MAX_NEEDS`.
     4. Log `log_event("fit_ghost_refused", json!({"session": sid, "need": need}))`.
     5. Return `Some(format!("Refused in a sandbox trial: {need}. The trial records it as a need for the fit; carry on without it."))`.
   - In `execute_tool_call`, right after the agent tool-policy block, in the same shape:
     ```text
     if let Some(msg) = fit_ghost::refusal(ctx.sandboxes, session_id, call, snap.ghost_policy.as_ref().and_then(|p| p.ssh_target.as_deref())) {
         client.send(Response::ToolResult { … output: msg.clone() }).await?;
         return Ok(ToolCallOutcome::Result(msg));
     }
     ```

4. **The route** (`ghost_sandbox.rs`).
   - `ensure_ghost_sandbox`: as its first statement, `if let Some(name) = super::fit_ghost::sandbox_of(sandboxes, session) { return Ok(name); }`. No profile is resolved, no preflight runs and nothing is created or added to `created`: the engine made the sandbox. Add one sentence to its doc comment saying so.
   - `teardown_ghost_sandbox` returns `Option<Teardown>`. For a registered trial ghost it returns `None` and makes no sbx call, because the engine tears the trial sandbox down after reading its policy log. Otherwise it returns `Some(…)` of what it returns today. Update its doc comment.
   - `ghost.rs`, `teardown_ghost_resources`: log `ghost_sandbox_teardown` only for `Some(outcome)`, with the same fields. Update the two tests at `ghost_sandbox.rs:1089` and `:1145` to expect `Some(…)`.

5. **Nothing else changes.** No new IPC type, config key or `PROTOCOL_VERSION` change. No change to `run_sandbox_name`, `ensure_sandbox`, `sbx_trial.rs`, `dispatch_fit.rs`, `route.rs`, the ghost turn loop or the chat client.

**Tests.** Put these in `fit_ghost.rs`'s `#[cfg(test)] mod tests`. Each builds its own `SandboxState::default()`. Each test that can reach `log_event` takes `let (_home, _dir) = crate::test_home();` first.
- **`need_of_allows_sandbox_work_and_names_the_rest`**, a table over `PendingCall`s built by hand:
  - `Foreground` with `host: None` → `None`; with `host: Some("local")` → `None`; with `host: Some("web1")` → `Some("run_terminal_command host web1")`;
  - `Background` with `host: None`, and `ssh_target` `Some("db01")` → `Some("run_terminal_command host db01")`;
  - `read_file` of `/etc/app.conf` → `Some("read_file /etc/app.conf")`;
  - `read_shell` → `None`;
  - an MCP call named `mcp__gh__search` → `Some("mcp__gh__search")`;
  - `spawn_ghost_shell` → `Some("spawn_ghost_shell")`;
  - `write_script` → `Some("write_script")`.

  Build each `CallKind` with its real fields. The compiler names them, and `src/ai/tools/dispatch_tests.rs` builds most of them.
- **`refusal_records_each_need_once_for_a_registered_ghost_only`.**
  - Register `"g1"` → `"de-fit-t1"`. A `read_file` of `/etc/app.conf` gives `Some(text)` containing `Refused in a sandbox trial: read_file /etc/app.conf`.
  - The same call again gives `Some` again, but `take(…, "g1")` then holds that need **once**. A `read_shell` call gives `None` and records nothing.
  - For an unregistered `"g2"`, and for `session_id: None`, the same `read_file` gives `None`.
  - After `take`, `sandbox_of(…, "g1")` is `None`.
- **`refusal_stops_recording_at_max_needs`.** `MAX_NEEDS + 5` distinct `read_file` paths each give `Some`, and `take` holds exactly `MAX_NEEDS` needs.
- **`a_trial_ghost_gets_the_trial_sandbox_and_keeps_it_at_exit`.**
  - Register `"g3"` → `"de-fit-t3"`. `ensure_ghost_sandbox(&state, &runner, &enabled_sbx(), "g3", None)` gives `Ok("de-fit-t3")`, and the fake records **no** call.
  - `teardown_ghost_sandbox(&state, &runner, "g3")` gives `None`, still with no call.
  - An unregistered `"g4"` gives `Some(_)` from `teardown_ghost_sandbox` and one recorded call whose first word is `rm`. The drained fake queue answers `Some(0)`.

  Use `crate::daemon::executor::ghost_sandbox::test_support::{fake, enabled_sbx}`.
- **`execute_tool_call_refuses_a_trial_ghost_call_outside_the_sandbox`.** Copy the `SessionCtx` from the send-input test, with your own `SandboxState` where `"g5"` is registered, and `session_id: Some("g5")`.
  - A `read_file` call of `/etc/app.conf` gives `ToolCallOutcome::Result(text)` containing `Refused in a sandbox trial`.
  - The frames hold one `Response::ToolResult` whose output is that text, and no `ToolStarted`. The gate sits before the feedback frames.
  - `take` holds `["read_file /etc/app.conf"]`.

**Gotchas.**
- **Caps.**
  - `ghost_sandbox.rs` production is about 420 lines, and `ghost.rs` is not near its cap.
  - `executor/mod.rs` is allowlisted at 803. The `mod` line and the gate grow it: set that line to the count the hygiene gate reports, with `M49 phase-07b2 / 08a` in its comment.
  - If the gate names any other file or function over its cap, add one allowlist line with the count it reports and the reason `M49 phase-08a — trial ghost gate`. Never squeeze blank lines or comments to fit.
- **No `#[allow]`.** `refusal` takes four arguments.
- **Test isolation.** Never register into `test_sandboxes()`, because libtest runs tests in parallel and the static is shared. Never let a test reach the real `sbx`: `teardown_ghost_sandbox` takes the runner you pass, so pass the fake.
- **The `clippy --fix` hook** deletes imports only tests use, so put test-only imports inside the test module. Do not use `sed -i`.

## Acceptance criteria

Today criterion 1 prints five `missing:` lines, and criteria 2 and 3 print `0`.

1. **The tests exist.** `cargo test` passes, and this loop prints nothing:
   `for t in need_of_allows_sandbox_work_and_names_the_rest refusal_records_each_need_once_for_a_registered_ghost_only refusal_stops_recording_at_max_needs a_trial_ghost_gets_the_trial_sandbox_and_keeps_it_at_exit execute_tool_call_refuses_a_trial_ghost_call_outside_the_sandbox; do grep -rqE "fn $t\\b" src/ || echo "missing: $t"; done`
2. **The module.** `grep -c '^pub mod fit_ghost;' src/daemon/executor/mod.rs` prints `1`. (Amended at the takeover: `register` and `take` have no caller until 08b, so the module is `pub`, as `sbx_trial` was before 07b2 used it.)
3. **The gate is wired.** `grep -c 'fit_ghost::gate(' src/daemon/executor/mod.rs` prints `1`. (Amended at the takeover: the reply moved into `fit_ghost::gate`, so `mod.rs` grows by 6 lines, not 15.)
4. **Mutation checks, run once each.** Paste the `test result:` lines. Restore each file with `git checkout -- <file>`, never from a backup copy, so commit your work first.
   - Delete the `fit_ghost::refusal` block from `execute_tool_call`. `execute_tool_call_refuses_a_trial_ghost_call_outside_the_sandbox` fails.
   - Delete the `sandbox_of` early return from `ensure_ghost_sandbox`. `a_trial_ghost_gets_the_trial_sandbox_and_keeps_it_at_exit` fails.
   - Drop the "already there" check in `refusal`. `refusal_records_each_need_once_for_a_registered_ghost_only` fails.
   - Make `need_of` return `None` for a `Foreground` call whatever its `host`. `need_of_allows_sandbox_work_and_names_the_rest` fails.
5. **Preservation.**
   - `git diff --stat 4ba79001 -- src/ipc.rs src/ipc_types.rs src/cli/ src/config/ src/daemon/executor/sbx_trial.rs src/daemon/executor/dispatch_fit.rs src/daemon/executor/route.rs Cargo.toml Cargo.lock` prints nothing.
   - `cargo test --test hygiene --test layering --test doc_truth` passes.
6. **No silencer.** `git diff 4ba79001 -- src/ | grep -c '^+.*#\[allow'` prints `0`.
7. **Evidence.** Paste into the Update Log each `test result:` line exactly as the command prints it: the lines from criterion 4, and the green lines for criteria 1 and 5. Use no `...` elisions and add no lines of your own.

## Scope

In scope:
- the `fit_ghost` registry, `need_of` and `refusal`;
- the `ensure_ghost_sandbox` route and the `teardown_ghost_sandbox` skip;
- the `execute_tool_call` gate;
- the tests.

Out of scope:
- Registering a ghost, starting it, capping its turns and the runbook trial report. Those are phase 08b.
- Anything in `trial_sandbox`.

## Instructions

Read the scoping hints above first, and widen your reading only if a hint proves wrong; log why in the Update Log. The closed file list is:
- `src/daemon/executor/fit_ghost.rs` (new);
- `src/daemon/executor/mod.rs`;
- `src/daemon/executor/ghost_sandbox.rs`;
- `src/daemon/ghost.rs`;
- `tests/hygiene_allowlist.txt`;
- this doc and the milestone README's row.

**Edit order.** Make your first edit by turn 10.
1. Create `fit_ghost.rs` with `FitGhost`, the three registry functions and `need_of`. Add the `SandboxState` field and the `mod` line, and write `need_of_allows_sandbox_work_and_names_the_rest`. Build and run that test.
2. Add `refusal` and its two tests. Run them.
3. Make the `ghost_sandbox.rs` route and teardown changes, the `ghost.rs` caller and the two test updates, plus `a_trial_ghost_gets_the_trial_sandbox_and_keeps_it_at_exit`. Run them.
4. Add the `execute_tool_call` gate and its test. Run it.
5. Run the four gates, then the hygiene fix-ups, then criterion 4.

You have up to 1200 turns, so use them efficiently. If a test hangs, a `timeout` kill means a hang, not a slow test: look for a lock held across a call that takes the same lock.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–5, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance criteria 1–6 hold.
4. **Evidence** — criterion 7: paste the outputs into the Update Log, then set Status to `review` here and in the milestone README.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-14 14:55 (started)

**Status:** in-progress.

**Task breakdown:**
1. Break down — task list recorded here; read the referenced files.
2. Implement — `fit_ghost.rs` registry + `need_of`; `refusal` + gate in `execute_tool_call`; route/teardown in `ghost_sandbox.rs` + `ghost.rs` caller; tests.
3. Definition of done — fmt, build, clippy, test; acceptance criteria 1–6.
4. Evidence — paste `test result:` lines into the Update Log.


### Takeover — 2026-12-14 (done)

The executor's run ended `hard_fail` at turn 110: 100 read-only calls in a row with no code edit. Its only
edits were the Status lines. The architect took the phase over (a3df9bdd) and built it as specified,
with two deviations, both amended into the criteria above:

- **`pub mod fit_ghost;` with `pub` `FitGhost`, `MAX_NEEDS`, `register`, `sandbox_of` and `take`.**
  `register` and `take` have no production caller until 08b, and clippy's dead-code lint fails on
  them under `-D warnings`. The spec forbids an `#[allow]`, so they are `pub`, as `sbx_trial` was
  before 07b2 used it. `need_of` and `refusal` stay `pub(super)`.
- **`fit_ghost::gate`.** The `ToolResult` reply lives in `gate(sandboxes, session_id, call,
  policy, client)`, so `execute_tool_call` grows by a five-line block. `mod.rs` is allowlisted at
  809 (it was 803), with the reason.

Evidence (a3df9bdd):

```
cargo test --lib fit_ghost
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 4438 filtered out; finished in 0.08s
cargo test (16 suites, test result: ok on each); lib under the sbx shim:
test result: ok. 4433 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 166.53s
criterion 4, mutation 1 (no gate in execute_tool_call):
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4442 filtered out; finished in 0.01s
criterion 4, mutation 2 (no sandbox_of early return):
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4442 filtered out; finished in 0.01s
criterion 4, mutation 3 (no "already there" check):
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4442 filtered out; finished in 0.05s
criterion 4, mutation 4 (Foreground always None):
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4442 filtered out; finished in 0.00s
criterion 5, cargo test --test hygiene --test layering --test doc_truth:
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.39s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.28s
```

Criterion 1 printed nothing, 2 and 3 printed `1`, the criterion 5 `git diff --stat` printed nothing,
and 6 printed `0`. fmt and clippy are clean. The leak check against the pre-dispatch marker printed
nothing. The sbx shim logged 0 calls for `cargo test --lib`, and `pgrep -fc '^/usr/bin/sbx daemon
start'` printed 0.
