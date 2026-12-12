use super::super::{ToolCallOutcome, USER_PROMPT_TIMEOUT, reply_approval};
use super::{ArtifactCtx, track_artifact};
use crate::daemon::utils::log_event;
use crate::ipc::Response;

// ---------------------------------------------------------------------------
// Agents
// ---------------------------------------------------------------------------

pub struct CreateAgentArgs<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub description: &'a str,
    pub prompt: &'a str,
    pub model: Option<&'a str>,
    pub sandbox: Option<&'a str>,
    pub memory_namespace: &'a str,
    pub max_turns: Option<u32>,
    pub auto_approve_read_only: bool,
    pub auto_approve_scripts: &'a [String],
}

pub async fn create_agent<C>(
    args: CreateAgentArgs<'_>,
    artifact_ctx: &ArtifactCtx<'_>,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    let CreateAgentArgs {
        id,
        name,
        description,
        prompt,
        model,
        sandbox,
        memory_namespace,
        max_turns,
        auto_approve_read_only,
        auto_approve_scripts,
    } = args;
    if artifact_ctx.is_ghost {
        return Ok(ToolCallOutcome::Result(
            "Error: cannot create agents in a Ghost Shell (requires user approval).".to_string(),
        ));
    }
    let existing = crate::agents::load_agent(name).ok();
    let existing_content = existing
        .as_ref()
        .map(|c| toml::to_string_pretty(c).unwrap_or_default());

    let config_str = toml::to_string_pretty(&crate::agents::AgentConfig {
        name: name.to_string(),
        description: description.to_string(),
        prompt: prompt.to_string(),
        model: model.map(|s| s.to_string()),
        sandbox: sandbox.map(|s| s.to_string()),
        memory_namespace: memory_namespace.to_string(),
        max_turns,
        auto_approve_read_only,
        auto_approve_scripts: auto_approve_scripts.to_vec(),
        read_namespaces: Vec::new(),
        skills: Vec::new(),
        tools: None,
    })
    .unwrap_or_default();

    client
        .send(Response::ScriptWritePrompt {
            id: id.to_string(),
            script_name: format!("agents/{}", name),
            content: config_str.clone(),
            existing_content,
            agent: true,
        })
        .await?;

    let mut line = Vec::new();
    let read_result = tokio::time::timeout(USER_PROMPT_TIMEOUT, client.read_reply(&mut line)).await;
    if matches!(read_result, Ok(Ok(0))) {
        return Err(anyhow::anyhow!("EOF"));
    }
    let approved = match read_result {
        Ok(Ok(_)) => reply_approval(id, &line, "agent write"),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::InvalidData => {
            return Err(anyhow::anyhow!(
                "agent reply line too large ({e}); refusing the prompt and ending the turn"
            ));
        }
        _ => false,
    };

    if approved {
        let config = crate::agents::AgentConfig {
            name: name.to_string(),
            description: description.to_string(),
            prompt: prompt.to_string(),
            model: model.map(|s| s.to_string()),
            sandbox: sandbox.map(|s| s.to_string()),
            memory_namespace: memory_namespace.to_string(),
            max_turns,
            auto_approve_read_only,
            auto_approve_scripts: auto_approve_scripts.to_vec(),
            read_namespaces: Vec::new(),
            skills: Vec::new(),
            tools: None,
        };
        match crate::agents::save_agent(&config) {
            Ok(()) => {
                track_artifact(artifact_ctx, "agent", name);
                log_event(
                    "agent_write",
                    serde_json::json!({
                        "session": artifact_ctx.session_id.unwrap_or("-"),
                        "agent": name,
                    }),
                );
                Ok(ToolCallOutcome::Result(format!(
                    "Agent '{}' created at ~/.daemoneye/agents/{}/config.toml",
                    name, name
                )))
            }
            Err(e) => Ok(ToolCallOutcome::Result(format!(
                "Failed to create agent '{}': {}",
                name, e
            ))),
        }
    } else {
        Ok(ToolCallOutcome::Result(
            "Agent creation denied by user".to_string(),
        ))
    }
}

pub fn read_agent(name: &str) -> String {
    match crate::agents::load_agent(name) {
        Ok(cfg) => {
            let mut out = format!("Agent: {}\n", cfg.name);
            out.push_str(&format!("  description: {}\n", cfg.description));
            out.push_str(&format!(
                "  model: {}\n",
                cfg.model.as_deref().unwrap_or("(default)")
            ));
            out.push_str(&format!(
                "  sandbox: {}\n",
                cfg.sandbox.as_deref().unwrap_or("(default profile)")
            ));
            out.push_str(&format!("  memory_namespace: {}\n", cfg.memory_namespace));
            if let Some(t) = cfg.max_turns {
                out.push_str(&format!("  max_turns: {}\n", t));
            }
            out.push_str(&format!(
                "  auto_approve_read_only: {}\n",
                cfg.auto_approve_read_only
            ));
            if !cfg.auto_approve_scripts.is_empty() {
                out.push_str("  auto_approve_scripts:\n");
                for s in &cfg.auto_approve_scripts {
                    out.push_str(&format!("    - {}\n", s));
                }
            }
            if !cfg.prompt.is_empty() {
                out.push_str(&format!("\n  prompt:\n{}\n", cfg.prompt));
            }
            if let Some(briefing) = crate::daemon::briefing::read_briefing(name) {
                out.push_str("\n## Briefing (from previous run)\n");
                out.push_str(&briefing);
                out.push('\n');
            }
            out
        }
        Err(e) => format!("Error reading agent '{}': {}", name, e),
    }
}

pub async fn list_agents_tool() -> anyhow::Result<ToolCallOutcome> {
    let agents = crate::agents::list_agents()?;
    let count = agents.len();
    if count == 0 {
        Ok(ToolCallOutcome::Result(
            "No agents defined. Use create_agent to create one.".to_string(),
        ))
    } else {
        let mut out = format!("{} agent(s):\n", count);
        for a in &agents {
            let model = a.model.as_deref().unwrap_or("(default)");
            let sandbox = a.sandbox.as_deref().unwrap_or("(default profile)");
            out.push_str(&format!(
                "  {} (model: {}, sandbox: {}) — {}\n",
                a.name, model, sandbox, a.description
            ));
        }
        Ok(ToolCallOutcome::Result(out))
    }
}

pub async fn delete_agent<C>(
    id: &str,
    name: &str,
    is_ghost: bool,
    session_id: Option<&str>,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    if is_ghost {
        return Ok(ToolCallOutcome::Result(
            "Error: cannot delete agents in a Ghost Shell (requires user approval).".to_string(),
        ));
    }
    client
        .send(Response::ScriptDeletePrompt {
            id: id.to_string(),
            script_name: format!("agent: {}", name),
            agent: true,
        })
        .await?;

    let mut line = Vec::new();
    let read_result = tokio::time::timeout(USER_PROMPT_TIMEOUT, client.read_reply(&mut line)).await;
    if matches!(read_result, Ok(Ok(0))) {
        return Err(anyhow::anyhow!("EOF"));
    }
    let approved = match read_result {
        Ok(Ok(_)) => reply_approval(id, &line, "agent delete"),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::InvalidData => {
            return Err(anyhow::anyhow!(
                "agent reply line too large ({e}); refusing the prompt and ending the turn"
            ));
        }
        _ => false,
    };

    if approved {
        match crate::agents::delete_agent(name) {
            Ok(()) => {
                log::info!("Agent '{}' deleted", name);
                log_event(
                    "agent_delete",
                    serde_json::json!({ "session": session_id.unwrap_or("-"), "agent": name }),
                );
                Ok(ToolCallOutcome::Result(format!("Agent '{}' deleted", name)))
            }
            Err(e) => Ok(ToolCallOutcome::Result(format!(
                "Failed to delete agent '{}': {}",
                name, e
            ))),
        }
    } else {
        Ok(ToolCallOutcome::Result(
            "Agent deletion denied by user".to_string(),
        ))
    }
}

// ---------------------------------------------------------------------------
// Await agent result (G5 — Agent-to-Agent Delegation)
// ---------------------------------------------------------------------------

pub async fn await_agent_result(
    job_id: &str,
    agent_name: &str,
    timeout_secs: u64,
    _namespaces: &[&str],
) -> anyhow::Result<ToolCallOutcome> {
    const MAX_TIMEOUT_SECS: u64 = 3600;
    let capped_secs = timeout_secs.min(MAX_TIMEOUT_SECS);
    let deadline = tokio::time::Duration::from_secs(capped_secs);
    let poll_interval = tokio::time::Duration::from_secs(2);

    if let Err(e) = crate::agents::validate_agent_name(agent_name) {
        return Ok(ToolCallOutcome::Result(format!(
            "Error: invalid agent_name: {}",
            e
        )));
    }
    if let Err(e) = crate::agents::mailbox::validate_job_id(job_id) {
        return Ok(ToolCallOutcome::Result(format!(
            "Error: invalid job_id: {}",
            e
        )));
    }

    let result = tokio::time::timeout(deadline, async {
        loop {
            match crate::agents::mailbox::read_mailbox(agent_name, job_id) {
                Ok(Some(entry)) => {
                    if entry.status != crate::agents::mailbox::MailboxStatus::Pending {
                        return Ok(entry);
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    return Err(format!("Error reading mailbox: {}", e));
                }
            }
            tokio::time::sleep(poll_interval).await;
        }
    })
    .await;

    match result {
        Ok(Ok(entry)) => Ok(ToolCallOutcome::Result(
            serde_json::to_string_pretty(&entry).unwrap_or_else(|_| {
                format!("job_id: {}, status: {:?}", entry.job_id, entry.status)
            }),
        )),
        Ok(Err(e)) => Ok(ToolCallOutcome::Result(format!("Error: {}", e))),
        Err(_) => Ok(ToolCallOutcome::Result(format!(
            "Error: await_agent_result timed out after {} seconds for job_id: {}",
            capped_secs, job_id
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::{TmpHome, with_home};
    use super::*;
    use crate::ipc::Request;

    #[test]
    fn read_agent_missing_reports_error() {
        let tmp = TmpHome::new();
        with_home(&tmp, || {
            let out = read_agent("nonexistent-agent");
            assert!(
                out.starts_with("Error reading agent 'nonexistent-agent':"),
                "got: {out}"
            );
        });
    }

    #[test]
    fn save_then_read_agent_round_trips() {
        let tmp = TmpHome::new();
        with_home(&tmp, || {
            crate::agents::save_agent(&crate::agents::AgentConfig {
                name: "test-agent".to_string(),
                description: "A test agent".to_string(),
                prompt: "You are a test agent".to_string(),
                model: None,
                sandbox: None,
                memory_namespace: "test-agent".to_string(),
                max_turns: None,
                auto_approve_read_only: false,
                auto_approve_scripts: Vec::new(),
                read_namespaces: Vec::new(),
                skills: Vec::new(),
                tools: None,
            })
            .unwrap();

            let out = read_agent("test-agent");
            assert!(out.starts_with("Agent: test-agent\n"), "got: {out}");
            assert!(out.contains("A test agent"), "got: {out}");
        });
    }

    #[test]
    fn list_agents_tool_empty_reports_none() {
        let tmp = TmpHome::new();
        with_home(&tmp, || {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let out = rt.block_on(async { list_agents_tool().await.unwrap() });
            match out {
                ToolCallOutcome::Result(s) => {
                    assert!(s.contains("No agents defined"), "got: {s}")
                }
                ToolCallOutcome::UserMessage(_) => {
                    panic!("unexpected UserMessage outcome")
                }
                ToolCallOutcome::SpawnGhostSession { .. } => {
                    panic!("unexpected SpawnGhostSession outcome")
                }
            }
        });
    }

    #[test]
    fn delete_agent_refuses_in_ghost_shell() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let out = rt.block_on(async {
            delete_agent(
                "id1",
                "some-agent",
                true,
                None,
                &mut crate::daemon::executor::client::NoClient,
            )
            .await
            .unwrap()
        });
        match out {
            ToolCallOutcome::Result(s) => {
                assert!(
                    s.contains("cannot delete agents in a Ghost Shell"),
                    "got: {s}"
                )
            }
            ToolCallOutcome::UserMessage(_) => {
                panic!("unexpected UserMessage outcome")
            }
            ToolCallOutcome::SpawnGhostSession { .. } => {
                panic!("unexpected SpawnGhostSession outcome")
            }
        }
    }

    #[test]
    fn mailbox_name_traversal_agent_refused() {
        let tmp = TmpHome::new();
        with_home(&tmp, || {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let out = rt.block_on(async {
                await_agent_result("job-1", "../evil-agent", 1, &[])
                    .await
                    .unwrap()
            });
            match out {
                ToolCallOutcome::Result(s) => assert!(
                    s.starts_with("Error: invalid agent_name:"),
                    "a model-supplied agent_name that escapes the mailbox root \
                     must be refused without polling: got: {s}"
                ),
                ToolCallOutcome::UserMessage(_) => panic!("unexpected UserMessage outcome"),
                ToolCallOutcome::SpawnGhostSession { .. } => {
                    panic!("unexpected SpawnGhostSession outcome")
                }
            }
        });
    }

    #[test]
    fn mailbox_name_traversal_job_refused() {
        let tmp = TmpHome::new();
        with_home(&tmp, || {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let out = rt.block_on(async {
                await_agent_result("../evil-job", "test-agent", 1, &[])
                    .await
                    .unwrap()
            });
            match out {
                ToolCallOutcome::Result(s) => assert!(
                    s.starts_with("Error: invalid job_id:"),
                    "a model-supplied job_id that escapes the mailbox root must be \
                     refused without polling: got: {s}"
                ),
                ToolCallOutcome::UserMessage(_) => panic!("unexpected UserMessage outcome"),
                ToolCallOutcome::SpawnGhostSession { .. } => {
                    panic!("unexpected SpawnGhostSession outcome")
                }
            }
        });
    }

    async fn approved_create_agent(name: &str, session_id: Option<&str>) -> ToolCallOutcome {
        let store: &'static crate::daemon::session::SessionStore =
            Box::leak(Box::new(crate::daemon::session::SessionStore::new()));
        let ns: &[&str] = &["global"];
        let ctx = ArtifactCtx {
            session_id,
            sessions: store,
            saved_name: None,
            turn_count: 0,
            is_ghost: false,
            namespaces: ns,
        };
        let args = CreateAgentArgs {
            id: "c1",
            name,
            description: "test agent",
            prompt: "do things",
            model: None,
            sandbox: None,
            memory_namespace: "global",
            max_turns: None,
            auto_approve_read_only: false,
            auto_approve_scripts: &[],
        };
        let reply = serde_json::to_string(&Request::ScriptWriteResponse {
            id: "c1".to_string(),
            approved: true,
        })
        .expect("reply serialises");
        let mut reader =
            tokio::io::BufReader::new(std::io::Cursor::new(format!("{reply}\n").into_bytes()));
        let mut out = Vec::new();
        let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
        create_agent(args, &ctx, &mut client)
            .await
            .expect("approved create returns Ok")
    }

    fn count_agent_write_events() -> usize {
        let mut found = 0;
        crate::events::for_each_event_between(None, None, &mut |v| {
            if v.get("event").and_then(|e| e.as_str()) == Some("agent_write") {
                found += 1;
            }
        });
        found
    }

    #[tokio::test]
    async fn create_agent_logs_agent_write() {
        let (_home, _dir) = crate::test_home();
        let out = approved_create_agent("logged-agent", Some("sess-7")).await;
        let ToolCallOutcome::Result(msg) = out else {
            panic!("expected Result outcome");
        };
        assert!(msg.contains("created at"), "success text: {msg}");

        let mut records: Vec<serde_json::Value> = Vec::new();
        crate::events::for_each_event_between(None, None, &mut |v| {
            if v.get("event").and_then(|e| e.as_str()) == Some("agent_write") {
                records.push(v.clone());
            }
        });
        assert_eq!(records.len(), 1, "exactly one agent_write record");
        assert_eq!(
            records[0].get("agent").and_then(|a| a.as_str()),
            Some("logged-agent"),
            "the record names the agent"
        );
        assert_eq!(
            records[0].get("session").and_then(|s| s.as_str()),
            Some("sess-7"),
            "the record carries the session id"
        );
    }

    #[tokio::test]
    async fn create_agent_denied_logs_no_event() {
        let (_home, _dir) = crate::test_home();
        let store: &'static crate::daemon::session::SessionStore =
            Box::leak(Box::new(crate::daemon::session::SessionStore::new()));
        let ns: &[&str] = &["global"];
        let ctx = ArtifactCtx {
            session_id: None,
            sessions: store,
            saved_name: None,
            turn_count: 0,
            is_ghost: false,
            namespaces: ns,
        };
        let args = CreateAgentArgs {
            id: "c1",
            name: "denied-agent",
            description: "test agent",
            prompt: "do things",
            model: None,
            sandbox: None,
            memory_namespace: "global",
            max_turns: None,
            auto_approve_read_only: false,
            auto_approve_scripts: &[],
        };
        let reply = serde_json::to_string(&Request::ScriptWriteResponse {
            id: "c1".to_string(),
            approved: false,
        })
        .expect("reply serialises");
        let mut reader =
            tokio::io::BufReader::new(std::io::Cursor::new(format!("{reply}\n").into_bytes()));
        let mut out = Vec::new();
        let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
        let out = create_agent(args, &ctx, &mut client)
            .await
            .expect("denied create returns Ok");
        let ToolCallOutcome::Result(msg) = out else {
            panic!("expected Result outcome");
        };
        assert!(msg.contains("denied"), "denial text: {msg}");
        assert_eq!(count_agent_write_events(), 0, "a denied save logs no event");
    }
}
