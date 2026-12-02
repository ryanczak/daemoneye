//! `daemoneye mcp list` — every configured MCP server, with its state,
//! transport and tools (M44 04b). Read-only: it asks the daemon over IPC and
//! prints; it never restarts or reloads a server (`daemoneye reload` does).

use std::process;

use crate::ipc::{McpServerInfo, Request, Response};

use super::ipc_client::request_once;

/// `daemoneye mcp list` — one block per configured server.
pub async fn run_mcp_list() -> anyhow::Result<()> {
    match request_once(Request::McpList).await {
        Ok(Response::McpServers { servers }) => {
            print!("{}", render_mcp_list(&servers));
        }
        Ok(Response::Error(e)) => {
            eprintln!("mcp list refused: {e}");
            process::exit(1);
        }
        Ok(other) => {
            eprintln!("unexpected reply from daemon ({})", other.kind());
            process::exit(1);
        }
        Err(_) => {
            eprintln!("daemon not running — start it with `daemoneye daemon`");
            process::exit(1);
        }
    }
    Ok(())
}

/// The pure render: one `<name>  <transport>  <state>  <detail>` line per
/// server, with an indented `tools:` line under each connected one. Empty for
/// no servers only means "nothing configured" is printed by the caller —
/// here the no-servers case gets its own line naming where to configure them.
pub fn render_mcp_list(servers: &[McpServerInfo]) -> String {
    if servers.is_empty() {
        return "no MCP servers configured ([mcp.servers.<name>] in config.toml)\n".to_string();
    }
    let mut out = String::new();
    for s in servers {
        out.push_str(&format!(
            "{}  {}  {}  {}\n",
            s.name, s.transport, s.state, s.detail
        ));
        if s.state == "connected" && !s.tools.is_empty() {
            out.push_str(&format!("  tools: {}\n", s.tools.join(", ")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(
        name: &str,
        transport: &str,
        state: &str,
        detail: &str,
        tools: &[&str],
    ) -> McpServerInfo {
        McpServerInfo {
            name: name.to_string(),
            transport: transport.to_string(),
            state: state.to_string(),
            detail: detail.to_string(),
            tools: tools.iter().map(|t| t.to_string()).collect(),
        }
    }

    #[test]
    fn render_mcp_list_shows_state_transport_and_tools() {
        let out = render_mcp_list(&[
            server(
                "rexymcp",
                "stdio",
                "connected",
                "pid 4242",
                &["search", "fetch"],
            ),
            server(
                "flaky",
                "stdio",
                "restarting",
                "attempt 3: connect timed out after 120s",
                &[],
            ),
            server("remote", "http", "connected", "http", &[]),
            server("off", "stdio", "disabled", "", &[]),
        ]);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(
            lines[0], "rexymcp  stdio  connected  pid 4242",
            "one line per server: {out}"
        );
        assert_eq!(
            lines[1], "  tools: search, fetch",
            "a connected server's tools are indented under it: {out}"
        );
        assert_eq!(
            lines[2],
            "flaky  stdio  restarting  attempt 3: connect timed out after 120s"
        );
        assert_eq!(
            lines[3], "remote  http  connected  http",
            "an http connection prints http instead of a pid"
        );
        assert!(
            !lines[3..].iter().any(|l| l.contains("tools:")),
            "a connected server with no tools prints no tools line: {out}"
        );
        assert_eq!(lines[4], "off  stdio  disabled  ");
    }

    #[test]
    fn render_mcp_list_says_none_configured() {
        assert_eq!(
            render_mcp_list(&[]),
            "no MCP servers configured ([mcp.servers.<name>] in config.toml)\n"
        );
    }
}
