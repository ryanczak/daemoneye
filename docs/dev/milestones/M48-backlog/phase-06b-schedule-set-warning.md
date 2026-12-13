# Phase 06b — schedule-set-warning: `schedule set` and the no-network job warning

**Milestone:** M48 — Issue backlog
**Status:** todo
**Drafted:** 2026-12-12
**Depends on:** phase 06a (done)
**Estimated diff:** about +400 / −40 lines (half of it tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-12 — drafted (todo).

## Goal

GitHub issue #25, the last part (M48 decision 1).

1. The user can change a script job's `sandbox` from the shell, with no
   chat: `daemoneye schedule set <id> --sandbox <inherit|host|profile>`.
2. A **warning at start, reload and `doctor`** names every job that will
   run in a sandbox with no network, which is the failure the issue
   reports. The warning comes from the workspace check, which is already
   logged at start, carried in the reload reply and shown by `doctor`.
3. The workspace check's unused-profile rule stops calling a profile
   unused when only a scheduled job names it.

## Architecture references

- `src/daemon/executor/schedule.rs`: `update_schedule` (phase 06a). It
  refuses a non-script job, resolves the value through
  `resolve_sandbox_placement`, and refuses an unchanged value, all
  before its prompt.
- `src/scheduler.rs`: `ScheduleStore::set_sandbox`, `load_or_create`,
  `JobSandbox`, `JobStatus`.
- `src/daemon/scheduled.rs`: `script_job_placement` (private) and
  `ScriptPlacement`.
- `src/daemon/executor/sbx_lifecycle.rs`: `profile_for`. Read it, but
  do not change it.
- `src/cli/local_cmds.rs`: `run_sched_cancel` (UUID-prefix matching
  against `schedules.json`). `src/main.rs`: `SchedCommands` and its
  dispatch.
- `src/cli/commands/ipc_client.rs`: `request_once`. `crate::daemon::daemon_liveness`
  and `DaemonLiveness`.
- `src/ipc.rs`: `Request`, `Response::Ok`, `Response::Error(String)`.
  `src/daemon/server/mod.rs`: the request match. `src/daemon/server/`
  holds one file per handler family.
- `src/daemon/workspace_check.rs`: `check_workspace` and
  `unused_profile_diagnostics`.

## Required behaviour

1. **One rule for a sandbox change.** Move `update_schedule`'s three
   pre-prompt checks into one function that takes the job, the value and
   the config, and returns the new `JobSandbox` or the refusal text:
   - not a script job;
   - an unknown profile;
   - the value it already has.

   `update_schedule` calls it with unchanged behaviour (its tests stay
   green, untouched), and so does the IPC handler below.
2. **IPC.** A new `Request::ScheduleSetSandbox { job_id, sandbox }`,
   with a full job id.
   - The daemon finds the job in its own store and applies the rule.
   - It calls `set_sandbox`, logs `schedule_updated` with `job_id`,
     `old`, `new` and `via: "cli"`, and replies `Response::Ok`.
   - On a refusal or an unknown id it replies
     `Response::Error(<text>)` and changes nothing.

   This adds a variant, so `PROTOCOL_VERSION` does not change.
3. **The CLI: `daemoneye schedule set <id> --sandbox <value>`.**
   - `<id>` is a UUID prefix, matched against `schedules.json` exactly
     as `schedule cancel` does: no match or an ambiguous match exits 1
     with its message.
   - With the daemon `Running` (`daemon_liveness`), the CLI sends the
     request:
     - On `Ok` it prints `Job <name> (<id8>): sandbox <old> → <new>`.
     - On `Error(text)` it prints the text to stderr and exits 1.
     - The file is **not** written. The daemon's in-memory store is the
       one that saves.
   - With the daemon `NotRunning`, the CLI loads the store and the config
     itself, applies the same rule, calls `set_sandbox`, and prints the
     same line.
   - With any other liveness state, it refuses with exit 1 and writes
     nothing: "the daemon is not answering; not editing schedules.json
     under it".
4. **The no-network warning.** The workspace check gets a rule over the
   jobs in `schedules.json`:
   - It applies only when `[sandbox] enabled` is set.
   - It covers script jobs whose status is not `Cancelled`.
   - A job is flagged when its placement is a sandbox (the same decision
     `run_script_job` makes) whose profile (`profile_for`) has
     `network = "none"`.
   - Such a job gets one `Warning`. The `file` is the schedules path, and
     the message names:
     - the job's name and short id;
     - the profile, or "the default sandbox". A profile name that is not
       configured, so that `profile_for` falls back, is named as such.
     - the fix:
       `daemoneye schedule set <id8> --sandbox host` or a profile with
       network.
   - A missing `schedules.json` gives no diagnostic, and the check never
     creates it. An unreadable one gives one `Warning` naming the file,
     and the rest of the check carries on.
5. **Unused profiles.** `unused_profile_diagnostics` also counts a
   profile named by any job's `sandbox` as used.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `src/daemon/executor/schedule.rs` (the extraction and its use; its
  existing tests must not change).
- `src/ipc.rs` (the variant only), `src/daemon/server/mod.rs` (one match
  arm) and a **new** `src/daemon/server/schedules.rs` (the handler and
  its tests).
- `src/main.rs` (`SchedCommands::Set` and its dispatch) and
  `src/cli/local_cmds.rs` (`run_sched_set`).
- `src/daemon/scheduled.rs` (only to make `script_job_placement` and
  `ScriptPlacement` `pub(crate)`) and `src/daemon/workspace_check.rs`.
- This phase doc, and its row in the milestone README.

**Edit order.** Make the first file edit by turn 10. The facts below
spare you the reading.
1. `workspace_check.rs`: the no-network rule, and its test
   `workspace_warns_on_a_no_network_job`. Paste that test's red
   `test result:` line **as your own tool output printed it**.
2. The rest of `workspace_check.rs`: the other rule tests and the
   unused-profile change.
3. The extraction in `schedule.rs`. Then run
   `cargo test --lib update_schedule` once. It stays green.
4. The IPC variant, its handler and its tests.
5. The CLI.

**Facts (verified at 16682e15).** Don't re-read files to re-derive these.
- **The store.** `ScheduleStore::load_or_create(path)` reads the file
  when it exists and returns an empty store when it does not. It never
  writes. `ScheduleStore::set_sandbox(id, JobSandbox)` exists (phase
  06a). `JobStatus` is `Pending`, `Running`, `Succeeded`,
  `Failed(String)` or `Cancelled`. `Config::schedules_path()` gives the
  file.
- **Placement.** `script_job_placement(&JobSandbox, &Config) ->
  ScriptPlacement` returns `Host` when the sandbox is disabled or the
  job is `host`, and otherwise `Sandbox(Option<String>)`, where `None`
  means the default profile.
  - `profile_for(&cfg.sandbox, name.as_deref())` returns the configured
    profile, or the default one for `None` or an unknown name.
  - `SandboxProfile.network` is a `crate::config::SandboxNetwork`, and
    `SandboxNetwork::None` is the no-network case (the default).
- **`update_schedule`** (`schedule.rs`, around line 446).
  - It checks `is_ghost` first, then the unknown id. Keep both of those
    in `update_schedule`.
  - Then it checks the non-script action, calls
    `resolve_sandbox_placement(Some(sandbox), &job.action, &config)`,
    and refuses when `job.sandbox == new_sandbox`. Those three checks
    are what moves.
  - Make the new function `pub(crate)`.
- **IPC.**
  - `Request` is in `src/ipc.rs`, which has about 730 production lines,
    so there is room.
  - `Response::Ok` and `Response::Error(String)` exist.
  - The server's `handle_client` match is in `src/daemon/server/mod.rs`;
    `Request::McpList` → `mcp::handle_mcp_list(tx, state)` is a model
    arm.
  - The daemon's store is `state.schedules`.
- **CLI.**
  - `request_once(Request) -> Result<Response>` is
    `pub(crate)` in `src/cli/commands/ipc_client.rs`.
    `crate::daemon::daemon_liveness().await` (it is `async`) returns
    `DaemonLiveness` (`NotRunning`, `Unresponsive`, …, `Running`).
  - The `SchedCommands` match in `main.rs` is inside the `async fn
    dispatch_subcommand_group`, so `run_sched_set` may be `async`.
  - `run_sched_cancel` in `local_cmds.rs` is the prefix-match model.
    Put the testable core (store + config + id + value, returning the
    line or the refusal) in a function apart from the `exit(1)` wrapper,
    and test that core.
- **The workspace check** has inline tests, three of them named
  `workspace_check_…`. They show how to set up a temp `HOME` and a
  config.

**Gotchas.**
- **`crate::test_home()`** is not re-entrant: take it once per test.
  Write `schedules.json` under the test's temp `HOME`, never the real
  one.
- **No new `#[allow]`**, `too_many_arguments` included: pass a struct.
- **A red line must come from your own tool output.** Earlier phases
  pasted red lines that no tool run printed.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `#[cfg(test)]` items.
- **Editing.** Do not use `sed -i`; the executor refuses it.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in workspace_warns_on_a_no_network_job workspace_is_quiet_for_a_host_job workspace_is_quiet_with_the_sandbox_disabled workspace_skips_a_cancelled_job workspace_names_an_unconfigured_job_profile workspace_counts_a_job_profile_as_used workspace_check_leaves_a_missing_schedules_file_absent schedule_set_sandbox_request_changes_the_job schedule_set_sandbox_request_refuses_a_ghost_job schedule_set_sandbox_request_refuses_an_unknown_job sched_set_without_a_daemon_edits_the_store sched_set_refuses_an_ambiguous_prefix; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - `workspace_warns_on_a_no_network_job` asserts exactly one
     `Warning` whose message names the job and `schedule set`.
   - `workspace_check_leaves_a_missing_schedules_file_absent` asserts
     that the file still does not exist after the check.
   - `schedule_set_sandbox_request_refuses_a_ghost_job` asserts a
     `Response::Error` and an unchanged stored `sandbox`.
2. **Mutation check.** Make the no-network rule skip every job.
   `workspace_warns_on_a_no_network_job` then fails. Restore it, and
   paste both `test result:` lines as your tool output printed them.
3. **Preservation:**
   - `git diff --stat 16682e15 -- Cargo.toml Cargo.lock tests/ src/daemon/executor/sbx_lifecycle.rs src/ai/`
     prints nothing.
   - `git diff 16682e15 -- src/daemon/executor/schedule.rs | grep -E '^-\s+(async )?fn update_schedule_'`
     prints nothing: no `update_schedule` test was removed.
   - `cargo test --test hygiene --test layering --test doc_truth`
     passes.
   - `grep -c "PROTOCOL_VERSION: u32 = 1;" src/ipc.rs` prints `1`.
4. **Evidence:** paste into the Update Log:
   - the red line from step 1 of the edit order;
   - the lines from criterion 2;
   - the green lines for criteria 1 and 3.

## Test plan

- Workspace rule tests in `workspace_check.rs` (criteria 1 and 2).
- Handler tests in the new `server/schedules.rs`, driving it with an
  in-memory writer and a test `DaemonState`
  (`DaemonState::new_for_test_parts` takes a schedule store).
- CLI core tests in `local_cmds.rs`.
- A real `schedule set` against a running daemon is phase 12's live
  check.

## Authorizations

- A new IPC request variant, `ScheduleSetSandbox`, with no protocol bump.
- A new CLI subcommand, `daemoneye schedule set`.
- A new workspace-check `Warning` rule.
- No new dependency, no new config key, no AI tool change.

## Out of scope

- Any other job field.
- The existing `schedule cancel` / `delete` writing `schedules.json`
  under a running daemon. That is a known pre-existing race; note it,
  do not fix it.
- Changing `profile_for`.

## Spec

1. **Break down** — read the files named in Architecture references,
   and record a task list in the Update Log.
2. **Implement** — Required behaviours 1–5, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–3 hold.
4. **Evidence** — criterion 4: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log
