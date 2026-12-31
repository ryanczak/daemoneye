//! The `effort_diagnostics` tests: a level the provider has no word for is
//! refused at its path; `medium` never is.

use super::*;
use crate::config::types::Config;
use crate::config::{models::ModelEntry, parse_provider};

fn config_with(name: &str, provider: &str, effort: &str) -> Config {
    let mut cfg = Config::default();
    cfg.models.insert(
        name.to_string(),
        ModelEntry {
            provider: parse_provider(provider),
            reasoning_effort: Some(crate::config::parse_effort(effort)),
            ..ModelEntry::default()
        },
    );
    cfg
}

fn one_error(cfg: &Config) -> String {
    let out = effort_diagnostics(cfg, "config.toml");
    assert_eq!(out.len(), 1, "one Error, got {out:?}");
    let d = &out[0];
    assert_eq!(d.severity, Severity::Error);
    d.message.clone()
}

#[test]
fn minimal_is_refused_for_anthropic() {
    let cfg = config_with("brain", "anthropic", "minimal");
    let message = one_error(&cfg);
    assert!(
        message.contains("anthropic") && message.contains("`minimal`"),
        "the message names the provider and the level: {message}"
    );
    assert!(
        message.contains("`none`") && message.contains("`max`"),
        "the message names the levels Anthropic has: {message}"
    );
}

#[test]
fn none_and_max_are_refused_for_gemini() {
    let message = one_error(&config_with("brain", "gemini", "none"));
    assert!(
        message.contains("gemini") && message.contains("`none`"),
        "{message}"
    );
    let message = one_error(&config_with("brain", "gemini", "max"));
    assert!(
        message.contains("gemini") && message.contains("`max`"),
        "{message}"
    );
}

#[test]
fn medium_is_refused_by_no_provider() {
    for provider in ["anthropic", "gemini", "openai", "ollama", "lmstudio"] {
        let cfg = config_with("brain", provider, "medium");
        assert!(
            effort_diagnostics(&cfg, "config.toml").is_empty(),
            "{provider} takes medium"
        );
    }
}

#[test]
fn the_diagnostic_names_the_entry_and_its_path() {
    let cfg = config_with("brain", "anthropic", "minimal");
    let out = effort_diagnostics(&cfg, "config.toml");
    assert_eq!(
        out[0].path.to_string(),
        "models.brain.reasoning_effort",
        "the path is the entry's key: {:?}",
        out[0].path
    );
    assert_eq!(out[0].file, "config.toml");
    assert!(
        out[0].message.contains("model 'brain'"),
        "{}",
        out[0].message
    );
}

#[test]
fn every_level_of_every_provider_is_taken_or_refused_once() {
    for (provider, refused) in [
        ("anthropic", vec!["minimal"]),
        ("gemini", vec!["none", "max"]),
        ("openai", vec![]),
        ("ollama", vec![]),
        ("lmstudio", vec![]),
    ] {
        for effort in ["none", "minimal", "low", "medium", "high", "xhigh", "max"] {
            let cfg = config_with("brain", provider, effort);
            let out = effort_diagnostics(&cfg, "config.toml");
            assert_eq!(
                out.len(),
                usize::from(refused.contains(&effort)),
                "{provider} `{effort}`: {out:?}"
            );
        }
    }
}
