//! MCP client (M44): one live connection to one configured MCP server.
//!
//! `McpConnection::connect` starts a `[mcp.servers.<name>]` stdio server
//! (cleared environment, captured stderr), completes the MCP handshake
//! through `rmcp`, and lists every tool; `call` runs one tool with a
//! timeout and a cancel signal; `close` ends the server. Layer L4
//! (domain): this module uses `config`, `ai` and the foundation only.

mod convert;
mod handler;
mod http;
mod stdio;

use crate::config::{McpServerEntry, McpTransport};
use anyhow::{Context, Result, anyhow, bail};
use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::service::{RoleClient, RunningService};
use rmcp::transport::TokioChildProcess;
use serde_json::Value;
use std::future::Future;
use std::time::Duration;

/// One tool a server offers, in DaemonEye's own terms.
#[derive(Debug, Clone, PartialEq)]
pub struct McpToolInfo {
    pub name: String,
    /// Empty when the server gives none.
    pub description: String,
    /// The tool's JSON Schema object for its arguments.
    pub input_schema: Value,
    /// Server-declared hints: shown to the user, never trusted.
    pub read_only_hint: Option<bool>,
    pub destructive_hint: Option<bool>,
}

/// One content block of a tool result.
#[derive(Debug, Clone, PartialEq)]
pub enum McpBlock {
    Text(String),
    /// A non-text block (image, audio, resource, …), named rather than
    /// dropped: `kind` says what it is, `note` its mime type and size or URI.
    Other {
        kind: String,
        note: String,
    },
}

/// A tool call that reached the server and returned.
#[derive(Debug, Clone, PartialEq)]
pub struct McpCallResult {
    /// The server's `isError`: the tool ran and reported a failure.
    pub is_error: bool,
    pub structured: Option<Value>,
    pub blocks: Vec<McpBlock>,
}

/// How one `call` ended.
#[derive(Debug, Clone, PartialEq)]
pub enum McpCallOutcome {
    Done(McpCallResult),
    /// The timeout ran out; the server was sent `notifications/cancelled`.
    TimedOut,
    /// The cancel signal fired; the server was sent `notifications/cancelled`.
    Cancelled,
    /// A transport or protocol error, named.
    Failed(String),
}

/// One live connection to one MCP server.
pub struct McpConnection {
    name: String,
    service: RunningService<RoleClient, handler::DaemonEyeClient>,
    tools: Vec<McpToolInfo>,
    pid: Option<u32>,
}

impl McpConnection {
    /// Start (stdio) the server `name`, complete the handshake and list
    /// every tool, all within `entry.timeout_secs`.
    pub async fn connect(name: &str, entry: &McpServerEntry) -> Result<Self> {
        let limit = Duration::from_secs(entry.timeout_secs.max(1));
        match tokio::time::timeout(limit, Self::connect_unbounded(name, entry)).await {
            Ok(result) => result,
            Err(_) => bail!(
                "mcp server {name}: connect timed out after {}s",
                limit.as_secs()
            ),
        }
    }

    async fn connect_unbounded(name: &str, entry: &McpServerEntry) -> Result<Self> {
        let client = handler::DaemonEyeClient::new(entry.roots.clone());
        let handshake = |e: rmcp::service::ClientInitializeError| {
            anyhow!("mcp server {name}: handshake failed: {e}")
        };
        let (service, pid) = match entry.transport {
            McpTransport::Http => {
                let transport =
                    http::transport(entry).with_context(|| format!("mcp server {name}"))?;
                let service = client.serve(transport).await.map_err(handshake)?;
                (service, None)
            }
            McpTransport::Stdio => {
                let cmd = stdio::command(entry).with_context(|| format!("mcp server {name}"))?;
                let (child, stderr) = TokioChildProcess::builder(cmd)
                    .stderr(std::process::Stdio::piped())
                    .spawn()
                    .with_context(|| format!("mcp server {name}: starting its command"))?;
                let pid = child.id();
                if let Some(stderr) = stderr {
                    stdio::drain_stderr(name.to_string(), stderr);
                }
                let service = client.serve(child).await.map_err(handshake)?;
                (service, pid)
            }
        };
        let tools = service
            .list_all_tools()
            .await
            .map_err(|e| anyhow!("mcp server {name}: listing tools failed: {e}"))?
            .iter()
            .map(convert::tool_info)
            .collect();
        Ok(Self {
            name: name.to_string(),
            service,
            tools,
            pid,
        })
    }

    /// The configured server name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Every tool the server listed at connect.
    pub fn tools(&self) -> &[McpToolInfo] {
        &self.tools
    }

    /// The stdio server's process id.
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Run one tool. Whichever ends first wins: the result, `timeout`, or
    /// `cancel`; a call that loses is dropped, which sends the server
    /// `notifications/cancelled`.
    pub async fn call(
        &self,
        tool: &str,
        arguments: serde_json::Map<String, Value>,
        timeout: Duration,
        cancel: impl Future<Output = ()>,
    ) -> McpCallOutcome {
        let params = CallToolRequestParams::new(tool.to_string()).with_arguments(arguments);
        tokio::select! {
            result = self.service.call_tool(params) => match result {
                Ok(result) => McpCallOutcome::Done(convert::call_result(result)),
                Err(e) => McpCallOutcome::Failed(format!("mcp server {}: {e}", self.name)),
            },
            _ = tokio::time::sleep(timeout) => McpCallOutcome::TimedOut,
            _ = cancel => McpCallOutcome::Cancelled,
        }
    }

    /// End the connection and the server: stdio closes, then SIGTERM, then
    /// a kill, within about ten seconds.
    pub async fn close(mut self) {
        if let Err(e) = self
            .service
            .close_with_timeout(Duration::from_secs(10))
            .await
        {
            log::warn!("mcp server {}: close: {e}", self.name);
        }
    }
}
