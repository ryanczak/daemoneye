//! The MCP stdio client against a real server process (M44 phase 03a).
//!
//! `harness = false`: a stdio server may write only JSON-RPC to stdout, and
//! libtest prints `running N tests` there. So this binary is both sides.
//! With `DE_MCP_FIXTURE=stdio` it serves the fixture on stdin/stdout and
//! prints nothing else; otherwise it runs the tests, each one starting
//! `current_exe()` as its server through `McpConnection::connect`.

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

// ── Test plumbing ───────────────────────────────────────────────────────────

/// A stdio entry whose server is this binary in fixture mode.
fn entry(extra: &str) -> McpServerEntry {
    let exe = std::env::current_exe().expect("current_exe");
    let toml = format!(
        "transport = \"stdio\"\ncommand = {exe:?}\ntimeout_secs = 20\n{extra}\n\
         [env]\nDE_MCP_FIXTURE = \"stdio\"\n",
        exe = exe.display().to_string()
    );
    toml::from_str(&toml).unwrap_or_else(|e| panic!("entry parses: {e}\n{toml}"))
}

fn entry_with_mark(mark: &Path) -> McpServerEntry {
    let mut e = entry("");
    e.env
        .insert("DE_MCP_CANCEL_MARK".into(), mark.display().to_string());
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

async fn the_server_sees_only_the_allowed_environment() {
    // SAFETY: the tests run one at a time on this thread's runtime; nothing
    // else reads the environment concurrently.
    unsafe {
        std::env::set_var("DE_MCP_SECRET_TEST", "leak");
        std::env::set_var("DE_MCP_PASS_TEST", "ok");
    }
    let mut e = entry("env_passthrough = [\"DE_MCP_PASS_TEST\"]");
    e.env.insert("DE_MCP_SET".into(), "set".into());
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
        toml::from_str("transport = \"stdio\"\ncommand = \"false\"\ntimeout_secs = 10\n").unwrap();
    let start = Instant::now();
    let err = match McpConnection::connect("quitter", &e).await {
        Ok(_) => panic!("a server that exits at once must not connect"),
        Err(err) => format!("{err:#}"),
    };
    assert!(start.elapsed() < Duration::from_secs(11));
    assert!(err.contains("quitter"), "{err}");
}

async fn an_http_entry_is_refused_until_03b() {
    let e: McpServerEntry =
        toml::from_str("transport = \"http\"\nurl = \"http://127.0.0.1:9/mcp\"\n").unwrap();
    let err = match McpConnection::connect("remote", &e).await {
        Ok(_) => panic!("http must be refused until 03b"),
        Err(err) => format!("{err:#}"),
    };
    assert!(err.contains("remote"), "{err}");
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
        the_server_sees_only_the_allowed_environment,
        roots_list_answers_from_config,
        close_leaves_no_process,
        a_server_that_exits_at_once_is_a_connect_error,
        an_http_entry_is_refused_until_03b,
    );
    println!("test result: ok. {passed} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out");
}
