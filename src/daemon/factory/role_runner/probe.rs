//! The keys, proven before a run starts: each role's model gets one small call
//! through the client that its steps use.

use std::path::Path;
use std::time::Duration;

use tokio::sync::mpsc::unbounded_channel;

use super::dispatch::{EXECUTOR, NO_EXECUTOR_MODEL, executor_model, find_program};
use super::{LoadAgent, RoleRunner};
use crate::agents::AgentConfig;
use crate::ai::tools::ToolSelection;
use crate::ai::{AiEvent, Message, TokenBreakdown, mask_sensitive};
use crate::config::{CompatibleProvider, Config, ModelEntry, ModelProvider, Secret};
use crate::cost::spend::SpendPath;
use crate::cost::{CostAttribution, CostCall, emit_cost};
use crate::factory::checkout_file::read_checkout_file;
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

/// The roles that are agents, as the configuration has them: all three, unless
/// rexyMCP is the executor.
fn agent_roles(config: &Config, load_agent: &LoadAgent) -> Vec<Role> {
    let roles = &config.factory.roles;
    let executor = (config.factory.executor.native).then_some(("executor", &roles.executor));
    [
        ("architect", &roles.architect),
        ("reviewer", &roles.reviewer),
    ]
    .into_iter()
    .chain(executor)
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
/// missing. The executor's model is the repository's when the configuration
/// names none.
pub fn roles_present(config: &Config, has_rexymcp: bool) -> Vec<(String, Result<String, String>)> {
    let load = |name: &str| crate::agents::load_agent(name).map_err(|e| format!("{e:#}"));
    let mut found: Vec<_> = agent_roles(config, &load)
        .into_iter()
        .map(|role| (role.name.to_string(), role.entry.map(|_| role.model)))
        .collect();
    if config.factory.executor.native {
        return found;
    }
    let executor = match executor_model(config) {
        _ if !has_rexymcp => Err("rexymcp is not on the PATH".to_string()),
        Err(e) => Err(e),
        Ok(Some(_)) => Ok(config
            .factory
            .roles
            .executor_model
            .clone()
            .unwrap_or_default()),
        Ok(None) => Ok("as the repository's rexymcp.toml says".to_string()),
    };
    found.push(("executor".to_string(), executor));
    found
}

/// The model that a repository's own `rexymcp.toml` names. A local provider's
/// entry, since a missing key must never become the person's OpenAI key.
fn own_model(repo: &Path) -> Result<ModelEntry, String> {
    let file = repo.join("rexymcp.toml");
    if file.symlink_metadata().is_err() {
        return Err(NO_EXECUTOR_MODEL.to_string());
    }
    let text = read_checkout_file(repo, Path::new("rexymcp.toml"))?;
    let table: toml::Table = text
        .parse()
        .map_err(|_| format!("{} is not TOML", file.display()))?;
    let word = |key: &str| {
        let value = table.get("executor").and_then(|executor| executor.get(key));
        value.and_then(toml::Value::as_str).map(str::to_string)
    };
    let needs =
        |key: &str| word(key).ok_or_else(|| format!("{} has no [executor] {key}", file.display()));
    Ok(ModelEntry {
        provider: ModelProvider::Lmstudio(CompatibleProvider {
            base_url: Some(needs("base_url")?),
        }),
        model: needs("model")?,
        api_key: word("api_key").map(Secret::literal),
        ..ModelEntry::default()
    })
}

impl RoleRunner {
    async fn executor_role(&self, config: &Config, repo: Option<&Path>) -> Role {
        let named = config.factory.roles.executor_model.clone();
        let entry = match find_program("rexymcp", &self.base_env) {
            None => Err("rexymcp, the executor, is not on the daemon's PATH".to_string()),
            Some(_) => match (executor_model(config), repo) {
                (Err(e), _) => Err(e),
                (Ok(Some(entry)), _) => Ok(entry),
                (Ok(None), Some(repo)) => {
                    let repo = repo.to_path_buf();
                    // A file of the repository can be on a slow disk.
                    let read = tokio::task::spawn_blocking(move || own_model(&repo)).await;
                    read.unwrap_or_else(|e| Err(format!("the look at rexymcp.toml failed: {e}")))
                }
                (Ok(None), None) => Err(
                    "[factory.roles] executor_model names no model; name a repository to check \
                     the one of its rexymcp.toml"
                        .to_string(),
                ),
            },
        };
        Role {
            name: "executor",
            payer: EXECUTOR.to_string(),
            model: named.unwrap_or_else(|| match &entry {
                // The address too: the code goes there.
                Ok(entry) => format!(
                    "{} at {} (the repository's rexymcp.toml)",
                    entry.model,
                    entry.effective_base_url()
                ),
                Err(_) => "rexymcp.toml".to_string(),
            }),
            entry,
        }
    }

    async fn all_roles(&self, config: &Config, repo: Option<&Path>) -> Vec<Role> {
        let mut roles = agent_roles(config, self.load_agent.as_ref());
        if !config.factory.executor.native {
            roles.push(self.executor_role(config, repo).await);
        }
        roles
    }

    /// Each role's model in `repo`, or what is missing for it, with no call.
    pub(super) async fn named_roles(&self, repo: &Path) -> Vec<FactoryKeyProbe> {
        let config = self.config.current();
        let named = |role: Role| FactoryKeyProbe {
            role: role.name.to_string(),
            model: role.model,
            error: role.entry.err().map(|e| mask_sensitive(&e)),
        };
        let roles = self.all_roles(&config, Some(repo)).await;
        roles.into_iter().map(named).collect()
    }

    /// Tries each role's model, all at once.
    pub(super) async fn probe_roles(&self, repo: Option<&Path>) -> Vec<FactoryKeyProbe> {
        let config = self.config.current();
        let roles = self.all_roles(&config, repo).await;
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
