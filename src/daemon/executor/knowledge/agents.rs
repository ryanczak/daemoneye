use super::super::ToolCallOutcome;
use super::artifact_gate::{Asker, ask, gate_call, writer_diff};
use super::{ArtifactCtx, track_artifact};
use crate::daemon::approval::gate::Gate;
use crate::daemon::session::{SessionStore, with_sessions};
use crate::daemon::utils::log_event;
use anyhow::Context as _;

// ---------------------------------------------------------------------------
// Agents
// ---------------------------------------------------------------------------

pub struct CreateAgentArgs<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub description: Option<&'a str>,
    pub prompt: Option<&'a str>,
    pub model: Option<&'a str>,
    pub sandbox: Option<&'a str>,
    pub memory_namespace: Option<&'a str>,
    pub max_turns: Option<u32>,
    pub auto_approve_read_only: Option<bool>,
    pub auto_approve_scripts: Option<&'a [String]>,
    pub read_namespaces: Option<&'a [String]>,
    pub skills: Option<&'a [String]>,
    pub tools_allow: Option<&'a [String]>,
    pub tools_deny: Option<&'a [String]>,
}

pub async fn create_agent<C>(
    args: CreateAgentArgs<'_>,
    artifact_ctx: &ArtifactCtx<'_>,
    sessions: &SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    let (id, name) = (args.id, args.name);
    if artifact_ctx.is_ghost {
        return Ok(ToolCallOutcome::Result(
            "Error: cannot create agents in a Ghost Shell (requires user approval).".to_string(),
        ));
    }
    if let Err(e) = crate::agents::validate_agent_name(name) {
        return Ok(ToolCallOutcome::Result(format!("Error: {e}")));
    }

    let config_path = crate::agents::config_path(name);
    let existing_text = match std::fs::read_to_string(&config_path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            return Ok(ToolCallOutcome::Result(format!(
                "Error: cannot read {}: {e}",
                config_path.display()
            )));
        }
    };
    let given = merge_fields(&args);
    let plan = match plan_agent_write(name, &config_path, existing_text.as_deref(), &given) {
        Ok(Some(plan)) => plan,
        Ok(None) => {
            return Ok(ToolCallOutcome::Result(format!(
                "Agent '{name}' updated: nothing changed"
            )));
        }
        Err(refusal) => return Ok(ToolCallOutcome::Result(refusal)),
    };

    let label = format!("~/.daemoneye/agents/{name}/config.toml");
    let who = Asker {
        id,
        session_id: artifact_ctx.session_id,
        human,
    };
    let mut call = gate_call(
        who,
        "create_agent",
        Gate::Agents,
        name,
        "Write agent",
        name,
        label.clone(),
    );
    call.diff = writer_diff(&label, existing_text.as_deref(), plan.text());
    if let Err(outcome) = ask(&call, sessions, client).await? {
        return Ok(outcome);
    }

    let write_result = match &plan {
        AgentPlan::Create { config, .. } => crate::agents::save_agent(config),
        AgentPlan::Update { candidate, .. } => write_candidate_atomically(&config_path, candidate),
    };
    match write_result {
        Ok(()) => {
            track_artifact(artifact_ctx, "agent", name);
            log_event(
                "agent_write",
                serde_json::json!({
                    "session": artifact_ctx.session_id.unwrap_or("-"),
                    "agent": name,
                    "op": plan.op(),
                }),
            );
            Ok(ToolCallOutcome::Result(match &plan {
                AgentPlan::Update { changed, .. } => {
                    format!("Agent '{}' updated: {}", name, changed.join(", "))
                }
                AgentPlan::Create { .. } => format!(
                    "Agent '{}' created at ~/.daemoneye/agents/{}/config.toml",
                    name, name
                ),
            }))
        }
        Err(e) => Ok(ToolCallOutcome::Result(format!(
            "Failed to write agent '{}': {}",
            name, e
        ))),
    }
}

/// What a `create_agent` call writes, decided before any prompt.
enum AgentPlan {
    /// A new agent: the config `save_agent` writes, and its text for the panel.
    Create {
        config: Box<crate::agents::AgentConfig>,
        text: String,
    },
    /// An existing agent: the merged candidate, written exactly as shown,
    /// and the names of the fields it changes.
    Update {
        candidate: String,
        changed: Vec<&'static str>,
    },
}

impl AgentPlan {
    /// The text the approval panel shows and the write lands.
    fn text(&self) -> &str {
        match self {
            AgentPlan::Create { text, .. } => text,
            AgentPlan::Update { candidate, .. } => candidate,
        }
    }

    /// The `agent_write` event's `op`.
    fn op(&self) -> &'static str {
        match self {
            AgentPlan::Create { .. } => "create",
            AgentPlan::Update { .. } => "update",
        }
    }
}

/// The call's fields as the merge takes them: omitted stays `None`, and a
/// `model` or `sandbox` given as `""` becomes `Some(None)` (clear the key).
fn merge_fields(args: &CreateAgentArgs<'_>) -> crate::agents::MergeFields {
    let clearable = |v: Option<&str>| v.map(|v| (!v.is_empty()).then(|| v.to_string()));
    crate::agents::MergeFields {
        description: args.description.map(String::from),
        prompt: args.prompt.map(String::from),
        model: clearable(args.model),
        sandbox: clearable(args.sandbox),
        memory_namespace: args.memory_namespace.map(String::from),
        max_turns: args.max_turns,
        auto_approve_read_only: args.auto_approve_read_only,
        auto_approve_scripts: args.auto_approve_scripts.map(<[String]>::to_vec),
        read_namespaces: args.read_namespaces.map(<[String]>::to_vec),
        skills: args.skills.map(<[String]>::to_vec),
        tools_allow: args.tools_allow.map(<[String]>::to_vec),
        tools_deny: args.tools_deny.map(<[String]>::to_vec),
    }
}

/// Decide what the call writes: `Ok(None)` when an existing agent would not
/// change, `Err` with the refusal text (sent with no prompt).
fn plan_agent_write(
    name: &str,
    path: &std::path::Path,
    existing: Option<&str>,
    given: &crate::agents::MergeFields,
) -> Result<Option<AgentPlan>, String> {
    crate::agents::edit::check_tools(given).map_err(|e| format!("Error: {e:#}"))?;
    let Some(current) = existing else {
        return plan_new_agent(name, given).map(Some);
    };
    let refused = |e: &dyn std::fmt::Display| format!("Error: cannot update agent '{name}': {e}");
    if let Err(e) = toml::from_str::<crate::agents::AgentConfig>(current) {
        return Err(refused(&format_args!(
            "{} does not parse as an agent config: {e}",
            path.display()
        )));
    }
    let (candidate, changed) =
        crate::agents::merge(current, given).map_err(|e| refused(&format_args!("{e:#}")))?;
    if changed.is_empty() {
        return Ok(None);
    }
    crate::agents::validate_agent_config_text(&candidate)
        .map_err(|e| refused(&format_args!("{e:#}")))?;
    Ok(Some(AgentPlan::Update { candidate, changed }))
}

/// A new agent: `description` and `prompt` are required; the config is
/// validated as `save_agent` will, and rendered for the panel.
fn plan_new_agent(name: &str, given: &crate::agents::MergeFields) -> Result<AgentPlan, String> {
    let missing = |arg: &str| {
        format!(
            "Error: creating an agent requires '{arg}' (the agent does not exist yet; it must be given on a create)."
        )
    };
    let description = given
        .description
        .clone()
        .ok_or_else(|| missing("description"))?;
    let prompt = given.prompt.clone().ok_or_else(|| missing("prompt"))?;
    let config = crate::agents::AgentConfig {
        name: name.to_string(),
        description,
        prompt,
        model: given.model.clone().flatten(),
        sandbox: given.sandbox.clone().flatten(),
        memory_namespace: given.memory_namespace.clone().unwrap_or_default(),
        max_turns: given.max_turns,
        auto_approve_read_only: given.auto_approve_read_only.unwrap_or(false),
        auto_approve_scripts: given.auto_approve_scripts.clone().unwrap_or_default(),
        read_namespaces: given.read_namespaces.clone().unwrap_or_default(),
        skills: given.skills.clone().unwrap_or_default(),
        tools: crate::agents::edit::tools_policy(given),
    };
    let refused = |e: &dyn std::fmt::Display| format!("Error: cannot create agent '{name}': {e}");
    crate::agents::validate_agent_config(&config).map_err(|e| refused(&format_args!("{e:#}")))?;
    let text = toml::to_string_pretty(&config).map_err(|e| refused(&e))?;
    Ok(AgentPlan::Create {
        config: Box::new(config),
        text,
    })
}

/// Write the candidate text over `path` atomically: temp file, fsync,
/// rename — the same sequence `save_agent` uses, but with the exact text
/// the approval panel showed.
fn write_candidate_atomically(path: &std::path::Path, text: &str) -> anyhow::Result<()> {
    use std::io::Write;
    let dir = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("agent config path has no parent: {}", path.display()))?;
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("toml.tmp");
    {
        let mut file =
            std::fs::File::create(&tmp).with_context(|| format!("writing {}", tmp.display()))?;
        file.write_all(text.as_bytes())
            .with_context(|| format!("writing {}", tmp.display()))?;
        file.sync_all()
            .with_context(|| format!("syncing {}", tmp.display()))?;
    }
    std::fs::rename(&tmp, path)
        .with_context(|| format!("renaming {} → {}", tmp.display(), path.display()))?;
    Ok(())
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
    sessions: &SessionStore,
    human: bool,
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
    let who = Asker {
        id,
        session_id,
        human,
    };
    let label = format!("~/.daemoneye/agents/{name}/config.toml");
    let call = gate_call(
        who,
        "delete_agent",
        Gate::Deletes,
        "agent",
        "Delete agent",
        name,
        label,
    );
    if let Err(outcome) = ask(&call, sessions, client).await? {
        return Ok(outcome);
    }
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
}

// ---------------------------------------------------------------------------
// Await agent result (G5 — Agent-to-Agent Delegation)
// ---------------------------------------------------------------------------

pub async fn await_agent_result(
    job_id: &str,
    agent_name: &str,
    timeout_secs: u64,
    _namespaces: &[&str],
    sessions: &SessionStore,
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
                        return Ok((entry, None::<String>));
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    return Err(format!("Error reading mailbox: {}", e));
                }
            }
            // The named agent's mailbox may not be the one the job wrote:
            // a runbook's `agent:` frontmatter wins over the tool argument,
            // so the ghost ran as another agent. Find the agent whose
            // mailbox holds the job's file (`write_mailbox_on_exit` writes
            // it there on exit, session live or evicted) and read it under
            // that name.
            if let Some(found) = crate::agents::mailbox::find_job_agent(job_id)
                .ok()
                .flatten()
                .filter(|found| found != agent_name)
                && let Some(entry) = read_under_job_agent(&found, job_id)
            {
                return Ok((entry, Some(found)));
            }
            // The daemon's own answer to "can this job ever produce a
            // result": only a positively identified interactive session is
            // refused. Absence, or any store error, keeps polling — a live
            // ghost without a finished mailbox can still publish, and an
            // absent session does not prove impossibility. A finished
            // mailbox can outlive its ghost session, which is why this sits
            // after the mailbox lookups above.
            if let Some(message) = interactive_job_refusal(sessions, job_id) {
                return Err(message);
            }
            tokio::time::sleep(poll_interval).await;
        }
    })
    .await;

    match result {
        Ok(Ok((entry, holder))) => Ok(mailbox_outcome(entry, holder, agent_name)),
        Ok(Err(e)) => Ok(ToolCallOutcome::Result(format!("Error: {}", e))),
        Err(_) => Ok(ToolCallOutcome::Result(format!(
            "Error: await_agent_result timed out after {} seconds for job_id: {}",
            capped_secs, job_id
        ))),
    }
}

fn mailbox_outcome(
    entry: crate::agents::mailbox::MailboxResult,
    holder: Option<String>,
    agent_name: &str,
) -> ToolCallOutcome {
    let mut text = serde_json::to_string_pretty(&entry)
        .unwrap_or_else(|_| format!("job_id: {}, status: {:?}", entry.job_id, entry.status));
    if let Some(agent) = holder {
        text = format!(
            "Note: the result was found in agent '{agent}'s mailbox, not '{agent_name}'s.\n{text}"
        );
    }
    ToolCallOutcome::Result(text)
}

/// The daemon's own answer to "can this job ever produce a result": the
/// session store positively identifies the job as an interactive session.
/// Absence, or any store error, stays `None` — only a known interactive
/// session can be refused without a wait.
fn interactive_job_refusal(sessions: &SessionStore, job_id: &str) -> Option<String> {
    let interactive = with_sessions(sessions, |store| {
        store.get(job_id).map(|e| !e.is_ghost()).unwrap_or_default()
    });
    interactive.then(|| {
        format!(
            "job_id '{}' is not a ghost shell; it is a live interactive \
             session and cannot produce an awaitable result.",
            job_id
        )
    })
}

/// Read a job's mailbox entry under the agent it actually ran as. The
/// agent name is validated before any path is built, so a name read from
/// a session or a directory cannot leave `agents/`. Pending entries stay
/// unread — the loop keeps polling until the ghost finishes.
fn read_under_job_agent(
    agent: &str,
    job_id: &str,
) -> Option<crate::agents::mailbox::MailboxResult> {
    if crate::agents::validate_agent_name(agent).is_err() {
        return None;
    }
    match crate::agents::mailbox::read_mailbox(agent, job_id) {
        Ok(Some(entry)) if entry.status != crate::agents::mailbox::MailboxStatus::Pending => {
            Some(entry)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::{TmpHome, with_home};
    use super::*;
    use crate::daemon::session::SessionEntry;
    use crate::ipc::{ApprovalAnswer, Request, Response};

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
                &crate::daemon::session::SessionStore::new(),
                true,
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
                await_agent_result("job-1", "../evil-agent", 1, &[], &SessionStore::new())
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
                await_agent_result("../evil-job", "test-agent", 1, &[], &SessionStore::new())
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
            description: Some("test agent"),
            prompt: Some("do things"),
            model: None,
            sandbox: None,
            memory_namespace: Some("global"),
            max_turns: None,
            auto_approve_read_only: Some(false),
            auto_approve_scripts: Some(&[]),
            read_namespaces: None,
            skills: None,
            tools_allow: None,
            tools_deny: None,
        };
        let reply = serde_json::to_string(&Request::ApprovalResponse {
            id: "c1".to_string(),
            answer: ApprovalAnswer::Once,
        })
        .expect("reply serialises");
        let mut reader =
            tokio::io::BufReader::new(std::io::Cursor::new(format!("{reply}\n").into_bytes()));
        let mut out = Vec::new();
        let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
        create_agent(args, &ctx, ctx.sessions, true, &mut client)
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
            description: Some("test agent"),
            prompt: Some("do things"),
            model: None,
            sandbox: None,
            memory_namespace: Some("global"),
            max_turns: None,
            auto_approve_read_only: Some(false),
            auto_approve_scripts: Some(&[]),
            read_namespaces: None,
            skills: None,
            tools_allow: None,
            tools_deny: None,
        };
        let reply = serde_json::to_string(&Request::ApprovalResponse {
            id: "c1".to_string(),
            answer: ApprovalAnswer::Deny,
        })
        .expect("reply serialises");
        let mut reader =
            tokio::io::BufReader::new(std::io::Cursor::new(format!("{reply}\n").into_bytes()));
        let mut out = Vec::new();
        let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
        let out = create_agent(args, &ctx, ctx.sessions, true, &mut client)
            .await
            .expect("denied create returns Ok");
        let ToolCallOutcome::Result(msg) = out else {
            panic!("expected Result outcome");
        };
        assert!(msg.contains("denied"), "denial text: {msg}");
        assert_eq!(count_agent_write_events(), 0, "a denied save logs no event");
    }

    // -- phase 02: agent-merge ------------------------------------------------

    const RICH_AGENT: &str = "\
# A rich agent
name = \"rich\"
description = \"Old description\"
prompt = \"Old prompt\"
model = \"haiku\"
memory_namespace = \"rich\"
read_namespaces = [\"global\"]
skills = [\"k8s\"]
auto_approve_scripts = []

[tools]
allow = [\"read_agent\"]
";

    fn write_rich_agent() -> std::path::PathBuf {
        let dir = crate::config::agent_dir("rich");
        std::fs::create_dir_all(&dir).expect("agent dir");
        let path = dir.join("config.toml");
        std::fs::write(&path, RICH_AGENT).expect("agent file");
        path
    }

    fn ctx_with_session(session_id: Option<&'static str>) -> ArtifactCtx<'static> {
        let store: &'static crate::daemon::session::SessionStore =
            Box::leak(Box::new(crate::daemon::session::SessionStore::new()));
        let ns: &[&str] = &["global"];
        ArtifactCtx {
            session_id,
            sessions: store,
            saved_name: None,
            turn_count: 0,
            is_ghost: false,
            namespaces: ns,
        }
    }

    /// Runs `create_agent` against a `StreamClient` whose wire output is
    /// captured in `out`, with the given reply preloaded.
    async fn run_create_agent(
        args: CreateAgentArgs<'_>,
        approved: bool,
        out: &mut Vec<u8>,
    ) -> ToolCallOutcome {
        let ctx = ctx_with_session(Some("sess-9"));
        let reply = serde_json::to_string(&Request::ApprovalResponse {
            id: "c1".to_string(),
            answer: if approved {
                ApprovalAnswer::Once
            } else {
                ApprovalAnswer::Deny
            },
        })
        .expect("reply serialises");
        let mut reader =
            tokio::io::BufReader::new(std::io::Cursor::new(format!("{reply}\n").into_bytes()));
        let mut client = crate::daemon::executor::client::StreamClient::new(out, &mut reader);
        create_agent(args, &ctx, ctx.sessions, true, &mut client)
            .await
            .expect("create_agent returns Ok")
    }

    /// The frames the client sent, parsed as `Response`s.
    fn sent_frames(out: &[u8]) -> Vec<Response> {
        std::str::from_utf8(out)
            .expect("wire output is UTF-8")
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("a Response frame"))
            .collect()
    }

    #[tokio::test]
    async fn create_agent_update_keeps_unexposed_fields() {
        let (_home, _dir) = crate::test_home();
        let path = write_rich_agent();
        let mut out = Vec::new();
        let args = CreateAgentArgs {
            id: "c1",
            name: "rich",
            description: None,
            prompt: None,
            model: Some("sonnet"),
            sandbox: None,
            memory_namespace: None,
            max_turns: None,
            auto_approve_read_only: None,
            auto_approve_scripts: None,
            read_namespaces: None,
            skills: None,
            tools_allow: None,
            tools_deny: None,
        };
        let outcome = run_create_agent(args, true, &mut out).await;
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result outcome");
        };
        assert!(
            msg.starts_with("Agent 'rich' updated: model"),
            "the result names the changed field: {msg}"
        );

        let text = std::fs::read_to_string(&path).expect("the file still exists");
        let parsed: crate::agents::AgentConfig =
            toml::from_str(&text).expect("the written file parses");
        assert_eq!(parsed.model.as_deref(), Some("sonnet"), "the model changed");
        assert_eq!(
            parsed.read_namespaces,
            vec!["global"],
            "read_namespaces kept"
        );
        assert_eq!(parsed.skills, vec!["k8s"], "skills kept");
        let tools = parsed.tools.expect("the [tools] table is kept");
        assert_eq!(tools.allow, Some(vec!["read_agent".to_string()]));
        assert!(
            text.contains("# A rich agent"),
            "the comment survives: {text}"
        );
    }

    #[tokio::test]
    async fn create_agent_preview_shows_the_file_text() {
        let (_home, _dir) = crate::test_home();
        let path = write_rich_agent();
        let on_disk = std::fs::read_to_string(&path).expect("read");
        let mut out = Vec::new();
        let args = CreateAgentArgs {
            id: "c1",
            name: "rich",
            description: None,
            prompt: None,
            model: Some("sonnet"),
            sandbox: None,
            memory_namespace: None,
            max_turns: None,
            auto_approve_read_only: None,
            auto_approve_scripts: None,
            read_namespaces: None,
            skills: None,
            tools_allow: None,
            tools_deny: None,
        };
        let _ = run_create_agent(args, false, &mut out).await;
        let frames = sent_frames(&out);
        let [Response::ApprovalPrompt(frame)] = frames.as_slice() else {
            panic!("one ApprovalPrompt frame was sent; frames: {frames:?}");
        };
        assert_eq!(frame.gate, "agents", "the agents gate asks");
        let diff = frame.diff.as_deref().expect("the panel carries a diff");
        assert!(
            diff.contains("-model = \"haiku\"") && diff.contains("+model = \"sonnet\""),
            "the diff runs from the file's real text to the candidate: {diff}"
        );
        assert!(
            !diff.contains("+# A rich agent") && !diff.contains("-# A rich agent"),
            "the comment is kept, not rewritten: {diff}"
        );
        assert!(
            on_disk.contains("model = \"haiku\""),
            "a denied update leaves the file alone"
        );
    }

    #[tokio::test]
    async fn create_agent_nothing_changed_sends_no_prompt() {
        let (_home, _dir) = crate::test_home();
        let path = write_rich_agent();
        let before = std::fs::read_to_string(&path).expect("read");
        let mut out = Vec::new();
        let args = CreateAgentArgs {
            id: "c1",
            name: "rich",
            description: Some("Old description"),
            prompt: None,
            model: Some("haiku"),
            sandbox: None,
            memory_namespace: Some("rich"),
            max_turns: None,
            auto_approve_read_only: Some(false),
            auto_approve_scripts: Some(&[]),
            read_namespaces: Some(&["global".to_string()]),
            skills: Some(&["k8s".to_string()]),
            tools_allow: None,
            tools_deny: None,
        };
        let outcome = run_create_agent(args, true, &mut out).await;
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result outcome");
        };
        assert!(
            msg.contains("nothing changed"),
            "an identical call changes nothing: {msg}"
        );
        assert!(
            out.is_empty(),
            "no prompt frame was sent: {}",
            String::from_utf8_lossy(&out)
        );
        let after = std::fs::read_to_string(&path).expect("read");
        assert_eq!(after, before, "the file is untouched");
        assert_eq!(count_agent_write_events(), 0, "no write, no event");
    }

    #[tokio::test]
    async fn create_agent_new_agent_needs_description_and_prompt() {
        let (_home, _dir) = crate::test_home();

        let mut out = Vec::new();
        let args = CreateAgentArgs {
            id: "c1",
            name: "fresh-agent",
            description: None,
            prompt: Some("do things"),
            model: None,
            sandbox: None,
            memory_namespace: None,
            max_turns: None,
            auto_approve_read_only: None,
            auto_approve_scripts: None,
            read_namespaces: None,
            skills: None,
            tools_allow: None,
            tools_deny: None,
        };
        let outcome = run_create_agent(args, true, &mut out).await;
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result outcome");
        };
        assert!(
            msg.contains("description"),
            "the refusal names the missing argument: {msg}"
        );
        assert!(
            out.is_empty(),
            "a refusal sends no prompt: {}",
            String::from_utf8_lossy(&out)
        );

        let mut out = Vec::new();
        let args = CreateAgentArgs {
            id: "c1",
            name: "fresh-agent",
            description: Some("d"),
            prompt: None,
            model: None,
            sandbox: None,
            memory_namespace: None,
            max_turns: None,
            auto_approve_read_only: None,
            auto_approve_scripts: None,
            read_namespaces: None,
            skills: None,
            tools_allow: None,
            tools_deny: None,
        };
        let outcome = run_create_agent(args, true, &mut out).await;
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result outcome");
        };
        assert!(
            msg.contains("prompt"),
            "the refusal names the missing argument: {msg}"
        );
        assert!(
            !crate::config::agent_dir("fresh-agent")
                .join("config.toml")
                .exists(),
            "no file is written on a refusal"
        );
    }

    #[tokio::test]
    async fn create_agent_refuses_an_unparseable_existing_file() {
        let (_home, _dir) = crate::test_home();
        let dir = crate::config::agent_dir("broken");
        std::fs::create_dir_all(&dir).expect("agent dir");
        let path = dir.join("config.toml");
        std::fs::write(&path, "name = \"broken\"\nbogus line !!!").expect("broken file");
        let before = std::fs::read(&path).expect("read bytes");

        let mut out = Vec::new();
        let args = CreateAgentArgs {
            id: "c1",
            name: "broken",
            description: Some("d"),
            prompt: Some("p"),
            model: None,
            sandbox: None,
            memory_namespace: None,
            max_turns: None,
            auto_approve_read_only: None,
            auto_approve_scripts: None,
            read_namespaces: None,
            skills: None,
            tools_allow: None,
            tools_deny: None,
        };
        let outcome = run_create_agent(args, true, &mut out).await;
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result outcome");
        };
        assert!(
            msg.contains("does not parse"),
            "the refusal names the problem: {msg}"
        );
        assert!(out.is_empty(), "no prompt frame was sent");
        assert_eq!(
            std::fs::read(&path).expect("read bytes"),
            before,
            "the file's bytes are unchanged"
        );
        assert_eq!(count_agent_write_events(), 0, "no write, no event");
    }

    #[tokio::test]
    async fn create_agent_update_logs_op_update_event() {
        let (_home, _dir) = crate::test_home();
        let _ = write_rich_agent();
        let mut out = Vec::new();
        let args = CreateAgentArgs {
            id: "c1",
            name: "rich",
            description: Some("New description"),
            prompt: None,
            model: None,
            sandbox: None,
            memory_namespace: None,
            max_turns: None,
            auto_approve_read_only: None,
            auto_approve_scripts: None,
            read_namespaces: None,
            skills: None,
            tools_allow: None,
            tools_deny: None,
        };
        let outcome = run_create_agent(args, true, &mut out).await;
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result outcome");
        };
        assert!(
            msg.contains("description"),
            "the result names the changed field: {msg}"
        );
        let mut records: Vec<serde_json::Value> = Vec::new();
        crate::events::for_each_event_between(None, None, &mut |v| {
            if v.get("event").and_then(|e| e.as_str()) == Some("agent_write") {
                records.push(v.clone());
            }
        });
        assert_eq!(records.len(), 1, "exactly one agent_write record");
        assert_eq!(
            records[0].get("op").and_then(|o| o.as_str()),
            Some("update"),
            "the record carries op=update"
        );
    }

    #[tokio::test]
    async fn create_agent_new_agent_keeps_its_tools_policy() {
        let (_home, _dir) = crate::test_home();
        let deny = vec!["send_input".to_string()];
        let mut out = Vec::new();
        let args = CreateAgentArgs {
            id: "c1",
            name: "guarded",
            description: Some("d"),
            prompt: Some("p"),
            model: None,
            sandbox: None,
            memory_namespace: None,
            max_turns: None,
            auto_approve_read_only: None,
            auto_approve_scripts: None,
            read_namespaces: None,
            skills: None,
            tools_allow: None,
            tools_deny: Some(&deny),
        };
        let outcome = run_create_agent(args, true, &mut out).await;
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result outcome");
        };
        assert!(msg.contains("created"), "the agent is created: {msg}");
        let saved = crate::agents::load_agent("guarded").expect("the agent loads");
        assert_eq!(
            saved.tools.and_then(|t| t.deny),
            Some(deny.clone()),
            "a create writes the given [tools] policy"
        );

        let allow = vec!["read_agent".to_string()];
        let mut out = Vec::new();
        let args = CreateAgentArgs {
            id: "c1",
            name: "both",
            description: Some("d"),
            prompt: Some("p"),
            model: None,
            sandbox: None,
            memory_namespace: None,
            max_turns: None,
            auto_approve_read_only: None,
            auto_approve_scripts: None,
            read_namespaces: None,
            skills: None,
            tools_allow: Some(&allow),
            tools_deny: Some(&deny),
        };
        let outcome = run_create_agent(args, true, &mut out).await;
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result outcome");
        };
        assert!(msg.contains("only one of"), "both lists are refused: {msg}");
        assert!(out.is_empty(), "a refusal sends no prompt");
        assert!(
            !crate::agents::config_path("both").exists(),
            "a refusal writes nothing"
        );
    }

    /// The spawn result can name an agent the coordinator did not pass: a
    /// runbook's `agent:` frontmatter wins over the tool argument. A wait
    /// on the name that never receives the file must still find the job's
    /// result under the agent that actually ran, and say whose mailbox
    /// held it.
    #[test]
    fn await_finds_a_result_under_the_jobs_agent() {
        let tmp = TmpHome::new();
        with_home(&tmp, || {
            let entry = crate::agents::mailbox::MailboxResult {
                job_id: "job-11a-1".to_string(),
                agent: "reviewer".to_string(),
                task: "delegated task".to_string(),
                status: crate::agents::mailbox::MailboxStatus::Complete,
                result: Some("the analysis".to_string()),
                error: None,
                completed_at: Some(1_000),
                run: None,
            };
            crate::agents::mailbox::write_mailbox("reviewer", &entry).expect("write mailbox");

            let rt = tokio::runtime::Runtime::new().unwrap();
            let out = rt
                .block_on(async {
                    await_agent_result("job-11a-1", "default", 5, &[], &SessionStore::new()).await
                })
                .unwrap();
            match out {
                ToolCallOutcome::Result(s) => {
                    assert!(
                        s.contains("the analysis"),
                        "the result under the job's agent is returned: {s}"
                    );
                    assert!(
                        s.contains("reviewer"),
                        "the result names the agent whose mailbox held it: {s}"
                    );
                }
                ToolCallOutcome::UserMessage(_) => panic!("unexpected UserMessage outcome"),
                ToolCallOutcome::SpawnGhostSession { .. } => {
                    panic!("unexpected SpawnGhostSession outcome")
                }
            }
        });
    }

    /// The fallback that searches other agents' mailboxes goes through the
    /// same validators as the named-mailbox read: a crafted job id or agent
    /// name must never build a path outside `agents/`.
    #[test]
    fn await_still_refuses_a_traversal_name() {
        let tmp = TmpHome::new();
        with_home(&tmp, || {
            let rt = tokio::runtime::Runtime::new().unwrap();

            let out = rt
                .block_on(async {
                    await_agent_result("../evil-job", "reviewer", 1, &[], &SessionStore::new())
                        .await
                })
                .unwrap();
            match out {
                ToolCallOutcome::Result(s) => assert!(
                    s.starts_with("Error: invalid job_id:"),
                    "a traversal job_id is refused as today: got: {s}"
                ),
                ToolCallOutcome::UserMessage(_) => panic!("unexpected UserMessage outcome"),
                ToolCallOutcome::SpawnGhostSession { .. } => {
                    panic!("unexpected SpawnGhostSession outcome")
                }
            }

            let out = rt
                .block_on(async {
                    await_agent_result("job-11a-2", "../evil-agent", 1, &[], &SessionStore::new())
                        .await
                })
                .unwrap();
            match out {
                ToolCallOutcome::Result(s) => assert!(
                    s.starts_with("Error: invalid agent_name:"),
                    "a traversal agent_name is refused as today: got: {s}"
                ),
                ToolCallOutcome::UserMessage(_) => panic!("unexpected UserMessage outcome"),
                ToolCallOutcome::SpawnGhostSession { .. } => {
                    panic!("unexpected SpawnGhostSession outcome")
                }
            }

            // The traversal names must not have written anything outside
            // the mailbox root, and must not have been reached by the
            // cross-agent scan either.
            let entry = crate::agents::mailbox::MailboxResult {
                job_id: "job-11a-2".to_string(),
                agent: "reviewer".to_string(),
                task: "t".to_string(),
                status: crate::agents::mailbox::MailboxStatus::Complete,
                result: Some("r".to_string()),
                error: None,
                completed_at: Some(1_000),
                run: None,
            };
            crate::agents::mailbox::write_mailbox("reviewer", &entry).expect("write mailbox");
            let found = crate::agents::mailbox::find_job_agent("job-11a-2")
                .expect("scan runs")
                .expect("a validated name is found");
            assert_eq!(found, "reviewer", "the scan reports the validated name");
        });
    }

    // ── The await's timing and dispatch (issue #44) ──────────────────────

    /// Drive production dispatch's `await_agent_result` arm through `route`,
    /// with `NoClient` and an `ArtifactCtx` backed by `store`. This is the
    /// call path the daemon's tool loop takes, keepalive included.
    async fn dispatch_await(
        job_id: &str,
        agent_name: &str,
        timeout_secs: u64,
        store: &SessionStore,
    ) -> anyhow::Result<ToolCallOutcome> {
        let call = crate::ai::PendingCall {
            id: "call-await".to_string(),
            thought_signature: None,
            kind: crate::ai::CallKind::Memory(crate::ai::MemoryCall::AwaitAgentResult {
                job_id: job_id.to_string(),
                agent_name: agent_name.to_string(),
                timeout_secs,
            }),
        };
        let mut client = crate::daemon::executor::client::NoClient;
        let ctx = crate::daemon::executor::SessionCtx {
            session_id: Some("sess-caller-absent"),
            sessions: store,
            bus: &std::sync::Arc::new(crate::bus::Bus::with_journal(|_| {})),
            shells: &crate::shell::ShellRegistry::default(),
            sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState::default(),
            mcp: &crate::mcp::McpSupervisor::new(),
            cancel: None,
            runs: &crate::daemon::run::RunRegistry::default(),
            human: false,
            daemon: None,
        };
        crate::daemon::executor::execute_tool_call(
            &call,
            &mut client,
            ctx,
            &std::sync::Arc::new(crate::scheduler::ScheduleStore::new_empty()),
        )
        .await
    }

    /// The interactive refusal must come back before the first mailbox
    /// polling interval: a wait on a job the store positively identifies as
    /// an interactive session can never produce a result, and a two-poll
    /// wait would burn half its timeout before saying so.
    #[tokio::test(start_paused = true)]
    async fn await_refuses_a_known_interactive_job_without_polling() {
        let _guard = crate::test_home_guard();
        let home = tempfile::tempdir().expect("tempdir");
        unsafe { std::env::set_var("HOME", home.path()) };
        crate::config::Config::ensure_dirs().expect("daemon tree");
        let sessions = SessionStore::new();
        with_sessions(&sessions, |store| {
            store.insert(
                "sess-interactive-1".to_string(),
                SessionEntry::new_interactive(),
            );
        });

        let t0 = tokio::time::Instant::now();
        let out = dispatch_await("sess-interactive-1", "default", 30, &sessions)
            .await
            .expect("the refusal is a normal outcome, not an error");
        let elapsed = t0.elapsed();
        assert!(
            elapsed < std::time::Duration::from_secs(2),
            "the refusal must precede the first 2s polling interval, at {elapsed:?}"
        );
        match out {
            ToolCallOutcome::Result(text) => {
                assert!(
                    text.starts_with("Error:"),
                    "the refusal is a tool error: {text}"
                );
                assert!(
                    text.contains("sess-interactive-1"),
                    "the refusal names the job ID: {text}"
                );
                assert!(
                    text.contains("not a ghost"),
                    "the refusal says why no result can exist: {text}"
                );
            }
            other => panic!("expected a Result outcome, got {other:?}"),
        }
        // The store lock is free again after the dispatch.
        let _lock_still_free = sessions
            .try_lock()
            .expect("the dispatch must not hold the session lock");
    }

    /// A result that cannot be read is an error at once, also when another
    /// agent's mailbox holds a file for the same job.
    #[tokio::test(start_paused = true)]
    async fn await_reports_a_result_that_cannot_be_read() {
        let (_guard, _home) = crate::test_home();
        for (agent, text) in [("default", "{ not json"), ("other", "{}")] {
            crate::agents::mailbox::ensure_mailbox_dir(agent).unwrap();
            std::fs::write(crate::agents::mailbox::mailbox_path(agent, "job-1"), text).unwrap();
        }
        let t0 = tokio::time::Instant::now();
        let out = await_agent_result("job-1", "default", 30, &[], &SessionStore::new())
            .await
            .unwrap();
        assert_eq!(t0.elapsed(), std::time::Duration::ZERO);
        let ToolCallOutcome::Result(text) = out else {
            panic!("expected a Result outcome, got {out:?}");
        };
        assert!(text.starts_with("Error: Error reading mailbox"), "{text}");
    }

    /// An unknown job ID keeps its bounded wait: nothing is known about it,
    /// so the await polls until the deadline and then reports the timeout
    /// for that ID.
    #[tokio::test(start_paused = true)]
    async fn await_keeps_the_timeout_for_an_unknown_job() {
        let _guard = crate::test_home_guard();
        let home = tempfile::tempdir().expect("tempdir");
        unsafe { std::env::set_var("HOME", home.path()) };
        crate::config::Config::ensure_dirs().expect("daemon tree");
        let sessions = SessionStore::new();

        let t0 = tokio::time::Instant::now();
        let mut wait = std::pin::pin!(await_agent_result(
            "job-unknown-1",
            "default",
            5,
            &[],
            &sessions,
        ));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(
            wait.as_mut().poll(&mut cx).is_pending(),
            "an unknown job cannot resolve before its deadline"
        );
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(2),
            "still pending before the first polling interval"
        );

        tokio::time::advance(std::time::Duration::from_secs(5)).await;
        let out = match wait.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(out) => out.expect("the timeout is a normal outcome"),
            std::task::Poll::Pending => panic!("the 5s deadline must resolve the wait"),
        };
        assert_eq!(
            t0.elapsed(),
            std::time::Duration::from_secs(5),
            "the timeout is reported exactly at the deadline"
        );
        match out {
            ToolCallOutcome::Result(text) => {
                assert!(
                    text.contains("timed out after 5 seconds"),
                    "the timeout says the configured cap: {text}"
                );
                assert!(
                    text.contains("job-unknown-1"),
                    "the timeout names the job ID: {text}"
                );
            }
            other => panic!("expected a Result outcome, got {other:?}"),
        }
    }
}
