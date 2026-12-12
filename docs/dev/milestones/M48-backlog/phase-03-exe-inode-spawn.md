# Phase 03 — exe-inode-spawn: shell hosts run the daemon's own binary

**Milestone:** M48 — Issue backlog
**Status:** done
**Drafted:** 2026-12-12
**Depends on:** phase 02 (done)
**Estimated diff:** about +180 / −10 lines (half of it tests)
**Tags:** language=rust, kind=bugfix, size=s

## Status history

- 2026-12-12 — drafted (todo).
- 2026-12-12 — review → in-progress: bounced on [bug-03-1](bugs/bug-03-1.md) (`doctor` hangs on a daemon that does not answer).
- 2026-12-12 — in-progress → done: bug-03-1 fixed by architect takeover.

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
   `for t in exe_path_with_deleted_suffix_is_replaced exe_path_without_suffix_is_not_replaced shell_host_program_is_the_running_inode shell_host_arg0_is_the_daemon_path doctor_warns_on_a_replaced_binary doctor_daemon_running_on_its_own_binary_is_ok status_report_without_exe_replaced_parses_as_false doctor_daemon_status_gives_up_on_a_silent_socket; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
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
5. **bug-03-1: `doctor` never hangs on a silent daemon.** `doctor` asks
   for the status only when the liveness probe says the daemon is
   running, and the status read is bounded (seconds); a status that does
   not arrive counts as "cannot be read".
   - After `cargo build`, this prints `exit=` with any value but `124`,
     then `1`. It prints `exit=124` and `0` on the bounced tree. Run it
     once, from the repo root:
     `H=$(mktemp -d) && mkdir -p "$H/.daemoneye/var/run" && { python3 -I -c 'import socket,sys,time; s=socket.socket(socket.AF_UNIX); s.bind(sys.argv[1]); s.listen(8); time.sleep(30)' "$H/.daemoneye/var/run/daemoneye.sock" & } && sleep 1 && { HOME="$H" timeout 10 target/debug/daemoneye doctor > "$H/out" 2>&1; echo "exit=$?"; grep -c 'daemon: not answering' "$H/out"; }; kill %1 2>/dev/null; wait 2>/dev/null; rm -rf "$H"`
     (`doctor` exits `1` under the temp `HOME`, which has no API key;
     only `124`, the timeout, is a failure.)
   - `doctor_daemon_status_gives_up_on_a_silent_socket` (criterion 1's
     loop) uses a listener the test owns that never answers, never the
     real `HOME`'s socket. It asserts that the fetch returns "cannot be
     read" within its bound. It wraps the call in its own longer
     `tokio::time::timeout` and fails on that, so a missing bound makes
     it **fail, not hang**. A test killed by a timeout is a hang, not a
     slow test.
   - Mutation: remove the bound. The test fails. Paste that
     `test result:` line, then the green one after the restore.
   - Files: `src/cli/doctor.rs` and `src/cli/doctor_daemon.rs`.
     `src/cli/commands/ipc_client.rs` only if you must, and log why.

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
4. **Fix bug-03-1** — criterion 5: gate the status fetch on a running
   daemon and bound its read, then add the test and run the mutation.
5. **Evidence** — criteria 4 and 5: paste the outputs into the Update
   Log, then set Status to `review` here and in the milestone README.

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

### Update — 2026-12-12 19:39 (complete, server-authored)

**Summary:** Phase 03 (exe-inode-spawn) is implemented and committed (`3e70bd9d` code, `4bcbbd84` evidence). Shell hosts now spawn from `/proc/self/exe` — the daemon's running inode, which survives a binary upgrade that unlinks the path — with `arg0` set to the daemon path with the kernel's `" (deleted)"` marker stripped so `ps` still reads `…/daemoneye shell-host --id …`. The replaced-binary check (`exe_path_is_replaced`, `strip_deleted_suffix`) lives in `src/process.rs` (L0); the first spawn that finds the binary replaced logs one `warn!` per daemon process naming the exe and the `daemoneye restart` remedy. `DaemonStatusReport` gained `exe_replaced: bool` with `#[serde(default)]` (no protocol bump — `PROTOCOL_VERSION` still `1`), and doctor's daemon row warns "running a replaced binary" with the restart fix via a new `src/cli/doctor_daemon.rs`, which kept `doctor.rs` at 779 production lines, under the 800 cap.

**Notes for review**

- **One deviation to flag:** `strip_deleted_suffix` now lives in `src/process.rs` because the layering gate forbids `shell → daemon` imports. The phase pinned `restart.rs` as read-only, so it keeps its own identical copy — `successor_exe`'s behavior (restart picks the *new* binary) is unchanged, verified by `git diff --stat 2c682a33 -- src/daemon/restart.rs` printing nothing. The duplicate is noted for a later phase to collapse.
- The layering gate initially failed on my first approach (the `shell → daemon` edge); it passes since the helper moved to L0.
- Mutation check: reverting the seam to `current_exe()` fails `shell_host_program_is_the_running_inode`; restored, it passes. All four gates pass; full `cargo test` has zero failures; the named-test loop from criterion 1 prints nothing. The live replaced-binary run remains phase 12's check per the test plan. Phase status left at `in-progress` for the server's completion bookkeeping.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.15s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


TEST
.. ok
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

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.25s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-347930ae2dec15d4)
kill: (443880): No such process
kill: (-444558): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-469a35b959ee11ce)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-47afa0c75851a92d)
     Running tests/config_cli.rs (target/debug/deps/config_cli-537425107c4affd8)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-4aad92c6a153f9c1)
     Running tests/hygiene.rs (target/debug/deps/hygiene-b55d94ab253ee89a)
     Running tests/integration.rs (target/debug/deps/integration-dabbfde6b1287bf1)
     Running tests/isolation.rs (target/debug/deps/isolation-4d2097aeb9cb45bf)
     Running tests/layering.rs (target/debug/deps/layering-eaaaf92d8cf8b254)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-fd1bbc2e604701e9)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-7b96aec5980a4c82)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-d93c028ac0e77eff)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-0c044ea363227023)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-1a3bd84d006814e6)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-6a806e059bd8323b)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M48-backlog/README.md` — +1 -1
- `docs/dev/milestones/M48-backlog/phase-03-exe-inode-spawn.md` — +92 -1
- `src/cli/doctor.rs` — +17 -18
- `src/cli/doctor_daemon.rs` — +118 -0
- `src/daemon/server/handlers.rs` — +1 -0
- `src/ipc_tests.rs` — +28 -0
- `src/ipc_types.rs` — +5 -0
- `src/process.rs` — +73 -0
- `src/shell/launch.rs` — +76 -3

**Commit:** 4bcbbd8498bf5995f65379262ac6365dd4a20fca

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Update — 2026-12-12 (architect takeover: bug-03-1)

Taken over in the main loop (assist 1 of 3). The fix touched two files:
- `src/cli/doctor_daemon.rs`: the status fetch is `status_at(socket,
  bound)`, which connects directly and wraps the whole exchange in
  `tokio::time::timeout`. `daemon_status()` passes the default socket and
  `STATUS_BOUND` (2 s, the bound `daemon_liveness` gives its `Ping`).
  A silent socket is now a status that cannot be read.
- `src/cli/doctor.rs`: `gather` asks only when the liveness probe said
  `Running`:
  `daemon_exe_replaced: daemon == Running && daemon_status().await.is_some_and(|r| r.exe_replaced)`.
  It is at 778 production lines.

New test: `doctor_daemon_status_gives_up_on_a_silent_socket`. It owns a
listener that accepts and never answers, and wraps the call in its own
10 s timeout, so it fails rather than hangs. The bug doc's nit is fixed
too: `shell_host_arg0_is_the_daemon_path` now `expect`s the exe's file
name instead of defaulting it to `""`.

**Evidence:**

- Mutation (bound removed, the fetch awaited directly):
  `test result: FAILED. 0 passed; 1 failed … finished in 10.00s`.
  Restored: `test result: ok. 1 passed … finished in 0.30s`.
- Bug-03-1 probe (a silent socket under a temp `HOME`): `exit=1`, then
  `1`, with the row `WARN daemon: not answering` (fix `daemoneye daemon`).
- Gates, each run once:
  - `cargo fmt --all -- --check`: exit 0.
  - clippy: `Finished`.
  - `cargo test`: lib `test result: ok. 4220 passed; 0 failed; 10 ignored`,
    every integration suite `ok`.
- Criterion 1's loop prints nothing.
- `git diff --stat 2c682a33 -- Cargo.toml Cargo.lock tests/ src/daemon/restart.rs`
  prints nothing.

### Review verdict — 2026-12-12

- **Verdict:** escalated
- **Bounces:** 1 (bug-03-1, major: the status fetch was unbounded and
  ungated, so `doctor` hung on a silent daemon). Fixed by architect
  takeover.
- **Executor:** GLM-5.3-Flash (180 turns, complete), bug fix by Claude Code
  (direct)
- **Scope deviations:** none. `strip_deleted_suffix` now exists in both
  `src/process.rs` and `src/daemon/restart.rs`, because the layering rule
  keeps `shell` from importing `daemon` and the phase pinned `restart.rs`.
  A later cleanup may make `restart` call the `process` one.
- **Calibration:** the spec named `answering_pid` as the pattern for the
  status fetch, and that function has no read timeout. A spec that points
  at an analogue for socket I/O in a diagnostic path must name the bound.
  `doctor` is run when the daemon is in trouble.

