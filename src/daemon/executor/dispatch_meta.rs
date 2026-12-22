//! `execute_tool_call`'s arms for the tool-set and delegation tools: `InvalidArgs`, `LoadTools`, `SpawnGhost`.
//! A child module of `src/daemon/executor/mod.rs`.

use super::*;

/// The chat approval round trip for a ghost spawn: build the gate call for
/// `spawn_ghost_shell` and answer with the gate's ask. A ghost caller never
/// reaches this.
#[allow(clippy::too_many_arguments)]
async fn ask_chat_approval<C>(
    call: &PendingCall,
    client: &mut C,
    session_id: Option<&str>,
    sessions: &SessionStore,
    human: bool,
    runbook: &str,
    agent: Option<&str>,
    host: Option<&str>,
    message: &str,
) -> anyhow::Result<Result<(), ToolCallOutcome>>
where
    C: super::client::ToolClient,
{
    let who = knowledge::artifact_gate::Asker {
        id: call.id(),
        session_id,
        human,
    };
    let mut gate_call = knowledge::artifact_gate::gate_call(
        who,
        "spawn_ghost_shell",
        crate::daemon::approval::gate::Gate::GhostSpawn,
        runbook,
        "Spawn Ghost Shell",
        runbook,
        runbook.to_string(),
    );
    if let Some(agent) = agent {
        gate_call.lines.push(format!("agent: {agent}"));
    }
    if let Some(host) = host {
        gate_call.lines.push(format!("host: {host}"));
    }
    gate_call.lines.push(format!("message: {message}"));
    knowledge::artifact_gate::ask(&gate_call, sessions, client).await
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn dispatch<C>(
    call: &PendingCall,
    client: &mut C,
    session_id: Option<&str>,
    sessions: &SessionStore,
    bus: &crate::bus::Bus,
    ghost_policy: &Option<GhostPolicy>,
    tool_policy: &Option<crate::agents::ToolPolicy>,
    spawn_depth: u8,
    effective_parent_job_id: &Option<String>,
    catalog: &crate::mcp::McpCatalog,
    human: bool,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let id = &call.id;
    match &call.kind {
        CallKind::InvalidArgs { name, error, .. } => {
            let msg = format!(
                "Error: invalid arguments for {name}: {error}. Fix the arguments and call {name} again."
            );
            log::warn!("model sent invalid arguments for tool '{name}': {error}");
            client
                .send(Response::ToolResult {
                    tool_call_id: id.to_string(),
                    output: msg.clone(),
                })
                .await?;
            Ok(ToolCallOutcome::Result(msg))
        }
        CallKind::LoadTools { groups, .. } => {
            let mut loaded: Vec<String> = Vec::new();
            let mut unknown: Vec<String> = Vec::new();
            let mut result_parts = Vec::new();
            for g in groups {
                let members = if g.starts_with("mcp:") {
                    catalog
                        .group_members(g)
                        .into_iter()
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                } else {
                    crate::ai::tools::tools_in_group(g)
                        .into_iter()
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                };
                if members.is_empty() && (g == "config" || g == "sandboxes") {
                    result_parts.push(format!(
                        "The {g} tools are always available; no need to load them."
                    ));
                } else if members.is_empty() {
                    unknown.push(g.clone());
                } else {
                    result_parts.push(format!("Loaded group(s): {} → {}", g, members.join(", ")));
                    loaded.extend(members);
                }
            }
            // Persist into session state
            if let Some(sid) = session_id {
                with_sessions(sessions, |store| {
                    if let Some(entry) = store.get_mut(sid) {
                        for name in &loaded {
                            entry.loaded_tools.insert(name.clone());
                        }
                        entry.persistence.dirty = true;
                    }
                });
            }
            if !unknown.is_empty() {
                result_parts.push(format!(
                    "Unknown group(s): {} (valid groups: {}{})",
                    unknown.join(", "),
                    crate::ai::tools::deferred_catalog_text(),
                    crate::ai::dynamic_catalog_lines(&catalog.tools)
                ));
            }
            result_parts.push("They are now available; call them directly.".to_string());
            Ok(ToolCallOutcome::Result(result_parts.join(". ")))
        }

        CallKind::SpawnGhost {
            runbook,
            message,
            agent,
            host,
            ..
        } => 'arm: {
            if spawn_depth >= 2 {
                break 'arm Ok(ToolCallOutcome::Result(
                    "Delegation depth limit reached (max: coordinator + 1 level of specialists)."
                        .to_string(),
                ));
            }
            if ghost_policy.is_none() {
                let gated = ask_chat_approval(
                    call,
                    client,
                    session_id,
                    sessions,
                    human,
                    runbook,
                    agent.as_deref(),
                    host.as_deref(),
                    message,
                )
                .await;
                let gated = gated?;
                if let Err(outcome) = gated {
                    crate::daemon::utils::log_event(
                        "ghost_spawn_approval",
                        serde_json::json!({
                            "session": session_id.unwrap_or("-"),
                            "runbook": runbook,
                            "decision": "denied",
                        }),
                    );
                    break 'arm Ok(outcome);
                }
                crate::daemon::utils::log_event(
                    "ghost_spawn_approval",
                    serde_json::json!({
                        "session": session_id.unwrap_or("-"),
                        "runbook": runbook,
                        "decision": "approved",
                    }),
                );
            }
            knowledge::spawn_ghost(
                runbook,
                message,
                agent.as_deref(),
                host.as_deref(),
                ghost_policy.as_ref(),
                tool_policy.as_ref(),
                sessions,
                bus,
                spawn_depth,
                effective_parent_job_id.as_deref(),
            )
            .await
        }

        _ => anyhow::bail!(
            "{} is not one of the tool-set and delegation tools",
            call.tool_name()
        ),
    }
}

#[cfg(test)]
#[path = "dispatch_meta_gate_tests.rs"]
mod gate_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Request;

    fn spawn_ghost_call() -> PendingCall {
        PendingCall {
            id: "gs-1".to_string(),
            thought_signature: None,
            kind: CallKind::SpawnGhost {
                runbook: "rb06b".to_string(),
                message: "do the thing".to_string(),
                agent: None,
                host: None,
            },
        }
    }

    async fn run_spawn(approved: bool) -> ToolCallOutcome {
        let (_guard, _home) = crate::test_home();
        let (mut daemon_tx, client_rx) = tokio::io::duplex(64 * 1024);
        let (mut client_tx, daemon_rx) = tokio::io::duplex(64 * 1024);
        let mut daemon_rx = tokio::io::BufReader::new(daemon_rx);
        let mut client_rx = tokio::io::BufReader::new(client_rx);
        let sessions = SessionStore::new();
        let call = spawn_ghost_call();

        let daemon = async move {
            let mut client =
                crate::daemon::executor::client::StreamClient::new(&mut daemon_tx, &mut daemon_rx);
            dispatch(
                &call,
                &mut client,
                Some("chat-1"),
                &sessions,
                crate::bus::global(),
                &None,
                &None,
                0,
                &None,
                &crate::mcp::McpCatalog::default(),
                true,
            )
            .await
        };
        let client = async {
            let mut line = Vec::new();
            crate::ipc::read_bounded_line(&mut client_rx, &mut line, 1024 * 1024)
                .await
                .expect("read prompt");
            let resp: Response = serde_json::from_slice(&line).expect("parse prompt");
            match resp {
                Response::ApprovalPrompt(frame) => {
                    assert_eq!(frame.gate, "ghost_spawn");
                    assert_eq!(frame.session_offer.as_deref(), Some("rb06b"));
                    let answer = if approved {
                        crate::ipc::ApprovalAnswer::Once
                    } else {
                        crate::ipc::ApprovalAnswer::Deny
                    };
                    let reply = Request::ApprovalResponse {
                        id: frame.id,
                        answer,
                    };
                    use tokio::io::AsyncWriteExt;
                    client_tx
                        .write_all(
                            format!("{}\n", serde_json::to_string(&reply).unwrap()).as_bytes(),
                        )
                        .await
                        .unwrap();
                    client_tx.flush().await.unwrap();
                    drop(client_tx);
                    client_rx
                }
                other => panic!("expected ApprovalPrompt, got {other:?}"),
            }
        };
        let (outcome, client_rx) = tokio::join!(daemon, client);
        drop(client_rx);
        outcome.expect("dispatch must not error")
    }

    #[tokio::test]
    async fn spawn_ghost_from_chat_asks_first() {
        let outcome = run_spawn(false).await;
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("expected Result");
        };
        assert!(
            text.contains("denied"),
            "denied leg must name the denial, got: {text}"
        );
    }

    #[tokio::test]
    async fn approved_spawn_proceeds_to_load_the_runbook() {
        let outcome = run_spawn(true).await;
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("expected Result");
        };
        assert!(
            text.contains("Failed to load runbook"),
            "an approved spawn proceeds to spawn_ghost, got: {text}"
        );
    }

    #[tokio::test]
    async fn spawn_ghost_from_a_ghost_sends_no_prompt() {
        let (_guard, _home) = crate::test_home();
        let (daemon_tx, client_rx) = tokio::io::duplex(64 * 1024);
        let (_client_tx, daemon_rx) = tokio::io::duplex(64 * 1024);
        let mut daemon_tx = daemon_tx;
        let mut daemon_rx = tokio::io::BufReader::new(daemon_rx);
        let mut client_rx = tokio::io::BufReader::new(client_rx);
        let sessions = SessionStore::new();
        let policy = crate::daemon::policy::GhostPolicy::from_config(&crate::ipc::GhostConfig {
            spawn_depth: 1,
            ..Default::default()
        });
        let ghost_policy = Some(policy);

        let outcome = {
            let mut client =
                crate::daemon::executor::client::StreamClient::new(&mut daemon_tx, &mut daemon_rx);
            dispatch(
                &spawn_ghost_call(),
                &mut client,
                Some("gsid-1"),
                &sessions,
                crate::bus::global(),
                &ghost_policy,
                &None,
                1,
                &None,
                &crate::mcp::McpCatalog::default(),
                true,
            )
            .await
            .expect("dispatch must not error")
        };
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("expected Result");
        };
        assert!(
            text.contains("Failed to load runbook"),
            "a ghost caller spawns without asking, got: {text}"
        );
        drop(daemon_tx);
        let mut line = Vec::new();
        let n = crate::ipc::read_bounded_line(&mut client_rx, &mut line, 1024 * 1024)
            .await
            .expect("read after drop");
        assert_eq!(n, 0, "no prompt frame may reach the client");
    }

    #[tokio::test]
    async fn spawn_ghost_from_a_ghost_logs_no_approval_event() {
        let (_guard, home) = crate::test_home();
        let (daemon_tx, client_rx) = tokio::io::duplex(64 * 1024);
        let (_client_tx, daemon_rx) = tokio::io::duplex(64 * 1024);
        let mut daemon_tx = daemon_tx;
        let mut daemon_rx = tokio::io::BufReader::new(daemon_rx);
        let mut client_rx = tokio::io::BufReader::new(client_rx);
        let sessions = SessionStore::new();
        let policy = crate::daemon::policy::GhostPolicy::from_config(&crate::ipc::GhostConfig {
            spawn_depth: 1,
            ..Default::default()
        });
        let ghost_policy = Some(policy);

        let outcome = {
            let mut client =
                crate::daemon::executor::client::StreamClient::new(&mut daemon_tx, &mut daemon_rx);
            dispatch(
                &spawn_ghost_call(),
                &mut client,
                Some("gsid-1"),
                &sessions,
                crate::bus::global(),
                &ghost_policy,
                &None,
                1,
                &None,
                &crate::mcp::McpCatalog::default(),
                true,
            )
            .await
            .expect("dispatch must not error")
        };
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("expected Result");
        };
        assert!(
            text.contains("Failed to load runbook"),
            "a ghost caller spawns without asking, got: {text}"
        );
        drop(daemon_tx);
        let mut line = Vec::new();
        let n = crate::ipc::read_bounded_line(&mut client_rx, &mut line, 1024 * 1024)
            .await
            .expect("read after drop");
        assert_eq!(n, 0, "no prompt frame may reach the client");

        let mut saw_approval = false;
        crate::daemon::utils::for_each_event_between(None, None, &mut |v| {
            if v.get("event").and_then(|e| e.as_str()) == Some("ghost_spawn_approval") {
                saw_approval = true;
            }
        });
        assert!(
            !saw_approval,
            "a ghost caller must not log a ghost_spawn_approval event (home: {})",
            home.path().display()
        );
    }

    fn mcp_catalog() -> crate::mcp::McpCatalog {
        let entry = crate::config::McpServerEntry::default();
        let tools = [
            crate::mcp::McpToolInfo {
                name: "echo".to_string(),
                description: "Echo back".to_string(),
                input_schema: serde_json::json!({"type": "object", "properties": {}}),
                read_only_hint: None,
                destructive_hint: None,
            },
            crate::mcp::McpToolInfo {
                name: "fail".to_string(),
                description: "Always fails".to_string(),
                input_schema: serde_json::json!({"type": "object", "properties": {}}),
                read_only_hint: None,
                destructive_hint: None,
            },
        ];
        crate::mcp::McpCatalog::build(&[("srv", &entry, &tools)])
    }

    pub(super) async fn run_load_tools(
        groups: &[&str],
        catalog: &crate::mcp::McpCatalog,
    ) -> String {
        let (_guard, _home) = crate::test_home();
        let (daemon_tx, _client_rx) = tokio::io::duplex(64 * 1024);
        let (_client_tx, daemon_rx) = tokio::io::duplex(64 * 1024);
        let mut daemon_tx = daemon_tx;
        let mut daemon_rx = tokio::io::BufReader::new(daemon_rx);
        let sessions = SessionStore::new();
        crate::daemon::session::with_sessions(&sessions, |store| {
            store.insert(
                "chat-lt".to_string(),
                crate::daemon::SessionEntry::new_interactive(),
            );
        });
        let call = PendingCall {
            id: "lt-1".to_string(),
            thought_signature: None,
            kind: CallKind::LoadTools {
                groups: groups.iter().map(|g| (*g).to_string()).collect(),
            },
        };
        let mut client =
            crate::daemon::executor::client::StreamClient::new(&mut daemon_tx, &mut daemon_rx);
        let outcome = dispatch(
            &call,
            &mut client,
            Some("chat-lt"),
            &sessions,
            crate::bus::global(),
            &None,
            &None,
            0,
            &None,
            catalog,
            true,
        )
        .await
        .expect("dispatch must not error");
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("expected Result");
        };
        let loaded = crate::daemon::session::with_sessions(&sessions, |store| {
            store
                .get("chat-lt")
                .map(|e| e.loaded_tools.iter().cloned().collect::<Vec<_>>())
                .unwrap_or_default()
        });
        format!("{text}|loaded={loaded:?}")
    }

    #[tokio::test]
    async fn load_tools_loads_an_mcp_group() {
        let catalog = mcp_catalog();
        let text = run_load_tools(&["mcp:srv"], &catalog).await;
        assert!(
            text.contains("mcp__srv__echo") && text.contains("mcp__srv__fail"),
            "both mangled names must be named: {text}"
        );
        assert!(
            text.contains("|loaded=[")
                && text.contains("\"mcp__srv__echo\"")
                && text.contains("\"mcp__srv__fail\""),
            "both mangled names must be in loaded_tools: {text}"
        );
    }

    #[tokio::test]
    async fn an_unknown_mcp_group_lists_the_mcp_groups() {
        let catalog = mcp_catalog();
        let text = run_load_tools(&["mcp:nope"], &catalog).await;
        assert!(
            text.contains("mcp:nope"),
            "the unknown group must be reported: {text}"
        );
        assert!(
            text.contains("mcp:srv: mcp__srv__echo, mcp__srv__fail"),
            "the message must hold the mcp:srv line: {text}"
        );
        assert!(
            !text.contains("|loaded=[\"mcp__"),
            "nothing may be loaded: {text}"
        );
    }

    #[test]
    fn an_mcp_tool_result_carries_the_wire_name() {
        let mcp_call = PendingCall {
            id: "c1".to_string(),
            thought_signature: None,
            kind: CallKind::Mcp {
                name: "mcp__srv__echo".to_string(),
                arguments: serde_json::json!({}),
            },
        };
        let r = crate::daemon::stream::tool_result_for_tests(&mcp_call, "out".to_string());
        assert_eq!(r.tool_name, "mcp__srv__echo");
        let static_call = spawn_ghost_call();
        let r = crate::daemon::stream::tool_result_for_tests(&static_call, "out".to_string());
        assert_eq!(r.tool_name, "spawn_ghost_shell");
    }
}

#[cfg(test)]
mod core_group_tests {
    use super::tests::run_load_tools;

    /// Phase-06a: loading the now-core groups is not an error — the result
    /// says they are always available and any other group still loads beside
    /// them; a truly unknown group is still refused.
    #[tokio::test]
    async fn loading_a_core_group_is_not_an_error() {
        let catalog = crate::mcp::McpCatalog::default();
        let text = run_load_tools(&["config", "runs"], &catalog).await;
        assert!(
            text.contains("always available"),
            "the result must say the config tools are always available: {text}"
        );
        assert!(
            text.contains("runs"),
            "the runs group must still load: {text}"
        );
        assert!(
            !text.contains("Unknown group"),
            "config must not be refused: {text}"
        );

        let text = run_load_tools(&["sandboxes"], &catalog).await;
        assert!(
            text.contains("always available"),
            "the result must say the sandbox tools are always available: {text}"
        );

        let text = run_load_tools(&["nope"], &catalog).await;
        assert!(
            text.contains("Unknown group(s): nope"),
            "an unknown group is still refused: {text}"
        );
        assert!(
            text.contains("valid groups:") && text.contains("runs") && text.contains("skills"),
            "the refusal lists the valid groups: {text}"
        );
    }
}
