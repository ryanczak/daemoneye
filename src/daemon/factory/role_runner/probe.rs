//! The keys, proven before a run starts: each role's model gets one small call
//! through the client that its steps use.

use std::time::Duration;

use tokio::sync::mpsc::unbounded_channel;

use super::{LoadAgent, RoleRunner};
use crate::agents::AgentConfig;
use crate::ai::tools::ToolSelection;
use crate::ai::{AiEvent, Message, TokenBreakdown, mask_sensitive};
use crate::config::{Config, ModelEntry};
use crate::cost::spend::SpendPath;
use crate::cost::{CostAttribution, CostCall, emit_cost};
use crate::factory::roles::{Task, result_tools};
use crate::ipc::FactoryKeyProbe;

/// How long a role's call may take. A local model may have to be loaded first.
const CALL_LIMIT: Duration = Duration::from_secs(120);

const PROMPT: &str = "This only checks that you can be reached. Answer with the word ready, and \
     call no tool.";

/// The agent `name` and its own model. Nothing stands in for a model that is
/// not there: a run must not go on with another one.
pub(super) fn agent_model(
    config: &Config,
    load_agent: &LoadAgent,
    name: &str,
) -> Result<(AgentConfig, ModelEntry), String> {
    let agent = load_agent(name).map_err(|e| format!("cannot load the agent {name}: {e}"))?;
    let model = agent
        .model
        .as_deref()
        .ok_or_else(|| format!("the agent {name} names no model"))?;
    let entry = config.models.get(model).ok_or_else(|| {
        format!("the agent {name} uses the model {model}, but there is no [models.{model}]")
    })?;
    if entry.resolve_api_key().trim().is_empty() {
        return Err(format!(
            "[models.{model}], which the agent {name} uses, has no API key"
        ));
    }
    Ok((agent, entry.clone()))
}

/// One role and what stands for its model, or why it has none.
struct Role {
    name: &'static str,
    /// What its cost record is under.
    payer: String,
    /// The `[models]` name.
    model: String,
    entry: Result<ModelEntry, String>,
}

/// The three roles as the configuration has them.
fn all_roles(config: &Config, load_agent: &LoadAgent) -> Vec<Role> {
    let roles = &config.factory.roles;
    [
        ("architect", &roles.architect),
        ("reviewer", &roles.reviewer),
        ("executor", &roles.executor),
    ]
    .into_iter()
    .map(|(name, agent)| {
        let found = agent_model(config, load_agent, agent);
        let model = found.as_ref().ok().and_then(|(a, _)| a.model.clone());
        Role {
            name,
            payer: agent.clone(),
            model: model.unwrap_or_default(),
            entry: found.map(|(_, entry)| entry),
        }
    })
    .collect()
}

/// `text` without the entry's key, which a provider can quote and which need
/// not look like one.
fn without_key(text: &str, entry: &ModelEntry) -> String {
    let key = entry.resolve_api_key();
    match key.trim() {
        key if key.len() >= 8 => text.replace(key, "<SECRET>"),
        _ => text.to_string(),
    }
}

/// What each role lacks, with no call: the role, and its model or what is
/// missing.
pub fn roles_present(config: &Config) -> Vec<(String, Result<String, String>)> {
    let load = |name: &str| crate::agents::load_agent(name).map_err(|e| format!("{e:#}"));
    all_roles(config, &load)
        .into_iter()
        .map(|role| (role.name.to_string(), role.entry.map(|_| role.model)))
        .collect()
}

impl RoleRunner {
    /// Each role's model, or what is missing for it, with no call.
    pub(super) fn named_roles(&self) -> Vec<FactoryKeyProbe> {
        let config = self.config.current();
        let named = |role: Role| FactoryKeyProbe {
            role: role.name.to_string(),
            model: role.model,
            error: role.entry.err().map(|e| mask_sensitive(&e)),
        };
        let roles = all_roles(&config, self.load_agent.as_ref());
        roles.into_iter().map(named).collect()
    }

    /// Tries each role's model, all at once.
    pub(super) async fn probe_roles(&self) -> Vec<FactoryKeyProbe> {
        let config = self.config.current();
        let roles = all_roles(&config, self.load_agent.as_ref());
        let capped = self.spend.cost_gate(&config, SpendPath::Factory).err();
        let tried = roles.into_iter().map(|role| {
            let capped = capped.clone();
            async move {
                let error = match (&role.entry, capped) {
                    (Err(e), _) => Some(e.clone()),
                    (Ok(_), Some(cap)) => Some(cap),
                    (Ok(entry), None) => {
                        let tried = self.try_model(entry, &role.payer).await;
                        tried.err().map(|e| without_key(&e, entry))
                    }
                };
                FactoryKeyProbe {
                    role: role.name.to_string(),
                    model: role.model,
                    error: error.map(|e| mask_sensitive(&e)),
                }
            }
        });
        futures_util::future::join_all(tried).await
    }

    /// One small call with a tool in it, as the role's steps have.
    async fn try_model(&self, entry: &ModelEntry, payer: &str) -> Result<(), String> {
        let client = (self.make_client)(entry);
        let tools = ToolSelection {
            loaded: vec![],
            dynamic: result_tools(Task::Draft),
            only: Some(vec![]),
        };
        let message = Message {
            role: "user".to_string(),
            content: PROMPT.to_string(),
            tool_calls: None,
            tool_results: None,
            turn: Some(1),
        };
        let (tx, mut rx) = unbounded_channel();
        let call = client.chat("", vec![message], tx, true, tools);
        match tokio::time::timeout(CALL_LIMIT, call).await {
            Err(_) => return Err(format!("no answer in {} s", CALL_LIMIT.as_secs())),
            Ok(ended) => ended.map_err(|e| format!("{e:#}"))?,
        }
        let mut usage: Option<TokenBreakdown> = None;
        while let Ok(event) = rx.try_recv() {
            match event {
                AiEvent::Error(e) => return Err(e),
                AiEvent::Done(used) => usage = Some(used),
                _ => {}
            }
        }
        let usage = usage.ok_or("the answer broke off before its end")?;
        emit_cost(CostCall {
            model_entry: entry,
            usage: &usage,
            attribution: &CostAttribution {
                agent_name: payer.to_string(),
                is_ghost: false,
                parent_job_id: None,
            },
            session_id: "-",
            run_id: "-",
            now: chrono::Utc::now(),
            spend: &self.spend,
        });
        Ok(())
    }
}
