//! Which `reasoning_effort` levels each provider has a word for. A level the
//! provider cannot name is an `Error` at `models.<name>.reasoning_effort`
//! when the config is loaded — the provider's own refusal would only reach
//! the user mid-session. Split out of `load.rs` so the loader stays under
//! the file cap; `check_config_text` is the only caller.

use super::diagnostic::{Diagnostic, KeyPath, Severity};
use super::models::ModelProvider;

/// The levels Anthropic's documents name: `low` through `max`, and `none` to
/// turn thinking off. `minimal` is OpenAI's word.
const ANTHROPIC_LEVELS: [&str; 6] = ["none", "low", "medium", "high", "xhigh", "max"];

/// The levels Gemini's documents name. `none` and `max` are not among them.
const GEMINI_LEVELS: [&str; 5] = ["minimal", "low", "medium", "high", "xhigh"];

/// Every `models.<name>.reasoning_effort` diagnostic, one per entry whose
/// provider has no word for the level it was given. The OpenAI-compatible
/// providers take all seven levels, so only Anthropic and Gemini can refuse.
pub fn effort_diagnostics(cfg: &super::types::Config, file: &str) -> Vec<Diagnostic> {
    let mut names: Vec<&String> = cfg.models.keys().collect();
    names.sort();
    names
        .into_iter()
        .filter_map(|name| {
            let entry = &cfg.models[name];
            let effort = entry.reasoning_effort?;
            let word = effort.as_str();
            let levels: &[&str] = match &entry.provider {
                ModelProvider::Anthropic => &ANTHROPIC_LEVELS,
                ModelProvider::Gemini => &GEMINI_LEVELS,
                ModelProvider::Openai(_)
                | ModelProvider::Ollama(_)
                | ModelProvider::Lmstudio(_) => {
                    return None;
                }
            };
            if levels.contains(&word) {
                return None;
            }
            Some(Diagnostic::new(
                Severity::Error,
                KeyPath::new()
                    .key("models")
                    .key(name)
                    .key("reasoning_effort"),
                file,
                format!(
                    "model '{name}': the {provider} provider has no `{word}` reasoning effort; \
                     its levels are {levels}",
                    provider = entry.provider.name(),
                    levels = levels
                        .iter()
                        .map(|l| format!("`{l}`"))
                        .collect::<Vec<_>>()
                        .join(", "),
                ),
            ))
        })
        .collect()
}

#[cfg(test)]
#[path = "models_effort_tests.rs"]
mod tests;
