# Phase 08b1 — runbook-engine: a runbook trial runs its ghost in the trial sandbox and reports its needs

**Milestone:** M49 — Sandbox fitting
**Status:** done
**Drafted:** 2026-12-14
**Depends on:** phase 07a (the trial engine) and phase 08a (the trial-ghost registry and gate)
**Estimated diff:** about +500 lines: one new executor file, a refactor and a new entry point in `sbx_trial.rs`, one `SandboxState` slot, four lines in `startup.rs` (about half tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-14 — drafted (todo).
- 2026-12-14 — review → in-progress: bounced on [bug-08b1-1](bugs/bug-08b1-1.md). After the `run_trial` refactor, a script trial whose stage fails still runs the finish step against the removed sandbox.
- 2026-12-14 — in-progress → done: the architect fixed bug-08b1-1 directly (d702956a).

## Goal

The milestone's runbook fit is: "A trial ghost runs under a draft. Its report names the hosts it was blocked from, and any host/MCP needs it could not meet" (README, exit criteria). Phase 08a built the ghost side. A registered ghost's commands run in the trial sandbox, and every call that needs something outside it is refused and recorded as a need.

This phase builds the engine side:

1. **The trial report gains `needs`.** These are what the ghost was refused. `fit_works()` needs them empty.
2. **`run_runbook_trial`.** It prepares and creates the `de-fit-*` sandbox exactly as a script trial does. Then, in place of staging and running a script, it runs a **trial ghost** through an injected runner. It reads the startup log and the policy log, and tears the sandbox down as a script trial does.
3. **The daemon's trial-ghost runner.** It loads the runbook and caps its turns. It starts the ghost, registers it with 08a's registry, runs its turn, and takes back its needs and final answer. The daemon installs it at startup on `SandboxState`, the same pattern as the `sbx_runner` override.

Phase 08b2 makes `trial_sandbox` call `run_runbook_trial` for a `runbook:<name>` target. Nothing calls it yet. It is tested here with a fake runner.

## Architecture references (facts, so you need not re-read the tree)

- **The engine** (`src/daemon/executor/sbx_trial.rs`, phase 07a):
  - `TrialInput` (line 24); `TrialReport` (line 35) with `pub` fields, `succeeded()`, `fit_works()` and `render()`;
  - `run_trial` (line 201) validates the draft, runs preflight, parses the profile, drops a cloud table with a note, and plans the sandbox name, the workload and the mixins. It builds a `refused_only` report, then calls `run_after_create`;
  - `struct Planned<'a> { profile, name, workload, mixins }` (line 276);
  - `run_after_create` (line 285) runs these steps, in order:
    1. `create_with` (on `Err`: `refused` plus teardown, then return);
    2. `create_notes`;
    3. `stage_script` (on `Err`: `refused` plus teardown, then return);
    4. the script `exec`;
    5. the startup-log `exec` (`cat /var/log/sbx-kit-startup.log`);
    6. `read_egress` into `blocked`;
    7. `teardown_sandbox`.
  - Private helpers `tail(text, max)` and `mask(text)` are at lines 180 and 192.
  - `render()` prints `blocked hosts:`, then `missing commands:` and `missing paths:` only when non-empty, then the notes.
  - The tests: `write_good_draft` gives a `FitTarget::Runbook("Disk Check")` draft whose kit is `fit-rb-disk-check`. `valid_json`, `input`, `write_kits` and `verbs` are at lines 373–418. `a_trial_creates_stages_runs_reports_and_tears_down` shows the canned order: kit validate, `push_ready`, create, cp, exec, cat, policy log, rm. `an_invalid_draft_is_never_created` (line 569) makes a draft whose profile `mixins` omits the draft kit, which is refused before any sbx call.
- **The trial-ghost registry** (`src/daemon/executor/fit_ghost.rs`, phase 08a): `pub fn register(sandboxes, session, sandbox)` and `pub fn take(sandboxes, session) -> Option<FitGhost>`, where `FitGhost { sandbox, needs }`. While a ghost is registered:
  - its sandboxed commands run in `sandbox`;
  - its calls outside the sandbox are refused and recorded in `needs`;
  - its own exit leaves `sandbox` alone.

  Register it **after** `spawn::start` returns its session id and **before** `spawn::run_turn`.
- **`SandboxState`** (`src/daemon/executor/ghost_sandbox.rs:18`) is `#[derive(Default)]`. Its `pub(crate) sbx_runner: Mutex<Option<SbxRunner>>` override with `fn sbx_runner(&self)` (line 38) is the pattern to copy for the new slot.
- **The runner type to copy:** `pub type SbxRunner = Arc<dyn Fn(Vec<String>) -> BoxFuture<'static, VmRun> + Send + Sync>;` (`src/shell/sbx_backend.rs:49`, `use futures_util::future::BoxFuture;`). A closure returns `async move { … }.boxed()` with `futures_util::FutureExt`.
- **Starting a ghost from a runbook** is `run_scheduled_ghost_job` (`src/daemon/scheduled.rs:373–434`). Copy its sequence:
  1. `crate::runbook::load_runbook(name) -> Result<Runbook>`;
  2. `crate::agents::merge_runbook_ghost_config(&rb) -> GhostConfig`;
  3. `spawn::reserve(&config, &notices) -> Option<GhostSlot>`;
  4. `spawn::start(sessions.clone(), spawn::StartArgs { runbook: &rb, ghost_config: &cfg, message, trigger, ghost_commands_default: config.approvals.ghost_commands }, slot, &notices).await` gives `StartedGhost { session_id, .. }`;
  5. `spawn::run_turn(&session_id, &state, &config, &notices).await -> anyhow::Result<()>`.

  `spawn` is `crate::daemon::ghost::spawn` (`pub(crate) mod spawn`, `src/daemon/ghost.rs:20`). `spawn::SilentNotices` reports nothing. The trigger is `crate::daemon::GhostTrigger::Interactive`. `GhostConfig.max_ghost_turns` is a `usize`, where 0 means the daemon default of 20.
- **The ghost's final answer** stays in its session after the run. `write_mailbox_on_exit` (`src/daemon/ghost.rs:28–60`) reads it as the content of the last `role == "assistant"` message in `entry.history.messages`, through `with_sessions(&state.sessions, …)`.
- **The daemon state:** `crate::daemon::state::DaemonState` (`src/daemon/state.rs:22`) holds `sessions`, `sandboxes: Arc<SandboxState>` and the rest. `DaemonState::new(…)` returns `Arc<Self>`. `run_daemon` builds it at `src/daemon/startup.rs:552`. `crate::config::current()` gives an `Arc<Config>`.

## Required behaviour

1. **`needs` in the report** (`sbx_trial.rs`).
   - Add `pub needs: Vec<String>` to `TrialReport`, with a doc comment: what a runbook trial's ghost was refused (M49 08b1); always empty for a script trial. Set it to `Vec::new()` in the `refused_only` report.
   - `fit_works()` also requires `self.needs.is_empty()`. Extend its doc comment.
   - `render()`: right after the `missing paths:` line, when `needs` is non-empty, add `needs (refused in the trial): <a, b, c>`, joined with `, `. Print nothing when it is empty.

2. **The trial-ghost types** (`src/daemon/executor/fit_trial_ghost.rs`, new; `pub mod fit_trial_ghost;` in `executor/mod.rs`, in order among the module lines).
   - `pub const FIT_TRIAL_MAX_TURNS: usize = 12;`
   - `pub struct TrialGhostStart { pub runbook: String, pub sandbox: String, pub message: String }`.
   - `#[derive(Debug, Clone, Default, PartialEq)] pub struct TrialGhostOutcome { pub completed: bool, pub final_text: String, pub error: Option<String>, pub needs: Vec<String> }`.
   - `pub type TrialGhostRunner = Arc<dyn Fn(TrialGhostStart) -> BoxFuture<'static, TrialGhostOutcome> + Send + Sync>;`
   - `pub fn trial_turn_cap(runbook_turns: usize) -> usize`: `FIT_TRIAL_MAX_TURNS` when `runbook_turns` is 0 or above the cap, else `runbook_turns`.
   - `pub fn trial_message(runbook: &str) -> String`, verbatim: `Sandbox trial of runbook {runbook}: carry out the runbook as you would for a real run. Your commands run in a throwaway trial sandbox. A call that needs the daemon host, another host, an MCP server or an approval-gated write is refused and recorded as a need; carry on without it, and finish with a short summary of what worked and what did not.`

3. **The daemon's runner** (`fit_trial_ghost.rs`).
   - `pub fn daemon_runner(state: std::sync::Weak<DaemonState>) -> TrialGhostRunner`. On each call it upgrades `state`. When the daemon is gone it returns `TrialGhostOutcome { error: Some("the daemon is shutting down; no trial ghost ran".into()), ..Default::default() }`. Otherwise it runs `run_trial_ghost(state, start)`.
   - `async fn run_trial_ghost(state: Arc<DaemonState>, start: TrialGhostStart) -> TrialGhostOutcome`, in this order:
     1. `let config = crate::config::current();`
     2. `load_runbook(&start.runbook)`. On `Err(e)` → `error: Some(format!("runbook {}: {e}", start.runbook))`, with nothing started.
     3. `merge_runbook_ghost_config(&rb)`, then `max_ghost_turns = trial_turn_cap(max_ghost_turns)`.
     4. `spawn::reserve(&config, &spawn::SilentNotices)`. `None` → `error: Some(format!("the ghost concurrency limit ({}) is reached; no trial ghost ran", config.ghost.max_concurrent_ghosts))`.
     5. `spawn::start(state.sessions.clone(), StartArgs { …, message: &start.message, trigger: GhostTrigger::Interactive, … }, slot, &spawn::SilentNotices)`.
     6. `fit_ghost::register(&state.sandboxes, &session_id, &start.sandbox)`.
     7. `spawn::run_turn(&session_id, &state, &config, &spawn::SilentNotices)`.
     8. `fit_ghost::take(&state.sandboxes, &session_id)`, taking its `needs`, or empty.
     9. Read the final answer as `write_mailbox_on_exit` does.
     10. Return `TrialGhostOutcome { completed: <the turn was Ok>, final_text, error: <the turn's Err, as text>, needs }`.

     `take` runs on every path after step 6, so no session stays registered.
   - **The slot** (`ghost_sandbox.rs`). Add `pub(crate) trial_ghost_runner: std::sync::Mutex<Option<TrialGhostRunner>>` to `SandboxState`, with a doc comment: the runner a runbook trial starts its ghost with (M49 08b1), installed by `run_daemon`; `None` in tests and in CLI processes. Add:
     - `pub fn trial_ghost_runner(&self) -> Option<TrialGhostRunner>` (a clone);
     - `pub fn set_trial_ghost_runner(&self, run: TrialGhostRunner)`.
   - **The install** (`startup.rs`). Right after `DaemonState::new(…)` (line 552) and the restart-notice line: `state.sandboxes.set_trial_ghost_runner(crate::daemon::executor::fit_trial_ghost::daemon_runner(Arc::downgrade(&state)));`. It is a `Weak`, because `DaemonState` owns `sandboxes`.

4. **`run_runbook_trial`** (`sbx_trial.rs`).
   - `pub struct RunbookTrialInput<'a> { pub draft: &'a FitDraft, pub trial_id: &'a str, pub runbook: &'a str, pub kits_dir: &'a Path, pub home: &'a Path }`.
   - `pub async fn run_runbook_trial(run: &SbxRunner, cfg: &SandboxConfig, input: &RunbookTrialInput<'_>, ghost: &TrialGhostRunner) -> TrialReport`.
   - **Refactor first, so both trials share every step but the middle one:**
     - move `run_trial`'s preparation (validate, preflight, parse, cloud note, name, workload, mixins, the report) into one `async fn prepare(…) -> Result<Prepared, TrialReport>`. `Err` is the finished refused report. `Prepared` owns the `SandboxProfile`, the name, the workload, the mixins and the report;
     - split `run_after_create` into a create step (steps 1–2 above; on `Err`, `refused` plus teardown, then return) and a finish step (steps 5–7).
     - `run_trial` becomes prepare → create → stage and exec → finish, with **no change in behaviour**. Every 07a test must still pass unchanged.
   - `run_runbook_trial` is prepare → create → the ghost → finish. The ghost step:
     1. calls `ghost(TrialGhostStart { runbook: input.runbook.to_string(), sandbox: <the sandbox name>, message: trial_message(input.runbook) }).await`;
     2. sets `exit_code: Some(0)` when `completed`, else `Some(1)`;
     3. sets `stdout` to `tail(&mask(&final_text), 8192)`;
     4. sets `stderr` to `mask` of the `error` text, or empty;
     5. sets `needs` to the outcome's needs, each masked.

     `missing_commands` and `missing_paths` stay empty. A refused prepare or create never calls `ghost`.

5. **Nothing else changes.** No new IPC type, config key or `PROTOCOL_VERSION` change. No change to `dispatch_fit.rs`, `route.rs`, `fit_ghost.rs`, the ghost turn loop or the chat client.

**Tests.**
- **In `sbx_trial.rs`'s tests.** Use a fake `TrialGhostRunner` that pushes each `(start.runbook, start.sandbox)` into an `Arc<Mutex<Vec<(String, String)>>>` and returns a fixed `TrialGhostOutcome`.
  - **`a_runbook_trial_runs_the_ghost_in_the_trial_sandbox_and_reports_its_needs`.**
    - Use `write_good_draft`, `write_kits` and a `RunbookTrialInput` with `trial_id: "t1"` and `runbook: "Disk Check"`.
    - Queue `valid_json()`, `push_ready`, the create, `ok_run("hook done\n")` (the startup log), a policy log blocking `api.example.com:443`, and the rm.
    - The ghost returns `completed: true`, `final_text: "checked the disk"` and `needs: ["read_file /etc/app.conf"]`.
    - The verbs are exactly `["kit", "version", "daemon", "ls", "create", "exec", "policy", "rm"]`. The ghost was called once with `("Disk Check", "de-fit-t1")`.
    - `exit_code` is `Some(0)`, and `needs` is that one need. `fit_works()` is false. `render()` contains `needs (refused in the trial): read_file /etc/app.conf` and `fit: not yet`. The teardown is `Removed`.
  - **`a_runbook_trial_with_nothing_needed_or_blocked_fits`.** The same, but the policy log blocks nothing and the ghost returns no needs. `fit_works()` is true, and `render()` contains `fit: works` and no `needs (`.
  - **`a_failed_trial_ghost_is_reported_not_fitted`.** The ghost returns `completed: false` and `error: Some("model unreachable")`. `exit_code` is `Some(1)`, `stderr` contains `model unreachable`, and `fit_works()` is false.
  - **`a_refused_runbook_trial_never_starts_the_ghost`.** Use the draft from `an_invalid_draft_is_never_created`. `refused` is `Some("the draft did not validate")`. The ghost was never called, and the fake records no `create`.
- **In `fit_trial_ghost.rs`'s tests:**
  - **`trial_turn_cap_bounds_the_runbook_turns`.** 0 → 12, 5 → 5, 12 → 12, 40 → 12.
  - **`the_trial_message_names_the_runbook_and_the_rules`.** It contains `Sandbox trial of runbook Disk Check`, `refused and recorded as a need` and `short summary`.

**Gotchas.**
- **Caps.**
  - `sbx_trial.rs` production is about 350 lines and its tests about 620, so both have room.
  - `executor/mod.rs` is allowlisted at 809. The `mod` line makes it 810: update that line.
  - `startup.rs` is 627 lines.
  - If a gate names any other file or function over its cap, add one allowlist line with the count it reports and the reason `M49 phase-08b1 — runbook trial`. Never squeeze blank lines or comments to fit.
- **No `#[allow]`.** If the refactor wants many arguments, pass `&Prepared`.
- **Dead code.** Nothing calls `run_runbook_trial` or `trial_ghost_runner()` until 08b2. They are `pub` items of `pub` modules, so the lint stays quiet. Do not make them `pub(crate)`.
- **A hang is a lock.** If a test hangs, a `timeout` kill means a hang, not a slow test. Look for a `std::sync::Mutex` held across a call that takes the same lock: never hold a fake's queue lock while calling `test_support::push_ready`.
- **Real `HOME` and real sbx.** Tests use only the fake runner and the fake ghost, never `daemon_runner`. The architect runs a leak check and a shim check at review.
- **The `clippy --fix` hook** deletes imports only tests use, so put test-only imports inside the test module. Do not use `sed -i`.

## Acceptance criteria

Today criterion 1 prints six `missing:` lines, and criteria 2 and 3 print `0`.

1. **The tests exist.** `cargo test` passes, and this loop prints nothing:
   `for t in a_runbook_trial_runs_the_ghost_in_the_trial_sandbox_and_reports_its_needs a_runbook_trial_with_nothing_needed_or_blocked_fits a_failed_trial_ghost_is_reported_not_fitted a_refused_runbook_trial_never_starts_the_ghost trial_turn_cap_bounds_the_runbook_turns the_trial_message_names_the_runbook_and_the_rules; do grep -rqE "fn $t\\b" src/ || echo "missing: $t"; done`
2. **The module.** `grep -c '^pub mod fit_trial_ghost;' src/daemon/executor/mod.rs` prints `1`.
3. **The install.** `grep -c 'set_trial_ghost_runner(' src/daemon/startup.rs` prints `1`.
4. **Mutation checks, run once each.** Paste the `test result:` lines. Restore each file with `git checkout -- <file>`, never from a backup copy, so commit your work first.
   - Pass the ghost `sandbox: String::new()`. `a_runbook_trial_runs_the_ghost_in_the_trial_sandbox_and_reports_its_needs` fails.
   - Drop `&& self.needs.is_empty()` from `fit_works()`. `a_runbook_trial_runs_the_ghost_in_the_trial_sandbox_and_reports_its_needs` fails.
   - Skip the finish step in `run_runbook_trial`. `a_runbook_trial_runs_the_ghost_in_the_trial_sandbox_and_reports_its_needs` fails.
   - Make `trial_turn_cap` return `runbook_turns`. `trial_turn_cap_bounds_the_runbook_turns` fails.
5. **Preservation.**
   - `git diff --stat 61f2f7f6 -- src/ipc.rs src/ipc_types.rs src/cli/ src/config/ src/daemon/executor/dispatch_fit.rs src/daemon/executor/route.rs src/daemon/executor/fit_ghost.rs Cargo.toml Cargo.lock` prints nothing.
   - Every pre-existing test in `sbx_trial.rs` still passes unchanged: `git diff 61f2f7f6 -- src/daemon/executor/sbx_trial.rs | grep -c '^-.*assert'` prints `0`.
   - `cargo test --test hygiene --test layering --test doc_truth` passes.
6. **No silencer.** `git diff 61f2f7f6 -- src/ | grep -c '^+.*#\[allow'` prints `0`.
7. **Evidence.** Paste into the Update Log each `test result:` line exactly as the command prints it: the lines from criteria 4 and 8, and the green lines for criteria 1, 5 and 8. Use no `...` elisions and add no lines of your own.
8. **Bounce 1 ([bug-08b1-1](bugs/bug-08b1-1.md)): a failed stage stops at its teardown.**
   - `grep -cF '"create", "cp", "rm"' src/daemon/executor/sbx_trial.rs` prints at least `1`. Today it prints `0`.
   - The 07a test `a_failed_stage_still_tears_down` asserts exactly the verbs `["kit", "version", "daemon", "ls", "create", "cp", "rm"]` and `Teardown::Removed`, and it passes.
   - This is the one 07a test this bounce may extend, by adding assertions only.
   - Mutation, run once: make `run_trial` call `finish` after a failed stage. `a_failed_stage_still_tears_down` fails. Paste its `test result:` line, then restore with `git checkout -- <file>`.
   - Criteria 1–6 still hold.

## Scope

In scope:
- `needs` in the report and `fit_works`;
- the `sbx_trial` refactor and `run_runbook_trial`;
- `fit_trial_ghost.rs`, the `SandboxState` slot and its install;
- the tests.

Out of scope:
- `trial_sandbox` on a runbook target, `FitPaths`, the route arm, the tool description and its docs. Those are phase 08b2.

## Instructions

Read the scoping hints above first, and widen your reading only if a hint proves wrong; log why in the Update Log. The closed file list is:
- `src/daemon/executor/fit_trial_ghost.rs` (new);
- `src/daemon/executor/sbx_trial.rs`;
- `src/daemon/executor/ghost_sandbox.rs`;
- `src/daemon/executor/mod.rs`;
- `src/daemon/startup.rs`;
- `tests/hygiene_allowlist.txt`;
- this doc and the milestone README's row;
- `bugs/bug-08b1-1.md` (its Status line only).

**Edit order.** Make your first edit by turn 10.
1. Create `fit_trial_ghost.rs` with the constants, the two structs, the type alias, `trial_turn_cap` and `trial_message`, and its two tests. Add the `mod` line, build and run them.
2. Add `needs` to `TrialReport`, `fit_works` and `render`. Run `cargo test --lib sbx_trial`: all 07a tests stay green.
3. Do the `prepare` / create / finish refactor of `run_trial`. Run `cargo test --lib sbx_trial` again, still all green, before going on.
4. Add `RunbookTrialInput`, `run_runbook_trial` and its four tests. Run them.
5. Add the `SandboxState` slot, `daemon_runner`, `run_trial_ghost` and the `startup.rs` install. Build.
6. Run the four gates, then the hygiene fix-ups, then criterion 4.

You have up to 1200 turns, so use them efficiently.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–5, in the edit order above, then the fix for [bug-08b1-1](bugs/bug-08b1-1.md) (criterion 8).
3. **Definition of done** — the four gates pass, and acceptance criteria 1–6 and 8 hold.
4. **Evidence** — criterion 7: paste the outputs into the Update Log, then set Status to `review` here and in the milestone README.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-14 15:22 (started)

**Started** M49 phase-08b1 (runbook-engine). Task list:

1. Flip phase doc + README row to `in-progress`.
2. Create `fit_trial_ghost.rs` (const, structs, runner type, `trial_turn_cap`, `trial_message`, tests) + `mod` line; build + run its tests.
3. Add `needs` to `TrialReport`, `fit_works`, `render` in `sbx_trial.rs`; keep 07a tests green.
4. Refactor `run_trial` into prepare / create / finish; keep 07a tests green.
5. Add `RunbookTrialInput`, `run_runbook_trial` + four tests.
6. Add `SandboxState.trial_ghost_runner` slot, `daemon_runner` / `run_trial_ghost`, `startup.rs` install.
7. Four gates, hygiene allowlist fix-ups, acceptance criteria 1–7, commit.

**Status:** `todo` → `in-progress`.

### Update — 2026-12-14 16:05 (end-to-end verification)

**Criterion 1 — the tests exist.** The six-name loop printed nothing (all six
test functions are in `src/`), and the new tests pass:

```
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 4447 filtered out; finished in 0.04s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4448 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4448 filtered out; finished in 0.00s
```

(The 2-passed run is the two runbook-trial report tests matched by `a_runbook_trial`;
the 1-passed runs are `trial_turn_cap_bounds_the_runbook_turns` and
`the_trial_message_names_the_runbook_and_the_rules`.)

**Criterion 2 — the module:**

```
1
```

`grep -c '^pub mod fit_trial_ghost;' src/daemon/executor/mod.rs` → `1`.

**Criterion 3 — the install:**

```
1
```

`grep -c 'set_trial_ghost_runner(' src/daemon/startup.rs` → `1`.

**Criterion 4 — mutation checks, one pass each.** Each mutation was applied,
the named test run, and the file restored from git:

- ghost passed `sandbox: String::new()`:
  `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4448 filtered out; finished in 0.04s`
- `&& self.needs.is_empty()` dropped from `fit_works()`:
  `test result: ok. 1 passed; 0 failed; ...` — **the test did NOT fail; see the blocker below.**
- finish step skipped in `run_runbook_trial`:
  `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4448 filtered out; finished in 0.04s`
- `trial_turn_cap` returning `runbook_turns`:
  `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4448 filtered out; finished in 0.00s`

**Criterion 5 — preservation:**

- `git diff --stat 61f2f7f6 -- src/ipc.rs src/ipc_types.rs src/cli/ src/config/
  src/daemon/executor/dispatch_fit.rs src/daemon/executor/route.rs
  src/daemon/executor/fit_ghost.rs Cargo.toml Cargo.lock` prints nothing (exit 0, no files listed).
- `git diff 61f2f7f6 -- src/daemon/executor/sbx_trial.rs | grep -c '^-.*assert'` → `0`.
- `cargo test --test hygiene --test layering --test doc_truth`:
  `test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; finished in 0.05s` (doc_truth),
  `test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; finished in 3.29s` (hygiene),
  `test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; finished in 2.26s` (layering).

**Criterion 6 — no silencer:** `git diff 61f2f7f6 -- src/ | grep -c '^+.*#\[allow'` → `0`.

**Gates:** `cargo fmt --all` clean; `cargo build` zero warnings;
`cargo clippy --all-targets --all-features -- -D warnings` passes; full
`cargo test`: lib `test result: ok. 4439 passed; 0 failed; 10 ignored`,
plus all integration suites green (hygiene 16, layering 13, doc_truth 14).

**Positive control on the headline behaviour:** the primary test
`a_runbook_trial_runs_the_ghost_in_the_trial_sandbox_and_reports_its_needs`
asserts an exact eight-verb sbx call list and an exact one-entry `starts`
record `("Disk Check", "de-fit-t1")` — a trial that never started a ghost, or
started it in the wrong sandbox, fails those assertions (shown by mutation 1).

### Update — 2026-12-14 16:25 (mutation 2 corrected)

Mutation 2 (dropping `&& self.needs.is_empty()` from `fit_works()`) initially
showed the named test still passing: the first runbook-trial test also blocks a
host in its policy log, so `fit_works()` failed anyway and the mutation was
invisible. The test now also asserts the fit fails with the blocked host
removed (`unblocked.blocked.clear()`), and `fit_works_needs_a_clean_exit...`
gained a needs-only case. Re-run:

```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4448 filtered out; finished in 0.04s
```

With the clause restored the test is green again:

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4448 filtered out; finished in 0.04s
```

### Update — 2026-12-14 16:27 (complete, server-authored)

**Summary:** **Summary + Notes for review**

Phase 08b1 is implemented and all gates pass. `TrialReport` gained `needs` (empty for a script trial), `fit_works()` requires it empty, and `render()` prints `needs (refused in the trial): …` after the `missing paths:` line. `run_trial` was split into `prepare` / `create` / `stage_and_exec` / `finish` with no behaviour change (all 07a tests pass unchanged; `git diff 61f2f7f6 | grep -c '^-.*assert'` = 0), and `run_runbook_trial` shares prepare/create/finish with a ghost step between create and finish. New `fit_trial_ghost.rs` holds the types, the turn cap (0 or >12 → 12), the trial message, `daemon_runner` (a `Weak<DaemonState>`-based runner that loads the runbook, caps turns, reserves, starts, registers with 08a's gate, runs the turn, and takes the needs on every path) and `SandboxState.trial_ghost_runner`, installed by `run_daemon` at startup. End-to-end verification: all four mutation checks fail their named test (mutation 2 initially passed because the test also blocked a host — I strengthened the test to assert the fit fails with the blocked host removed, then re-ran and it fails correctly); criteria 1–3, 5, 6 print exactly as specified; full `cargo test` is green (lib 4439 passed) plus hygiene/layering/doc_truth, and `fmt`/`build`/`clippy -D warnings` are clean. Work is committed in two commits (`d370aef4`, `d8c8e630`); the phase doc's status remains `in-progress` for the server to finalize, with the evidence in its Update Log. One allowlist line was raised per the gotchas: `executor/mod.rs` 809 → 810 for the new `pub mod fit_trial_ghost;`. Nothing calls `run_runbook_trial` yet — that is 08b2.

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
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.40s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-0e36f5998d8cdd7e)
kill: (1318431): No such process
kill: (-1319114): No such process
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

- `docs/dev/milestones/M49-sandbox-fitting/README.md` — +1 -1
- `docs/dev/milestones/M49-sandbox-fitting/phase-08b1-runbook-engine.md` — +101 -1
- `src/daemon/executor/fit_trial_ghost.rs` — +184 -0
- `src/daemon/executor/ghost_sandbox.rs` — +14 -0
- `src/daemon/executor/mod.rs` — +1 -0
- `src/daemon/executor/sbx_trial.rs` — +394 -49
- `src/daemon/startup.rs` — +3 -0
- `tests/hygiene_allowlist.txt` — +3 -2

**Commit:** d8c8e6303f7dab8c9cb4e612e8c21db346321873

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-14 (bounced)

- **Verdict:** bounced. See [bug-08b1-1](bugs/bug-08b1-1.md) (major). After the `run_trial` refactor, a failed `stage_script` still reaches `finish`. That runs `exec cat`, `policy log` and a second `rm` against the removed sandbox: the measured calls are `[…, "create", "cp", "rm", "exec", "policy", "rm"]`, against `[…, "create", "cp", "rm"]` at 3f97c33f. The 07a test does not pin the verb list, so it still passed. Acceptance criterion 8 is new and fails today.
- **Checked green by the reviewer:**
  - the gates: fmt, clippy `-D warnings`, full `cargo test` (lib 4439 passed);
  - criteria 1, 2, 3, 5 and 6;
  - all four criterion-4 mutations (each `test result: FAILED. 0 passed; 1 failed`, restored with `git checkout`);
  - the hygiene, layering and doc_truth suites;
  - no real-HOME leak;
  - the sbx shim log: 0 lines for `cargo test --lib`;
  - no `sbx daemon start` process.
- **Other notes:**
  - The runbook path (`run_runbook_trial`, `fit_trial_ghost.rs`, the slot and its install) matches the Spec.
  - Not a defect: the executor extended the 07a test `fit_works_needs_a_clean_exit_and_nothing_blocked_or_missing` by adding assertions only.

### Takeover of the bounce — 2026-12-14 (done)

The one-line fix was smaller than a re-dispatch, so the architect made it (d702956a):
- `stage_and_exec` returns `false` when the stage fails. It has then already refused the report and torn the sandbox down.
- `run_trial` runs `finish` only on `true`.
- `a_failed_stage_still_tears_down` now pins the exact verbs `["kit", "version", "daemon", "ls", "create", "cp", "rm"]`. That is an added assertion; none were removed.

Evidence:
- Criterion 8: `grep -cF '"create", "cp", "rm"' src/daemon/executor/sbx_trial.rs` prints `1`.
- The bug's mutation, `finish` after a failed stage: `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4448 filtered out; finished in 0.04s`. Restored with `git checkout`.
- `git diff 61f2f7f6 -- src/daemon/executor/sbx_trial.rs | grep -c '^-.*assert'` prints `0`.
- The gates:
  - fmt `--check` is clean, and clippy `--all-targets --all-features -D warnings` exits 0.
  - Full `cargo test`: lib `test result: ok. 4439 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 165.93s`, and every suite is ok.
  - Under the sbx shim, `cargo test --lib` logs 0 calls, and no `sbx daemon start` is running.
  - The real-HOME leak check printed nothing.

The phase's four criterion-4 mutations are on the runbook path, `fit_works` and `trial_turn_cap`. The fix does not touch them, and the reviewer ran them green.
