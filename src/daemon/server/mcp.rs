//! The MCP list handler (M44 04b): `Request::McpList` → `Response::McpServers`.
//! Read-only: it converts the supervisor's snapshot to wire rows and never
//! touches the connections.

use anyhow::Result;

use crate::daemon::state::DaemonState;
use crate::daemon::utils::send_response_split;
use crate::ipc::{McpServerInfo, Response};
use crate::mcp::{McpServerState, McpServerStatus};

/// One snapshot row → one wire row. Pure, so the tests call it directly.
/// The `detail` string goes through `mask_sensitive`: a restarting state's
/// last error or an invalid entry's problems can quote config values.
pub(crate) fn server_info(status: &McpServerStatus) -> McpServerInfo {
    let transport = match status.transport {
        crate::config::McpTransport::Stdio => "stdio",
        crate::config::McpTransport::Http => "http",
    };
    let (state, detail, tools) = match &status.state {
        McpServerState::Disabled => ("disabled".to_string(), String::new(), Vec::new()),
        McpServerState::Invalid { problems } => {
            ("invalid".to_string(), problems.join("; "), Vec::new())
        }
        McpServerState::Connecting => ("connecting".to_string(), String::new(), Vec::new()),
        McpServerState::Connected { tools, pid, .. } => (
            "connected".to_string(),
            match pid {
                Some(pid) => format!("pid {pid}"),
                None => "http".to_string(),
            },
            tools.iter().map(|t| t.name.clone()).collect(),
        ),
        McpServerState::Restarting {
            attempt,
            last_error,
            ..
        } => (
            "restarting".to_string(),
            format!("attempt {attempt}: {last_error}"),
            Vec::new(),
        ),
    };
    McpServerInfo {
        name: status.name.clone(),
        transport: transport.to_string(),
        state,
        detail: crate::ai::mask_sensitive(&detail),
        tools,
    }
}

/// Every configured server's wire rows, sorted by name.
pub(crate) fn servers_info(supervisor: &crate::mcp::McpSupervisor) -> Vec<McpServerInfo> {
    supervisor.snapshot().iter().map(server_info).collect()
}

pub(super) async fn handle_mcp_list<W>(tx: &mut W, state: &DaemonState) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    let servers = servers_info(&state.mcp);
    send_response_split(tx, Response::McpServers { servers }).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    fn status(
        name: &str,
        transport: crate::config::McpTransport,
        state: McpServerState,
    ) -> McpServerStatus {
        McpServerStatus {
            name: name.to_string(),
            transport,
            state,
        }
    }

    #[test]
    fn server_info_maps_every_state() {
        let stdio = crate::config::McpTransport::Stdio;
        let http = crate::config::McpTransport::Http;
        let rows = [
            status("off", stdio, McpServerState::Disabled),
            status(
                "bad",
                stdio,
                McpServerState::Invalid {
                    problems: vec!["[mcp.servers.bad] http transport needs a url".to_string()],
                },
            ),
            status("starting", stdio, McpServerState::Connecting),
            status(
                "live",
                stdio,
                McpServerState::Connected {
                    tools: vec![
                        crate::mcp::McpToolInfo {
                            name: "search".to_string(),
                            description: String::new(),
                            input_schema: serde_json::Value::Null,
                            read_only_hint: None,
                            destructive_hint: None,
                        },
                        crate::mcp::McpToolInfo {
                            name: "fetch".to_string(),
                            description: String::new(),
                            input_schema: serde_json::Value::Null,
                            read_only_hint: None,
                            destructive_hint: None,
                        },
                    ],
                    pid: Some(4242),
                    since: SystemTime::now(),
                },
            ),
            status(
                "remote",
                http,
                McpServerState::Connected {
                    tools: vec![],
                    pid: None,
                    since: SystemTime::now(),
                },
            ),
            status(
                "flaky",
                stdio,
                McpServerState::Restarting {
                    attempt: 3,
                    last_error: "connect timed out after 120s".to_string(),
                    retry_at: SystemTime::now() + Duration::from_secs(8),
                },
            ),
        ];
        let infos: Vec<McpServerInfo> = rows.iter().map(server_info).collect();

        assert_eq!(infos[0].state, "disabled");
        assert_eq!(infos[0].detail, "", "disabled carries no detail");
        assert!(infos[0].tools.is_empty());

        assert_eq!(infos[1].state, "invalid");
        assert_eq!(
            infos[1].detail, "[mcp.servers.bad] http transport needs a url",
            "the invalid detail is the problems joined"
        );

        assert_eq!(infos[2].state, "connecting");
        assert_eq!(infos[2].detail, "");

        assert_eq!(infos[3].state, "connected");
        assert_eq!(
            infos[3].detail, "pid 4242",
            "a stdio connection names its pid"
        );
        assert_eq!(infos[3].tools, vec!["search", "fetch"]);

        assert_eq!(infos[4].transport, "http");
        assert_eq!(infos[4].detail, "http", "an http connection has no pid");

        assert_eq!(infos[5].state, "restarting");
        assert_eq!(
            infos[5].detail, "attempt 3: connect timed out after 120s",
            "the restarting detail names the attempt and the error"
        );
    }

    #[test]
    fn server_info_masks_the_detail() {
        let row = server_info(&status(
            "srv",
            crate::config::McpTransport::Http,
            McpServerState::Restarting {
                attempt: 2,
                last_error: "connect failed: token=abc123SECRETxyz".to_string(),
                retry_at: SystemTime::now(),
            },
        ));
        assert!(
            !row.detail.contains("abc123SECRETxyz"),
            "the detail reaches IPC masked: {}",
            row.detail
        );
        assert!(row.detail.starts_with("attempt 2: "), "{}", row.detail);
    }

    #[tokio::test]
    async fn mcp_list_reports_disabled_and_invalid_servers() {
        let _home = crate::test_home();
        let mut servers = std::collections::BTreeMap::new();
        servers.insert(
            "off".to_string(),
            crate::config::McpServerEntry {
                transport: crate::config::McpServerTransport::Stdio(crate::config::StdioServer {
                    command: "sleep".to_string(),
                    ..Default::default()
                }),
                enabled: false,
                timeout: crate::config::ConfigDuration::from_secs(120),
                ..Default::default()
            },
        );
        servers.insert(
            "nourl".to_string(),
            crate::config::McpServerEntry {
                transport: crate::config::McpServerTransport::Http(crate::config::HttpServer {
                    url: String::new(),
                    ..Default::default()
                }),
                enabled: true,
                timeout: crate::config::ConfigDuration::from_secs(120),
                ..Default::default()
            },
        );
        let state = crate::daemon::state::DaemonState::new_for_test(crate::config::Config {
            mcp: crate::config::McpConfig { servers },
            ..Default::default()
        });
        state.mcp.reconcile(&state.config.current().mcp.servers);

        let mut buf = Vec::new();
        handle_mcp_list(&mut buf, &state)
            .await
            .expect("the handler answers");
        let line = std::str::from_utf8(&buf).expect("utf8").trim();
        let Response::McpServers { servers: rows } =
            serde_json::from_str(line).expect("the handler's frame parses")
        else {
            panic!("wrong response: {line}");
        };

        assert_eq!(
            rows.len(),
            2,
            "both configured servers are listed: {rows:?}"
        );
        let off = rows.iter().find(|r| r.name == "off").expect("off row");
        assert_eq!(off.state, "disabled");
        assert_eq!(off.detail, "", "a disabled server carries an empty detail");
        assert_eq!(off.transport, "stdio");
        let bad = rows.iter().find(|r| r.name == "nourl").expect("nourl row");
        assert_eq!(bad.state, "invalid");
        assert!(
            bad.detail
                .contains("http transport url must start with http://"),
            "the invalid detail names the bad url: {}",
            bad.detail
        );
        assert_eq!(bad.transport, "http");
    }
}
