# Phase 03a — mcp-connect-stdio: one MCP connection to a stdio server, through rmcp

**Milestone:** M44 — MCP client
**Status:** done
**Drafted:** 2026-12-01
**Depends on:** phase 02 (done)
**Estimated diff:** about +700 lines, mostly new
**Tags:** language=rust, kind=feature, size=m

## Goal

A new `mcp` module, at layer L4 (domain), holds `McpConnection`: one live
connection to one configured MCP server. This phase covers the **stdio**
transport; phase 03b adds HTTP. After this phase:
- `McpConnection::connect(name, &McpServerEntry)` starts the server
  process, which DaemonEye controls: a cleared environment, its `cwd`,
  stderr captured. It completes the MCP handshake and lists every tool.
- `call` runs one tool. It has a timeout, takes a cancel signal, and
  converts the result into DaemonEye's own types.
- The connection answers the server's `roots/list` from the entry's
  `roots`.
- `close` ends the server, and no process is left behind.

Nothing in the daemon uses it yet. Phase 04 supervises connections, and
phase 06 calls tools from a turn.

## Facts (pre-verified 2026-12-01 against rmcp 3.12.0 — do not re-derive)

The rmcp source is at
`~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/rmcp-3.12.0/`.
Read a file there only when a signature below does not compile. Its
`tests/` directory has working examples. **rmcp 3.x renamed several
things that older docs and your memory may use:**
- it is `CallToolRequestParams`, not `CallToolRequestParam`;
- it is `ContentBlock`, not `Content`/`RawContent`;
- it is `ClientConfig`, not `ClientInfo`.

1. **Dependencies (PE-approved 2026-12-01; add nothing else).** In
   `Cargo.toml`:
   - `[dependencies]`:
     `rmcp = { version = "3.12", default-features = false, features = ["client", "transport-child-process", "transport-streamable-http-client-reqwest"] }`.
   - `[dev-dependencies]`: the same line, with `"server"`, `"macros"`,
     `"transport-io"` and `"transport-streamable-http-server"` added to
     the features.
   - TLS for `https://` comes from DaemonEye's own `reqwest` through
     feature unification. Add no TLS feature.
   - `axum` (needed in 03b) is already a regular dependency.
2. **The module.**
   - `src/mcp/mod.rs`, declared as `pub mod mcp;` in `src/lib.rs`
     (it is `pub` so the integration test can reach it).
   - In `tests/layering.rs`, add `"mcp"` to the `"domain"` row of
     `LAYERS`. `mcp` may use `config`, `ai` and the foundation, and
     must not name `daemon`, `cli`, `ipc` or `bus`.
   - Split it into child files as you see fit, for example `connect.rs`,
     `call.rs` and `handler.rs`. Each file stays under the hygiene caps.
3. **Connecting a stdio server**
   (`rmcp::transport::{TokioChildProcess, ConfigureCommandExt}`).
   - Build a `tokio::process::Command` from `entry.command` +
     `entry.args`, then:
     - **`env_clear()`**, then copy these daemon variables when set:
       `PATH`, `HOME`, `USER`, `LOGNAME`, `LANG`, `LC_ALL`, `TMPDIR`;
     - then each name in `entry.env_passthrough`;
     - then every `entry.env` pair, which wins over the others;
     - `current_dir(cwd)` when `entry.cwd` is set.
   - Spawn it with
     `TokioChildProcess::builder(cmd).stderr(std::process::Stdio::piped()).spawn()`,
     which returns `(TokioChildProcess, Option<ChildStderr>)`.
     - stderr defaults to *inherit*, which would write into the daemon's
       log file descriptor. Never leave it inherited.
     - Drain the `ChildStderr` in a spawned task that logs each line at
       `log::debug!`, prefixed `mcp[<name>] stderr:`. Each line is masked
       with `crate::ai::mask_sensitive` and cut to 1000 characters.
   - `TokioChildProcess::id()` gives the child pid. Keep it on the
     connection as `pid() -> Option<u32>`.
   - Connect with `handler.serve(transport).await`, which returns
     `Result<RunningService<RoleClient, H>, ClientInitializeError>`, from
     `rmcp::ServiceExt`. Bound the whole connect (spawn + handshake +
     listing) by `entry.timeout_secs`. A timeout is an error naming the
     server.
   - An `entry.transport` of `Http` returns an error naming phase 03b for
     now. 03b replaces it.
4. **The handler.** It is a struct implementing `rmcp::ClientHandler`,
   holding the entry's roots.
   - `fn get_info(&self) -> ClientConfig` returns
     `InitializeRequestParams::new(caps, Implementation::new("daemoneye", env!("CARGO_PKG_VERSION")))`.
     - `caps` is `ClientCapabilities::default()` with
       `roots = Some(RootsCapabilities::default())`.
     - The capability *builder* only exists with rmcp's `server`
       feature, so set the field directly.
     - Roots items are marked deprecated in 3.12 (SEP-2577). Put
       `#[allow(deprecated)]` on the smallest item that needs it.
   - `async fn list_roots(&self, _ctx: RequestContext<RoleClient>) -> Result<ListRootsResult, McpError>`
     returns one `Root::new(uri)` per entry root. Build the `file://` URI
     with `reqwest::Url::from_file_path`.
   - Leave every other method at its default.
5. **Tools.** At connect, `list_all_tools()` reads every page, capped at
   64 pages. Store them on the connection as DaemonEye-owned
   `McpToolInfo` values: `name: String`, `description: String` (empty
   when absent), `input_schema: serde_json::Value` (the object),
   `read_only_hint: Option<bool>`, `destructive_hint: Option<bool>`.
   `rmcp::model::Tool` carries these as `name`, `description`,
   `input_schema: Arc<JsonObject>` and `annotations: Option<ToolAnnotations>`.
   Expose them with `tools(&self) -> &[McpToolInfo]`.
6. **Calling.** Write this signature:

   ```
   pub async fn call(&self, tool: &str, arguments: serde_json::Map<String, Value>, timeout: Duration, cancel: impl Future<Output = ()>) -> McpCallOutcome
   ```

   - Build the request with
     `CallToolRequestParams::new(tool.to_string()).with_arguments(arguments)`.
     The struct is `#[non_exhaustive]`, so no struct literal.
   - Send it with `RunningService::call_tool`, inside a `tokio::select!`
     against `tokio::time::sleep(timeout)` and `cancel`.
   - **Dropping the losing `call_tool` future sends the server
     `notifications/cancelled`** (rmcp's `AbandonedRequestGuard`, in
     `src/service/client.rs`). No extra code is needed, but a test
     proves it.
   - `McpCallOutcome` is DaemonEye's own enum:
     - `Done(McpCallResult)`;
     - `TimedOut`;
     - `Cancelled`;
     - `Failed(String)`, for a transport or protocol error (rmcp's
       `ServiceError` names the error).
   - `McpCallResult` holds:
     - `is_error: bool`, from `CallToolResult.is_error` (absent means
       false);
     - `structured: Option<Value>`;
     - `blocks: Vec<McpBlock>`, where `McpBlock` is `Text(String)` or
       `Other { kind: String, note: String }`.
       - `ContentBlock` is `Text`, `Image`, `Audio`, `Resource` or
         `ResourceLink`, and `#[non_exhaustive]`.
       - Map `Text` to `Text`. Every other variant becomes `Other`,
         naming its kind and a short note (mime type and size, or the
         resource URI). **Never drop it silently.**
       - A wildcard arm covers future variants.
7. **Closing.** `pub async fn close(self)` calls
   `RunningService::close_with_timeout(Duration::from_secs(10))`. That
   runs rmcp's graceful shutdown: it closes stdio, waits 3 s, sends
   SIGTERM, waits 3 s, then kills. Dropping a connection without
   `close` also ends the child, through rmcp's own cleanup.
8. **The test server is a `harness = false` integration test,
   `tests/mcp_stdio.rs`.** Register it in `Cargo.toml` as a `[[test]]`
   with `name = "mcp_stdio"`, `path = "tests/mcp_stdio.rs"` and
   `harness = false`.
   - **Why:** a stdio server must write only JSON-RPC to stdout. A
     libtest binary prints `running N tests` there, and a `[[bin]]`
     would ship in the release build.
   - The binary's `main()`:
     - **if** the env var `DE_MCP_FIXTURE` is `stdio`, it serves the
       fixture on `rmcp::transport::stdio()` and exits when stdin
       closes. It prints **nothing** else to stdout.
     - **otherwise** it runs each test function in turn, on a
       multi-thread tokio runtime. Each test spawns the server as
       `std::env::current_exe()` with `DE_MCP_FIXTURE=stdio`, in the
       entry's `env`, through `McpConnection::connect`. It prints
       `test <name> ... ok` per test and, at the end,
       `test result: ok. <N> passed; 0 failed`, or panics naming the
       failed test.
   - **The fixture server** uses rmcp's server macros:
     - a struct with a `tool_router: ToolRouter<Self>` field;
     - `#[tool_router(server_handler)] impl … { #[tool(description = "…")] fn echo(&self, Parameters(req): Parameters<EchoReq>) -> String … }`.
     - An argument struct derives `serde::Deserialize` and
       `rmcp::schemars::JsonSchema`. Add
       `#[schemars(crate = "rmcp::schemars")]` if the derive cannot find
       the crate.
     - rmcp's `tests/common/calculator.rs` is a working model.
   - **Tools:**
     - `echo {text}` returns the text;
     - `fail` returns a result with `is_error` true;
     - `image` returns one image block;
     - `env {name}` returns the variable's value in the server, or
       `<unset>`;
     - `roots` asks the client `list_roots` through the request
       context's peer, and returns the URIs joined by newlines;
     - `slow {ms}` sleeps, but watches the request's cancellation token.
       When cancelled, it creates the file named by the env var
       `DE_MCP_CANCEL_MARK` before returning.
   - For the **pagination** test, give the server a second, hand-written
     `ServerHandler::list_tools` that returns the tools in two pages
     (`next_cursor`). If the macros make that awkward, a second small
     server struct is fine.

## Required behaviour

The tests, all in `tests/mcp_stdio.rs`, each through the public
`daemoneye::mcp` API:

1. **`connects_and_lists_every_tool_across_pages`:** `tools()` holds all
   six tools from the two-page listing, with descriptions and
   `input_schema` objects. `pid()` is `Some`.
2. **`echo_round_trips_text`:** `call("echo", {"text":"hi"})` gives
   `Done` with `blocks == [Text("hi")]` and `is_error == false`.
3. **`a_tool_error_is_is_error_not_a_failure`:** `fail` gives `Done`
   with `is_error == true`.
4. **`a_non_text_block_is_named_not_dropped`:** `image` gives one
   `Other` block whose `kind` names an image.
5. **`a_call_past_its_timeout_is_cancelled_on_the_server`:**
   `slow {ms: 5000}` with a 300 ms timeout gives `TimedOut` within 2 s,
   and the `DE_MCP_CANCEL_MARK` file appears within 3 s.
6. **`a_cancel_signal_cancels_the_call`:** `slow {ms: 5000}` with a
   30 s timeout and a cancel future that resolves after 200 ms gives
   `Cancelled`, and the mark file appears.
7. **`the_server_sees_only_the_allowed_environment`:** the test sets two
   variables in its own environment before connecting,
   `DE_MCP_SECRET_TEST=leak` and `DE_MCP_PASS_TEST=ok`. The entry sets
   `env_passthrough = ["DE_MCP_PASS_TEST"]` and `env = {DE_MCP_SET="set"}`.
   - `env DE_MCP_SECRET_TEST` returns `<unset>`.
   - `env DE_MCP_PASS_TEST` returns `ok`.
   - `env DE_MCP_SET` returns `set`.
   - `env PATH` is non-empty.
8. **`roots_list_answers_from_config`:** with `roots = [<tempdir>]`,
   `roots` returns that directory's `file://` URI.
9. **`close_leaves_no_process`:** after `close()`, the saved pid is gone
   within 10 s. Check `kill(pid, 0)` failing with `ESRCH`, or
   `/proc/<pid>` missing; `libc` is already a dependency.
10. **`a_server_that_exits_at_once_is_a_connect_error`:** an entry whose
    command is `false` (`/bin/false`) makes `connect` return `Err`
    within the timeout. Also check its message names the server.
11. **`an_http_entry_is_refused_until_03b`:** an `Http` entry makes
    `connect` return `Err`.

**Also:**
- the existing lib, integration, isolation and layering counts are
  unchanged, apart from the layering row;
- `cargo test --test layering` passes;
- `tests/layering_allowlist.txt` is unchanged;
- add no new comments beyond doc comments on the new public items.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `Cargo.toml`, `Cargo.lock` (by cargo only)
- `src/lib.rs` (the one `pub mod mcp;` line)
- `src/mcp/` (new)
- `tests/mcp_stdio.rs` (new), `tests/layering.rs` (the `LAYERS` row only)
- `CLAUDE.md`: a Key files row for `src/mcp/` naming `McpConnection`,
  `connect`, `call` / `McpCallOutcome` and `close`, and saying stdio
  children start with a cleared environment
- this doc, the milestone README's 03a row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change. **Do not survey;**
the Facts give every site.
- **Edit 1, by turn 3:**
  - add the two `Cargo.toml` lines and the `[[test]]` entry;
  - write `tests/mcp_stdio.rs` with the fixture server and tests 1–2;
  - write a `src/mcp/mod.rs` that declares `McpConnection` with `todo!()`
    bodies.
  - Run `cargo test --test mcp_stdio`, and paste the red.
- **Then:**
  1. connect + tools, until tests 1–2 pass;
  2. call + its outcome types (tests 3–6);
  3. the environment, roots and close (tests 7–9);
  4. the error paths (10–11);
  5. the layering row and CLAUDE.md.
- **Make a file edit at least every 10 turns.** If you have read for 8
  turns without editing, make the next edit from the Facts.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it. A run that hits the timeout is a **hang**, not
  slowness. Look for a future that never resolves: a select! with no
  timeout arm, or a stdin the test still holds open.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **The post-write `cargo clippy --fix` hook deletes imports that only
  tests use.** Keep test-only imports inside test code.
- **Fixture stdout is the protocol.** Never `println!` in the fixture's
  server mode. Use `eprintln!`, which the client logs at debug.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] The red run of `cargo test --test mcp_stdio`, then the green run
      with 11 `... ok` lines and its `test result:` line. Paste both.
- [ ] `cargo test --test layering 2>&1 | grep 'test result'` passes.
      `git diff --stat tests/layering_allowlist.txt` prints nothing.
- [ ] `grep -rn 'crate::\(daemon\|cli\|ipc\|bus\)' src/mcp/` prints
      nothing.
- [ ] `cargo tree -e normal -i rmcp | head -3` shows `rmcp v3.12.x` as a
      normal dependency of `daemoneye`. Paste it.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line into an Update Log entry headed
      `### Update — <date> (evidence)`.
      - The lib count is unchanged from phase 02.
      - Integration stays 45, isolation 14, and layering 13.
      - The new mcp_stdio line shows 11 passed.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when all 11
   `mcp_stdio` tests pass.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The `rmcp` dependency and dev-dependency with exactly the features in
  Fact 1 (PE, 2026-12-01).
- The new `mcp` module and its layer row; the `harness = false`
  integration test.

## Out of scope

- The HTTP transport, headers and bearer tokens (03b).
- Supervision, restart, reload and `daemoneye mcp list` (04).
- Tool names, `load_tools`, and the providers (05).
- Approval, masking of results, the output cap and events (06).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-02 05:30 (started)

Work has begun on phase 03a. Status flipped to `in-progress`.

**Task breakdown:**

1. Add the `rmcp` dependency and dev-dependency, the `[[test]]` entry for
   `mcp_stdio`, and the `pub mod mcp;` line in `src/lib.rs`.
2. Write `tests/mcp_stdio.rs`: fixture server (echo, fail, image, env,
   roots, slow, two-page listing) + tests 1–2, plus a red `src/mcp/mod.rs`
   with `todo!()` bodies. Paste the red run.
3. Implement connect + tools listing (tests 1–2 green).
4. Implement call / `McpCallOutcome` / `McpCallResult` / `McpBlock`
   (tests 3–6 green).
5. Environment clearing, roots, close (tests 7–9 green).
6. Error paths: command that exits at once, `Http` refused (tests 10–11).
7. Add `"mcp"` to the layering `domain` row; CLAUDE.md Key files row;
   `docs/dev/NEXT.md` if needed.
8. Run the four gates, paste evidence into an `(evidence)` entry, commit.


### Update — 2026-12-01 (executor hard_fail → architect takeover)

The executor wrote the two `Cargo.toml` dependency lines and the `[[test]]` entry. It then spent 60 consecutive read-only turns surveying the rmcp source, so the run ended in a `NoProgressStall` at turn 84. The architect took the phase over. The executor's `Cargo.toml` lines were kept.

**The architect wrote:**
- `src/mcp/mod.rs`: `McpConnection`, `McpToolInfo`, `McpCallOutcome`, `McpCallResult` and `McpBlock`.
- `src/mcp/stdio.rs`: the command, with the cleared environment and base set, and a bounded stderr drain that masks each line and cuts it to 1000 characters.
- `src/mcp/handler.rs`: the client handler (roots).
- `src/mcp/convert.rs`: the conversions.
- `tests/mcp_stdio.rs`: the `harness = false` fixture.
- The `mcp` row in the layering `"domain"` list.
- The CLAUDE.md row.

**Deviations from the spec:**
- `handler.rs` carries `#![allow(deprecated, reason = …)]`. rmcp 3.12 marks every roots type deprecated (SEP-2577), and rexyMCP still checks roots.
- The test fixture uses `ServerConfig`, not the deprecated `ServerInfo`.

**Red.** All 11 tests passed on their first run, so the evidence of failure is two mutations, each restored afterwards.
- `env_clear()` removed:
```
thread 'main' (584252) panicked at tests/mcp_stdio.rs:318:5:
assertion `left == right` failed
  left: "leak"
```
- `list_roots` answering an empty list:
```
thread 'main' (585201) panicked at tests/mcp_stdio.rs:331:5:
assertion `left == right` failed
  left: ""
```

### Update — 2026-12-01 (evidence)

`cargo tree -e normal -i rmcp | head -3`:
```
rmcp v3.12.0
└── daemoneye v2.15.0 (/home/matt/src/daemoneye)
```
- `cargo test --test layering`: `test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.65s`.
- `git diff --stat tests/layering_allowlist.txt` printed nothing.
- `grep -rn 'crate::\(daemon\|cli\|ipc\|bus\)' src/mcp/` printed nothing.

**Gates** (output captured to files):
```
fmt exit=0
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 8.56s
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 42.21s
clippy exit=0
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3307 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 145.46s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.49s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.21s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.44s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.67s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.89s
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.79s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
Lib is unchanged at 3307. Integration is 45, isolation 14 and layering 13, and `mcp_stdio` shows 11 passed.

### Update — 2026-12-01 (done — architect takeover)

The status is now `done`.
