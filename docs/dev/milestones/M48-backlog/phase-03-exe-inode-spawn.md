# Phase 03 — exe-inode-spawn: shell hosts run the daemon's own binary

**Milestone:** M48 — Issue backlog
**Status:** in-progress
**Drafted:** 2026-12-12
**Depends on:** phase 02 (done)
**Estimated diff:** about +180 / −10 lines (half of it tests)
**Tags:** language=rust, kind=bugfix, size=s

## Status history

- 2026-12-12 — drafted (todo).

## Goal

GitHub issue #22, first half (M48 decision 2). When the `daemoneye`
binary is replaced under a running daemon (a `cargo install` or a
package upgrade renames a new file over the old path), every new shell
host is spawned from `current_exe()`. That is the *path*, so it starts
the *new* binary, which may speak another wire version than the daemon.
Scheduled jobs and new shells then fail.

The fix: spawn shell hosts from `/proc/self/exe`. That still runs the
daemon's own inode, even after the path is unlinked (probed on pinky,
2026-12-12). The daemon also says when it runs a replaced binary:
- a `warn!` in `daemon.log` the first time a shell-host spawn finds it;
- a `doctor` WARN, "restart to pick up the new one".

The self-restart is unchanged. `daemon::restart::successor_exe` strips
` (deleted)` on purpose, so that the successor is the *new* binary.

## Architecture references

- `src/shell/launch.rs`: `spawn_detached` and `shell_host_command`.
  `spawn_detached` is the one place shell hosts are spawned. Every path
  reaches it: chat shells, `wait: false`, scheduled jobs, ghosts, sbx
  and remote hosts.
- `src/daemon/restart.rs`: `successor_exe` and `strip_deleted_suffix`.
  Read them; do not change them.
- `src/process.rs`: an L0 foundation module (see
  `docs/design/m43-module-layering.md` § 2). The `shell` layer (L4) may
  import it, but not `daemon`.
- `src/ipc_types.rs`: `DaemonStatusReport`, built in
  `src/daemon/server/handlers.rs` `build_daemon_status`. The existing
  `#[serde(default)]` fields are the pattern for a new one.
- `src/cli/doctor.rs`: `DoctorInputs`, `daemon_check` and `run_doctor`.
  `src/cli/commands/restart.rs` `answering_pid` shows how to fetch a
  `DaemonStatusReport` over the socket.

## Required behaviour

1. **The replaced-binary check (in `src/process.rs`).**
   - A pure function, given an exe path, answers whether it names a
     replaced binary. The test is the path ending in ` (deleted)`, which
     is what the kernel shows for an unlinked exe.
   - A wrapper answers it for the running process, through
     `std::env::current_exe()`. An error there counts as not replaced.
2. **Shell hosts exec the running inode.**
   - `spawn_detached` runs `/proc/self/exe` when that path exists, and
     falls back to `current_exe()` when it does not.
   - The child's `argv[0]` is set with `CommandExt::arg0` to the
     daemon's exe path with ` (deleted)` stripped. Its command line then
     still reads `…/daemoneye shell-host --id …` in `ps`.
   - The choice is a small pure-ish seam that the test can call: it
     returns the program and the `arg0`.
   - The first time a spawn finds the binary replaced, the daemon logs
     one `warn!` per daemon process, naming the exe and saying "restart
     to pick up the new one" (`daemoneye restart`). Later spawns stay
     quiet.
3. **The status report carries it.** `DaemonStatusReport` gains
   `exe_replaced: bool`, with `#[serde(default)]`, which needs no
   protocol bump. `build_daemon_status` fills it from the wrapper in 1.
4. **`doctor`.**
   - When the daemon is running, `doctor` asks it for its status, as
     `answering_pid` does.
   - When `exe_replaced` is true, the daemon row is a WARN: "running a
     replaced binary". Its fix is `daemoneye restart`, to pick up the
     new one.
   - A running daemon on its own binary stays OK `running`. When the
     status cannot be read, the row stays OK `running` too.
   - The not-running and not-answering rows are unchanged. It is never
     a FAIL.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- `src/process.rs` (the check and its tests).
- `src/shell/launch.rs` (the spawn and its tests).
- `src/ipc_types.rs`, `src/daemon/server/handlers.rs` and
  `src/ipc_tests.rs` (the new field; the struct literals in those files
  follow).
- `src/cli/doctor.rs`, and a new `src/cli/doctor_daemon.rs` if needed
  (see Gotchas), plus its `mod` line.
- This phase doc, and its row in the milestone README.

No other doc changes. `CLAUDE.md`, the README and `architecture.md` are
phase 12's.

**Edit order.** Make the first file edit by turn 25.
1. `src/process.rs`: the check, and its tests first. Paste one red
   `test result:` line.
2. `src/shell/launch.rs`: the exec seam, `arg0`, the once-only warn,
   and the test.
3. The `exe_replaced` field, through `ipc_types.rs` → `handlers.rs` →
   `ipc_tests.rs`. Run `cargo build` after it.
4. `doctor`, and its tests.

**Gotchas.**
- **Do not change `successor_exe` or `strip_deleted_suffix`.** The
  restart must run the new binary. Neither file is in the list.
- **Layering.** `shell` cannot import `daemon`. Put the check in
  `process` (L0). Run `cargo test --test layering` after step 2.
- **`spawn_detached` cannot run under a test binary.** It would spawn
  the test binary as a shell host. Test the seam that picks the program
  and `arg0`, and `shell_host_command`'s argv, not a real spawn.
- **`src/cli/doctor.rs` is at about 781 production lines**; the hygiene
  cap is 800. If the change takes it past 800, move the daemon row
  (`daemon_check` and the status fetch) into a new
  `src/cli/doctor_daemon.rs`, as `doctor_skills.rs` holds the skills
  row. Do not add an allowlist entry.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `#[cfg(test)]` items.
- **Editing.** Do not use `sed -i`; the executor refuses it. Edit with
  `patch` against a unique `old` text.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in exe_path_with_deleted_suffix_is_replaced exe_path_without_suffix_is_not_replaced shell_host_program_is_the_running_inode shell_host_arg0_is_the_daemon_path doctor_warns_on_a_replaced_binary doctor_daemon_running_on_its_own_binary_is_ok status_report_without_exe_replaced_parses_as_false; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - `exe_path_with_deleted_suffix_is_replaced` covers
     `/usr/bin/daemoneye (deleted)`. The not-replaced test covers
     `/usr/bin/daemoneye`, and a path that has `deleted` in the middle,
     such as `/home/u/deleted/daemoneye`, which must not count.
   - `shell_host_program_is_the_running_inode` asserts that the program
     is `/proc/self/exe` (on Linux, where `/proc/self/exe` exists).
   - `shell_host_arg0_is_the_daemon_path` asserts that `arg0` has no
     ` (deleted)` suffix and ends in the test binary's file name.
   - `status_report_without_exe_replaced_parses_as_false` parses a
     `DaemonStatusReport` JSON with no `exe_replaced` key.
2. **Mutation check.** Make the spawn use `current_exe()` again.
   `shell_host_program_is_the_running_inode` then fails. Restore the
   spawn, and paste both `test result:` lines.
3. **Preservation:**
   - `git diff --stat 2c682a33 -- Cargo.toml Cargo.lock tests/ src/daemon/restart.rs`
     prints nothing.
   - `cargo test --test hygiene --test layering --test doc_truth`
     passes.
   - `grep -c "PROTOCOL_VERSION: u32 = " src/ipc.rs` is unchanged, and
     the value is not bumped.
4. **Evidence:** paste into the Update Log:
   - the red line from step 1 of the edit order;
   - the lines from criterion 2;
   - the green lines for criteria 1 and 3.

## Test plan

- Pure tests for the check in `src/process.rs` (criterion 1).
- Seam and argv tests in `src/shell/launch.rs` (criteria 1 and 2).
- `doctor` row tests over `DoctorInputs`, as the existing `daemon` row
  tests do (criterion 1).
- A wire test for the old report shape in `src/ipc_tests.rs`
  (criterion 1).
- The real replaced-binary run (install a new binary under a running
  daemon, then start a shell and a scheduled job) is phase 12's live
  check.

## Authorizations

- A new `#[serde(default)]` field on `DaemonStatusReport`. No
  `PROTOCOL_VERSION` bump.
- A new `src/cli/doctor_daemon.rs`, only if the cap requires it.
- No new dependency, no new config key.

## Out of scope

- `RefusedBeforeWrite` and the `not_started` failure class (phase 04).
- `daemoneye status` showing the flag.
- The self-restart's exe (`successor_exe`).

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

### Update — 2026-12-12 18:58 (started)

Work has begun. Task breakdown:

1. Read the named files (`process.rs`, `launch.rs`, `restart.rs`,
   `ipc_types.rs`, `handlers.rs`, `ipc_tests.rs`, `doctor.rs`,
   `commands/restart.rs`) and the hygiene/layering gates. — done.
2. `src/process.rs`: `exe_path_is_replaced` (pure) +
   `running_exe_is_replaced` wrapper + tests; run red first.
3. `src/shell/launch.rs`: `shell_host_program` seam (program + `arg0`),
   `spawn_detached` uses it, once-per-process `warn!`, tests; run
   `cargo test --test layering`.
4. `exe_replaced` field: `ipc_types.rs` → `handlers.rs` →
   `ipc_tests.rs`, then `cargo build`.
5. `doctor`: `daemon_exe_replaced` input, `gather` fetches the status
   report when the daemon answers, `daemon_check` WARN row, tests; check
   the 800-line cap and split into `doctor_daemon.rs` if needed.
6. Verification: mutation check, preservation commands, fmt/build/
   clippy/test, paste evidence.

### Update — 2026-12-12 19:35 (evidence)

**Red line (edit-order step 1, the pure check broken to `false`):**

```
test process::replaced_exe_tests::exe_path_with_deleted_suffix_is_replaced ... FAILED
assertion failed: exe_path_is_replaced(Path::new("/usr/bin/daemoneye (deleted)"))
test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 4218 filtered out; finished in 0.00s
```

**Mutation check (criterion 2):** with `shell_host_program` reverted to
`current_exe()` only:

```
test shell::launch::tests::shell_host_program_is_the_running_inode ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4228 filtered out; finished in 0.00s
```

Restored:

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4228 filtered out; finished in 0.00s
```

**Criterion 1** — the named-test loop prints nothing (all seven `fn`s
present); the targeted runs:

```
cargo test --lib process::replaced_exe_tests → test result: ok. 3 passed
cargo test --lib strip_deleted               → test result: ok. 1 passed
cargo test --lib shell_host_                 → test result: ok. 3 passed
cargo test --lib doctor_daemon               → test result: ok. 5 passed
cargo test --lib status_report_without_exe_replaced → test result: ok. 1 passed
cargo test --lib                             → test result: ok. 4219 passed; 0 failed; 10 ignored
```

**Criterion 3 (preservation):**

- `git diff --stat 2c682a33 -- Cargo.toml Cargo.lock tests/ src/daemon/restart.rs`
  prints nothing (empty diff, exit 0).
- `cargo test --test hygiene --test layering --test doc_truth`:
  `ok. 14 passed` / `ok. 16 passed` / `ok. 13 passed`.
- `grep -c "PROTOCOL_VERSION: u32 = " src/ipc.rs` → `1`, value still `1`
  (`pub const PROTOCOL_VERSION: u32 = 1;`).

**Gates:** `cargo fmt --all` clean; `cargo build` zero new warnings;
`cargo clippy --all-targets --all-features -- -D warnings` clean;
`cargo test` full run: zero FAILED lines.

**Notes for review:**

- **`strip_deleted_suffix` moved.** `shell` cannot import `daemon` (the
  layering gate), so the suffix helper now lives in `src/process.rs`
  (L0) and `src/shell/launch.rs` calls it there. `restart.rs` still has
  its own `strip_deleted_suffix` untouched — the phase pinned it, so the
  duplicate remains rather than widening the closed file list;
  `successor_exe` behaviour is unchanged (the restart still picks the
  new binary). A later phase may collapse the duplicate.
- **`doctor_daemon.rs` created.** `doctor.rs` was at ~781 production
  lines before this phase; moving the daemon row (check + the
  `daemon_status` socket fetch) out left it at 779 and needed no
  allowlist entry.
- **`doctor` status fetch.** `gather` now asks the daemon for its
  `Status` report once (`daemon_status()` in `doctor_daemon.rs`, the
  same round-trip `answering_pid` does); `daemon_exe_replaced` is
  `false` whenever nothing answers, so the not-running / not-answering
  rows are unchanged and never FAIL.
- The live replaced-binary run (install a new binary under a running
  daemon, then start a shell and a scheduled job) is phase 12's check,
  per the test plan.
