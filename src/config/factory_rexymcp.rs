//! Generating `rexymcp.toml` from a resolved repo config, and importing an
//! existing one. Pure text: nothing here reads or writes a file. 02f's
//! The factory's setup and the phase-08 executor step are the callers.

use crate::ai::ReasoningEffort;
use crate::config::factory_repo::{RepoConfig, RepoPreset, resolve_factory_repo};
use crate::config::models::ModelEntry;
use crate::config::models::ModelProvider;

/// The turn budget rexyMCP's executor gets. One value, fixed for now.
const MAX_TURNS: u32 = 1200;
/// How full the model's context may get before rexyMCP compacts it: the value
/// its own `init` writes. It refuses a config without one.
const MAX_CONTEXT_PCT: u32 = 70;

/// The `rexymcp.toml` text for a run's worktree: the project id, the
/// executor's model entry, the budget and the repo's four gate commands.
/// Refuses providers that do not speak the OpenAI-compatible API.
pub fn generate_rexymcp_toml(
    config: &RepoConfig,
    project_id: &str,
    entry: &ModelEntry,
) -> Result<String, Vec<String>> {
    let provider = match &entry.provider {
        ModelProvider::Openai(_) => "openai",
        ModelProvider::Ollama(_) => "ollama",
        ModelProvider::Lmstudio(_) => "lmstudio",
        other => {
            return Err(vec![format!(
                "provider `{}` does not speak the OpenAI-compatible API — \
                 rexymcp.toml supports openai, ollama and lmstudio",
                other.name()
            )]);
        }
    };
    let mut table = toml::Table::new();
    let mut project = toml::Table::new();
    project.insert("id".into(), project_id.into());
    table.insert("project".into(), project.into());

    let mut executor = toml::Table::new();
    executor.insert("provider".into(), provider.into());
    executor.insert("model".into(), entry.model.clone().into());
    executor.insert("base_url".into(), entry.effective_base_url().into());
    executor.insert("max_tokens".into(), entry.effective_max_tokens().into());
    if let Some(effort) = entry.reasoning_effort {
        let level = rexymcp_level(effort);
        executor.insert("enable_thinking".into(), level.is_some().into());
        if let Some(level) = level {
            executor.insert("reasoning_effort".into(), level.into());
        }
    }
    table.insert("executor".into(), executor.into());

    let mut budget = toml::Table::new();
    budget.insert("context_length".into(), entry.context_window().into());
    budget.insert("max_context_pct".into(), MAX_CONTEXT_PCT.into());
    budget.insert("max_turns".into(), MAX_TURNS.into());
    table.insert("budget".into(), budget.into());

    let mut commands = toml::Table::new();
    commands.insert("format".into(), config.format.clone().into());
    commands.insert("build".into(), config.build.clone().into());
    commands.insert("lint".into(), config.lint.clone().into());
    commands.insert("test".into(), config.test.clone().into());
    table.insert("commands".into(), commands.into());

    toml::to_string(&table).map_err(|e| vec![format!("rexymcp.toml could not be serialized: {e}")])
}

/// The nearest of the three levels that rexyMCP has: its config does not load
/// with another. `None` is no thinking.
fn rexymcp_level(effort: ReasoningEffort) -> Option<&'static str> {
    match effort {
        ReasoningEffort::None => None,
        ReasoningEffort::Minimal | ReasoningEffort::Low => Some("low"),
        ReasoningEffort::Medium => Some("medium"),
        ReasoningEffort::High | ReasoningEffort::Xhigh | ReasoningEffort::Max => Some("xhigh"),
    }
}

/// The `[gates]` commands a preset text writes out: the imported ones when
/// all four are given, else the preset's own.
fn gate_commands(
    preset: RepoPreset,
    imported: Option<&[String; 4]>,
) -> Result<[String; 4], Vec<String>> {
    if let Some(gates) = imported {
        return Ok(gates.clone());
    }
    let text = preset_text_gates(preset);
    let config = match resolve_factory_repo(&text) {
        Ok(config) => config,
        Err(_) => {
            return Err(vec![format!(
                "preset `{}` needs all four gate commands imported",
                preset.as_str()
            )]);
        }
    };
    Ok([config.format, config.build, config.lint, config.test])
}

fn preset_text_gates(preset: RepoPreset) -> String {
    match preset {
        RepoPreset::Rust | RepoPreset::Go | RepoPreset::Python | RepoPreset::TypeScript => {
            format!("preset = \"{}\"\n", preset.as_str())
        }
        RepoPreset::Custom => String::new(),
    }
}

/// The `factory.toml` text the factory's setup proposes for a preset:
/// the preset, the four gate commands, the docs defaults and the project id.
/// Refuses a preset whose gates must all be imported (`custom`) when the
/// imports are missing or incomplete.
pub fn generate_factory_toml(
    preset: RepoPreset,
    imported: Option<&[String; 4]>,
    project_id: Option<&str>,
) -> Result<String, Vec<String>> {
    let [format, build, lint, test] = gate_commands(preset, imported)?;
    let mut text = String::from("# .daemoneye/factory.toml — written by `daemoneye factory`.\n");
    text.push_str("# What is left out has the preset's value.\n\n");
    text.push_str(&format!("preset = \"{}\"\n", preset.as_str()));
    text.push_str("\n[gates]\n");
    text.push_str(&format!("format = {format:?}\n"));
    text.push_str(&format!("build = {build:?}\n"));
    text.push_str(&format!("lint = {lint:?}\n"));
    text.push_str(&format!("test = {test:?}\n"));
    text.push_str("\n[docs]\n");
    text.push_str("architecture = \"docs/architecture.md\"\n");
    text.push_str("root = \"docs/dev\"\n");
    if let Some(id) = project_id {
        text.push_str("\n[executor]\n");
        text.push_str(&format!("project_id = \"{id}\"\n"));
    }
    Ok(text)
}

/// What an existing `rexymcp.toml` holds that this repo cares about: the
/// project id and the four gate commands, only when all four are present.
#[derive(Debug, Default, PartialEq, Eq, Clone)]
pub struct RexymcpImport {
    pub project_id: Option<String>,
    pub commands: Option<[String; 4]>,
}

/// Import an existing `rexymcp.toml`: its `[project] id` and its four
/// `[commands]` gates. Other keys and rexyMCP-only commands are ignored.
/// Refuses text that does not parse as TOML.
pub fn import_rexymcp_toml(text: &str) -> Result<RexymcpImport, Vec<String>> {
    let table: toml::Table = text
        .parse()
        .map_err(|e| vec![format!("rexymcp.toml is not valid TOML: {e}")])?;
    let mut out = RexymcpImport::default();
    if let Some(project) = table.get("project").and_then(|t| t.as_table()) {
        out.project_id = project
            .get("id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
    }
    if let Some(commands) = table.get("commands").and_then(|t| t.as_table()) {
        let four: Option<Vec<String>> = ["format", "build", "lint", "test"]
            .iter()
            .map(|name| {
                commands
                    .get(*name)
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
            })
            .collect();
        out.commands = four.map(|v| v.try_into().expect("collected exactly four"));
    }
    Ok(out)
}

#[cfg(test)]
#[path = "factory_rexymcp_tests.rs"]
mod tests;
