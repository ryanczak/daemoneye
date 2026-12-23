# Phase 03d1: background-runs

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** phase-03c2 (done)
**Estimated diff:** ~250 lines, about half of them tests
**Tags:** language=rust, kind=feature, size=s

## Goal

The PE decided on 2026-12-22 (milestone README, decision 3 amendment) that each running `wait: false` command gets one dim line above the chat's prompt, with its elapsed time, until its completion arrives. Today the chat knows only how many run: `Response::SessionCounters { background, .. }`. This phase sends the list. The daemon pushes, for each running `wait: false` command of the session, its shell id, its command (masked, one line) and its start time. The chat client stores the list on its status model. Drawing the lines is phase 03d2.

## Design

- **Wire** (`src/ipc_types.rs`, `src/ipc.rs`): a new `BackgroundRun { shell: String, command: String, started_unix: u64 }`, which derives `Serialize`, `Deserialize`, `Clone`, `Debug`, `PartialEq`, `Eq`. `Response::SessionCounters` gains `#[serde(default)] running: Vec<BackgroundRun>`. It is a defaulted field, so `ipc::PROTOCOL_VERSION` is not bumped, and a frame from an older daemon decodes with an empty list. Update the variant's doc comment.
- **Daemon** (`src/daemon/counters.rs`): `SessionCounters` gains `running: Vec<BackgroundRun>`, so it is no longer `Copy`. `counters_for_session` fills it from the same snapshot that counts `background`: the session's own shells that have not exited, are `dedicated`, and have an `in_flight`. Each gives one `BackgroundRun`:
  - `shell`: the shell id (`s5`).
  - `command`: `in_flight.cmd` run through `crate::ai::filter::mask_sensitive`, cut to its first line and trimmed. When more lines follow, add ` …`. Keep at most 200 characters, cut on a character boundary.
  - `started_unix`: from `in_flight`.

  Sort by `started_unix`, then by shell id. `background` must always equal `running.len()`. Every place that builds `Response::SessionCounters` (`record_session_counters`, the 1 s push task) sends `running`. The tracker already compares whole values, so a start or an end pushes once, and a quiet second pushes nothing.
- **Client** (`src/cli/commands/chat_presence.rs`, `chat_loop.rs`, `src/cli/status_bar.rs`): `PresencePush::Counters` carries `running`. `StatusModel` gains `pub running: Vec<BackgroundRun>`, which `set_session_counters` sets. Nothing draws it yet.

## Facts

1. `in_flight` for a `wait: false` command is set in `src/daemon/executor/bg_shell.rs` (`set_in_flight(reg, &shell_id, cmd, …)`), with the command as the model gave it. Check that this holds for the chat-sandbox route too. If `cmd` there is the marker-wrapped form, strip the wrapper.
2. `counters.rs`'s tests build registries with `set_in_flight`. Reuse that pattern.
3. Tests take `crate::test_home()` at most once each, and never set an environment variable.
4. A test that goes is deleted outright. Never leave an empty stub.
5. File sizes: `counters.rs` 537 lines, `chat_presence.rs` 727, `ipc_types.rs` 667, `ipc.rs` 623, `status_bar.rs` 734 (the 800 cap counts production lines). A file pushed over the cap gets an allowlist line with a reason.

**Closed file list:** `src/ipc.rs`, `src/ipc_types.rs`, `src/daemon/counters.rs`, `src/cli/commands/chat_presence.rs`, `src/cli/commands/chat_loop.rs`, `src/cli/status_bar.rs`, any test file of these, `tests/integration.rs` (only if a `SessionCounters` literal there needs the field), `tests/hygiene_allowlist.txt` (only if the gate says so), this phase doc. Widen only if a gate demands it, and log why.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: add `BackgroundRun` and the `running` field to `Response::SessionCounters`, then follow the compiler. Edit order: the wire type, the daemon's `counters_for_session` and its pushes, the client's push and model, then the tests. Commit after each step that builds.

## Tests (names are fixed)

- `background_runs_list_the_sessions_running_wait_false_commands` (`counters.rs`). One registry holds:
  - own dedicated in-flight `s2` running `sleep 60`, started at 100;
  - own dedicated in-flight `s4` running `make`, started at 50;
  - own non-dedicated in-flight `s1`;
  - another session's dedicated in-flight `s3`;
  - own dedicated in-flight `s5` that has exited.

  `running` is `[s4 make 50, s2 sleep 60 100]`, in that order, and `background` is 2.
- `a_background_run_shows_one_masked_line` (`counters.rs`): a command `psql postgres://admin:hunter2@db/prod` followed by a newline and a second line gives a `command` without `hunter2` and without a newline, ending in ` …`. A 500-character command gives at most 200 characters.
- `session_counters_carry_the_running_list` (`ipc.rs`): a frame with one run round-trips. The old frame `{"SessionCounters":{"background":2,"ghosts":1,"shells":3}}` decodes with `running` empty.
- `a_counters_push_forwards_the_running_list` (`chat_presence.rs`): a fake daemon's `SessionCounters` frame with one run arrives as `PresencePush::Counters` carrying that run. `set_session_counters` stores it on `StatusModel.running`.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore it from the copy, and confirm with `cmp`; the named test must FAIL, and a mutation that does not compile is not evidence)

1. In `counters_for_session`, drop the `dedicated` condition from the `running` filter → `background_runs_list_the_sessions_running_wait_false_commands`.
2. Skip `mask_sensitive` on the command → `a_background_run_shows_one_masked_line`.

**Paste a failure only from a run you made at that step, verbatim.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the Design and the four named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the two mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1–3 fail today; run each from `bash -c '…'`, once)

1. `for t in background_runs_list_the_sessions_running_wait_false_commands a_background_run_shows_one_masked_line session_counters_carry_the_running_list a_counters_push_forwards_the_running_list; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `grep -c "pub struct BackgroundRun" src/ipc_types.rs` prints `1`.
3. `grep -c "pub running: Vec<" src/cli/status_bar.rs` prints `1`.
4. The four gates exit 0.

## Out of scope

- Drawing the lines, the viewport and the redraw tick: phase 03d2.
- Ghost and scheduler shells, and background watches (`watch_shell` / `read_shell_screen` with `background: true`).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-23 03:25 (started)

Work has begun.

Task breakdown (edit order):
1. Wire: add `BackgroundRun` to `ipc_types.rs`; add `#[serde(default)] running` to `Response::SessionCounters`; update its doc comment.
2. Daemon: `counters.rs` — `SessionCounters.running`, fill in `counters_for_session` (own + not exited + dedicated + in_flight), masked one-line 200-char command, sort by `(started_unix, shell)`, thread through `record_session_counters` and the 1 s push task.
3. Client: `chat_presence.rs` `PresencePush::Counters` carries `running`; `StatusModel.running` set by `set_session_counters` (`status_bar.rs`, `chat_loop.rs` wiring as the compiler demands).
4. Tests: the four named tests.
5. Mutation checks, gates, end-to-end evidence.

### Update — 2026-12-23 03:35 (end-to-end verification)

Every acceptance criterion run once, from `bash -c`, output captured to
`.rexymcp/output/e2e-03d1/` and pasted verbatim.

**Criterion 1 — the four named tests exist** (`grep -rqE "fn $t\b" src tests`
for each; nothing printed):

```
== acceptance criterion 1: the four named tests exist ==
(no output above = all four present)
```

**Criterion 2 — `pub struct BackgroundRun` in `src/ipc_types.rs`:**

```
1
```

**Criterion 3 — `pub running: Vec<` in `src/cli/status_bar.rs`:**

```
1
```

**Criterion 4 — the four gates** (`.rexymcp/output/e2e-03d1/four-gates.txt`):

```
== gate 2: cargo fmt --all -- --check ==
exit 0

== gate 3: cargo build ==
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s

== gate 4: cargo clippy --all-targets --all-features -- -D warnings ==
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s

== gate 5: cargo test (summary) ==
passed: 5166  failed: 0
```

The four named tests together:

```
running 4 tests
test cli::commands::chat_presence::tests::a_counters_push_forwards_the_running_list ... ok
test ipc::counters_wire_tests::session_counters_carry_the_running_list ... ok
test daemon::counters::tests::background_runs_list_the_sessions_running_wait_false_commands ... ok
test daemon::counters::tests::a_background_run_shows_one_masked_line ... ok

test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 4990 filtered out; finished in 0.06s
```

**Mutation check 1** — `dedicated` dropped from the `running` filter in
`counters_for_session` → `background_runs_list_the_sessions_running_wait_false_commands`
FAILS (the non-dedicated own shell `s1` leaks into the list):

```
assertion `left == right` failed: the two background runs, earliest start first
  left: [BackgroundRun { shell: "s1", command: "grep -r pattern .", started_unix: 30 }, BackgroundRun { shell: "s4", command: "make", started_unix: 50 }, BackgroundRun { shell: "s2", command: "sleep 60", started_unix: 100 }]
 right: [BackgroundRun { shell: "s4", command: "make", started_unix: 50 }, BackgroundRun { shell: "s2", command: "sleep 60", started_unix: 100 }]

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4993 filtered out; finished in 0.04s
```

**Mutation check 2** — `mask_sensitive` skipped in `one_line_command` →
`a_background_run_shows_one_masked_line` FAILS:

```
the secret is masked: "psql postgres://admin:hunter2@db/prod …"

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4993 filtered out; finished in 0.00s
```

Both mutations were made under `timeout 300`, the file restored from a copy
and confirmed with `cmp` (RESTORED). After the mutations the working tree was
clean again, and the four gates were re-run on the restored tree (the outputs
above are from that run).
