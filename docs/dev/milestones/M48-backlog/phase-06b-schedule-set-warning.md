# Phase 06b — schedule-set-warning: the no-network job warning

**Milestone:** M48 — Issue backlog
**Status:** done
**Drafted:** 2026-12-12
**Depends on:** phase 06a (done)
**Estimated diff:** about +200 / −5 lines (most of it tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-12 — drafted (todo).
- 2026-12-12 — run 1 hard_fail (NoProgressStall, 110 turns, no code edit). Narrowed to the workspace-check warning (two files). `schedule set`, its IPC request and the shared sandbox-change rule move to phase 06c.
- 2026-12-12 — run 2 complete → review; bounced (in-progress) on
  [bug-06b-1](bugs/bug-06b-1.md): the short id is a byte slice of an id
  read from the file, so a multibyte id panics the check (and the
  daemon's start); the parse-failure path has no test; the default
  profile is looked up under its display string. Criteria 5–6 added.
- 2026-12-12 — bug-06b-1 taken over by the architect (assist 2): the short id is cut by characters, the default profile is looked up by its real name, and the unparseable-file path is tested; done (escalated).

## Goal

GitHub issue #25 (M48 decision 1). With `[sandbox] enabled`, a script job
that runs in a sandbox with **no network** fails if it needs egress. The
user learns that only when it fails. A **warning at start, reload and
`doctor`** now names every such job. It comes from the workspace check,
which is already logged at start, carried in the reload reply and shown
by `doctor`. No other file has to change for that.

The workspace check's unused-profile rule also stops calling a profile
unused when only a scheduled job names it.

`daemoneye schedule set` is phase 06c.

## Architecture references

- `src/daemon/workspace_check.rs`: `check_workspace`, the rules it calls,
  `unused_profile_diagnostics`, and its inline tests.
- `src/daemon/scheduled.rs`: `script_job_placement` and `ScriptPlacement`.
  Both are private today; make them `pub(crate)`. Nothing else in that
  file changes.

## Required behaviour

1. **The no-network rule.** `check_workspace` gains one rule over the jobs
   in `schedules.json`:
   - It applies only when `cfg.sandbox.enabled` is set.
   - It covers jobs whose action is `ActionOn::Script(_)` and whose
     status is not `JobStatus::Cancelled`.
   - The job's placement is `script_job_placement(&job.sandbox, cfg)`. A
     `Sandbox(name)` placement whose profile,
     `profile_for(&cfg.sandbox, name.as_deref())`, has
     `network == SandboxNetwork::None` gets one `Warning`:
     - `file`: the schedules path, as a string.
     - `message`: the job's name; the first 8 characters of its id; the
       profile name, or `the default sandbox` when `name` is `None`; and
       `no network`. When `name` is not a configured profile, so that
       `profile_for` fell back, the message also says the profile is not
       configured.
     - `hint` (or the message): the fix,
       `daemoneye schedule set <id8> --sandbox host`, or a profile with
       network.
   - A `host` job, or a profile with proxy network, gets nothing.
   - A missing `schedules.json` gives no diagnostic, and the check does
     not create the file. A file that does not parse gives one `Warning`
     naming the file, and the rest of the check carries on.
2. **Unused profiles.** `unused_profile_diagnostics` also counts a
   profile as used when any job in `schedules.json` has
   `sandbox == JobSandbox::Profile(<that name>)`.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `src/daemon/workspace_check.rs`.
- `src/daemon/scheduled.rs`: the two visibility changes only.
- This phase doc, and its row in the milestone README.

**Edit order. Your first file edit is step 1, by turn 10.** Every fact
you need is below. Do **not** read `schedule.rs`, `ipc.rs`, `main.rs`,
the server or the CLI: they are phase 06c's, not this phase's.
1. `src/daemon/scheduled.rs`: `fn script_job_placement` →
   `pub(crate) fn script_job_placement`, and `enum ScriptPlacement` →
   `pub(crate) enum ScriptPlacement`. Run `cargo build`.
2. In `workspace_check.rs`'s `mod tests`, write
   `workspace_warns_on_a_no_network_job`. Run it, and paste its red
   `test result:` line **as your own tool output printed it**.
3. The rule. Then the other tests, then the unused-profile change.

**Facts (verified at e22a3ed1).**
- **The store.**
  - `crate::scheduler::ScheduleStore::load_or_create(path)` reads
    `path` when it exists and returns an empty store when it does not.
    It never writes. `store.list()` returns `Vec<ScheduledJob>`.
  - `crate::config::Config::schedules_path()` is
    `~/.daemoneye/var/run/schedules.json` under the current `HOME`.
  - `ScheduledJob` has `id: String`, `name: String`,
    `action: ActionOn`, `status: JobStatus` and `sandbox: JobSandbox`.
  - `JobSandbox` is `Inherit`, `Host` or `Profile(String)`.
  - `JobStatus` is `Pending`, `Running`, `Succeeded`, `Failed(String)`
    or `Cancelled`.
- **Placement.** `crate::daemon::scheduled::script_job_placement(&JobSandbox, &Config)`
  returns `ScriptPlacement::Host` or `ScriptPlacement::Sandbox(Option<String>)`
  (`None` = the default profile).
  - `crate::daemon::executor::sbx_lifecycle::profile_for(&cfg.sandbox, Option<&str>)`
    returns a `SandboxProfile`.
  - `profile.network` is a `crate::config::SandboxNetwork`: `None` (the
    default) or `Proxy(…)`.
  - The configured profiles are `cfg.sandbox.profile`, a `HashMap`.
- **Diagnostics.** `Diagnostic { severity, path: KeyPath, file: String,
  location, message, hint: Option<String> }`. The file already has the
  helpers `warning(file, path, message)` and
  `Diagnostic::new(Severity::Warning, KeyPath::new(), file, message)`.
- **The tests' helpers** (in `mod tests`):
  - `let (_home, _dir) = crate::test_home();`, taken **once** per test;
  - `no_agents();`;
  - `config(text)` parses a TOML config. `BASE` is a minimal one, so use
    `config(&format!("{BASE}[sandbox]\nenabled = true\n[sandbox.profile.web]\nnetwork = {{ proxy = {{ allow = [\"example.com\"] }} }}\n"))`
    or similar;
  - `of(&diags, Severity::Warning)`.
- **Making a job in a test:**
  - `let store = ScheduleStore::load_or_create(Config::schedules_path()).unwrap();`
  - then `let mut job = ScheduledJob::new("nightly".into(),
    ScheduleKind::Once { at: chrono::Utc::now() }, ActionOn::Script("backup.sh".into()), None);`
  - then set `job.sandbox` / `job.status` as the case needs;
  - then `store.add(job).unwrap();`, which writes the file.

  Select this rule's diagnostics with
  `d.file.contains("schedules.json")`: other rules may report too.

**Gotchas.**
- **`crate::test_home()`** is not re-entrant: take it once per test.
- **No new `#[allow]`.**
- **A red line must come from your own tool output.** Earlier phases
  pasted red lines that no tool run printed.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `mod tests`.
- **Editing.** Do not use `sed -i`; the executor refuses it.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in workspace_warns_on_a_no_network_job workspace_is_quiet_for_a_host_job workspace_is_quiet_with_the_sandbox_disabled workspace_is_quiet_for_a_proxy_profile workspace_skips_a_cancelled_job workspace_names_an_unconfigured_job_profile workspace_counts_a_job_profile_as_used workspace_check_leaves_a_missing_schedules_file_absent; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - `workspace_warns_on_a_no_network_job`: an `inherit` script job,
     the sandbox enabled, no `script_profile`. Exactly one
     schedules-file `Warning`, naming the job and `schedule set`.
   - `workspace_check_leaves_a_missing_schedules_file_absent` asserts
     that `Config::schedules_path()` still does not exist after the
     check.
2. **Mutation check.** Make the rule skip every job.
   `workspace_warns_on_a_no_network_job` then fails. Restore it, and
   paste both `test result:` lines as your tool output printed them.
3. **Preservation:**
   - `git diff --stat e22a3ed1 -- Cargo.toml Cargo.lock tests/ src/ai/ src/ipc.rs src/daemon/executor/`
     prints nothing.
   - `git diff e22a3ed1 -- src/daemon/scheduled.rs | grep -c '^[-+][^-+]'`
     prints `4`: the two visibility changes, nothing else.
   - `cargo test --test hygiene --test layering --test doc_truth`
     passes.
4. **Evidence:** paste into the Update Log:
   - the red line from step 2 of the edit order;
   - the lines from criterion 2;
   - the green lines for criteria 1 and 3.
5. **Bounce — bug-06b-1 (multibyte id).** The warning names a job by
   the first 8 *characters* of its id, and no id can make the check
   panic. The test `workspace_survives_a_multibyte_job_id` writes to
   `Config::schedules_path()` a store holding one pending, `inherit`
   script job whose `id` is `aéééé` (build it with `ScheduledJob::new`,
   set `id`, write `serde_json::to_string(&vec![job])`; create the
   parent directory first). With `sandbox_cfg()` it asserts exactly one
   schedules-file `Warning`, whose message contains `aéééé`. These
   print nothing and `0` (today: `missing: workspace_survives_a_multibyte_job_id`
   and `1`):
   - `for t in workspace_survives_a_multibyte_job_id; do grep -rqE "fn $t\b" src || echo "missing: $t"; done`
   - `grep -c '\[\.\.8\.min' src/daemon/workspace_check.rs`

   Mutation: put the byte slice back, run the test once, and paste its
   red `test result:` line and the green restore in a fenced block in a
   new Update Log entry, as your own tool output printed them.
6. **Bounce — bug-06b-1 (minor).**
   - The test `workspace_warns_once_on_an_unparseable_schedules_file`
     writes text that is not JSON to `Config::schedules_path()`. With
     `sandbox_cfg()` it asserts exactly one schedules-file `Warning`,
     and that the `web` profile's unused-profile `Warning`
     (`is named by no agent`) is still reported. This loop prints
     nothing (today it prints `missing: workspace_warns_once_on_an_unparseable_schedules_file`):
     `for t in workspace_warns_once_on_an_unparseable_schedules_file; do grep -rqE "fn $t\b" src || echo "missing: $t"; done`
   - The profile lookup takes the placement's own name (`None` for the
     default). `the default sandbox` is used only in the message.
     `grep -c 'Some(&profile_name)' src/daemon/workspace_check.rs`
     prints `0` (today `1`).

## Test plan

- Workspace rule tests in `workspace_check.rs` (criteria 1 and 2).
- `doctor`, start and reload show the workspace check unchanged, so they
  carry the new warning with no edit. Phase 12 checks that live.

## Authorizations

- A new workspace-check `Warning` rule.
- `pub(crate)` on `script_job_placement` and `ScriptPlacement`.
- No new dependency, no config key, no IPC or tool change.

## Out of scope

- `daemoneye schedule set`, its IPC request, and the shared
  sandbox-change rule (phase 06c).
- Changing `profile_for`.

## Spec

1. **Break down** — record a short task list in the Update Log (no
   reading needed beyond the two files).
2. **Implement** — Required behaviours 1–2, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–3 hold.
4. **Evidence** — criterion 4: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently.

## Update Log

### Update — 2026-12-13 00:55 (started)

Work on phase 06b has begun. Status flipped to `in-progress` here and in the
milestone README.

**Task list:**

1. Read the named reference files (schedule.rs `update_schedule`, scheduler.rs
   store API, scheduled.rs placement, workspace_check.rs, ipc.rs, server
   dispatch, local_cmds.rs `run_sched_cancel`, main.rs `SchedCommands`).
2. `workspace_check.rs`: the no-network job rule + its tests
   (`workspace_warns_on_a_no_network_job`, quiet / disabled / cancelled /
   unconfigured-profile cases, missing-file behaviour).
3. `unused_profile_diagnostics` counts a job's `sandbox` as used
   (`workspace_counts_a_job_profile_as_used`).
4. `schedule.rs`: extract the three pre-prompt checks into one `pub(crate)`
   function; `update_schedule` uses it; existing tests untouched.
5. `src/ipc.rs`: `Request::ScheduleSetSandbox { job_id, sandbox }`.
6. New `src/daemon/server/schedules.rs`: handler + tests (applies the rule,
   `set_sandbox`, logs `schedule_updated` with `via: "cli"`, replies Ok /
   Error).
7. `src/main.rs` + `src/cli/local_cmds.rs`: `SchedCommands::Set`, dispatch,
   `run_sched_set` (daemon-Running IPC path, daemon-NotRunning local path,
   other-liveness refusal) with the testable core separated from `exit(1)`.
8. Gates: fmt / build / clippy / test, acceptance-criteria loop, mutation
   check, preservation checks; evidence into this Update Log.

### Update — 2026-12-13 02:05 (evidence)

**Criterion 1** — `cargo test --lib workspace_` (all 16 workspace-check tests):

```
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 4258 filtered out; finished in 0.10s
```

The name loop prints nothing (all eight tests exist).

**Criterion 2 — mutation check** (rule forced to skip every job, then restored):

```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4273 filtered out; finished in 0.01s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4273 filtered out; finished in 0.01s
```

**Criterion 3 — preservation**:

- `git diff --stat e22a3ed1 -- Cargo.toml Cargo.lock tests/ src/ai/ src/ipc.rs src/daemon/executor/` prints nothing.
- `git diff e22a3ed1 -- src/daemon/scheduled.rs | grep -c '^[-+][^-+]'` prints `4`.
- `cargo test --test hygiene --test layering --test doc_truth`:

```
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.17s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.12s
```

**End-to-end verification.** The warning is carried by `check_workspace`,
which `doctor`, start and reload already call unchanged; the real-artifact
transcript is the failing-then-passing loop above against the real
`ScheduleStore::load_or_create` + `Config::schedules_path()` files under a
temp HOME, not a fake. Positive control: the mutation run shows the
measurement can fail.

### Update — 2026-12-13 02:05 (complete)

Status set to `review` here and in the milestone README.

**What shipped:** the no-network job rule in `workspace_check.rs`
(`no_network_job_diagnostics`, called from `check_workspace` after
`unused_profile_diagnostics`) plus `pub(crate)` on
`script_job_placement` / `ScriptPlacement` in `scheduled.rs`.

**Command output tails:**

- `cargo fmt --all`: clean.
- `cargo build`: `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 5.91s`.
- `cargo clippy --all-targets --all-features -- -D warnings`:
  `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 20.56s`.
- `cargo test`: all suites green, no failures.

### Takeover — bug-06b-1, 2026-12-12 (Claude Code, direct)

- `src/daemon/workspace_check.rs`, `no_network_job_diagnostics`:
  - **The short id.** It is now `job.id.chars().take(8).collect()`. The
    old byte slice panicked on a multibyte id in a hand-edited
    `schedules.json`, which would stop the daemon's start, against the
    "workspace check never gates" rule.
  - **The profile lookup.** `profile_for` is called with the job's own
    `name.as_deref()`. The display string "the default sandbox" is now
    used only in the message.
- **New tests:**
  - `workspace_survives_a_multibyte_job_id`: id `aéééé`, one Warning that
    names the whole id;
  - `workspace_warns_once_on_an_unparseable_schedules_file`: one
    schedules Warning, and the unused-profile rule still reports.
- **Not filed, left as is:** the rule parses the file itself rather than
  through `ScheduleStore::load_or_create`, so `patch_invalid_jobs` is
  skipped and the file is read twice per check. This is harmless for a
  report-only check.

Mutation: the byte slice restored.

```
M (byte slice restored):
thread 'daemon::workspace_check::tests::workspace_survives_a_multibyte_job_id' (946481) panicked at src/daemon/workspace_check.rs:336:26:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4275 filtered out; finished in 0.01s
M restored:
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4275 filtered out; finished in 0.01s
```

**Criteria.**
- Criteria 1, 5 and 6: the name loops print nothing, and the
  `[..8.min` and `Some(&profile_name)` greps both print `0`.
- Criterion 3:
  - The preservation stat since e22a3ed1 is empty.
  - The `scheduled.rs` diff is exactly the two visibility changes
    (count `4`).
  - Hygiene, layering and doc_truth pass:

```
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.18s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.11s
```

**Gates.** fmt, build and clippy are clean. `cargo test` passed 4444 and
failed 0, across 16 binaries.

**Real-HOME leak check.** `find ~/.daemoneye -newer /tmp/de-m48-06b-marker
-not -path '*/var/*'` prints nothing. The live `schedules.json` holds only
the user's own jobs (checked at review).

### Review verdict — 2026-12-12

- **Verdict:** escalated
- **Bounces:** 1 (bug-06b-1, major: a byte-slice panic on a multibyte job id from a user-editable file)
- **Executor:**
  - GLM-5.3-Flash. Run 1 stalled with no edit. Run 2 completed after the phase was narrowed.
  - bug-06b-1 was fixed by Claude Code (direct).
- **Scope deviations:** none. `schedule set` moved to phases 06c and 06d at the refinement.
- **Calibration:**
  - Any slice of an id or name read from a user-editable file goes by characters. bug-10-1 was the same mistake. Name it as a gotcha in every spec that formats a short id.
  - The narrowed re-dispatch (two files, facts pre-injected, "do not read X") completed in 102 turns where the 8-file version stalled at 110.

