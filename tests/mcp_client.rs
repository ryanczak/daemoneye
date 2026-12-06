//! The MCP client against a real server (M44 phases 03a stdio and 03b http).
//!
//! `harness = false`: a stdio server may write only JSON-RPC to stdout, and
//! libtest prints `running N tests` there. So this binary is both sides.
//! With `DE_MCP_FIXTURE=stdio` it serves the fixture on stdin/stdout and
//! prints nothing else; otherwise it runs the tests: each stdio test starts
//! `current_exe()` as its server through `McpConnection::connect`, and each
//! http test serves the same fixture in-process over Streamable HTTP on a
//! loopback port.

use daemoneye::config::McpServerEntry;
use daemoneye::mcp::{McpBlock, McpCallOutcome, McpConnection};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolResult, ContentBlock, ListToolsResult, PaginatedRequestParams, ServerCapabilities,
    ServerConfig,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData, ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// ── The fixture server ──────────────────────────────────────────────────────

#[derive(serde::Deserialize, rmcp::schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
struct EchoReq {
    text: String,
}

#[derive(serde::Deserialize, rmcp::schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
struct EnvReq {
    name: String,
}

#[derive(serde::Deserialize, rmcp::schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
struct SlowReq {
    ms: u64,
}

#[derive(Clone)]
struct Fixture {
    tool_router: ToolRouter<Fixture>,
}

#[tool_router]
impl Fixture {
    fn new() -> Self {
        Self {
            tool_router: Self::tool_router(),
        }
    }

    #[tool(description = "Return the text unchanged.")]
    fn echo(&self, Parameters(req): Parameters<EchoReq>) -> String {
        req.text
    }

    #[tool(description = "Always report a tool error.")]
    fn fail(&self) -> CallToolResult {
        CallToolResult::error(vec![ContentBlock::text("the fixture failed on purpose")])
    }

    #[tool(description = "Return one small PNG image block.")]
    fn image(&self) -> CallToolResult {
        CallToolResult::success(vec![ContentBlock::image("aGVsbG8=", "image/png")])
    }

    #[tool(description = "Read one environment variable in the server.")]
    fn env(&self, Parameters(req): Parameters<EnvReq>) -> String {
        std::env::var(&req.name).unwrap_or_else(|_| "<unset>".to_string())
    }

    #[tool(description = "Ask the client for its roots.")]
    async fn roots(&self, ctx: RequestContext<RoleServer>) -> String {
        #[allow(
            deprecated,
            reason = "roots are deprecated in rmcp 3.12 (SEP-2577); the client still answers them"
        )]
        match ctx.peer.list_roots().await {
            Ok(result) => result
                .roots
                .iter()
                .map(|r| r.uri.clone())
                .collect::<Vec<_>>()
                .join("\n"),
            Err(e) => format!("list_roots failed: {e}"),
        }
    }

    #[tool(description = "Sleep; on cancellation, create the DE_MCP_CANCEL_MARK file.")]
    async fn slow(
        &self,
        Parameters(req): Parameters<SlowReq>,
        ctx: RequestContext<RoleServer>,
    ) -> String {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(req.ms)) => "slept".to_string(),
            _ = ctx.ct.cancelled() => {
                if let Ok(mark) = std::env::var("DE_MCP_CANCEL_MARK") {
                    let _ = std::fs::write(mark, "cancelled");
                }
                "cancelled".to_string()
            }
        }
    }
}

/// The tools come back in two pages, so the client must follow the cursor.
#[tool_handler]
impl ServerHandler for Fixture {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let all = self.tool_router.list_all();
        let half = all.len() / 2;
        let second_page = request.and_then(|r| r.cursor).is_some();
        let mut page = if second_page {
            ListToolsResult::with_all_items(all[half..].to_vec())
        } else {
            ListToolsResult::with_all_items(all[..half].to_vec())
        };
        if !second_page {
            page.next_cursor = Some("page-2".to_string());
        }
        Ok(page)
    }
}

async fn serve_fixture() {
    let server = Fixture::new()
        .serve(rmcp::transport::stdio())
        .await
        .expect("fixture server starts");
    let _ = server.waiting().await;
}

/// The Streamable HTTP fixture: the same `Fixture` mounted at `/mcp` on a
/// loopback port, behind a middleware that 401s any request missing the
/// expected `Authorization` bearer or `X-Fixture` value. Returns the url.
async fn start_http_fixture(
    expect_bearer: Option<&str>,
    expect_header: Option<(&str, &str)>,
) -> String {
    use axum::http::Request;
    use axum::middleware::Next;
    use axum::response::Response;

    let service = rmcp::transport::StreamableHttpService::new(
        || Ok(Fixture::new()),
        std::sync::Arc::new(
            rmcp::transport::streamable_http_server::session::local::LocalSessionManager::default(),
        ),
        rmcp::transport::StreamableHttpServerConfig::default(),
    );
    let (expect_bearer, expect_header) = (
        expect_bearer.map(str::to_string),
        expect_header.map(|(k, v)| (k.to_string(), v.to_string())),
    );
    let router =
        axum::Router::new()
            .nest_service("/mcp", service)
            .layer(axum::middleware::from_fn(
                move |req: Request<axum::body::Body>, next: Next| {
                    let expect_bearer = expect_bearer.clone();
                    let expect_header = expect_header.clone();
                    async move {
                        if let Some(bearer) = &expect_bearer {
                            let ok = req
                                .headers()
                                .get(axum::http::header::AUTHORIZATION)
                                .and_then(|v| v.to_str().ok())
                                .is_some_and(|v| v == format!("Bearer {bearer}"));
                            if !ok {
                                return Response::builder()
                                    .status(axum::http::StatusCode::UNAUTHORIZED)
                                    .body(axum::body::Body::empty())
                                    .expect("a 401 response");
                            }
                        }
                        if let Some((name, value)) = &expect_header {
                            let ok = req
                                .headers()
                                .get(name)
                                .and_then(|v| v.to_str().ok())
                                .is_some_and(|v| v == value);
                            if !ok {
                                return Response::builder()
                                    .status(axum::http::StatusCode::UNAUTHORIZED)
                                    .body(axum::body::Body::empty())
                                    .expect("a 401 response");
                            }
                        }
                        next.run(req).await
                    }
                },
            ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("loopback listener");
    let port = listener.local_addr().expect("local addr").port();
    tokio::spawn(async move {
        axum::serve(listener, router)
            .await
            .expect("the http fixture serves");
    });
    format!("http://127.0.0.1:{port}/mcp")
}

/// An http entry against `url`: `http_extra` goes inside the `http = { … }`
/// table (headers), `extra` on the entry (`timeout` when needed; the
/// default is 120 s).
fn http_entry(url: &str, token_env: Option<&str>, http_extra: &str, extra: &str) -> McpServerEntry {
    let toml = format!("http = {{ url = {url:?}, {http_extra} }}\n{extra}");
    let mut e: McpServerEntry =
        toml::from_str(&toml).unwrap_or_else(|e| panic!("entry parses: {e}\n{toml}"));
    if let daemoneye::config::McpServerTransport::Http(http) = &mut e.transport {
        http.bearer_token = token_env.map(daemoneye::config::Secret::env);
    }
    e
}

// ── Test plumbing ───────────────────────────────────────────────────────────

/// A stdio entry whose server is this binary in fixture mode.
fn entry(extra: &str) -> McpServerEntry {
    let exe = std::env::current_exe().expect("current_exe");
    let toml = format!(
        "stdio = {{ command = {exe:?}, env = {{ DE_MCP_FIXTURE = \"stdio\" }} }}\n\
         timeout = \"20s\"\n{extra}\n",
        exe = exe.display().to_string()
    );
    toml::from_str(&toml).unwrap_or_else(|e| panic!("entry parses: {e}\n{toml}"))
}

fn entry_with_mark(mark: &Path) -> McpServerEntry {
    let mut e = entry("");
    if let daemoneye::config::McpServerTransport::Stdio(stdio) = &mut e.transport {
        stdio
            .env
            .insert("DE_MCP_CANCEL_MARK".into(), mark.display().to_string());
    }
    e
}

fn args(v: Value) -> Map<String, Value> {
    v.as_object().cloned().expect("an object")
}

async fn connect(e: &McpServerEntry) -> McpConnection {
    McpConnection::connect("fixture", e)
        .await
        .unwrap_or_else(|err| panic!("connect: {err:#}"))
}

async fn text_of(conn: &McpConnection, tool: &str, a: Value) -> String {
    match conn
        .call(
            tool,
            args(a),
            Duration::from_secs(10),
            std::future::pending(),
        )
        .await
    {
        McpCallOutcome::Done(r) => match r.blocks.as_slice() {
            [McpBlock::Text(t)] => t.clone(),
            other => panic!("{tool}: expected one text block, got {other:?}"),
        },
        other => panic!("{tool}: expected Done, got {other:?}"),
    }
}

async fn wait_for_file(path: &Path, within: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < within {
        if path.exists() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

fn process_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

// ── The tests ───────────────────────────────────────────────────────────────

async fn connects_and_lists_every_tool_across_pages() {
    let conn = connect(&entry("")).await;
    let mut names: Vec<&str> = conn.tools().iter().map(|t| t.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["echo", "env", "fail", "image", "roots", "slow"]);
    let echo = conn.tools().iter().find(|t| t.name == "echo").unwrap();
    assert_eq!(echo.description, "Return the text unchanged.");
    assert!(echo.input_schema.is_object(), "{:?}", echo.input_schema);
    assert!(conn.pid().is_some());
    conn.close().await;
}

async fn echo_round_trips_text() {
    let conn = connect(&entry("")).await;
    match conn
        .call(
            "echo",
            args(json!({"text": "hi"})),
            Duration::from_secs(10),
            std::future::pending(),
        )
        .await
    {
        McpCallOutcome::Done(r) => {
            assert_eq!(r.blocks, vec![McpBlock::Text("hi".into())]);
            assert!(!r.is_error);
        }
        other => panic!("expected Done, got {other:?}"),
    }
    conn.close().await;
}

async fn a_tool_error_is_is_error_not_a_failure() {
    let conn = connect(&entry("")).await;
    match conn
        .call(
            "fail",
            Map::new(),
            Duration::from_secs(10),
            std::future::pending(),
        )
        .await
    {
        McpCallOutcome::Done(r) => assert!(r.is_error, "{r:?}"),
        other => panic!("expected Done with is_error, got {other:?}"),
    }
    conn.close().await;
}

async fn a_non_text_block_is_named_not_dropped() {
    let conn = connect(&entry("")).await;
    match conn
        .call(
            "image",
            Map::new(),
            Duration::from_secs(10),
            std::future::pending(),
        )
        .await
    {
        McpCallOutcome::Done(r) => match r.blocks.as_slice() {
            [McpBlock::Other { kind, note }] => {
                assert_eq!(kind, "image");
                assert!(note.contains("image/png"), "{note}");
            }
            other => panic!("expected one Other block, got {other:?}"),
        },
        other => panic!("expected Done, got {other:?}"),
    }
    conn.close().await;
}

async fn a_call_past_its_timeout_is_cancelled_on_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let mark = dir.path().join("cancelled");
    let conn = connect(&entry_with_mark(&mark)).await;
    let start = Instant::now();
    let outcome = conn
        .call(
            "slow",
            args(json!({"ms": 5000})),
            Duration::from_millis(300),
            std::future::pending(),
        )
        .await;
    assert_eq!(outcome, McpCallOutcome::TimedOut);
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "{:?}",
        start.elapsed()
    );
    assert!(
        wait_for_file(&mark, Duration::from_secs(3)).await,
        "the server never saw notifications/cancelled"
    );
    conn.close().await;
}

async fn a_cancel_signal_cancels_the_call() {
    let dir = tempfile::tempdir().unwrap();
    let mark = dir.path().join("cancelled");
    let conn = connect(&entry_with_mark(&mark)).await;
    let outcome = conn
        .call(
            "slow",
            args(json!({"ms": 5000})),
            Duration::from_secs(30),
            tokio::time::sleep(Duration::from_millis(200)),
        )
        .await;
    assert_eq!(outcome, McpCallOutcome::Cancelled);
    assert!(
        wait_for_file(&mark, Duration::from_secs(3)).await,
        "the server never saw notifications/cancelled"
    );
    conn.close().await;
}

async fn a_run_cancel_cancels_an_in_flight_mcp_call() {
    let dir = tempfile::tempdir().unwrap();
    let mark = dir.path().join("cancelled");
    let conn = connect(&entry_with_mark(&mark)).await;
    let (handle, mut sig) = daemoneye::daemon::run::RunCancelSignal::new();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        handle.cancel(daemoneye::daemon::run::CancelReason::UserStop);
    });
    let outcome = conn
        .call(
            "slow",
            args(json!({"ms": 5000})),
            Duration::from_secs(30),
            async {
                sig.cancelled().await;
            },
        )
        .await;
    assert_eq!(outcome, McpCallOutcome::Cancelled);
    assert_eq!(
        outcome.to_text("mcp__a__slow", 30),
        "MCP tool mcp__a__slow was cancelled"
    );
    assert!(
        wait_for_file(&mark, Duration::from_secs(3)).await,
        "the server never saw notifications/cancelled"
    );
    conn.close().await;
}

async fn the_server_sees_only_the_allowed_environment() {
    // SAFETY: the tests run one at a time on this thread's runtime; nothing
    // else reads the environment concurrently.
    unsafe {
        std::env::set_var("DE_MCP_SECRET_TEST", "leak");
        std::env::set_var("DE_MCP_PASS_TEST", "ok");
    }
    let mut e = entry("");
    if let daemoneye::config::McpServerTransport::Stdio(stdio) = &mut e.transport {
        stdio.env_passthrough = vec!["DE_MCP_PASS_TEST".to_string()];
        stdio.env.insert("DE_MCP_SET".into(), "set".into());
    }
    let conn = connect(&e).await;
    let env = |name: &str| json!({ "name": name });
    assert_eq!(
        text_of(&conn, "env", env("DE_MCP_SECRET_TEST")).await,
        "<unset>"
    );
    assert_eq!(text_of(&conn, "env", env("DE_MCP_PASS_TEST")).await, "ok");
    assert_eq!(text_of(&conn, "env", env("DE_MCP_SET")).await, "set");
    assert!(!text_of(&conn, "env", env("PATH")).await.is_empty());
    conn.close().await;
}

async fn roots_list_answers_from_config() {
    let dir = tempfile::tempdir().unwrap();
    let root: PathBuf = dir.path().canonicalize().unwrap();
    let e = entry(&format!("roots = [{:?}]", root.display().to_string()));
    let conn = connect(&e).await;
    let uri = reqwest::Url::from_file_path(&root).unwrap().to_string();
    assert_eq!(text_of(&conn, "roots", json!({})).await, uri);
    conn.close().await;
}

async fn close_leaves_no_process() {
    let conn = connect(&entry("")).await;
    let pid = conn.pid().expect("a pid");
    assert!(process_alive(pid));
    conn.close().await;
    let start = Instant::now();
    while process_alive(pid) && start.elapsed() < Duration::from_secs(10) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!process_alive(pid), "pid {pid} outlived close()");
}

async fn a_server_that_exits_at_once_is_a_connect_error() {
    let e: McpServerEntry =
        toml::from_str("stdio = { command = \"false\" }\ntimeout = \"10s\"\n").unwrap();
    let start = Instant::now();
    let err = match McpConnection::connect("quitter", &e).await {
        Ok(_) => panic!("a server that exits at once must not connect"),
        Err(err) => format!("{err:#}"),
    };
    assert!(start.elapsed() < Duration::from_secs(11));
    assert!(err.contains("quitter"), "{err}");
}

async fn an_unreachable_http_server_is_a_connect_error() {
    let e = http_entry("http://127.0.0.1:9/mcp", None, "", "timeout = \"5s\"");
    let start = Instant::now();
    let err = match McpConnection::connect("remote", &e).await {
        Ok(_) => panic!("an unreachable http server must not connect"),
        Err(err) => format!("{err:#}"),
    };
    assert!(
        start.elapsed() < Duration::from_secs(7),
        "{:?}",
        start.elapsed()
    );
    assert!(err.contains("remote"), "{err}");
}

// ── The http tests (03b) ────────────────────────────────────────────────────

async fn http_connects_lists_and_calls() {
    let url = start_http_fixture(None, None).await;
    let conn = connect(&http_entry(&url, None, "", "timeout = \"20s\"")).await;
    let mut names: Vec<&str> = conn.tools().iter().map(|t| t.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["echo", "env", "fail", "image", "roots", "slow"]);
    assert_eq!(text_of(&conn, "echo", json!({"text": "hi"})).await, "hi");
    assert_eq!(conn.pid(), None);
    conn.close().await;
}

async fn http_sends_the_bearer_token_from_the_environment() {
    let url = start_http_fixture(Some("s3cret"), None).await;
    // SAFETY: the tests run one at a time on this thread's runtime; nothing
    // else reads the environment concurrently.
    unsafe {
        std::env::set_var("DE_MCP_HTTP_TOKEN_TEST", "s3cret");
    }
    let e = http_entry(
        &url,
        Some("DE_MCP_HTTP_TOKEN_TEST"),
        "",
        "timeout = \"20s\"",
    );
    let conn = connect(&e).await;
    assert_eq!(text_of(&conn, "echo", json!({"text": "hi"})).await, "hi");
    conn.close().await;
}

async fn http_a_wrong_token_is_refused() {
    let url = start_http_fixture(Some("s3cret"), None).await;
    // SAFETY: the tests run one at a time on this thread's runtime; nothing
    // else reads the environment concurrently.
    unsafe {
        std::env::set_var("DE_MCP_HTTP_TOKEN_TEST", "wrong");
    }
    let e = http_entry(
        &url,
        Some("DE_MCP_HTTP_TOKEN_TEST"),
        "",
        "timeout = \"20s\"",
    );
    let err = match McpConnection::connect("remote", &e).await {
        Ok(_) => panic!("a wrong token must not connect"),
        Err(err) => format!("{err:#}"),
    };
    assert!(!err.contains("wrong"), "{err}");
    assert!(!err.contains("s3cret"), "{err}");
}

async fn http_an_unset_token_variable_is_a_connect_error() {
    // SAFETY: the tests run one at a time on this thread's runtime; nothing
    // else reads the environment concurrently.
    unsafe {
        std::env::remove_var("DE_MCP_HTTP_TOKEN_UNSET_TEST");
    }
    let e = http_entry(
        "http://127.0.0.1:9/mcp",
        Some("DE_MCP_HTTP_TOKEN_UNSET_TEST"),
        "",
        "",
    );
    let start = Instant::now();
    let err = match McpConnection::connect("remote", &e).await {
        Ok(_) => panic!("an unset token variable must not connect"),
        Err(err) => format!("{err:#}"),
    };
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "{:?}",
        start.elapsed()
    );
    assert!(err.contains("DE_MCP_HTTP_TOKEN_UNSET_TEST"), "{err}");
}

async fn http_sends_the_static_headers() {
    let url = start_http_fixture(None, Some(("X-Fixture", "yes"))).await;
    let conn = connect(&http_entry(
        &url,
        None,
        "headers = { X-Fixture = \"yes\" }",
        "timeout = \"20s\"",
    ))
    .await;
    assert_eq!(text_of(&conn, "echo", json!({"text": "hi"})).await, "hi");
    conn.close().await;

    let url = start_http_fixture(None, Some(("X-Fixture", "yes"))).await;
    let e = http_entry(
        &url,
        None,
        "headers = { X-Fixture = \"no\" }",
        "timeout = \"20s\"",
    );
    let err = match McpConnection::connect("remote", &e).await {
        Ok(_) => panic!("a wrong static header value must not connect"),
        Err(err) => format!("{err:#}"),
    };
    let says_no = err
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w.eq_ignore_ascii_case("no"));
    assert!(!says_no, "the error names the rejected value: {err}");
}

async fn http_a_bad_or_reserved_header_is_refused_by_name() {
    for (name, value) in [("Bad Name", "v1"), ("Accept", "v2")] {
        let e = http_entry(
            "http://127.0.0.1:9/mcp",
            None,
            &format!("headers = {{ {name:?} = {value:?} }}"),
            "",
        );
        let start = Instant::now();
        let err = match McpConnection::connect("remote", &e).await {
            Ok(_) => panic!("header {name:?} must be refused before connecting"),
            Err(err) => format!("{err:#}"),
        };
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "{:?}",
            start.elapsed()
        );
        assert!(err.contains(name), "{err}");
        assert!(!err.contains(value), "{err}");
    }
}

async fn http_an_authorization_header_is_refused_by_name() {
    let e = http_entry(
        "http://127.0.0.1:9/mcp",
        None,
        "headers = { Authorization = \"v3\" }",
        "",
    );
    let start = Instant::now();
    let err = match McpConnection::connect("remote", &e).await {
        Ok(_) => panic!("the Authorization header must be refused before connecting"),
        Err(err) => format!("{err:#}"),
    };
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "{:?}",
        start.elapsed()
    );
    assert!(err.contains("Authorization"), "{err}");
    assert!(!err.contains("v3"), "{err}");
}

async fn http_an_empty_token_variable_is_a_connect_error() {
    // SAFETY: the tests run one at a time on this thread's runtime; nothing
    // else reads the environment concurrently.
    unsafe {
        std::env::set_var("DE_MCP_HTTP_EMPTY_TEST", "");
    }
    let e = http_entry(
        "http://127.0.0.1:9/mcp",
        Some("DE_MCP_HTTP_EMPTY_TEST"),
        "",
        "",
    );
    let start = Instant::now();
    let err = match McpConnection::connect("remote", &e).await {
        Ok(_) => panic!("an empty token variable must not connect"),
        Err(err) => format!("{err:#}"),
    };
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "{:?}",
        start.elapsed()
    );
    assert!(err.contains("DE_MCP_HTTP_EMPTY_TEST"), "{err}");
}

async fn http_a_call_past_its_timeout_is_timed_out() {
    let url = start_http_fixture(None, None).await;
    let conn = connect(&http_entry(&url, None, "", "timeout = \"20s\"")).await;
    let start = Instant::now();
    let outcome = conn
        .call(
            "slow",
            args(json!({"ms": 5000})),
            Duration::from_millis(300),
            std::future::pending(),
        )
        .await;
    assert_eq!(outcome, McpCallOutcome::TimedOut);
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "{:?}",
        start.elapsed()
    );
    conn.close().await;
}

// ── The supervisor (phase 04a) ──────────────────────────────────────────────

use daemoneye::mcp::{McpServerState, McpSupervisor};

fn status_of<'a>(
    snap: &'a [daemoneye::mcp::McpServerStatus],
    name: &str,
) -> &'a daemoneye::mcp::McpServerStatus {
    snap.iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no status for {name} in {snap:?}"))
}

async fn wait_for(
    sup: &std::sync::Arc<McpSupervisor>,
    name: &str,
    within: Duration,
    want: impl Fn(&McpServerState) -> bool,
) -> daemoneye::mcp::McpServerStatus {
    let start = Instant::now();
    loop {
        let snap = sup.snapshot();
        if let Some(s) = snap.iter().find(|s| s.name == name)
            && want(&s.state)
        {
            return s.clone();
        }
        assert!(
            start.elapsed() < within,
            "{name} did not reach the wanted state within {within:?}: {:?}",
            sup.snapshot()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn stdio_map(
    entries: &[(&str, &McpServerEntry)],
) -> std::collections::BTreeMap<String, McpServerEntry> {
    entries
        .iter()
        .map(|(n, e)| ((*n).to_string(), (*e).clone()))
        .collect()
}

async fn supervisor_connects_every_enabled_server() {
    let sup = McpSupervisor::new();
    let bad = McpServerEntry {
        transport: daemoneye::config::McpServerTransport::Http(daemoneye::config::HttpServer {
            url: String::new(),
            ..Default::default()
        }),
        ..http_entry("not a url", None, "", "")
    };
    let servers = stdio_map(&[
        ("a", &entry("")),
        ("b", &entry("")),
        ("off", &disabled_entry()),
        ("bad", &bad),
    ]);
    sup.reconcile(&servers);
    for name in ["a", "b"] {
        let status = wait_for(
            &sup,
            name,
            Duration::from_secs(10),
            |st| matches!(st, McpServerState::Connected { tools, .. } if tools.len() == 6),
        )
        .await;
        let McpServerState::Connected { tools, pid, .. } = &status.state else {
            unreachable!("wait_for matched");
        };
        assert_eq!(tools.len(), 6, "{name}: {tools:?}");
        assert!(pid.is_some(), "{name} is stdio: it must have a pid");
    }
    let off = wait_for(&sup, "off", Duration::from_secs(2), |st| {
        matches!(st, McpServerState::Disabled)
    })
    .await;
    assert!(matches!(off.state, McpServerState::Disabled));
    let bad = wait_for(&sup, "bad", Duration::from_secs(2), |st| {
        matches!(st, McpServerState::Invalid { .. })
    })
    .await;
    let McpServerState::Invalid { problems } = &bad.state else {
        unreachable!("wait_for matched");
    };
    assert!(problems.iter().any(|p| p.contains("url")), "{problems:?}");
    sup.shutdown().await;
}

fn disabled_entry() -> McpServerEntry {
    let mut e = entry("");
    e.enabled = false;
    e
}

/// The path the daemon's MCP arm takes after its gate: resolve the mangled
/// name through the catalog, take the server's live connection, call, and
/// give the model `to_text`. (The gate itself is unit-tested in
/// `src/daemon/executor/dispatch_mcp.rs`, which `tests/` cannot reach.)
async fn mcp_call_text(
    sup: &std::sync::Arc<McpSupervisor>,
    name: &str,
    a: Value,
    timeout_secs: u64,
) -> String {
    let catalog = sup.catalog();
    let (server, tool) = catalog
        .resolve(name)
        .unwrap_or_else(|| panic!("{name} is in the catalog: {:?}", catalog.tools));
    let conn = sup.connection(server).expect("the server is connected");
    conn.call(
        tool,
        args(a),
        Duration::from_secs(timeout_secs),
        std::future::pending(),
    )
    .await
    .to_text(name, timeout_secs)
}

async fn an_mcp_call_through_the_catalog_gives_the_model_text() {
    let sup = McpSupervisor::new();
    sup.reconcile(&stdio_map(&[("a", &entry(""))]));
    wait_for(&sup, "a", Duration::from_secs(10), |st| {
        matches!(st, McpServerState::Connected { .. })
    })
    .await;
    assert_eq!(
        mcp_call_text(&sup, "mcp__a__echo", json!({"text": "hi"}), 10).await,
        "hi"
    );
    assert_eq!(
        mcp_call_text(&sup, "mcp__a__fail", json!({}), 10).await,
        "MCP tool mcp__a__fail reported an error:\nthe fixture failed on purpose"
    );
    sup.shutdown().await;
}

async fn an_mcp_call_past_its_timeout_reports_timed_out() {
    let sup = McpSupervisor::new();
    sup.reconcile(&stdio_map(&[("a", &entry(""))]));
    wait_for(&sup, "a", Duration::from_secs(10), |st| {
        matches!(st, McpServerState::Connected { .. })
    })
    .await;
    let start = Instant::now();
    let text = mcp_call_text(&sup, "mcp__a__slow", json!({"ms": 5000}), 1).await;
    assert_eq!(text, "MCP tool mcp__a__slow timed out after 1s");
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
    sup.shutdown().await;
}

async fn supervisor_restarts_a_killed_server() {
    let sup = McpSupervisor::new();
    let servers = stdio_map(&[("a", &entry(""))]);
    sup.reconcile(&servers);
    let first = wait_for(&sup, "a", Duration::from_secs(10), |st| {
        matches!(st, McpServerState::Connected { .. })
    })
    .await;
    let McpServerState::Connected { pid: Some(pid), .. } = first.state else {
        unreachable!("wait_for matched");
    };
    // SAFETY: the test process owns this child; SIGKILL is the point.
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
    // A closed connection takes the backoff path: Restarting, with a named
    // reason, before the next connect.
    let down = wait_for(&sup, "a", Duration::from_secs(10), |st| {
        matches!(st, McpServerState::Restarting { .. })
    })
    .await;
    let McpServerState::Restarting { last_error, .. } = &down.state else {
        unreachable!("wait_for matched");
    };
    assert!(!last_error.is_empty(), "Restarting must name why");
    let second = wait_for(
        &sup,
        "a",
        Duration::from_secs(10),
        |st| matches!(st, McpServerState::Connected { pid: Some(p), .. } if *p != pid),
    )
    .await;
    let McpServerState::Connected {
        pid: Some(new_pid), ..
    } = second.state
    else {
        unreachable!("wait_for matched");
    };
    assert_ne!(new_pid, pid);
    let conn = sup.connection("a").expect("connected again");
    match conn
        .call(
            "echo",
            args(json!({"text": "back"})),
            Duration::from_secs(10),
            std::future::pending(),
        )
        .await
    {
        McpCallOutcome::Done(r) => assert_eq!(r.blocks, vec![McpBlock::Text("back".into())]),
        other => panic!("expected Done after the restart, got {other:?}"),
    }
    sup.shutdown().await;
}

async fn supervisor_reconcile_applies_added_removed_and_changed() {
    let sup = McpSupervisor::new();
    let initial = stdio_map(&[("a", &entry("")), ("b", &entry(""))]);
    sup.reconcile(&initial);
    let a_first = wait_for(&sup, "a", Duration::from_secs(10), |st| {
        matches!(st, McpServerState::Connected { .. })
    })
    .await;
    let a_pid = match &a_first.state {
        McpServerState::Connected { pid: Some(p), .. } => *p,
        other => panic!("a should have been Connected, got {other:?}"),
    };
    wait_for(&sup, "b", Duration::from_secs(10), |st| {
        matches!(st, McpServerState::Connected { .. })
    })
    .await;
    let b_snapshot = sup.snapshot();
    let b_old = status_of(&b_snapshot, "b");
    let b_old_pid = match &b_old.state {
        McpServerState::Connected { pid: Some(p), .. } => *p,
        other => panic!("b should have been Connected, got {other:?}"),
    };

    let mut b_changed = entry("");
    b_changed.timeout = daemoneye::config::ConfigDuration::from_secs(42);
    let second = stdio_map(&[("a", &entry("")), ("b", &b_changed), ("c", &entry(""))]);
    sup.reconcile(&second);
    let a_again = wait_for(
        &sup,
        "a",
        Duration::from_secs(10),
        |st| matches!(st, McpServerState::Connected { pid: Some(p), .. } if *p == a_pid),
    )
    .await;
    let McpServerState::Connected {
        pid: Some(a_pid2), ..
    } = a_again.state
    else {
        unreachable!("wait_for matched");
    };
    assert_eq!(a_pid2, a_pid, "an unchanged entry keeps its server");

    wait_for(
        &sup,
        "b",
        Duration::from_secs(10),
        |st| matches!(st, McpServerState::Connected { pid: Some(p), .. } if *p != b_old_pid),
    )
    .await;
    let b_start = Instant::now();
    while process_alive(b_old_pid) {
        assert!(
            b_start.elapsed() < Duration::from_secs(10),
            "b's old pid {b_old_pid} is still alive after its entry changed"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    wait_for(&sup, "c", Duration::from_secs(10), |st| {
        matches!(st, McpServerState::Connected { .. })
    })
    .await;
    let c_snapshot = sup.snapshot();
    let c_status = status_of(&c_snapshot, "c");
    let McpServerState::Connected {
        pid: Some(c_pid), ..
    } = c_status.state
    else {
        unreachable!("wait_for matched");
    };

    let final_map = stdio_map(&[("a", &entry("")), ("b", &b_changed)]);
    sup.reconcile(&final_map);
    let start = Instant::now();
    while sup.snapshot().iter().any(|s| s.name == "c") {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "c's status is still in the snapshot after removal"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    while process_alive(c_pid) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "c's pid {c_pid} is still alive after removal"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        !sup.snapshot().iter().any(|s| s.name == "c"),
        "c's status must leave the snapshot"
    );
    sup.shutdown().await;
}

async fn supervisor_catalog_lists_a_connected_servers_tools() {
    let sup = std::sync::Arc::new(McpSupervisor::new());
    let servers = stdio_map(&[("a", &entry("")), ("off", &disabled_entry())]);
    sup.reconcile(&servers);
    wait_for(
        &sup,
        "a",
        Duration::from_secs(10),
        |st| matches!(st, McpServerState::Connected { tools, .. } if tools.len() == 6),
    )
    .await;
    wait_for(&sup, "off", Duration::from_secs(2), |st| {
        matches!(st, McpServerState::Disabled)
    })
    .await;

    let cat = sup.catalog();
    assert_eq!(cat.refused, Vec::<String>::new(), "{:?}", cat.refused);
    let mut names: Vec<&str> = cat.tools.iter().map(|t| t.name.as_str()).collect();
    names.sort_unstable();
    let expected: Vec<String> = ["echo", "env", "fail", "image", "roots", "slow"]
        .iter()
        .map(|t| format!("mcp__a__{t}"))
        .collect();
    let expected_refs: Vec<&str> = expected.iter().map(|s| s.as_str()).collect();
    assert_eq!(names, expected_refs, "{:?}", cat.tools);
    assert!(
        cat.tools.iter().all(|t| t.group == "mcp:a"),
        "{:?}",
        cat.tools
    );
    assert_eq!(cat.resolve("mcp__a__echo"), Some(("a", "echo")));
    assert!(
        !cat.tools.iter().any(|t| t.name.starts_with("mcp__off__")),
        "a disabled server contributes nothing: {:?}",
        cat.tools
    );
    sup.shutdown().await;
}

async fn supervisor_shutdown_leaves_no_process() {
    let sup = McpSupervisor::new();
    let servers = stdio_map(&[("a", &entry("")), ("b", &entry(""))]);
    sup.reconcile(&servers);
    let mut pids = Vec::new();
    for name in ["a", "b"] {
        let s = wait_for(&sup, name, Duration::from_secs(10), |st| {
            matches!(st, McpServerState::Connected { .. })
        })
        .await;
        let McpServerState::Connected { pid: Some(p), .. } = s.state else {
            unreachable!("wait_for matched");
        };
        pids.push(p);
    }
    let start = Instant::now();
    sup.shutdown().await;
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "{:?}",
        start.elapsed()
    );
    for pid in pids {
        assert!(!process_alive(pid), "pid {pid} survived shutdown");
    }
    assert!(sup.snapshot().is_empty(), "{:?}", sup.snapshot());
}

async fn supervisor_backs_off_a_server_that_cannot_start() {
    let sup = McpSupervisor::new();
    let toml = "stdio = { command = \"false\" }\n";
    let e: McpServerEntry =
        toml::from_str(toml).unwrap_or_else(|err| panic!("entry parses: {err}"));
    let servers = stdio_map(&[("dead", &e)]);
    sup.reconcile(&servers);
    let s = wait_for(
        &sup,
        "dead",
        Duration::from_secs(4),
        |st| matches!(st, McpServerState::Restarting { attempt, .. } if *attempt >= 2),
    )
    .await;
    let McpServerState::Restarting {
        attempt,
        last_error,
        ..
    } = s.state
    else {
        unreachable!("wait_for matched");
    };
    assert!(attempt >= 2, "{attempt}");
    assert!(!last_error.is_empty(), "{last_error}");
    assert!(
        !matches!(
            status_of(&sup.snapshot(), "dead").state,
            McpServerState::Connected { .. }
        ),
        "a server that cannot start must never reach Connected"
    );
    let start = Instant::now();
    sup.shutdown().await;
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "shutdown must end even mid-backoff: {:?}",
        start.elapsed()
    );
}

// ── main ────────────────────────────────────────────────────────────────────

macro_rules! run_tests {
    ($rt:expr, $($name:ident),+ $(,)?) => {{
        let mut passed = 0;
        $(
            $rt.block_on(async {
                tokio::time::timeout(Duration::from_secs(60), $name())
                    .await
                    .unwrap_or_else(|_| panic!("{} hung past 60 s", stringify!($name)))
            });
            println!("test {} ... ok", stringify!($name));
            passed += 1;
        )+
        passed
    }};
}

fn main() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("a tokio runtime");
    if std::env::var("DE_MCP_FIXTURE").as_deref() == Ok("stdio") {
        rt.block_on(serve_fixture());
        return;
    }
    let passed = run_tests!(
        rt,
        connects_and_lists_every_tool_across_pages,
        echo_round_trips_text,
        a_tool_error_is_is_error_not_a_failure,
        a_non_text_block_is_named_not_dropped,
        a_call_past_its_timeout_is_cancelled_on_the_server,
        a_cancel_signal_cancels_the_call,
        a_run_cancel_cancels_an_in_flight_mcp_call,
        the_server_sees_only_the_allowed_environment,
        roots_list_answers_from_config,
        close_leaves_no_process,
        a_server_that_exits_at_once_is_a_connect_error,
        an_unreachable_http_server_is_a_connect_error,
        http_connects_lists_and_calls,
        http_sends_the_bearer_token_from_the_environment,
        http_a_wrong_token_is_refused,
        http_an_unset_token_variable_is_a_connect_error,
        http_sends_the_static_headers,
        http_a_bad_or_reserved_header_is_refused_by_name,
        http_an_authorization_header_is_refused_by_name,
        http_an_empty_token_variable_is_a_connect_error,
        http_a_call_past_its_timeout_is_timed_out,
        supervisor_connects_every_enabled_server,
        supervisor_catalog_lists_a_connected_servers_tools,
        an_mcp_call_through_the_catalog_gives_the_model_text,
        an_mcp_call_past_its_timeout_reports_timed_out,
        supervisor_restarts_a_killed_server,
        supervisor_reconcile_applies_added_removed_and_changed,
        supervisor_shutdown_leaves_no_process,
        supervisor_backs_off_a_server_that_cannot_start,
    );
    println!("test result: ok. {passed} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out");
}
