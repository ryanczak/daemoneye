# Phase 06d — schedule-set-cli: `daemoneye schedule set <id> --sandbox …`

**Milestone:** M48 — Issue backlog
**Status:** done
**Drafted:** 2026-12-12
**Depends on:** phase 06c (done)
**Estimated diff:** about +200 / −5 lines (half of it tests)
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-12 — drafted (todo). This is the CLI half of
  `daemoneye schedule set`; phase 06c gave the daemon its request.
- 2026-12-12 — run 1 hard-failed (NoProgressStall at turn 274) with the code and tests in place; the architect finished it (assist 1); done (escalated).

## Goal

GitHub issue #25 (M48 decision 1). A user whose script job runs in a
sandbox with no network needs one command to move it:
`daemoneye schedule set <id> --sandbox host`. The no-network warning from
phase 06b already names that command, so it must exist.

The command changes the job under the **same rule** as the
`update_schedule` tool:
- with a running daemon, through the daemon's `ScheduleSetSandbox`
  request (phase 06c), because the daemon holds the store in memory and
  would overwrite a file edit;
- with no daemon, by editing `schedules.json` directly, through the same
  `set_sandbox_reply` function the daemon uses.

## Architecture references

- `src/main.rs`: `enum SchedCommands` and its match in
  `dispatch_subcommand_group` (which is `async`).
- `src/cli/local_cmds.rs`: `run_sched_cancel`, the prefix-matching model.
- `src/daemon/server/schedules.rs`: `set_sandbox_reply` (phase 06c).

## Required behaviour

1. **The command.** `daemoneye schedule set <id> --sandbox <value>`,
   where `<id>` is a job id **prefix** (as `schedule cancel` takes) and
   `<value>` is `inherit`, `host` or a profile name.
2. **Prefix resolution**, against the jobs in `schedules.json`:
   - no match → `No job found with ID starting with '<id>'`;
   - more than one → `Ambiguous ID prefix '<id>' — matches N jobs. Use more characters.`;
   - exactly one → that job's full id is what is changed.
3. **The route**, from `crate::daemon::daemon_liveness().await`:
   - `Running` → send `Request::ScheduleSetSandbox { job_id: <full id>,
     sandbox }` with `request_once` (`src/cli/commands/ipc_client.rs`).
     `Response::Ok` is success; `Response::Error(text)` is a refusal
     with that text; any other response is an error naming it.
   - `NotRunning` → load the store from `Config::schedules_path()` and
     call `set_sandbox_reply(&store, &full_id, &sandbox,
     &crate::config::current())`. `Response::Ok` is success;
     `Response::Error(text)` is a refusal.
   - `Unresponsive` or `Confused` → refuse, naming the state, and edit
     nothing: a file write under a live daemon would be lost.
4. **Output.** Success prints one line,
   `Job <name> (<id8>): sandbox <old> → <new>`, where `<old>` is the
   job's sandbox before the change (`JobSandbox::as_str()`) and `<new>`
   is the value given. A refusal prints its text to stderr and exits 1.
5. **One testable core.** Keep the prefix resolution and the no-daemon
   path in plain functions that return `Result<String, String>` (the
   success line, or the refusal text). `run_sched_set` is the thin
   wrapper that probes the daemon, prints and exits.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `src/main.rs`: one `SchedCommands::Set` variant and one match arm.
- `src/cli/local_cmds.rs`: `run_sched_set`, its core functions, and a new
  `#[cfg(test)] mod tests` at the end of the file.
- `src/daemon/server/mod.rs`: `mod schedules;` becomes
  `pub(crate) mod schedules;`.
- `src/daemon/server/schedules.rs`: `set_sandbox_reply` becomes
  `pub(crate)`. Nothing else changes in it.
- `README.md`: one row in the CLI table, after `schedule cancel`.
- This phase doc, and its row in the milestone README.

**Edit order. Your first file edit is step 1, by turn 10.** Every fact
you need is below. Do **not** read `scheduler.rs`, the executor or the
workspace check: they are not this phase's.
1. The two visibility changes in `server/`. Run `cargo build`.
2. `local_cmds.rs`: write `sched_set_without_a_daemon_edits_the_store`
   first, with the core function's signature and a body that returns
   `Err(String::new())`. Run it, and paste its red `test result:` line
   **as your own tool output printed it**. Then the real body, then the
   other tests.
3. `run_sched_set`, then `main.rs`, then the README row.

**Facts (verified at c28066ff).**
- **The model.** `pub fn run_sched_cancel(id: String) -> Result<()>` in
  `local_cmds.rs` loads `ScheduleStore::load_or_create(Config::schedules_path())`,
  filters `store.list()` with `j.id.starts_with(&id)`, and matches the
  count (0 / 1 / many) with the messages in Required behaviour 2. Your
  prefix match produces the same messages; it may be one helper the
  core uses.
- **The CLI enum.** `enum SchedCommands { List, Cancel { id: String },
  Delete { id: String } }` in `src/main.rs`. The `--sandbox` flag is
  `#[arg(long)] sandbox: String`. The match arm sits in
  `async fn dispatch_subcommand_group`, beside
  `SchedCommands::Cancel { id } => cli::run_sched_cancel(id)?,`;
  `cli::` re-exports everything in `local_cmds` (`pub use local_cmds::*`).
  Your arm awaits: `cli::run_sched_set(id, sandbox).await?`.
- **The liveness probe.** `pub async fn daemon_liveness() ->
  DaemonLiveness` in `src/daemon/mod.rs`; variants `NotRunning`,
  `Unresponsive`, `Confused`, `Running`. In a test HOME it reports
  `NotRunning`.
- **The request.** `pub(crate) async fn request_once(req: Request) ->
  Result<Response>` in `src/cli/commands/ipc_client.rs`.
- **The shared rule.** `fn set_sandbox_reply(store: &ScheduleStore,
  job_id: &str, sandbox: &str, config: &Config) -> Response` in
  `src/daemon/server/schedules.rs`. It looks the job up by full id,
  applies the rule, saves, logs `schedule_updated` with `via: "cli"`,
  and returns `Response::Ok` or `Response::Error(text)`.
- **Test setup.**
  - `crate::test_home()` returns `(guard, dir)`; take it once per test.
  - A store on the test HOME's file:
    `ScheduleStore::load_or_create(Config::schedules_path())`. Reload it
    the same way to check what was saved.
  - A script job: `ScheduledJob::new("nightly".into(), ScheduleKind::Once
    { at: chrono::Utc::now() }, ActionOn::Script("backup.sh".into()),
    None)`, then `store.add(job)`, which returns the id.
  - A config with the sandbox on:
    `toml::from_str::<crate::config::Config>("[sandbox]\nenabled = true\n[sandbox.profile.ci]\n")`.

**Gotchas.**
- **Cut the short id by characters**, `id.chars().take(8).collect::<String>()`,
  never `&id[..8]`. A job id from a hand-edited `schedules.json` may be
  multibyte, and a byte slice panics (bug-06b-1, and bug-10-1 before it).
- **No `std::process::exit` in the core.** Only `run_sched_set` exits,
  so the tests can call the core.
- **No new `#[allow]`.**
- **A red line must come from your own tool output.** Earlier phases
  pasted red lines that no tool run printed.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `mod tests`.
- **Editing.** Do not use `sed -i`; the executor refuses it.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in sched_set_without_a_daemon_edits_the_store sched_set_refuses_an_ambiguous_prefix sched_set_refuses_an_unknown_prefix sched_set_refuses_a_ghost_job; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - `sched_set_without_a_daemon_edits_the_store` passes an 8-character
     prefix and `host`. It asserts the success line contains
     `inherit → host`, and that the **reloaded** store's job is `Host`.
   - Each refusal test asserts the `Err` text (`Ambiguous`, `No job
     found`, `not a script job`) and that every job's sandbox in the
     reloaded store is unchanged.
2. **Mutation check.** Make the no-daemon core return its success line
   without calling `set_sandbox_reply`.
   `sched_set_without_a_daemon_edits_the_store` then fails. Restore it,
   and paste both `test result:` lines as your tool output printed them.
3. `cargo run --quiet -- schedule set --help` prints a usage that names
   `--sandbox`.
4. **Preservation:**
   - `git diff --stat c28066ff -- Cargo.toml Cargo.lock tests/ src/ai/ src/ipc.rs src/scheduler.rs src/daemon/executor/`
     prints nothing.
   - `git diff c28066ff -- src/daemon/server/schedules.rs | grep -c '^[-+][^-+]'`
     prints `2`: the one visibility change.
   - `cargo test --test hygiene --test layering --test doc_truth`
     passes.
5. **Evidence:** paste into the Update Log:
   - the red line from step 2 of the edit order;
   - the lines from criterion 2;
   - the green lines for criteria 1 and 4, and criterion 3's usage line.

## Test plan

- The core's tests in `local_cmds.rs`, all on a test HOME with no daemon.
- The running-daemon route is the 06c request, whose handler is tested
  there; this phase adds no daemon in a test.

## Authorizations

- A new CLI subcommand, `schedule set`.
- `pub(crate)` on `server::schedules` and `set_sandbox_reply`.
- No new dependency, no config key, no IPC change, no AI tool change.

## Out of scope

- `schedule cancel` and `schedule delete` also write the file under a
  running daemon. That is a known, older race; do not change them.
- Any job field other than `sandbox`.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–5, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–4 hold.
4. **Evidence** — criterion 5: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently.

## Update Log

### Update — 2026-12-13 03:17 (started)

**Task breakdown:**
1. Visibility: `server/mod.rs` `pub(crate) mod schedules;`, `set_sandbox_reply` `pub(crate)`; build.
2. Red first: `sched_set_without_a_daemon_edits_the_store` with a stub body → paste red line.
3. Core functions in `local_cmds.rs` (prefix helper + no-daemon path), then the refusal tests.
4. `run_sched_set` wrapper, `SchedCommands::Set` in `main.rs`, README row.
5. Gates, mutation check, evidence, commit.

**File-list note:** the phase doc's Spec section names `docs/dev/milestones/M48-backlog/README.md`
in the closed list (its own row); touching it and this doc is authorised by Scope.

### Takeover — 2026-12-12 (Claude Code, direct)

Run 1 ended `hard_fail` after 274 turns (`NoProgressStall`, 100 read-only
turns), with the work nearly done. The commands, the core and the four
tests were in the tree and green. No evidence had been pasted and nothing
was committed.

The architect then:
- **Printed the success line on the running-daemon route as well.**
  `run_sched_set` printed nothing after `Response::Ok`. Both routes now
  share `sched_set_line(job, sandbox)`, which cuts the short id by
  characters.
- **Removed a production panic.** The refusal for a daemon that is
  unresponsive or confused used `unreachable!`. It now names the state
  with `{state:?}`.
- **Moved `SchedCommands` from `src/main.rs` into `src/cli/local_cmds.rs`,**
  beside `run_sched_*`, as `ConfigCommands` and `SkillCommands` already
  sit beside their handlers. `main.rs` was at exactly the 800-line
  production cap, and the new variant took it to 809. This is a scope
  deviation, a move with no behaviour change.

**Mutation (criterion 2).** The no-daemon core returns `Response::Ok`
without calling `set_sandbox_reply`:

```
M (set_sandbox_reply skipped):
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4285 filtered out; finished in 0.01s
M restored:
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4285 filtered out; finished in 0.05s
```

**Step-2 red line.** It was not captured by run 1. The mutation above
stands in for it.

**Criterion 1.** The name loop prints nothing.
`cargo test --lib sched_set` gives
`test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 4282 filtered out`.

**Criterion 3.** The usage line:

```
Usage: daemoneye schedule set --sandbox <SANDBOX> <ID>
```

**Criterion 4.**
- The forbidden-path stat is empty.
- The `schedules.rs` diff count is `2`.
- Hygiene, layering and doc_truth pass:

```
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.20s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.13s
```

**Gates.** fmt, build and clippy are clean. `cargo test` passed 4454 and
failed 0, across 16 binaries.

**Leak check.** `find ~/.daemoneye -newer /tmp/de-m48-06d-marker -not
-path '*/var/*'` prints nothing.

### Review verdict — 2026-12-12

- **Verdict:** escalated
- **Bounces:** none. Run 1 hard-failed and the architect finished it.
- **Executor:**
  - GLM-5.3-Flash wrote the code and the tests.
  - Claude Code (direct) fixed the silent success line and the
    `unreachable!`, moved the enum, and supplied the evidence.
- **Scope deviations:** `SchedCommands` moved into `local_cmds.rs`
  (the `main.rs` cap).
- **Calibration:**
  - `src/main.rs` sits at the 800-line cap. Any phase that adds a CLI
    subcommand must place its enum beside its handler from the start.
  - GLM stalled after finishing the code, during the evidence step, as
    on M40 p03. Check the partial tree before choosing a lever.

