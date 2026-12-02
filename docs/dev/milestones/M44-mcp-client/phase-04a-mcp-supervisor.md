# Phase 04a — mcp-supervisor: the daemon keeps every configured MCP server connected

**Milestone:** M44 — MCP client
**Status:** todo
**Drafted:** 2026-12-01
**Depends on:** phase 03b (done)
**Estimated diff:** about +550 lines
**Tags:** language=rust, kind=feature, size=m

## Goal

Decision 6: "each enabled server starts in `run_daemon`… a server that
fails or exits restarts with capped backoff. `daemoneye reload` starts
added servers, stops removed ones, and restarts any whose config
changed. Daemon shutdown ends every server and leaves no orphan
process."

After this phase:
- `McpSupervisor` (in `src/mcp/`) owns one task per configured server.
  It keeps a per-server status and hands out the live connection for a
  call.
- The daemon holds it as `DaemonState.mcp`, starts it at startup,
  reconciles it after a successful reload, and shuts it down before
  `run_daemon` returns.

Phase 04b adds the surfaces (`daemoneye mcp list`, the status line, the
doctor row). Phase 06 makes the calls.

## Facts (pre-verified 2026-12-01 — do not re-derive)

1. **Shareable connections.**
   - `McpConnection::close(self)` consumes the connection, because rmcp's
     `RunningService::close_with_timeout` takes `&mut self`. A supervisor
     needs to hand out `Arc<McpConnection>` for calls, and still close
     it.
   - **Change `McpConnection`** (`src/mcp/mod.rs`) to hold:
     - `peer: rmcp::Peer<rmcp::service::RoleClient>`, taken with
       `service.peer().clone()` at connect;
     - `service: tokio::sync::Mutex<Option<RunningService<…>>>`.
   - `call` uses `self.peer.call_tool(params)`. `Peer::call_tool` drops
     the same way, so a lost call still sends `notifications/cancelled`.
     The existing mcp_client timeout and cancel tests prove that: run
     them.
   - `close(&self)` takes the service out of the mutex and closes it.
     Calling it again is a no-op.
   - Add `is_closed(&self) -> bool`: `self.peer.is_transport_closed()`.
     It is true once the server process has exited or the HTTP transport
     has ended.
   - Every existing `mcp_client` test keeps passing unchanged. `close()`
     callers in the tests now pass `&self`, which still compiles,
     because method-call syntax auto-refs.
2. **`McpConfig` comparisons.** Add `PartialEq` to `McpServerEntry`'s
   and `McpTransport`'s derives in `src/config/mcp.rs`. Reconcile compares
   a running entry with the new one.
3. **The supervisor: `src/mcp/supervisor.rs`, `pub struct McpSupervisor`.**
   - `McpSupervisor::new() -> Arc<Self>`.
   - **`reconcile(&self, servers: &BTreeMap<String, McpServerEntry>)`:**
     the one entry point for both startup and reload. Synchronous: it
     spawns and signals, and never awaits a connect. For each name:
     - an entry with `entry.problems(name)` non-empty gets status
       `Invalid { problems }`, and no task;
     - `enabled = false` gets status `Disabled`, and no task;
     - otherwise, if no task runs for the name, start one;
     - if a task runs with a different entry, stop it and start a fresh
       one;
     - if a task runs with an equal entry, leave it alone.

     A name in the running set but not in `servers` is stopped and
     removed.
   - **A server task** loops until it is told to stop. Each round:
     1. set `Connecting`, then call `McpConnection::connect(name, &entry)`;
     2. on `Ok`, store the `Arc<McpConnection>`, set
        `Connected { tools, pid, since }`, then wait until
        `is_closed()` is true (poll every 500 ms) or the task is told to
        stop;
     3. on a stop signal, `close()` the connection and end the task;
     4. on connect `Err`, or a connection that closed, drop the
        connection, set `Restarting { attempt, last_error, retry_at }`,
        and sleep the backoff, waking early on a stop signal.

     **Backoff:** 1, 2, 4, 8, 16 then 30 s, capped. A connection that
     stayed up 60 s resets `attempt` to 0. This mirrors `supervise()` in
     `src/daemon/mod.rs`, but write it in `mcp`, since `mcp` (L4) cannot
     name `daemon` (L5).
   - **Stop signal:** a `tokio::sync::watch::Sender<bool>` (or a
     `Notify`) per task, kept in the server's slot with its
     `JoinHandle`.
   - **`connection(&self, name) -> Option<Arc<McpConnection>>`:** the
     live connection, when `Connected`.
   - **`snapshot(&self) -> Vec<McpServerStatus>`:** sorted by name. Each
     carries `name`, `transport`, and
     `state: McpServerState { Disabled | Invalid { problems } | Connecting | Connected { tools: Vec<McpToolInfo>, pid: Option<u32>, since: SystemTime } | Restarting { attempt: u32, last_error: String, retry_at: SystemTime } }`.
     Both types live in `mcp`; 04b converts them for IPC.
   - **`async fn shutdown(&self)`:** signals every task to stop, then
     awaits every `JoinHandle`, together bounded by 15 s. Each task
     closes its own connection, so stdio children get rmcp's graceful
     close. A task still running after 15 s is aborted; aborting drops
     the connection, and rmcp's drop guard kills the child.
   - **Locking.** Hold the per-server map in a `std::sync::Mutex`, taken
     with `.unwrap_or_log()` (crate invariant, `crate::util::UnpoisonExt`).
     **Never hold it across an `.await`.** Status updates from tasks
     take it briefly.
   - **Logging:** `log::info!` on Connected, and `log::warn!` on each
     Restarting, with the error and the attempt. Errors are already
     masked of values by `connect`.
4. **The daemon wiring.**
   - `src/daemon/state.rs`: add a field `mcp: Arc<crate::mcp::McpSupervisor>`.
     A field is added at four sites:
     - a `DaemonState::new` parameter;
     - a fresh `McpSupervisor::new()` in `new_for_test_parts`;
     - the `run_daemon` call;
     - the full struct literal in the test
       `status_uptime_comes_from_started_at`
       (`src/daemon/server/handlers.rs`).

     The compiler names each one.
   - `src/daemon/startup.rs` `run_daemon`:
     - create the supervisor;
     - after `DaemonState::new`, call
       `state.mcp.reconcile(&crate::config::current().mcp.servers)`;
     - keep `let mcp = Arc::clone(&state.mcp);` before
       `bind_and_serve_ipc(state, shutdown).await`, and after it returns,
       `mcp.shutdown().await`. There is no other async shutdown hook:
       the runtime drops when `run_daemon` returns.
   - `src/daemon/server/mod.rs`: in the `Request::Reload` arm's `Ok`
     branch, call
     `state.mcp.reconcile(&crate::config::current().mcp.servers)` before
     replying.
   - `mcp` is not a restart-only section, so `current()` already holds
     the new config there.

## Required behaviour

New tests in `tests/mcp_client.rs` (the `harness = false` binary; add
them to `run_tests!`), against fixture servers started as
`current_exe()` in stdio mode:

1. **`supervisor_connects_every_enabled_server`:** `reconcile` with
   three entries:
   - `a` and `b` reach `Connected`, with six tools each, within 10 s;
   - `off` (`enabled = false`) is `Disabled`;
   - `bad` (an http entry with no url) is `Invalid` naming the problem.

   Then `shutdown`.
2. **`supervisor_restarts_a_killed_server`:**
   - Kill the `Connected` server's pid with `libc::kill(pid, SIGKILL)`.
   - It shows `Restarting`, and is `Connected` again with a **different**
     pid within 10 s.
   - `connection("a")` then answers `echo`.
3. **`supervisor_reconcile_applies_added_removed_and_changed`:**
   - Start with `a` and `b`, then reconcile with:
     - `a` unchanged;
     - `b` with `timeout_secs` changed;
     - a new `c`.
   - `a` keeps its pid. `b` gets a new pid, and its old pid is gone
     within 10 s. `c` connects.
   - A last reconcile without `c` closes `c`: its pid is gone, and its
     status is no longer in the snapshot.
4. **`supervisor_shutdown_leaves_no_process`:** with two `Connected`
   servers, `shutdown().await` returns within 20 s, and neither pid is
   alive.
5. **`supervisor_backs_off_a_server_that_cannot_start`:**
   - The entry's command is `false`.
   - After 4 s the status is `Restarting`, with `attempt` ≥ 2 and a
     non-empty `last_error`.
   - It never reaches `Connected`.
   - `shutdown` then returns within 5 s, even mid-backoff.

6. **`http_an_authorization_header_is_refused_by_name`** and
   **`http_an_empty_token_variable_is_a_connect_error`:** these two
   cover the gaps the 03b review found (`http.rs`'s `RESERVED`
   `authorization` entry, and the empty-value branch).
   - The first uses `headers = { Authorization = "v3" }`; the second
     sets `DE_MCP_HTTP_EMPTY_TEST=""`.
   - Each gives `Err` within 1 s on the port-9 url, naming the header
     or the variable, without `v3`.
   - Write the SAFETY comment the other `set_var` blocks carry. Add one
     to the two 03b `unsafe set_var` blocks that lack it.

Also:
- all 03a/03b `mcp_client` tests pass after the Fact 1 change;
- `cargo test --test layering` passes with the allowlist unchanged;
- `grep -rn 'crate::\(daemon\|cli\|ipc\|bus\)' src/mcp/` prints
  nothing;
- the lib count is unchanged, apart from any unit tests you add.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/mcp/mod.rs`, `src/mcp/supervisor.rs` (new)
- `src/config/mcp.rs` (the two derives only)
- `src/daemon/state.rs`, `src/daemon/startup.rs`, `src/daemon/server/mod.rs`,
  `src/daemon/server/handlers.rs` (the test struct literal only)
- `tests/mcp_client.rs`
- `CLAUDE.md`:
  - in the `src/mcp/` row, add `McpSupervisor` (`reconcile`,
    `connection`, `snapshot`, `shutdown`; backoff 1–30 s, reset after
    60 s);
  - in the `src/daemon/startup.rs` row, say `run_daemon` reconciles MCP
    servers at start and shuts them down before returning.
- this doc, the milestone README's 04a row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change.
- **Edit 1, by turn 3:** the Fact 1 change to `McpConnection`. Run
  `cargo test --test mcp_client` until all of its tests pass again.
- **Edit 2:** write `supervisor.rs` with `todo!()` bodies, plus tests 1
  and 4. Run them, and paste the red.
- **Then:**
  1. the supervisor, until tests 1–5 pass;
  2. the daemon wiring, followed by `cargo build` and
     `cargo test --lib daemon::server`;
  3. CLAUDE.md.
- **Make a file edit at least every 10 turns.** If you have read for 8
  turns without editing, make the next edit from the Facts. **Do not
  read the rmcp source:** every rmcp item you need is named above.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it. A run that hits a timeout is a **hang**. Each
  `mcp_client` test has a 60 s guard that names the test that hung.
  Look for a lock held across an `.await`, or a stop signal nobody
  checks during a sleep.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] The red run, then the green run of `cargo test --test mcp_client`,
      showing every test `... ok` (03a/03b plus the five new ones). Paste
      both.
- [ ] A mutation: make the reconcile treat a changed entry as unchanged.
      Test 3 goes red. Paste the red, then restore.
- [ ] `grep -rn 'crate::\(daemon\|cli\|ipc\|bus\)' src/mcp/` prints
      nothing. `cargo test --test layering` passes.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Capture each run to a file, then paste the file, into an Update Log
      entry headed `### Update — <date> (evidence)`.
      - The lib count is 3307 or more.
      - Integration stays 45, isolation 14 and layering 13.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when every
   `mcp_client` test passes and the daemon builds with the wiring.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The `McpConnection` change, the supervisor, and the
  `DaemonState.mcp` field with its startup, reload and shutdown wiring
  (M44 decision 6).

## Out of scope

- `daemoneye mcp list`, the status line and the doctor row (04b).
- Tool names, `load_tools` and calls from a turn (05, 06).
- Re-listing tools on `notifications/tools/list_changed`. A restart
  re-lists them.

## Update Log

<!-- entries appended below this line -->
