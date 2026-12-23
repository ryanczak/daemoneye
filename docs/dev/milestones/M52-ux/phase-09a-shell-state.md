# Phase 09a: shell-state

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** none
**Estimated diff:** ~300 lines, about half of them tests
**Tags:** language=rust, kind=fix, size=s

## Goal

Three small shell-state issues from the M50 live session, each found and filed on GitHub. Fix all three:

- **#40.** A sandbox shell's foreground reads `running <remote> (TUI)` in the `send_input` panel and the `read_shell_screen` header. The shell's local child is `sbx exec`, so the probe cannot see inside the VM.
- **#41.** `/shells` and `list_shells` show `last:—` for a shell where a TUI was launched with `run_terminal_command(interactive: true)`. The launch is typed input, not a marker-wrapped command, so the recording never lists it.
- **#42.** A shell whose host dies on its own (an `sbx stop` by hand, a VM crash, a killed host) shows as live in `/shells`, `top`, `list_shells` and the status bar's counters until the hourly reap stamps it.

## Design

- **#40** (`classify_transport` / `classify_record`, `src/shell/foreground.rs`): when a transport record runs in a sandbox (`record.sandbox` is `Some`), the "something the daemon did not start" case names the sandbox instead of `<remote>`. Use the record's `profile` when there is one, else the sandbox's name, as `in sandbox <name>`. The foreground then reads `running in sandbox dev (TUI)`. An ssh transport shell (no sandbox) keeps `<remote>`. The `in_flight` and prompt rules are unchanged.
- **#41:** an interactive launch (`launch_interactive`, `src/daemon/executor/shell_exec.rs`) records the launched command, and when it was launched, on the shell's record. The shell list (`fill_last_command_and_line`, `src/daemon/server/shells.rs`; and `list_shells`, `src/daemon/executor/knowledge/shell.rs`, if it shows a last command — check) shows the newer of the recording's last command and the last launch. A launch shows as `<cmd> (interactive)`. A later marker-wrapped command in the same shell is newer, so it shows instead. The command is masked like the recording's last command.
- **#42:** a stamp-only pass, `stamp_dead_hosts(reg, now_unix)` beside `reap_exited` in `src/shell/registry.rs`, with a `_with(probe)` seam like `reap_exited_with`. For each record not yet stamped, probe `host_is_alive`, then stamp the dead ones' `exited_unix`. It never removes a record and never clears a stamp; removal stays with the hourly reaper. Run the probes outside the registry lock, as `reap_exited_with` does. Call it at the start of the 1 s session-counters tick (`counters_tick` / `counters_tick_with_state`, `src/daemon/counters.rs`), so the counters pushed in the same tick already leave the dead shell out.

## Facts

1. `host_is_alive` fails closed: an unreadable lock reads as alive, so this pass can only stamp a host whose lock nobody holds.
2. `ShellRecord` (`src/shell/registry.rs`) is built in many tests. A new field needs a default (`None`) wherever records are built, and the sidecar adoption path must not break.
3. The tests that pin `<remote>` (`classify_transport_matches_the_design_matrix` and its neighbours) keep passing for a shell with no sandbox.
4. Tests take `crate::test_home()` at most once each, and never set an environment variable. A test that goes is deleted outright; never leave an empty stub.
5. File sizes: `src/shell/registry.rs` is in the hygiene allowlist at 835 production lines, `shell_exec.rs` is 808 lines and `counters.rs` 690, both with their inline tests. Put `stamp_dead_hosts` in `src/shell/registry_sweep.rs` if `registry.rs` would grow past its allowlisted count. A file pushed over the cap gets an allowlist line with a reason.

**Closed file list:** `src/shell/foreground.rs`, `src/shell/registry.rs`, `src/shell/registry_sweep.rs`, `src/shell/registry_tests.rs`, `src/daemon/executor/shell_exec.rs`, `src/daemon/server/shells.rs`, `src/daemon/executor/knowledge/shell.rs` (the `list_shells` read), `src/daemon/counters.rs`, any test file of these, test helpers that build a `ShellRecord` (only to add the new field), `tests/hygiene_allowlist.txt` (only if the gate says so), this phase doc. Widen only if a gate demands it, and log why.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: the #40 rule in `foreground.rs` and its test. Edit order: #40, #42 (`stamp_dead_hosts`, then the tick), #41, then the tests. Commit after each step that builds.

## Tests (names are fixed)

- `a_sandbox_shell_foreground_names_its_sandbox` (`foreground.rs`): a transport record with `sandbox: Some("de-shell-1")`, `profile: Some("dev")`, no `in_flight` and no prompt line classifies as `Program { cmd: "in sandbox dev", tui: true }`. With `profile: None`, it is `in sandbox de-shell-1`. With no sandbox, it is still `<remote>`.
- `stamp_dead_hosts_stamps_only_the_dead` (`registry_tests.rs`): over three unstamped records, where the probe says `s2` is dead, only `s2` gets `exited_unix == now`. A record already stamped keeps its old stamp, and no record is removed.
- `the_counters_tick_leaves_out_a_shell_whose_host_died`: a session with two shells, where the probe says one host is dead. The tick's pushed `shells` count is 1, and that record is stamped.
- `an_interactive_launch_is_the_shells_last_command` (`shells.rs` or its tests): a record whose last launch is `claude` (newer than the recording's last command) lists `last_command` as `claude (interactive)`. When the recording's last command is newer, that command shows instead.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore it from the copy, and confirm with `cmp`; the named test must FAIL, and a mutation that does not compile is not evidence)

1. In `stamp_dead_hosts`, also stamp records whose probe says alive → `stamp_dead_hosts_stamps_only_the_dead`.
2. In the shell list, always prefer the recording's last command → `an_interactive_launch_is_the_shells_last_command`.

**Paste a failure only from a run you made at that step, verbatim.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the Design and the four named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the two mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1–2 fail today; run each from `bash -c '…'`, once)

1. `for t in a_sandbox_shell_foreground_names_its_sandbox stamp_dead_hosts_stamps_only_the_dead the_counters_tick_leaves_out_a_shell_whose_host_died an_interactive_launch_is_the_shells_last_command; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `grep -rc "fn stamp_dead_hosts" src/shell` prints a total of `1` or more.
3. The four gates exit 0.

## Out of scope

- Probing the VM's own foreground through `sbx exec`.
- Changing the hourly reaper's removal or retention.
- `daemoneye top` (09b–09d).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-23 05:32 (started)

Status flipped to `in-progress`; the milestone README's row updated to match.

**Task list (edit order):**

1. **#40** — `foreground.rs`: sandbox records name their sandbox in the transport fallback (`in sandbox <profile-or-name>`); new test `a_sandbox_shell_foreground_names_its_sandbox`. Commit.
2. **#42a** — `stamp_dead_hosts` + a `_with(probe)` seam beside `reap_exited`; test `stamp_dead_hosts_stamps_only_the_dead`. Commit.
3. **#42b** — call the stamp pass at the start of the 1 s counters tick; test `the_counters_tick_leaves_out_a_shell_whose_host_died`. Commit.
4. **#41** — the last interactive launch recorded on the shell's record; the shell list shows the newer of it and the recording's last command as `<cmd> (interactive)`; test `an_interactive_launch_is_the_shells_last_command`. Commit.
5. **DoD** — the four gates, the two mutation checks, then the end-to-end evidence entry.

<!-- entries appended below this line -->

### Update — 2026-12-23 (architect takeover after hard_fail)

The run hard-failed at turn 333 (`NoProgressStall: consecutive_read_only: 100`). By then it had committed #40 (cfdbd9c2) and #42 (e566078b, 1769324e) with their tests. #41's `last_launch` field and recording were uncommitted, the newer-of rule was missing (the recording always won), and the test was not written. The architect took over:
- **#41:** `newer_last_command(recorded, launch)` (pure) picks the newer, with the launch winning a tie, and says which one won. A launch reads `<cmd> (interactive)`, and when it wins, the row's `last_line` is dropped, because the recording's output belongs to an older command. `last_command_and_line` now returns the recorded command with its start second (the recording's start plus the command's offset). `list_shells` shows no last command, so only `/shells` (`Request::ShellList`) needed this. The list's last-command code moved to a child module, `src/daemon/server/shells_last.rs`, which brings `shells.rs` back under the cap, and its allowlist line is removed.
- **#42 race (found by the Opus review of the takeover):** `spawn_for` inserts the record before the host process takes its lock, so a probe every second could stamp a shell that is still starting. For a sandbox shell, that lets the reaper remove a live sandbox. `stamp_dead_hosts` now skips records younger than `STAMP_GRACE_SECS` (15 s, past the host's 10 s ready wait). New test: `stamp_dead_hosts_spares_a_shell_still_starting`.
- **Real HOME:** GLM's `the_counters_tick_leaves_out_a_shell_whose_host_died` used the real probe without `test_home()`. During the run it took `~/.daemoneye/var/run/shells/s1.lock` and `s2.lock` (mtime 21:56 local). Both hosts were dead and both locks free, so only the diagnostic PID payload changed. The test now takes `test_home()` and asserts that its lock directory is under it. It also had a clippy failure (`assert_eq!` with `true`), now fixed.
- Added `the_shell_list_row_shows_a_launch_with_no_recording` and a `last_launch` assertion in `launch_interactive_returns_the_settled_screen`.
- Allowlist: `registry.rs` 835 → 846 and `shell_exec_tests.rs` 2004 → 2015, plus a new `shell_exec.rs 810` line, each with its reason. The `server/shells.rs` line is removed.

Mutation check, run by the architect (copy, mutate, `timeout 300`, restore, `cmp`): the grace filter replaced by `< u64::MAX`.

```
thread 'shell::registry::tests::stamp_dead_hosts_spares_a_shell_still_starting' (1080766) panicked at src/shell/registry_tests.rs:768:5:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5006 filtered out; finished in 0.01s
```

Gates: fmt, build and clippy clean; `cargo test` passes (lib 4997 passed, hygiene 16). Nothing new was written under the real `~/.daemoneye` since the run; the two lock files keep their 21:56 mtime.

### Review verdict — 2026-12-23

- **Verdict:** escalated
- **Bounces:** none; hard_fail (read-only stall), taken over by the architect
- **Executor:** GLM-5.3-Flash (333 turns; #40 and #42 are its work)
- **Scope deviations:** `list_shells` needed no change. The last-command code moved to `shells_last.rs`.
- **Phase 11 live check:** open a sandbox shell and run `top` in it, then check the `send_input` panel names the sandbox. Launch `vim` with `interactive: true` and check that `/shells` shows `vim (interactive)`. Stop a sandbox by hand (`sbx stop`) and check that its shell leaves `/shells` and the counters within a few seconds.
- **Calibration:** a spec that adds a test calling a real probe (`host_is_alive`, `socket_path`) must name `test_home()`. A spec that adds a 1 s probe must name the spawn-insert race. Two read-only stalls in a row (03d2, 09a) on phases with three loosely coupled parts: split such phases.
