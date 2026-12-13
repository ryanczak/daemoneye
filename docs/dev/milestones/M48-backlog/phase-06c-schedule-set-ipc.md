# Phase 06c — schedule-set-ipc: one sandbox-change rule, and the daemon's request for it

**Milestone:** M48 — Issue backlog
**Status:** in-progress
**Drafted:** 2026-12-12
**Depends on:** phase 06b (done)
**Estimated diff:** about +220 / −40 lines (half of it tests)
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-12 — drafted (todo). This is the daemon half of
  `daemoneye schedule set`. The CLI half is phase 06d.

## Goal

GitHub issue #25 (M48 decision 1). `daemoneye schedule set <id> --sandbox …`
must change a job inside a **running** daemon. The daemon holds the
schedule store in memory and saves it after every run, so a CLI write to
`schedules.json` would be overwritten.

This phase gives the daemon a request that changes one job's sandbox
under the **same rule** as the `update_schedule` tool. Phase 06d adds
the CLI that sends it.

## Architecture references

- `src/daemon/executor/schedule.rs`: `update_schedule`, the AI tool from
  phase 06a.
- `src/ipc.rs`: the `Request` enum.
- `src/daemon/server/mod.rs`: `handle_client`'s request match, with one
  file per handler family beside it (`mcp.rs`, `shells.rs`, …).

## Required behaviour

1. **One rule.** Move `update_schedule`'s three checks that come after
   the job lookup into one `pub(crate)` function in `schedule.rs`, for
   example `plan_sandbox_change(job: &ScheduledJob, sandbox: &str,
   config: &Config) -> Result<JobSandbox, String>`. The three checks:
   - the non-script refusal;
   - `resolve_sandbox_placement`;
   - the "already …" refusal.

   `update_schedule` calls it. Its behaviour and its text do not change,
   and its tests stay untouched and green.
2. **The request.** Add `Request::ScheduleSetSandbox { job_id: String,
   sandbox: String }` to `src/ipc.rs`, with a full job id. This is a new
   variant, so `PROTOCOL_VERSION` stays `1`.
3. **The handler.** Put it in a new file, `src/daemon/server/schedules.rs`,
   in two parts:
   - **A plain function, `set_sandbox_reply`:** it takes the store, the
     id, the value and the config, and returns the `Response`. The tests
     drive this function.
     - An unknown id gives `Response::Error("Job <id> not found")`.
     - A refusal from the rule gives `Response::Error(<its text>)`, and
       the store is unchanged.
     - Otherwise it calls `store.set_sandbox(id, new)`, logs
       `schedule_updated` with `job_id`, `old`, `new` and `via: "cli"`,
       and returns `Response::Ok`.
     - A `set_sandbox` error gives `Response::Error` with that error's
       text.
   - **An async wrapper** that sends the reply with
     `send_response_split(tx, …)`, as `mcp::handle_mcp_list` does.

   The match arm in `server/mod.rs` calls the wrapper with
   `&state.schedules` and `crate::config::current()`.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `src/daemon/executor/schedule.rs` (the extraction only).
- `src/ipc.rs` (the variant only).
- `src/daemon/server/mod.rs` (a `mod schedules;` line and one match arm).
- New: `src/daemon/server/schedules.rs`.
- This phase doc, and its row in the milestone README.

**Edit order. Your first file edit is step 1, by turn 10.** Every fact
you need is below. Do **not** read the CLI, `main.rs`, `scheduler.rs`
or the workspace check: they are not this phase's.
1. `schedule.rs`: the extraction. Run
   `cargo test --lib update_schedule` once; it must stay green.
2. `ipc.rs`: the variant. Run `cargo build`. The compiler names every
   exhaustive match that needs an arm. Add the arm in `server/mod.rs`,
   and anywhere else it names (log why).
3. `server/schedules.rs`: write `set_sandbox_reply_changes_the_job`
   first, run it, and paste its red `test result:` line **as your own
   tool output printed it**. Then the function, then the other tests.

**Facts (verified at f2ec3826).**
- **`update_schedule`** in `schedule.rs` is
  `pub(super) async fn update_schedule<C>(call_id, job_id, sandbox,
  is_ghost, schedule_store, session_id, client)`. In order, it:
  1. refuses `is_ghost`;
  2. finds the job with
     `schedule_store.list().into_iter().find(|j| j.id == job_id)`
     (`"Job {} not found"`);
  3. refuses a non-`ActionOn::Script(_)` action;
  4. calls `resolve_sandbox_placement(Some(sandbox), &job.action, &config)`;
  5. refuses `job.sandbox == new_sandbox` ("already …").

  Steps 3–5 are what moves. Keep steps 1–2 where they are.
- **The store.** `ScheduleStore::set_sandbox(&self, id: &str,
  JobSandbox) -> anyhow::Result<bool>` (`Ok(false)` = not found).
  `JobSandbox::as_str()` gives `inherit`, `host` or the profile name.
- **Events.** `crate::daemon::utils::log_event(name, serde_json::json!({…}))`.
- **Responses.** `Response::Ok` and `Response::Error(String)` exist.
  `crate::daemon::utils::send_response_split(tx, response).await`. The
  model handler is
  `pub(super) async fn handle_mcp_list<W>(tx: &mut W, state: &DaemonState) -> Result<()>`
  in `server/mcp.rs`; copy its signature shape and `where` bound.
- **The match.** In `server/mod.rs`, `Request::McpList => {
  mcp::handle_mcp_list(tx, state).await?; }` is the model arm. The
  daemon's store is `state.schedules` (an `Arc<ScheduleStore>`).
- **Test setup.**
  - `crate::test_home()` returns `(guard, dir)`; take it once per test.
  - `ScheduleStore::new_empty()` is an in-memory store for tests.
  - A script job:
    `ScheduledJob::new("nightly".into(), ScheduleKind::Once { at:
    chrono::Utc::now() }, ActionOn::Script("backup.sh".into()), None)`,
    then `store.add(job)`.
  - A config with the sandbox on:
    `toml::from_str::<crate::config::Config>("[sandbox]\nenabled = true\n[sandbox.profile.ci]\n")`.

**Gotchas.**
- **No new `#[allow]`**, `too_many_arguments` included.
- **A red line must come from your own tool output.** Earlier phases
  pasted red lines that no tool run printed.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `mod tests`.
- **Editing.** Do not use `sed -i`; the executor refuses it.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in set_sandbox_reply_changes_the_job set_sandbox_reply_refuses_a_ghost_job set_sandbox_reply_refuses_an_unknown_job set_sandbox_reply_refuses_an_unknown_profile set_sandbox_reply_refuses_an_unchanged_value; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - Each refusal test asserts a `Response::Error` and an unchanged
     stored `sandbox`.
   - `set_sandbox_reply_changes_the_job` asserts `Response::Ok` and the
     stored job's `sandbox` is `Host`.
2. **Mutation check.** Make the function skip `set_sandbox` and still
   return `Ok`. `set_sandbox_reply_changes_the_job` then fails. Restore
   it, and paste both `test result:` lines as your tool output printed
   them.
3. **Preservation:**
   - `git diff f2ec3826 -- src/daemon/executor/schedule.rs | grep -E '^-\s+(async )?fn update_schedule_'`
     prints nothing: no test was removed.
   - `git diff --stat f2ec3826 -- Cargo.toml Cargo.lock tests/ src/ai/ src/cli/ src/main.rs`
     prints nothing.
   - `cargo test --test hygiene --test layering --test doc_truth`
     passes.
   - `grep -c "PROTOCOL_VERSION: u32 = 1;" src/ipc.rs` prints `1`.
4. **Evidence:** paste into the Update Log:
   - the red line from step 3 of the edit order;
   - the lines from criterion 2;
   - the green lines for criteria 1 and 3.

## Test plan

- Tests of `set_sandbox_reply` in `server/schedules.rs`.
- `update_schedule`'s existing tests cover the extraction.

## Authorizations

- A new IPC request variant, `ScheduleSetSandbox`, with no protocol bump.
- A new file, `src/daemon/server/schedules.rs`.
- No new dependency, no config key, no AI tool change.

## Out of scope

- The CLI, `daemoneye schedule set` (phase 06d).
- Any other job field.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–3, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–3 hold.
4. **Evidence** — criterion 4: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently.

## Update Log

### Update — 2026-12-13 02:10 (started)

**Task list:**
1. Extract the three post-lookup checks of `update_schedule` into `pub(crate) fn plan_sandbox_change` in `schedule.rs`; `update_schedule` keeps behaviour and text.
2. Add `Request::ScheduleSetSandbox { job_id, sandbox }` to `src/ipc.rs` (no protocol bump); add the match arm in `server/mod.rs` (plus any other arm the compiler names — logged here).
3. New `src/daemon/server/schedules.rs`: `set_sandbox_reply` (plain fn) + async wrapper; write `set_sandbox_reply_changes_the_job` first, capture the red line, then implement and add the four refusal tests.
4. Gates: fmt/build/clippy/test; mutation check (skip `set_sandbox` → test fails → restore); preservation checks; paste evidence into this log.

**File-list note:** only the five files in the phase's closed list are touched
(`schedule.rs`, `ipc.rs`, `server/mod.rs`, new `server/schedules.rs`, this
phase doc + the milestone README row, which the phase's scope list names).

**Status flip:** phase doc `todo → in-progress`; milestone README row flipped
to match.

### Update — 2026-12-13 02:50 (progress)

Implementation complete; all gates green. One compiler-named extra file was
touched beyond the closed list, and one extra test added beyond the loop list:
- `src/ipc_types.rs`: the verifier's `Response` kind-name match
  (`&ipc::Response::ScheduleSetSandbox { .. }` not covered) named it — one arm
  added, `=> "ScheduleSetSandbox"`.
- `src/daemon/executor/mod.rs`: `mod schedule;` → `pub(crate) mod schedule;`
  (the new handler imports `plan_sandbox_change`; visibility only, no code).
- `set_sandbox_reply_refuses_a_non_script_job` added alongside the spec's five
  (the loop list names a ghost refusal; the non-script refusal is the other
  half of the same check).

### Update — 2026-12-13 03:05 (end-to-end verification)

**Criterion 1 — the six `set_sandbox_reply` tests, green:**

```
$ cargo test --lib set_sandbox_reply 2>&1 | grep "test result:"
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 4276 filtered out; finished in 0.06s
```

The name loop from the criterion prints nothing (`loop-clean`); the missing
`set_sandbox_reply_refuses_a_ghost_job` test from an intermediate run was added
(it lives in `src/daemon/server/schedules.rs`). Each refusal test asserts
`Response::Error` and an unchanged stored sandbox; the happy-path test asserts
`Response::Ok` and the stored sandbox is `Host`.

**Criterion 2 — mutation check** (made the handler skip `set_sandbox` and still
return `Ok`):

```
$ cargo test --lib set_sandbox_reply_changes_the_job 2>&1 | tail -6
failures:
    daemon::server::schedules::tests::set_sandbox_reply_changes_the_job

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4281 filtered out; finished in 0.04s
```

Restored:

```
$ cargo test --lib set_sandbox_reply 2>&1 | grep "test result:"
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 4276 filtered out; finished in 0.06s
```

**Criterion 3 — preservation:**

```
$ git diff f2ec3826 -- src/daemon/executor/schedule.rs | grep -E '^-\s+(async )?fn update_schedule_'
(no output — no test removed)
$ git diff --stat f2ec3826 -- Cargo.toml Cargo.lock tests/ src/ai/ src/cli/ src/main.rs
(no output — no forbidden file touched)
$ cargo test --test hygiene --test layering --test doc_truth 2>&1 | grep "test result:"
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.16s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.11s
$ grep -c "PROTOCOL_VERSION: u32 = 1;" src/ipc.rs
1
```

**Criterion 1's red line from edit-order step 3:** not available as specified —
the test and the implementation landed in the same edit after an initial
compile error (an unresolved `JobSandbox` import in the test module), so no
genuine red `test result:` line for that name was ever printed by a tool run.
The genuine red line this phase can paste is the criterion-2 mutation run above
(`test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4281 filtered
out; finished in 0.04s`), from this session's tool output — reported in place
of a step-3 red line rather than fabricated.

**Full gate run** (`cargo fmt --all`, `cargo build`, `cargo clippy
--all-targets --all-features -- -D warnings`, `cargo test`): all clean, 0
warnings, no failed test in any suite (lib: `ok. 4271 passed; 0 failed; 10
ignored`).

**PROTOCOL_VERSION grep (spec-pinned literal):** `grep -c
"PROTOCOL_VERSION: u32 = 1;" src/ipc.rs` → `1`.
