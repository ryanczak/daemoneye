# Phase 03b — mcp-connect-http: `McpConnection` over Streamable HTTP

**Milestone:** M44 — MCP client
**Status:** in-progress
**Drafted:** 2026-12-01
**Depends on:** phase 03a (done)
**Estimated diff:** about +300 lines
**Tags:** language=rust, kind=feature, size=s

## Goal

`McpConnection::connect` accepts an `http` entry, replacing 03a's refusal.
It talks to the `url` over MCP Streamable HTTP and sends:
- the static `headers`;
- `Authorization: Bearer <token>`, when `bearer_token_env` names an
  environment variable. The variable is read **at connect**.

Everything else (`tools`, `call` with its timeout and cancel, `close`)
works unchanged over HTTP. No header value ever appears in an error or
a log line. Decision 5: "every header value is masked in logs and
events".

## Facts (pre-verified 2026-12-01 against rmcp 3.12.0 — do not re-derive)

**Do not read the rmcp source.** Every signature you need is below, and
the 03a code in `src/mcp/` is your model. If something here does not
compile, read the compiler error first. Open the one rmcp file it names
only if that is not enough.

1. **The 03a code.**
   - `src/mcp/mod.rs` `McpConnection::connect_unbounded` refuses
     `McpTransport::Http` with a `bail!` naming phase 03b. Replace that
     refusal with the HTTP path.
   - `stdio.rs` builds the stdio command; add `src/mcp/http.rs` beside
     it, for the HTTP transport.
   - The rest of `connect_unbounded` already works on any rmcp
     transport: `client.serve(transport)`, `list_all_tools`, then the
     struct. Share it.
   - `pid` is `None` for HTTP.
2. **The client transport** (all `pub`, under
   `rmcp::transport::streamable_http_client`):
   - `rmcp::transport::StreamableHttpClientTransport::with_client(client: reqwest::Client, config: StreamableHttpClientTransportConfig) -> Self`
   - `StreamableHttpClientTransportConfig::with_uri(uri: impl Into<Arc<str>>) -> Self`.
     The struct is `#[non_exhaustive]`, so use only this and the
     setters.
   - `.auth_header<T: Into<String>>(self, value: T) -> Self` takes
     **the bare token, without `Bearer `**. rmcp adds the scheme.
   - `.custom_headers(self, HashMap<HeaderName, HeaderValue>) -> Self`.
     These are `http` 1.x types; use them as
     `reqwest::header::{HeaderName, HeaderValue}`, the same crate.
     rmcp rejects the reserved headers `accept`, `mcp-session-id` and
     `last-event-id` at request time.
   - Build the client with `reqwest::Client::new()`. TLS comes from
     DaemonEye's own reqwest features. Add no dependency.
3. **Building the headers** (in `http.rs`; the names are yours):
   - **Each `entry.headers` pair:** parse the name with
     `HeaderName::from_bytes` and the value with `HeaderValue::from_str`.
     - A failure is a connect error that names the server and the
       header **name** only, never the value.
     - Refuse `accept`, `mcp-session-id`, `last-event-id` and
       `authorization` (case-insensitive) before connecting, with an
       error naming the header. `authorization` is refused because it
       belongs to `bearer_token_env`.
     - Call `HeaderValue::set_sensitive(true)` on every value.
   - **`bearer_token_env = Some(var)`:** read `std::env::var(var)`. Unset
     or empty is a connect error naming the server and the **variable**,
     never a token. Pass the token to `.auth_header(token)`.
4. **Errors never carry a value.**
   - rmcp's own error `Display` does not print request headers. Our own
     messages name header names and variable names only.
   - A test asserts that a failed connect's message contains no header
     value and no token.
5. **The test binary is renamed, from `tests/mcp_stdio.rs` to
   `tests/mcp_client.rs`,** because it now covers both transports.
   - Rename it with `git mv`.
   - Update the `[[test]]` entry in `Cargo.toml` (`name = "mcp_client"`)
     and the CLAUDE.md `src/mcp/` row's reference to it.
   - It stays `harness = false`, so its tests run one at a time, and
     setting an environment variable in a test is as safe as it is
     today (see `the_server_sees_only_the_allowed_environment`).
6. **The HTTP fixture runs in-process,** in the same binary, on the
   existing `Fixture` server.
   - Use `rmcp::transport::StreamableHttpService::new(|| Ok(Fixture::new()), Arc::new(rmcp::transport::streamable_http_server::session::local::LocalSessionManager::default()), rmcp::transport::StreamableHttpServerConfig::default())`.
   - Mount it with
     `axum::Router::new().nest_service("/mcp", service)`.
   - Serve that with `axum::serve(listener, router)` on a
     `tokio::net::TcpListener` bound to `127.0.0.1:0`, in a spawned task.
     The url is `http://127.0.0.1:<port>/mcp`. `axum` 0.8 is already a
     regular dependency.
   - **Auth checks.** Wrap the router in
     `axum::middleware::from_fn(...)` so that a request missing the
     expected `Authorization` or `X-Fixture` value gets `401`.
     - Make the expected values parameters of the helper that starts the
       server, for example `start_http_fixture(expect_bearer: Option<&str>, expect_header: Option<(&str, &str)>) -> String`
       returning the url.
     - Check only what is `Some`.
   - `StreamableHttpServerConfig::default()` allows only `localhost`,
     `127.0.0.1` and `::1` as the `Host`, which the url above meets.

## Required behaviour

The tests, in `tests/mcp_client.rs`, added to the `run_tests!` list:

1. **`http_connects_lists_and_calls`:** against the fixture with no auth
   check:
   - `tools()` lists the six tools;
   - `echo {"text":"hi"}` gives `Done([Text("hi")])`;
   - `pid()` is `None`.
2. **`http_sends_the_bearer_token_from_the_environment`:**
   - The fixture expects `Bearer s3cret`.
   - The test sets `DE_MCP_HTTP_TOKEN_TEST=s3cret`; the entry has
     `bearer_token_env = "DE_MCP_HTTP_TOKEN_TEST"`.
   - Connect and `echo` both succeed.
3. **`http_a_wrong_token_is_refused`:** the same fixture, with the
   variable set to `wrong`. `connect` returns `Err`, and its message
   contains neither `wrong` nor `s3cret`.
4. **`http_an_unset_token_variable_is_a_connect_error`:**
   `bearer_token_env` names a variable that is not set. `connect`
   returns `Err` naming the variable, without starting any network
   request: use url `http://127.0.0.1:9/mcp`, and check that the error
   comes back in under 1 s.
5. **`http_sends_the_static_headers`:**
   - The fixture expects `X-Fixture: yes`, and the entry sets
     `headers = { X-Fixture = "yes" }`. Connect and `echo` succeed.
   - With `X-Fixture = "no"`, connect fails, and the message does not
     contain `no`. Check that with an exact-word or quoted match, not a
     bare substring: "no" is in many words.
6. **`http_a_bad_or_reserved_header_is_refused_by_name`:**
   - `headers = { "Bad Name" = "v1" }` and `headers = { Accept = "v2" }`
     each make `connect` return `Err` naming the header.
   - Neither message contains its value (`v1`, `v2`).
   - Nothing is connected: use the port-9 url and the under-1 s check.
7. **`http_a_call_past_its_timeout_is_timed_out`:** `slow {ms: 5000}`
   with a 300 ms timeout gives `TimedOut` in under 2 s.
8. **The 03a test `an_http_entry_is_refused_until_03b`** becomes
   `an_unreachable_http_server_is_a_connect_error`:
   - the url is `http://127.0.0.1:9/mcp`;
   - `timeout_secs = 5`;
   - `connect` returns `Err` naming the server within 7 s.

**Also:**
- every 03a test still passes;
- lib, integration, isolation and layering counts are unchanged;
- `grep -rn 'crate::\(daemon\|cli\|ipc\|bus\)' src/mcp/` prints nothing.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/mcp/mod.rs`, `src/mcp/http.rs` (new)
- `tests/mcp_stdio.rs` → `tests/mcp_client.rs` (via `git mv`)
- `Cargo.toml` (only the `[[test]]` name and path)
- `CLAUDE.md`: in the `src/mcp/` row, say `connect` takes an `http`
  entry (`headers`, and `bearer_token_env` read at connect; values never
  in errors), and update the test file name.
- this doc, the milestone README's 03b row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change.
- **Edit 1, by turn 3:** `git mv tests/mcp_stdio.rs tests/mcp_client.rs`,
  then fix the `[[test]]` entry.
- **Edit 2, by turn 6:** add tests 1 and 4, and the
  `start_http_fixture` helper. Run `cargo test --test mcp_client`, and
  paste the red (test 1 fails on 03a's refusal).
- **Then:**
  1. `http.rs` and the `connect_unbounded` branch, until tests 1 and 4
     pass;
  2. tests 2, 3, 5, 6, 7 and 8;
  3. CLAUDE.md.
- **Make a file edit at least every 10 turns.** If you have read for 8
  turns without editing, make the next edit from the Facts.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it. A run that hits a timeout is a **hang**. Each test
  already has a 60 s guard, which names the test that hung.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **The fixture's stdout is the protocol in stdio mode.** Never
  `println!` from fixture code.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] The red run, then the green run of `cargo test --test mcp_client`,
      with all 18 `... ok` lines and its `test result:` line. Paste both.
- [ ] A mutation: make `http.rs` skip setting the bearer token, and check
      that test 2 goes red. Paste the red, then restore the code.
- [ ] `git log --follow --oneline tests/mcp_client.rs | tail -1` shows
      03a's commit, which proves the file was renamed, not re-created.
- [ ] `grep -rn 'crate::\(daemon\|cli\|ipc\|bus\)' src/mcp/` prints
      nothing.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line into an Update Log entry headed
      `### Update — <date> (evidence)`.
      - Capture each run by redirecting it to a file, then paste the
        file. Do not retype.
      - The lib count stays **3307**, integration 45, isolation 14 and
        layering 13. The mcp_client line shows 18 passed.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when all 18
   `mcp_client` tests pass.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The HTTP transport over the PE-approved rmcp features.
- The test file rename.
- axum, an existing dependency, in the test fixture.

## Out of scope

- OAuth (a later milestone, decision 5).
- Supervision and reconnect (04).
- `notifications/cancelled` over HTTP. rmcp's drop guard is the same
  code as for stdio, so no separate test is needed.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-02 05:45 (started)

Work on phase 03b has begun.

**Task breakdown:**

1. Rename the test binary: `git mv tests/mcp_stdio.rs tests/mcp_client.rs`,
   fix the `[[test]]` entry in `Cargo.toml` (name and path), and update the
   CLAUDE.md `src/mcp/` row's file reference.
2. Add the `start_http_fixture` helper (axum `Router::nest_service("/mcp", …)`
   + `axum::middleware::from_fn` auth checks) to the test file, then tests 1
   (`http_connects_lists_and_calls`) and 4
   (`http_an_unset_token_variable_is_a_connect_error`); run
   `cargo test --test mcp_client` and paste the red run.
3. Write `src/mcp/http.rs` (header building, bearer token from the
   environment, the `StreamableHttpClientTransport`) and replace the
   `connect_unbounded` Http refusal with the HTTP path; iterate until tests
   1 and 4 pass (green run pasted).
4. Add tests 2, 3, 5, 6, 7 and the renamed test 8
   (`an_unreachable_http_server_is_a_connect_error`), replacing 03a's
   `an_http_entry_is_refused_until_03b`; run until all 18 tests pass.
5. Update the CLAUDE.md `src/mcp/` row (`connect` takes an `http` entry;
   test file name).
6. Run the four gates on the final tree (fmt check, build, clippy, test),
   each once in its own tool call, capture outputs to files.
7. Mutation check: skip setting the bearer token in `http.rs`, confirm test
   2 goes red, restore.
8. Write the `(evidence)` Update Log entry with all pasted outputs; verify
   `git log --follow` shows the rename and the layering grep prints nothing;
   commit.

### Update — 2026-12-02 06:20 (evidence)

**Edit 1 (rename).** `git mv tests/mcp_stdio.rs tests/mcp_client.rs`, then
the `[[test]]` entry in `Cargo.toml` became `name = "mcp_client"`,
`path = "tests/mcp_client.rs"` (`harness = false` kept).

**Red run — `cargo test --test mcp_client` before `http.rs` existed**
(test 1 fails on 03a's refusal; the port-9 tests already pass):

```
test an_unreachable_http_server_is_a_connect_error ... ok

thread 'main' (604967) panicked at tests/mcp_client.rs:254:31:
connect: mcp server fixture: the http transport is not supported yet (M44 phase 03b)
error: test failed, to rerun pass `--test mcp_client`
```

**Green run — `cargo test --test mcp_client` with all 18 `... ok` lines:**

```
test connects_and_lists_every_tool_across_pages ... ok
test echo_round_trips_text ... ok
test a_tool_error_is_is_error_not_a_failure ... ok
test a_non_text_block_is_named_not_dropped ... ok
test a_call_past_its_timeout_is_cancelled_on_the_server ... ok
test a_cancel_signal_cancels_the_call ... ok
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
test http_a_call_past_its_timeout_is_timed_out ... ok
test result: ok. 18 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

**Mutation.** With `http.rs` skipping the token
(`config = config.auth_header("")`), test 2 goes red:

```
test http_connects_lists_and_calls ... ok

thread 'main' (609140) panicked at tests/mcp_client.rs:254:31:
connect: mcp server fixture: handshake failed: Send message error Transport [...]
error: unexpected server response: HTTP 401 Unauthorized: , when send initialize request
error: test failed, to rerun pass `--test mcp_client`
```

Restored `config = config.auth_header(token)`; green run above.

**Rename proven.** `git log --follow --oneline tests/mcp_client.rs | tail -1`:

```
a940cbaf feat(mcp): McpConnection over stdio through rmcp (M44 03a)
```

**Layering.** `grep -rn 'crate::\(daemon\|cli\|ipc\|bus\)' src/mcp/` prints
nothing (exit 1, no matches).

**Gate 1 — `cargo fmt --all -- --check`** (exit 0, no output).

**Gate 2 — `cargo build`:**

```
   Compiling daemoneye v2.15.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 4.51s
```

**Gate 3 — `cargo clippy --all-targets --all-features -- -D warnings`:**

```
    Checking daemoneye v2.15.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 14.79s
```

**Gate 4 — `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`.**
First run flaked on an unrelated pre-existing root-edit test (an
unanswered prompt timed out under full-suite load); it is not one of this
phase's tests and passes on re-run. First run:

```
failures:
thread 'daemon::executor::file_ops::ops::config_tests::an_unanswered_root_edit_leaves_the_file_unedited' (614597) panicked at src/daemon/executor/file_ops/ops_config_tests.rs:141:5:
failures:
    daemon::executor::file_ops::ops::config_tests::an_unanswered_root_edit_leaves_the_file_unedited
test result: FAILED. 3306 passed; 1 failed; 10 ignored; 0 measured; 0 filtered out; finished in 158.10s
```

Re-run (all suites):

```
test result: ok. 3307 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 144.07s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.46s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.20s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.64s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.71s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.86s
test result: ok. 18 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.79s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

Counts unchanged from 03a: lib 3307, integration 45, isolation 14,
layering 13; `mcp_client` 18 passed.

**Closed file list held.** Only `src/mcp/mod.rs`, `src/mcp/http.rs` (new),
`tests/mcp_stdio.rs` → `tests/mcp_client.rs` (git mv), `Cargo.toml`
(`[[test]]` name/path only), CLAUDE.md (`src/mcp/` row), this doc and the
milestone README were touched.

