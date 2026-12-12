# Phase 05 — job-sandbox-field: a scheduled job says where it runs

**Milestone:** M48 — Issue backlog
**Status:** todo
**Drafted:** 2026-12-12
**Depends on:** phase 04 (done)
**Estimated diff:** about +400 / −40 lines (half of it tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-12 — drafted (todo).
- 2026-12-12 — PE confirmed two architect calls: with `[sandbox]` disabled every job runs on the host, whatever its field; `schedule_command` refuses an unconfigured profile name before any prompt.

## Goal

GitHub issue #25, first half (M48 decision 1). With `[sandbox] enabled`,
every scheduled script job runs in a sandbox under
`[sandbox] script_profile`, or under the default profile with **no
network** when that is unset or unknown. There is no per-job way out.
Jobs that need egress, host files or the host environment fail. The
dead-man check, which reads the host's event log, raises a false
`DEADMAN FAIL` every five minutes.

The PE's decision: a per-job `sandbox` field on `ScheduledJob`, with
three values:
- `inherit` (the default, today's behaviour);
- `host`;
- a sandbox profile name.

`schedule_command` takes it, and its approval panel says where the job
will run, naming the host case as unsandboxed. The fail-closed fallback
for an unset or unknown profile stays.

The `update_schedule` tool, the `schedule set` CLI and the no-network
warning are phase 06.

## Architecture references

- `src/scheduler.rs`: `ScheduledJob` (its `last_error` field shows the
  `#[serde(default)]` pattern that keeps old `schedules.json` files
  loading), `ScheduledJob::new`, the `describe` helpers and the store's
  tests.
- `src/daemon/scheduled.rs`: `run_script_job`, which picks host or
  sandbox from `config.sandbox.enabled` alone; `run_script_in_sandbox`,
  which passes `config.sandbox.script_profile`; and the tests in
  `scheduled_tests.rs`.
- `src/daemon/executor/sbx_lifecycle.rs`: `profile_for`, the fail-closed
  fallback. Read it; do not change it.
- `schedule_command` from schema to executor:
  - `src/ai/tools/defs.rs` (its entry);
  - `src/ai/tools/args.rs`;
  - `src/ai/types/pending.rs` (`ScheduleCall::ScheduleCommand`);
  - `src/ai/types/pending_wire.rs`;
  - `src/ai/tools/dispatch_tests.rs`;
  - `src/daemon/executor/dispatch_schedule.rs`;
  - `src/daemon/executor/schedule.rs`: `run_schedule_command`, the
    `ScheduleWritePrompt` it sends (its `action` string is what the
    panel shows), and `list_schedules`.

## Required behaviour

1. **The field.**
   - `ScheduledJob` gains `sandbox`, a small type with three cases:
     inherit, host, and a profile name.
   - It is stored in `schedules.json` as a plain string: `"inherit"`,
     `"host"` or the profile name.
   - A job without the key (every existing store) loads as `inherit`,
     through `#[serde(default)]`.
   - The strings `inherit` and `host` are always the keywords, never
     profile names.
   - `ScheduledJob::new` sets `inherit`. Its callers do not change; a
     separate setter or builder sets another value.
2. **Routing a script job** (`run_script_job`). With `[sandbox] enabled`:
   - `inherit`: today's path, the sandbox under `script_profile`.
   - `host`: the host path, exactly as when the sandbox is disabled.
   - A profile name: the sandbox under **that** profile, through the
     same `ensure_sandbox` path. A profile that is not configured gets
     `profile_for`'s fail-closed default, as an unknown
     `script_profile` does today.

   With `[sandbox]` disabled, every job runs on the host whatever its
   field, which is today's behaviour. The field does not change alert
   or ghost jobs.

   The run's teardown (`teardown_job_run`) follows the **same** decision.
   It tears a sandbox down only for a run that went to a sandbox, so a
   `host` job with the sandbox enabled has nothing to tear down. Decide
   where the job runs once, in `run_script_job`, and hand that decision
   to both the runner and the bookkeeping.
3. **`schedule_command`.**
   - A new optional `sandbox` argument (a string): `"inherit"`,
     `"host"` or a profile name. Omitted means `inherit`.
   - Refused with no prompt, naming the reason:
     - a profile name that is not configured under
       `[sandbox.profile.*]` (the result lists the configured names);
     - `sandbox` given with `ghost_runbook` (a ghost's sandbox comes
       from its agent).
   - The approval panel says where the job will run, as a clause on
     its `action` text. With the sandbox enabled:
     - `host`: "runs on the host, unsandboxed";
     - a profile: "runs in sandbox profile `<name>`";
     - `inherit`: "runs in sandbox profile `<script_profile>`", or
       "runs in the default sandbox (no network)" when `script_profile`
       is unset.

     With the sandbox disabled there is no clause: everything runs on
     the host.
   - The created job carries the field.
4. **`list_schedules`.** A job whose field is not `inherit` shows it
   (`sandbox: host` or `sandbox: <profile>`).

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `src/scheduler.rs`.
- `src/daemon/scheduled.rs` and `src/daemon/scheduled_tests.rs`.
- The `schedule_command` chain:
  - `src/ai/tools/defs.rs` (its entry only);
  - `src/ai/tools/args.rs` and `src/ai/tools/dispatch_tests.rs`;
  - `src/ai/types/pending.rs` and `src/ai/types/pending_wire.rs`;
  - `src/daemon/executor/dispatch_schedule.rs` and
    `src/daemon/executor/schedule.rs`.
- This phase doc, and its row in the milestone README.

No other docs. `CLAUDE.md`, the README and the prompt (`sre.toml`) are
phase 12's.

**Edit order.** Make the first file edit by turn 10. The facts below
spare you the reading.
1. `src/scheduler.rs`: the type, the field and its serde. Write
   `old_store_loads_jobs_as_inherit` first, and paste its red
   `test result:` line.
2. The routing in `scheduled.rs`, and its tests.
3. The argument chain (`defs.rs` → `args.rs` → `pending.rs` /
   `pending_wire.rs` → `dispatch_schedule.rs`). Run `cargo build`
   after it.
4. `schedule.rs`: the refusals, the panel clause, the job, and
   `list_schedules`.

**Facts (verified at 4a409044).** Don't re-read files to re-derive these.
- **Routing.** `run_script_job` (`src/daemon/scheduled.rs`) picks with
  `if config.sandbox.enabled { run_script_in_sandbox(…) } else
  { run_script_on_host(…) }`.
  - `run_script_in_sandbox` passes
    `config.sandbox.script_profile.as_deref()` down to the sandbox
    lifecycle. A profile job passes its own name there instead.
  - The post-run tail is `script_job_bookkeeping`. It calls
    `teardown_job_run(job, reg, config, sandboxes)`, which closes the
    owner's shells and, when `config.sandbox.enabled`, tears the
    sandbox down.
- **Configured profiles** are `config.sandbox.profile`, a
  `HashMap<String, SandboxProfile>` (`src/config/sandbox.rs`).
  `config.sandbox.script_profile` is an `Option<String>`.
- **The panel.** `run_schedule_command` (`src/daemon/executor/schedule.rs`)
  sends `Response::ScheduleWritePrompt { id, name, kind, action:
  action.describe() }`, where `ActionOn::describe` is in
  `src/scheduler.rs`. Append the clause to that `action` string at the
  send. Don't change `ActionOn::describe`, which other callers share.
  - The ghost-session refusal is just above the send. Put the new
    refusals next to it, before the prompt.
  - The executor tests in that file drive the tool through
    `crate::daemon::executor::client::StreamClient::new(&mut out, &mut rx)`
    and read the frames from `out`. Copy the shape of the nearest one.
- **The serde default.** `ScheduledJob.last_error` shows the
  `#[serde(default)]` pattern.
- **The tool's arguments.** `ScheduleCall::ScheduleCommand` in
  `src/ai/types/pending.rs` is a struct variant with
  `ghost_runbook: Option<String>`, `cron`, `tz` and others. Add
  `sandbox: Option<String>` beside them.

**Gotchas.**
- **Do not change `profile_for`.** Its fail-closed default is the
  decision.
- **`spawn_detached` cannot run under a test binary.** Test the routing
  through the seams the scheduled tests already use. A routing test
  can assert *which* path ran, host or sandbox, and with *which*
  profile name, without running a real sandbox. If no seam exposes
  that, add the smallest pure "where does this job run" function and
  test it.
- **`large_enum_variant`.** If clippy flags `ScheduleCall` after the
  new field, box the variant's arguments in a struct, as
  `ArtifactCall::CreateAgent(Box<CreateAgentCall>)` does. Never add
  `#[allow]`.
- **`crate::test_home()`** is not re-entrant: take it once per test.
  Schedule stores in tests live under a temp path, never the real
  `~/.daemoneye/var/schedules.json`.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `#[cfg(test)]` items.
- **Editing.** Do not use `sed -i`; the executor refuses it. Edit with
  `patch` against a unique `old` text.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in old_store_loads_jobs_as_inherit job_sandbox_round_trips_as_a_string a_host_job_runs_on_the_host_with_the_sandbox_enabled an_inherit_job_runs_in_the_script_profile a_profile_job_runs_in_its_own_profile sandbox_disabled_runs_every_job_on_the_host schedule_command_refuses_an_unknown_sandbox_profile schedule_command_refuses_sandbox_with_a_ghost_runbook schedule_command_panel_names_the_host_case schedule_command_parses_sandbox list_schedules_shows_a_non_inherit_sandbox; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - `old_store_loads_jobs_as_inherit` loads a `schedules.json` text
     with no `sandbox` key.
   - `schedule_command_panel_names_the_host_case` reads the
     `ScheduleWritePrompt` frame from the client's output and asserts
     that its `action` contains `unsandboxed`.
2. **Mutation check.** Make the routing ignore the field, so that every
   job takes the `config.sandbox.enabled` branch as today.
   `a_host_job_runs_on_the_host_with_the_sandbox_enabled` then fails.
   Restore it, and paste both `test result:` lines.
3. **Preservation:**
   - `git diff --stat 4a409044 -- Cargo.toml Cargo.lock tests/ src/daemon/executor/sbx_lifecycle.rs`
     prints nothing.
   - `cargo test --test hygiene --test layering --test doc_truth`
     passes.
   - `grep -c "PROTOCOL_VERSION: u32 = 1;" src/ipc.rs` prints `1`.
4. **Evidence:** paste into the Update Log:
   - the red line from step 1 of the edit order;
   - the lines from criterion 2;
   - the green lines for criteria 1 and 3.

## Test plan

- Serde and store tests in `src/scheduler.rs` (criterion 1).
- Routing tests in `scheduled_tests.rs` (criteria 1 and 2).
- `schedule_command` parse tests in `dispatch_tests.rs`, and executor
  tests in `schedule.rs` through the `StreamClient` harness
  (criterion 1).
- A real host job with the sandbox enabled is phase 12's live check.

## Authorizations

- A new optional `schedule_command` argument, `sandbox`. The tool stays
  core and approval-gated.
- A new `schedules.json` field, defaulted, so old stores load.
- No IPC protocol change: the panel clause rides in the existing
  `action` string. No new dependency, no new config key.

## Out of scope

- `update_schedule`, `daemoneye schedule set`, and the start / reload /
  `doctor` no-network warning (phase 06).
- Changing `profile_for`, or refusing an unknown profile at run time.
- A sandbox for ghost or alert jobs.

## Spec

1. **Break down** — read the files named in Architecture references,
   and record a task list in the Update Log.
2. **Implement** — Required behaviours 1–4, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–3 hold.
4. **Evidence** — criterion 4: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log
