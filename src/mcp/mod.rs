//! MCP client (M44): one live connection to one configured MCP server.
//!
//! `McpConnection::connect` starts a `[mcp.servers.<name>]` stdio server
//! (cleared environment, captured stderr), completes the MCP handshake
//! through `rmcp`, and lists every tool; `call` runs one tool with a
//! timeout and a cancel signal; `close` ends the server. Layer L4
//! (domain): this module uses `config`, `ai` and the foundation only.

mod catalog;
mod convert;
mod handler;
mod http;
mod stdio;
mod supervisor;

pub use catalog::McpCatalog;
pub use supervisor::{McpServerState, McpServerStatus, McpSupervisor};

use crate::config::McpServerEntry;
use anyhow::{Context, Result, anyhow, bail};
use rmcp::Peer;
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

/// The most text one MCP result gives the model; history applies its own
/// `limits.tool_result_chars` cap after this.
pub const MAX_RESULT_BYTES: usize = 256 * 1024;

impl McpCallOutcome {
    /// The text the model gets for this outcome, the call named `name`
    /// (the mangled name the model used): the blocks joined (a non-text
    /// block named, never dropped; structured content when no block is
    /// text), a server-side error flagged, then masked and cut to
    /// [`MAX_RESULT_BYTES`].
    pub fn to_text(&self, name: &str, timeout_secs: u64) -> String {
        let raw = match self {
            McpCallOutcome::Done(result) => {
                let mut parts: Vec<String> = result
                    .blocks
                    .iter()
                    .map(|block| match block {
                        McpBlock::Text(text) => text.clone(),
                        McpBlock::Other { kind, note } => format!("[{kind}: {note}]"),
                    })
                    .collect();
                let has_text = result
                    .blocks
                    .iter()
                    .any(|block| matches!(block, McpBlock::Text(_)));
                if !has_text && let Some(structured) = &result.structured {
                    parts.push(structured.to_string());
                }
                let mut body = parts.join("\n");
                if body.is_empty() {
                    body = "(the tool returned no content)".to_string();
                }
                if result.is_error {
                    format!("MCP tool {name} reported an error:\n{body}")
                } else {
                    body
                }
            }
            McpCallOutcome::TimedOut => {
                format!("MCP tool {name} timed out after {timeout_secs}s")
            }
            McpCallOutcome::Cancelled => format!("MCP tool {name} was cancelled"),
            McpCallOutcome::Failed(e) => format!("MCP tool {name} failed: {e}"),
        };
        let masked = crate::ai::mask_sensitive(&raw);
        crate::util::truncate_chars(&masked, MAX_RESULT_BYTES).to_string()
    }

    /// The `outcome` field of the `mcp_call` event for this outcome.
    pub fn event_outcome(&self) -> &'static str {
        match self {
            McpCallOutcome::Done(result) if result.is_error => "tool_error",
            McpCallOutcome::Done(_) => "ok",
            McpCallOutcome::TimedOut => "timeout",
            McpCallOutcome::Cancelled => "cancelled",
            McpCallOutcome::Failed(_) => "failed",
        }
    }
}

/// One live connection to one MCP server.
///
/// Shareable behind an `Arc`: `peer` answers calls without the service, and
/// `service` stays in a mutex until [`close`](Self::close) takes it out.
pub struct McpConnection {
    name: String,
    peer: Peer<RoleClient>,
    service: tokio::sync::Mutex<Option<RunningService<RoleClient, handler::DaemonEyeClient>>>,
    tools: Vec<McpToolInfo>,
    pid: Option<u32>,
}

impl McpConnection {
    /// Start (stdio) the server `name`, complete the handshake and list
    /// every tool, all within `entry.timeout`.
    pub async fn connect(name: &str, entry: &McpServerEntry) -> Result<Self> {
        let limit = entry.timeout.get().max(Duration::from_secs(1));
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
        let (service, pid) = match &entry.transport {
            crate::config::McpServerTransport::Http(http) => {
                let transport =
                    http::transport(http).with_context(|| format!("mcp server {name}"))?;
                let service = client.serve(transport).await.map_err(handshake)?;
                (service, None)
            }
            crate::config::McpServerTransport::Stdio(stdio) => {
                let cmd = stdio::command(stdio).with_context(|| format!("mcp server {name}"))?;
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
        let peer = service.peer().clone();
        Ok(Self {
            name: name.to_string(),
            peer,
            service: tokio::sync::Mutex::new(Some(service)),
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
            result = self.peer.call_tool(params) => match result {
                Ok(result) => McpCallOutcome::Done(convert::call_result(result)),
                Err(e) => McpCallOutcome::Failed(format!("mcp server {}: {e}", self.name)),
            },
            _ = tokio::time::sleep(timeout) => McpCallOutcome::TimedOut,
            _ = cancel => McpCallOutcome::Cancelled,
        }
    }

    /// End the connection and the server: stdio closes, then SIGTERM, then
    /// a kill, within about ten seconds. Idempotent — a second `close` (or a
    /// close after the server itself exited) is a no-op.
    pub async fn close(&self) {
        let Some(mut service) = self.service.lock().await.take() else {
            return;
        };
        if let Err(e) = service.close_with_timeout(Duration::from_secs(10)).await {
            log::warn!("mcp server {}: close: {e}", self.name);
        }
    }

    /// True once the server process has exited or the HTTP transport has
    /// ended; the supervisor polls this to notice a dead server.
    pub fn is_closed(&self) -> bool {
        self.peer.is_transport_closed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(blocks: Vec<McpBlock>, structured: Option<Value>, is_error: bool) -> McpCallOutcome {
        McpCallOutcome::Done(McpCallResult {
            is_error,
            structured,
            blocks,
        })
    }

    #[test]
    fn outcome_text_joins_text_and_names_other_blocks() {
        let text = done(
            vec![
                McpBlock::Text("first".to_string()),
                McpBlock::Other {
                    kind: "image".to_string(),
                    note: "image/png, 68 bytes".to_string(),
                },
                McpBlock::Text("second".to_string()),
            ],
            Some(serde_json::json!({"ignored": true})),
            false,
        )
        .to_text("mcp__srv__echo", 30);
        assert_eq!(text, "first\n[image: image/png, 68 bytes]\nsecond");
    }

    #[test]
    fn outcome_text_flags_a_tool_error() {
        let text = done(vec![McpBlock::Text("boom".to_string())], None, true)
            .to_text("mcp__srv__fail", 30);
        assert_eq!(text, "MCP tool mcp__srv__fail reported an error:\nboom");
    }

    #[test]
    fn outcome_text_gives_structured_content_when_no_block_is_text() {
        let text = done(Vec::new(), Some(serde_json::json!({"n": 3})), false)
            .to_text("mcp__srv__count", 30);
        assert_eq!(text, r#"{"n":3}"#);
        let empty = done(Vec::new(), None, false).to_text("mcp__srv__count", 30);
        assert_eq!(empty, "(the tool returned no content)");
    }

    #[test]
    fn outcome_text_names_timeouts_cancels_and_failures() {
        assert_eq!(
            McpCallOutcome::TimedOut.to_text("mcp__srv__slow", 7),
            "MCP tool mcp__srv__slow timed out after 7s"
        );
        assert_eq!(
            McpCallOutcome::Cancelled.to_text("mcp__srv__slow", 7),
            "MCP tool mcp__srv__slow was cancelled"
        );
        assert_eq!(
            McpCallOutcome::Failed("transport closed".to_string()).to_text("mcp__srv__slow", 7),
            "MCP tool mcp__srv__slow failed: transport closed"
        );
    }

    #[test]
    fn outcome_text_masks_secrets() {
        let text = done(
            vec![McpBlock::Text(
                "connect failed: token=abc123SECRETxyz".to_string(),
            )],
            None,
            false,
        )
        .to_text("mcp__srv__echo", 30);
        assert!(!text.contains("abc123SECRETxyz"), "{text}");
    }

    #[test]
    fn outcome_text_is_cut_on_a_char_boundary() {
        let text = done(
            vec![McpBlock::Text("é".repeat(MAX_RESULT_BYTES))],
            None,
            false,
        )
        .to_text("mcp__srv__big", 30);
        assert!(text.len() <= MAX_RESULT_BYTES);
        assert!(text.chars().all(|c| c == 'é'));
    }

    #[test]
    fn event_outcome_names_each_outcome() {
        assert_eq!(done(Vec::new(), None, false).event_outcome(), "ok");
        assert_eq!(done(Vec::new(), None, true).event_outcome(), "tool_error");
        assert_eq!(McpCallOutcome::TimedOut.event_outcome(), "timeout");
        assert_eq!(McpCallOutcome::Cancelled.event_outcome(), "cancelled");
        assert_eq!(
            McpCallOutcome::Failed(String::new()).event_outcome(),
            "failed"
        );
    }
}
