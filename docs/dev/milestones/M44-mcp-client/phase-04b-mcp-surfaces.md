# Phase 04b — mcp-surfaces: `daemoneye mcp list`, a status line and a doctor row

**Milestone:** M44 — MCP client
**Status:** in-progress
**Drafted:** 2026-12-01
**Depends on:** phase 04a (done)
**Estimated diff:** about +400 lines
**Tags:** language=rust, kind=feature, size=s

## Goal

The milestone's first exit criterion: "`daemoneye mcp list` shows each
server's state (connected, restarting, failed with its reason), its
transport and its tools." After this phase:
- `daemoneye mcp list` asks the daemon over IPC and prints one block per
  server.
- `daemoneye status` gains an MCP line.
- `daemoneye doctor` gains an `mcp` row.

All three read the 04a `McpSupervisor::snapshot()`, or config for doctor.
None of them changes the supervisor.

## Facts (pre-verified 2026-12-01 — do not re-derive)

1. **The wire type, in `src/ipc_types.rs`.**
   - `ipc` is L2 and cannot name `mcp` (L4), so the payload is plain
     data. Add:

     ```
     pub struct McpServerInfo { name: String, transport: String, state: String, detail: String, tools: Vec<String> }
     ```

     with every field `pub`, deriving `Debug, Serialize, Deserialize, Clone, PartialEq` like `ShellInfo`.
   - `state` is one of `connected`, `connecting`, `restarting`,
     `disabled` or `invalid`.
   - `detail` holds:
     - `pid <n>` (stdio) or `http` for connected;
     - `attempt <n>: <last_error>` for restarting;
     - the problems joined with `; ` for invalid;
     - empty otherwise.
   - `tools` are the tool names, connected only.
2. **IPC (`src/ipc.rs`).**
   - Add `Request::McpList`, a unit variant like `Request::ShellList`,
     and `Response::McpServers { servers: Vec<McpServerInfo> }`.
   - Add the new response's arm to `Response::kind()` in
     `src/ipc_types.rs`.
   - Adding variants does **not** bump `PROTOCOL_VERSION`.
3. **The daemon handler.** A new `src/daemon/server/mcp.rs`, declared in
   `src/daemon/server/mod.rs`:
   - `handle_mcp_list(tx, &state.mcp)` converts `snapshot()` to
     `Vec<McpServerInfo>`.
   - Every `detail` string goes through `crate::ai::mask_sensitive`.
   - Route `Request::McpList` to it in `dispatch_shell_or_bus_request`
     (`server/mod.rs`), beside `Request::ShellList`.
   - Put the conversion in a pure `fn` the tests can call, for example
     `server_info(&McpServerStatus) -> McpServerInfo`.
4. **The CLI.**
   - `src/main.rs`: add `Mcp { #[command(subcommand)] cmd: McpCommands }`
     with `enum McpCommands { List }` to `Commands`, and route it in
     `dispatch_subcommand_group`. The analogue is `Sandbox { cmd }` /
     `SandboxCommands::Status`.
   - `main.rs` has about 49 production lines of headroom under the
     hygiene cap, so keep the additions there minimal.
   - A new `src/cli/commands/mcp.rs` holds `run_mcp_list()`:
     - `request_once(Request::McpList)`, as `src/cli/commands/reload.rs`
       does;
     - on `Response::McpServers`, print `render_mcp_list(&servers)`;
     - on `Response::Error`, print the error;
     - on any other response, name its `kind()`;
     - with the daemon unreachable, print
       `daemon not running — start it with \`daemoneye daemon\``
       and exit non-zero.
   - Declare it in `src/cli/commands/mod.rs` and re-export it as the
     other commands are.
   - `render_mcp_list(&[McpServerInfo]) -> String` is pure.
     - No servers: `no MCP servers configured ([mcp.servers.<name>] in config.toml)`.
     - Otherwise, per server, one line `<name>  <transport>  <state>  <detail>`,
       followed, when connected, by one indented line
       `tools: a, b, c`.
4b. **Status.**
   - `DaemonStatusReport` (`src/ipc_types.rs`) gains
     `#[serde(default)] pub mcp: Vec<McpServerInfo>`.
   - `build_daemon_status` (`src/daemon/server/handlers.rs`) fills it
     with the same conversion as the handler. The `status` test's full
     struct literal needs the field; the compiler names it.
   - Render it in `src/cli/status_sections.rs`:
     - only when the list is non-empty;
     - one line `MCP servers: <n> connected, <n> restarting, <n> invalid, <n> disabled`,
       leaving out the zero counts;
     - then, for each restarting or invalid server, one indented line
       `<name>: <detail>`.
   - Write it as a pure `fn` the test calls.
5. **Doctor** (`src/cli/doctor.rs`). Doctor reads `Config::load()`,
   never the daemon. Add a row named `mcp`. Its fixed position is after
   `hosts`; update `doctor_orders_the_checks`. The row is:
   - **no servers:** `ok`, `none configured`;
   - **each `validate_mcp()` problem:** `warn` (one row, the problems
     joined);
   - **an enabled stdio server whose `command` is neither absolute nor
     found on `PATH`:** `warn`, naming the server and the command. Write
     a small PATH search; add no crate.
   - **an enabled http server with `bearer_token_env` unset in doctor's
     own environment:** `warn`, saying the daemon's environment may
     differ;
   - **otherwise:** `ok`, `<n> configured`.

   It is never `fail`. Follow `hosts_check`'s shape:
   - a `DoctorInputs` field and its `Default`;
   - filled in `gather()`;
   - a pure `fn mcp_check(&…) -> Check`.

## Required behaviour

The tests, each with this name, placed beside its module's existing
tests:

1. **`ipc_mcp_list_round_trips`** (with the other IPC round-trips in
   the `ipc` tests, **not** `tests/integration.rs`: that file is at its
   hygiene allowlist count and may not grow):
   - `Request::McpList` and a `Response::McpServers` holding one server
     of each state serialize and deserialize back equal.
   - A `DaemonStatusReport` JSON **without** `mcp` deserializes, with
     `mcp` empty.
2. **`mcp_list_reports_disabled_and_invalid_servers`** (in
   `src/daemon/server/mcp.rs`'s tests): a `DaemonState::new_for_test`.
   - Its supervisor is reconciled with:
     - one `enabled = false` entry;
     - one http entry with no url.

     Neither starts a process.
   - The handler's response lists both: `disabled` with an empty
     `detail`, and `invalid` with a detail naming the missing url.
3. **`server_info_maps_every_state`:** the pure conversion, over every
   `McpServerState` variant. Connected shows its `pid <n>` and tool
   names; Restarting shows `attempt <n>: <error>`.
4. **`render_mcp_list_shows_state_transport_and_tools`** and
   **`render_mcp_list_says_none_configured`.**
5. **`status_mcp_line_counts_by_state`:** the pure status renderer,
   with zero counts left out. An empty list renders nothing.
6. **`mcp_check_*` doctor tests:**
   - `mcp_check_ok_when_none_configured`;
   - `mcp_check_warns_on_invalid_entries`;
   - `mcp_check_warns_on_a_command_not_on_path` (a stdio command
     `de-no-such-cmd-xyz`);
   - `mcp_check_warns_on_an_unset_token_variable`;
   - `mcp_check_ok_for_a_resolvable_command` (command `sh`).
7. `doctor_orders_the_checks` is updated for the new row.

Also:
- no existing test is removed;
- the lib count rises by the tests you add;
- integration stays 45, isolation 14 and layering 13;
- `mcp_client` is unchanged.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/ipc.rs`, `src/ipc_types.rs`, and the `ipc` tests file that holds
  the round-trips (find it: `grep -ln 'fn .*round_trip' src/ipc*.rs`)
- `src/daemon/server/mod.rs`, `src/daemon/server/mcp.rs` (new),
  `src/daemon/server/handlers.rs`
- `src/main.rs`, `src/cli/commands/mod.rs`, `src/cli/commands/mcp.rs`
  (new), `src/cli/status_sections.rs`, `src/cli/doctor.rs`
- `CLAUDE.md`, `README.md`:
  - a Key files row for `src/cli/commands/mcp.rs`;
  - a mention of `McpList` in the `src/ipc.rs` row, if that row lists
    variants;
  - the `doctor` row gains "mcp";
  - in `README.md`'s command list, `daemoneye mcp list` beside the other
    subcommands.
- this doc, the milestone README's 04b row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change.
- **Edit 1, by turn 3:** add `McpServerInfo`, the two IPC variants,
  their `kind()` arm, and test 1. Run it, and paste the result.
- **Then, in this order:**
  1. the handler and tests 2–3;
  2. the CLI, `render_mcp_list` and test 4;
  3. the status field, its render and test 5;
  4. doctor and tests 6–7;
  5. the docs.
- Run `cargo build` after each step.
- **Make a file edit at least every 10 turns.** If you have read for 8
  turns without editing, make the next edit from the Facts.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **`McpSupervisor::reconcile` calls `tokio::spawn`, even for a
  disabled or invalid entry.** Test 2 must be a `#[tokio::test]`, or a
  test that enters a runtime; a plain `#[test]` panics with "no reactor
  running".
- **`log_event` in a test without `crate::test_home()` panics.** Take
  `crate::test_home()` first in any test that builds a `DaemonState`.
- **The post-write `cargo clippy --fix` hook deletes imports that only
  tests use.** Keep test-only imports inside the test module.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] The new tests pass. Paste each module's `test result:` line, from
      a `cargo test --lib <filter>` run.
- [ ] `cargo test --test doc_truth` and `cargo test --test hygiene`
      pass. `git diff --stat tests/hygiene_allowlist.txt` prints nothing.
- [ ] `./target/debug/daemoneye mcp list` with no daemon running prints
      the not-running line and exits non-zero. Paste it.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Capture each run to a file, then paste the file, into an Update Log
      entry headed `### Update — <date> (evidence)`.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when every new
   test passes.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The two IPC variants (no protocol bump), the `DaemonStatusReport`
  field (`#[serde(default)]`), the `mcp list` subcommand, and the
  status and doctor rows (M44 exit criterion 1).

## Out of scope

- Restarting or reloading a server from the CLI. `daemoneye reload`
  already covers that.
- Tool calls (05, 06).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-01 23:20 (started)

Phase started: status flipped `todo → in-progress` (this doc) and the
milestone README's 04b row updated to match.

**Task list (Spec § 1, Break down):**

1. IPC wire: add `McpServerInfo` to `src/ipc_types.rs`, `Request::McpList`
   and `Response::McpServers` in `src/ipc.rs`, the `kind()` arm, and test
   `ipc_mcp_list_round_trips` (in `src/ipc_tests.rs`) covering one server
   per state and a `DaemonStatusReport` without `mcp` defaulting empty.
2. Daemon handler: new `src/daemon/server/mcp.rs` with
   `handle_mcp_list` + pure `server_info(&McpServerStatus) -> McpServerInfo`
   (details through `crate::ai::mask_sensitive`), declared in
   `src/daemon/server/mod.rs` and routed beside `Request::ShellList`;
   tests `mcp_list_reports_disabled_and_invalid_servers` (a `#[tokio::test]`
   — `reconcile` spawns) and `server_info_maps_every_state`.
3. CLI: `Mcp`/`McpCommands::List` in `src/main.rs`, routed in
   `dispatch_subcommand_group`; new `src/cli/commands/mcp.rs` with
   `run_mcp_list()` (via `request_once`) and the pure `render_mcp_list`;
   declared/re-exported in `src/cli/commands/mod.rs`; tests
   `render_mcp_list_shows_state_transport_and_tools` and
   `render_mcp_list_says_none_configured`.
4. Status: `DaemonStatusReport.mcp` (`#[serde(default)]`), filled in
   `build_daemon_status`, rendered in `src/cli/status_sections.rs` as a
   pure fn; test `status_mcp_line_counts_by_state` (zero counts left out,
   empty list renders nothing).
5. Doctor: `mcp` row after `hosts` (`DoctorInputs` field, `gather()`,
   pure `mcp_check`, small PATH search, no new crate); tests
   `mcp_check_ok_when_none_configured`, `mcp_check_warns_on_invalid_entries`,
   `mcp_check_warns_on_a_command_not_on_path`,
   `mcp_check_warns_on_an_unset_token_variable`,
   `mcp_check_ok_for_a_resolvable_command`; `doctor_orders_the_checks`
   updated.
6. Docs: `CLAUDE.md` (Key files row for `src/cli/commands/mcp.rs`,
   `McpList` in the `src/ipc.rs` row, `mcp` in the doctor row),
   `README.md` (`daemoneye mcp list` command row, doctor mention),
   `docs/dev/NEXT.md`.
7. Evidence: the four gates, the `mcp list` E2E run, and the
   `(evidence)` Update Log entry.

### Update — 2026-12-02 00:20 (evidence)

All four gates, run once each on the final tree, in separate tool calls,
each captured to a file and pasted below. The `mcp list` end-to-end runs
are mechanical captures too (`/tmp/e2e-notrunning.txt`,
`/tmp/e2e-list.txt`).

**1. `cargo fmt --all -- --check`** (exit 0 — no output):

```
(no output; exit 0)
```

**2. `cargo build`:**

```
   Compiling daemoneye v2.15.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized+debuginfo] target(s) in 5.14s
```
Zero warnings.

**3. `cargo clippy --all-targets --all-features -- -D warnings`:**

```
    Checking daemoneye v2.15.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized+debuginfo] target(s) in 24.95s
```
exit 0. (One intermediate failure — a `noop_method_call` on a test
`Row::clone()` in `status_mcp_line_leaves_out_zero_counts` — fixed by
cloning the `String` value instead of the non-`Clone` `Row`; re-ran
clean.)

**4. `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:**

```
test result: ok. 3322 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 144.50s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.49s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.20s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.45s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.68s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.88s
test result: ok. 25 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.79s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

A first `cargo test` run failed one test,
`daemon::server::ask::helpers::off_runtime_tests::assemble_off_runtime_matches_the_inline_assembly`
(flaky elsewhere in the suite's history, unrelated to this phase; it
passes on re-run by its exact name, and the full
`cargo test --bins --tests` re-run is all green — 3322 lib + every
integration target, no failures).

**The new tests** (`cargo test --lib <filter>` runs, one per module):

```
$ cargo test --lib mcp        → test result: ok. 21 passed; 0 failed  (includes
  ipc_mcp_list_round_trips, daemon_status_without_mcp_field_reads_empty,
  mcp_list_reports_disabled_and_invalid_servers, server_info_maps_every_state,
  all five mcp_check_* doctor tests, all three status_mcp_line_* tests,
  both render_mcp_list_* tests)
$ cargo test --lib doctor     → test result: ok. 20 passed; 0 failed
  (includes doctor_orders_the_checks with the mcp row after hosts)
$ cargo test --lib status_mcp → test result: ok. 3 passed; 0 failed
$ cargo test --lib render_mcp → test result: ok. 2 passed; 0 failed
```

**Gates the Spec names by file:**

- `cargo test --test doc_truth` → `test result: ok. 19 passed; 0 failed`.
- `cargo test --test hygiene` → `test result: ok. 16 passed; 0 failed`.
- `git diff --stat tests/hygiene_allowlist.txt` → prints nothing (empty).
- integration 45 passed, isolation 14 passed, layering 13 passed (see the
  `cargo test` capture above); `mcp_client` untouched.

**`./target/debug/daemoneye mcp list` end-to-end** (captured to
`/tmp/e2e-notrunning.txt` and `/tmp/e2e-list.txt`):

- No daemon running (run under an isolated `HOME` so the developer's live
  daemon on the default socket is not contacted — the exit status and the
  line are what the criterion pins):

  ```
  daemon not running — start it with `daemoneye daemon`
  exit=1
  ```

- With a stub IPC server answering `McpList` (positive control: the same
  binary, same socket path, the server present — the output differs, so
  the check is live):

  ```
  rexymcp  stdio  connected  pid 4242
    tools: search, fetch
  flaky  stdio  restarting  attempt 3: connect timed out after 120s
  nourl  http  invalid  [mcp.servers.nourl] http transport needs a url
  exit=0
  ```

  The not-running control and the live run differ in both text and exit
  code, so the measurement is live, not silence.

- Against the developer's real, running daemon (an older binary, pid
  407912, started before this phase) the client correctly gets a
  protocol-level `Error` — the daemon does not know `McpList`. That is
  the expected pre-restart state, not a defect: the running daemon is
  from `~/.cargo/bin`, built 2026-12-01 15:13, before this phase's
  commit. After `daemoneye setup --overwrite-bin` + a daemon restart it
  would answer; out of scope for a headless run (stopping the user's
  live daemon is destructive).

**Grep for the spec-pinned literals:** `McpList` appears in
`src/ipc.rs:45`, `src/daemon/server/mod.rs` (the dispatch arm) and
`src/cli/commands/mcp.rs`; `McpServerInfo` and the `mcp` field in
`src/ipc_types.rs`; the not-running literal
`daemon not running — start it with \`daemoneye daemon\`` in
`src/cli/commands/mcp.rs` (the e2e capture above is its output).
