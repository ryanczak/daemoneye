//! Config sections: [hosts.*], [models.*] and pricing, [ai], prompts.

use serde::{Deserialize, Serialize};

pub use crate::host::HostEntry;

use super::Config;
use crate::host::HostId;

/// A model's provider: one value the type checks. The bare word
/// (`provider = "openai"`) works for every provider; the table form
/// (`provider = { openai = { base_url = "…" } }`) exists for the three
/// OpenAI-compatible providers and carries their `base_url`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ModelProvider {
    #[default]
    Anthropic,
    Gemini,
    Openai(CompatibleProvider),
    Ollama(CompatibleProvider),
    Lmstudio(CompatibleProvider),
}

/// The provider-specific fields of an OpenAI-compatible provider
/// (`provider = { openai = { … } }`).
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct CompatibleProvider {
    /// Override the API base URL.  Useful for custom Ollama/LMStudio hosts or
    /// any OpenAI-compatible proxy.
    /// Defaults: ollama → http://localhost:11434/v1,
    ///           lmstudio → http://localhost:1234/v1,
    ///           openai → https://api.openai.com/v1 (or $OPENAI_API_BASE).
    #[serde(default)]
    pub base_url: Option<String>,
}

impl ModelProvider {
    /// The bare config word for this provider, as every log line and message
    /// formats it.
    pub fn name(&self) -> &'static str {
        match self {
            ModelProvider::Anthropic => "anthropic",
            ModelProvider::Gemini => "gemini",
            ModelProvider::Openai(_) => "openai",
            ModelProvider::Ollama(_) => "ollama",
            ModelProvider::Lmstudio(_) => "lmstudio",
        }
    }

    fn compatible(&self) -> Option<&CompatibleProvider> {
        match self {
            ModelProvider::Openai(c) | ModelProvider::Ollama(c) | ModelProvider::Lmstudio(c) => {
                Some(c)
            }
            ModelProvider::Anthropic | ModelProvider::Gemini => None,
        }
    }
}

impl std::fmt::Display for ModelProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

impl<'de> Deserialize<'de> for ModelProvider {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        const WORDS: &str = "\"anthropic\", \"openai\", \"gemini\", \"ollama\" or \"lmstudio\"";
        // serde prefixes `expecting` with "expected" itself.
        const EXPECTING: &str = "a provider name (anthropic, openai, gemini, ollama or \
                                 lmstudio) or { <name> = { base_url = \"…\" } }";
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = ModelProvider;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(EXPECTING)
            }
            fn visit_str<E: serde::de::Error>(self, word: &str) -> Result<Self::Value, E> {
                match word {
                    "anthropic" => Ok(ModelProvider::Anthropic),
                    "gemini" => Ok(ModelProvider::Gemini),
                    "openai" => Ok(ModelProvider::Openai(CompatibleProvider::default())),
                    "ollama" => Ok(ModelProvider::Ollama(CompatibleProvider::default())),
                    "lmstudio" => Ok(ModelProvider::Lmstudio(CompatibleProvider::default())),
                    other => Err(E::custom(format!(
                        "unknown provider `{other}`: valid providers are {WORDS}"
                    ))),
                }
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut access: A,
            ) -> Result<Self::Value, A::Error> {
                let first = access
                    .next_key::<String>()?
                    .ok_or_else(|| serde::de::Error::custom(format!("expected {EXPECTING}")))?;
                let provider = match first.as_str() {
                    "openai" => ModelProvider::Openai(access.next_value()?),
                    "ollama" => ModelProvider::Ollama(access.next_value()?),
                    "lmstudio" => ModelProvider::Lmstudio(access.next_value()?),
                    "anthropic" | "gemini" => {
                        return Err(serde::de::Error::custom(format!(
                            "`{first}` takes no options: write the bare word \
                             provider = \"{first}\""
                        )));
                    }
                    other => {
                        return Err(serde::de::Error::custom(format!(
                            "unknown provider `{other}`: valid providers are {WORDS}"
                        )));
                    }
                };
                if access.next_key::<String>()?.is_some() {
                    return Err(serde::de::Error::custom(format!(
                        "one provider per table: write provider = {{ {first} = {{ … }} }}"
                    )));
                }
                Ok(provider)
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

impl Serialize for ModelProvider {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            ModelProvider::Anthropic => serializer.serialize_str("anthropic"),
            ModelProvider::Gemini => serializer.serialize_str("gemini"),
            ModelProvider::Openai(c) if c.base_url.is_none() => serializer.serialize_str("openai"),
            ModelProvider::Ollama(c) if c.base_url.is_none() => serializer.serialize_str("ollama"),
            ModelProvider::Lmstudio(c) if c.base_url.is_none() => {
                serializer.serialize_str("lmstudio")
            }
            ModelProvider::Openai(c) => {
                use serde::ser::SerializeMap;
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("openai", c)?;
                map.end()
            }
            ModelProvider::Ollama(c) => {
                use serde::ser::SerializeMap;
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("ollama", c)?;
                map.end()
            }
            ModelProvider::Lmstudio(c) => {
                use serde::ser::SerializeMap;
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("lmstudio", c)?;
                map.end()
            }
        }
    }
}

/// Per-model AI provider configuration.  Define one or more named entries in
/// `config.toml` under `[models.<name>]`.  A `[models.default]` entry is
/// required; it is used when no model override is in effect.
///
/// Example:
/// ```toml
/// [models.default]
/// provider = "anthropic"
/// model    = "claude-sonnet-4-6"
///
/// [models.opus]
/// provider = "anthropic"
/// model    = "claude-opus-4-6"
///
/// [models.local]
/// provider = { ollama = { base_url = "http://localhost:11434/v1" } }
/// model    = "llama3:70b"
/// context_window_tokens = 8192
/// ```
#[derive(Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct ModelEntry {
    /// The provider: `"anthropic"`, `"openai"`, `"gemini"`, `"ollama"` or
    /// `"lmstudio"`; the OpenAI-compatible ones may carry options:
    /// `provider = { openai = { base_url = "…" } }`.
    #[serde(default)]
    pub provider: ModelProvider,
    /// API key: a literal, `{ env = "NAME" }` or `{ file = "PATH" }`.
    /// Absent (or `""`) → resolved from the provider's environment variable
    /// (`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY`).
    #[serde(default, deserialize_with = "super::secret::empty_literal_is_absent")]
    pub api_key: Option<super::secret::Secret>,
    /// Model identifier passed to the API (e.g. `"claude-sonnet-4-6"`,
    /// `"gpt-4o"`, `"gemini-2.5-pro"`, `"llama3:70b"`).
    #[serde(default = "default_model")]
    pub model: String,
    /// Override the model's context-window size in tokens.
    /// Set this for local models where the automatic lookup is wrong.
    #[serde(default)]
    pub context_window_tokens: Option<u32>,
    /// Maximum tokens the model may generate per response.
    /// Defaults to 8192; raise it for long-form answers or models whose
    /// reasoning tokens count against the output budget.
    #[serde(default)]
    pub max_tokens: Option<u32>,
    /// How much the model reasons before it answers: `"none"`, `"minimal"`,
    /// `"low"`, `"medium"`, `"high"`, `"xhigh"` or `"max"`. Absent = nothing
    /// is sent and the provider's default applies. Which levels a model takes
    /// is the provider's rule.
    #[serde(default)]
    pub reasoning_effort: Option<crate::ai::ReasoningEffort>,
    /// Per-1M-token input cost in USD. None = unknown (will log warning).
    /// Local providers (lmstudio, ollama) are free by default; set a rate
    /// here to price a self-hosted model.
    #[serde(default)]
    pub input_cost_per_mtok: Option<f64>,
    /// Per-1M-token output cost in USD.
    #[serde(default)]
    pub output_cost_per_mtok: Option<f64>,
    /// Cache-read rate (Anthropic ephemeral cache; Gemini implicit cache).
    /// Typically ~10% of input rate for Anthropic.
    #[serde(default)]
    pub cache_read_cost_per_mtok: Option<f64>,
    /// Cache-write rate (Anthropic cache creation; ~125% of input rate).
    #[serde(default)]
    pub cache_write_cost_per_mtok: Option<f64>,
}

fn default_model() -> String {
    "claude-sonnet-4-6".to_string()
}

/// The environment variable names that hold provider API keys. Spawn sites
/// that run model-chosen commands remove exactly these names from the
/// child's environment, so a key inherited by the daemon never reaches a
/// process the model can read. Kept beside [`ModelEntry::api_key_env_var`]:
/// a provider added there must add its name here, and
/// `provider_key_vars_cover_every_provider` pins the pairing.
pub const PROVIDER_KEY_VARS: &[&str] = &["ANTHROPIC_API_KEY", "OPENAI_API_KEY", "GEMINI_API_KEY"];

impl std::fmt::Debug for ModelEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut d = f.debug_struct("ModelEntry");
        d.field("provider", &self.provider.name());
        // The api_key is a secret: shown only as a placeholder, or "" when
        // unset, so a config dump never prints the key.
        match &self.api_key {
            None => d.field("api_key", &""),
            Some(_) => d.field("api_key", &"<redacted>"),
        };
        d.field("model", &self.model);
        d.field("context_window_tokens", &self.context_window_tokens);
        d.field("max_tokens", &self.max_tokens);
        d.field("input_cost_per_mtok", &self.input_cost_per_mtok);
        d.field("output_cost_per_mtok", &self.output_cost_per_mtok);
        d.field("cache_read_cost_per_mtok", &self.cache_read_cost_per_mtok);
        d.field("cache_write_cost_per_mtok", &self.cache_write_cost_per_mtok);
        d.finish()
    }
}

impl Default for ModelEntry {
    fn default() -> Self {
        ModelEntry {
            provider: ModelProvider::default(),
            api_key: None,
            model: default_model(),
            context_window_tokens: None,
            max_tokens: None,
            reasoning_effort: None,
            input_cost_per_mtok: None,
            output_cost_per_mtok: None,
            cache_read_cost_per_mtok: None,
            cache_write_cost_per_mtok: None,
        }
    }
}

impl ModelEntry {
    /// The provider-specific fields, when the provider is one of the three
    /// OpenAI-compatible ones.
    fn compatible(&self) -> Option<&CompatibleProvider> {
        self.provider.compatible()
    }

    /// The provider's configured `base_url`, when it set one through the
    /// provider table.
    pub fn base_url(&self) -> Option<&str> {
        self.compatible().and_then(|c| c.base_url.as_deref())
    }

    /// The environment variable name that holds the API key for this provider.
    pub fn api_key_env_var(&self) -> &'static str {
        match self.provider {
            ModelProvider::Openai(_) => "OPENAI_API_KEY",
            ModelProvider::Gemini => "GEMINI_API_KEY",
            ModelProvider::Ollama(_) | ModelProvider::Lmstudio(_) => "",
            ModelProvider::Anthropic => "ANTHROPIC_API_KEY",
        }
    }

    /// Resolve the API key: explicit config value → env var → dummy for local providers.
    pub fn resolve_api_key(&self) -> String {
        if let Some(key) = &self.api_key {
            return key.expose();
        }
        // Local providers don't require a real key — use a dummy so the OpenAI
        // client can still set the Authorization header without panicking.
        match self.provider {
            ModelProvider::Ollama(_) | ModelProvider::Lmstudio(_) => {
                return "local".to_string();
            }
            ModelProvider::Anthropic | ModelProvider::Gemini | ModelProvider::Openai(_) => {}
        }
        let env_var = self.api_key_env_var();
        if env_var.is_empty() {
            return String::new();
        }
        std::env::var(env_var).unwrap_or_default()
    }

    /// Resolve the effective API base URL.
    /// Priority: provider `base_url` → provider default → $OPENAI_API_BASE (openai only).
    pub fn effective_base_url(&self) -> String {
        if let Some(u) = self.base_url() {
            return u.to_string();
        }
        match &self.provider {
            ModelProvider::Ollama(_) => "http://localhost:11434/v1".to_string(),
            ModelProvider::Lmstudio(_) => "http://localhost:1234/v1".to_string(),
            ModelProvider::Openai(_) => std::env::var("OPENAI_API_BASE")
                .unwrap_or_else(|_| "https://api.openai.com/v1".to_string()),
            ModelProvider::Anthropic | ModelProvider::Gemini => String::new(),
        }
    }

    /// Maximum tokens the model may generate per response.
    /// `max_tokens` from the config wins; otherwise 8192.
    pub fn effective_max_tokens(&self) -> u32 {
        self.max_tokens.unwrap_or(8192)
    }

    /// Context-window size in tokens.  `context_window_tokens` wins; otherwise
    /// a built-in table is consulted.  Local/unknown models default to 32 768.
    pub fn context_window(&self) -> u32 {
        if let Some(override_val) = self.context_window_tokens {
            return override_val;
        }
        let m = self.model.as_str();
        if m.starts_with("claude") {
            200_000
        } else if m.starts_with("gemini-1.5-pro") {
            2_000_000
        } else if m.starts_with("gemini") {
            1_000_000
        } else if m.starts_with("gpt-5") {
            400_000
        } else if m.starts_with("gpt-4.1") {
            1_047_576
        } else if m.starts_with("gpt-4o") || m.starts_with("gpt-4-turbo") {
            128_000
        } else if m.starts_with("gpt-3.5") {
            16_000
        } else if m.starts_with("o1-mini") {
            128_000
        } else if m.starts_with("o1") || m.starts_with("o3") || m.starts_with("o4") {
            200_000
        } else {
            32_768
        }
    }

    /// Resolve pricing for this model entry.
    /// Returns a `Pricing` struct with rates from the user's config, or `None`
    /// if no cost fields are set (cost accounting will report `$0+` for the model).
    /// User-set rates win over the local-provider zero: an `ollama`/`lmstudio`
    /// entry with any `*_cost_per_mtok` field set is priced at those rates
    /// (unset fields at 0.0, `PricingSource::UserConfig`). A local entry with
    /// no rates at all returns `Pricing::zero()` (`PricingSource::Local`).
    pub fn pricing(&self) -> Option<Pricing> {
        let has_user = self.input_cost_per_mtok.is_some()
            || self.output_cost_per_mtok.is_some()
            || self.cache_read_cost_per_mtok.is_some()
            || self.cache_write_cost_per_mtok.is_some();

        if has_user {
            return Some(Pricing {
                input_per_mtok: self.input_cost_per_mtok.unwrap_or(0.0),
                output_per_mtok: self.output_cost_per_mtok.unwrap_or(0.0),
                cache_read_per_mtok: self.cache_read_cost_per_mtok.unwrap_or(0.0),
                cache_write_per_mtok: self.cache_write_cost_per_mtok.unwrap_or(0.0),
                source: PricingSource::UserConfig,
            });
        }

        if matches!(
            self.provider,
            ModelProvider::Ollama(_) | ModelProvider::Lmstudio(_)
        ) {
            return Some(Pricing::zero());
        }

        None
    }
}

// ---------------------------------------------------------------------------
// Pricing schema
// ---------------------------------------------------------------------------

/// Where a pricing rate originated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum PricingSource {
    /// Rate came from the user's `config.toml` `[models.<name>]` section.
    /// Alias covers records written before pricing moved to config-only.
    #[serde(alias = "BuiltinDefault")]
    UserConfig,
    /// Provider is local (ollama, lmstudio) and no user rate is set —
    /// all rates are 0.0.
    Local,
    /// Model is not recognized and no user pricing was set.
    Unknown,
}

/// Resolved per-model pricing rates (per million tokens, in USD).
///
/// All fields are concrete `f64` values — the resolution from `Option<f64>`
/// config fields to defaults happens in `ModelEntry::pricing()`.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pricing {
    /// Input cost per 1M tokens (USD).
    pub input_per_mtok: f64,
    /// Output cost per 1M tokens (USD).
    pub output_per_mtok: f64,
    /// Cache-read cost per 1M tokens (USD).
    pub cache_read_per_mtok: f64,
    /// Cache-write cost per 1M tokens (USD).
    pub cache_write_per_mtok: f64,
    /// Where these rates came from.
    pub source: PricingSource,
}

impl Pricing {
    /// Constructor for local providers — all rates are zero.
    pub fn zero() -> Self {
        Pricing {
            input_per_mtok: 0.0,
            output_per_mtok: 0.0,
            cache_read_per_mtok: 0.0,
            cache_write_per_mtok: 0.0,
            source: PricingSource::Local,
        }
    }
}

pub(super) fn default_models() -> std::collections::HashMap<String, ModelEntry> {
    let mut m = std::collections::HashMap::new();
    m.insert("default".to_string(), ModelEntry::default());
    m
}

/// Global AI settings from the `[ai]` section of `config.toml`.
/// Provider and model configuration has moved to `[models.<name>]` entries.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct AiConfig {
    /// Name of a role in `etc/prompts/` (without `.md`) or a built-in
    /// (`daemoneye`, `sre`): the role's text, then the built-in base, make
    /// the system prompt. A role with no text falls back to `daemoneye`.
    /// Defaults to `"daemoneye"`.
    #[serde(default = "default_role")]
    pub role: String,
    /// Removed in 2.24.0, replaced by `role`: accepted so an old config
    /// still loads, and never read. `key_changes` warns at `ai.prompt`, and
    /// the daemon removes the line at start.
    #[serde(default, rename = "prompt", skip_serializing)]
    #[schemars(skip)]
    pub(crate) _removed_prompt: Option<serde::de::IgnoredAny>,
    /// Max wait for the first real token of a response. Covers slow
    /// prefill on long prompts. Defaults to `"10m"`.
    #[serde(default = "default_first_token_timeout")]
    pub first_token_timeout: super::units::ConfigDuration,
    /// Max gap between chunks once the stream has produced a token.
    /// Defaults to `"4m"`.
    #[serde(default = "default_stream_idle_timeout")]
    pub stream_idle_timeout: super::units::ConfigDuration,
    /// TCP/TLS connect budget. Defaults to `"30s"`.
    #[serde(default = "default_connect_timeout")]
    pub connect_timeout: super::units::ConfigDuration,
}

impl AiConfig {
    /// The three stream budget fields converted to the durations `ai`'s
    /// `StreamTimeouts` holds. Same conversions the old
    /// `ai::init_stream_timeouts(&AiConfig)` did in place.
    pub fn stream_timeouts(&self) -> crate::ai::StreamTimeouts {
        crate::ai::StreamTimeouts {
            first_token: self.first_token_timeout.get(),
            stream_idle: self.stream_idle_timeout.get(),
            connect: self.connect_timeout.get(),
        }
    }
}

fn default_role() -> String {
    "daemoneye".to_string()
}

fn default_first_token_timeout() -> super::units::ConfigDuration {
    super::units::ConfigDuration::from_secs(600)
}

fn default_stream_idle_timeout() -> super::units::ConfigDuration {
    super::units::ConfigDuration::from_secs(240)
}

fn default_connect_timeout() -> super::units::ConfigDuration {
    super::units::ConfigDuration::from_secs(30)
}

impl Default for AiConfig {
    fn default() -> Self {
        AiConfig {
            role: default_role(),
            _removed_prompt: None,
            first_token_timeout: default_first_token_timeout(),
            stream_idle_timeout: default_stream_idle_timeout(),
            connect_timeout: default_connect_timeout(),
        }
    }
}

impl Config {
    /// One human-readable problem per bad `[hosts.<name>]` entry, in a
    /// stable order. Never panics and never stops the daemon: a typo'd host
    /// must not take the whole thing down, so the caller only logs what
    /// comes back.
    pub fn host_problems(entry: &HostEntry, name: &str) -> Vec<String> {
        let mut problems = Vec::new();
        if entry.ssh.trim().is_empty() {
            problems.push(format!(
                "[hosts.{name}] ssh is empty or whitespace — every host needs a destination; \
                 set ssh = \"user@hostname\" (or a bare alias from ~/.ssh/config)."
            ));
        }
        if crate::host::HostId::is_local_spelling(name) {
            problems.push(format!(
                "[hosts.{name}] `{}` is reserved — it names the daemon host itself and cannot \
                 be a [hosts] entry; remove this block and rely on HostId::Local.",
                name.to_ascii_lowercase()
            ));
            return problems;
        }
        if let Err(err) = HostId::parse(name) {
            problems.push(format!("[hosts.{name}] invalid host name: {err}"));
        }
        problems
    }

    /// Walk `[hosts.*]` and return one human-readable problem per bad entry.
    /// The diagnostic-producing form is `load.rs`'s `host_diagnostics`, which
    /// goes through [`Config::host_problems`].
    pub fn validate_hosts(&self) -> Vec<String> {
        let mut names: Vec<&String> = self.hosts.keys().collect();
        names.sort();
        let mut problems = Vec::new();
        for name in names {
            problems.extend(Config::host_problems(&self.hosts[name], name));
        }
        problems
    }

    /// One warning per `[hosts.<name>]` entry whose `ssh` names the daemon's
    /// own machine (M37 phase-06): `open_shell` opens such a host as the
    /// daemon host itself (M52 phase-11e), while the other host tools
    /// (`run_terminal_command`, `edit_file`, `read_file`) refuse it —
    /// there is nothing to ssh to. Signature-and-output sibling of
    /// [`Config::validate_hosts`]: the caller only logs what comes back, and
    /// a typo'd entry never stops the daemon.
    pub fn self_host_problems(&self, daemon_hostname: &str) -> Vec<String> {
        let mut problems = Vec::new();
        for (name, entry) in &self.hosts {
            if crate::host::is_self_destination(&entry.ssh, daemon_hostname) {
                problems.push(format!(
                    "[hosts.{name}] ssh = \"{}\" names the daemon host ({daemon_hostname}); \
                     open_shell opens host: \"{name}\" as the daemon host itself, while \
                     run_terminal_command / edit_file / read_file refuse it — point ssh \
                     at another machine, or omit host to run here.",
                    entry.ssh
                ));
            }
        }
        problems
    }
}

/// Parse a bare provider word through the same deserialize path a config
/// file takes. Test fixtures build entries exactly as production does.
#[cfg(test)]
pub(crate) fn parse_provider(word: &str) -> ModelProvider {
    #[derive(serde::Deserialize)]
    struct Wrapper {
        provider: ModelProvider,
    }
    let text = format!("provider = \"{word}\"");
    let wrapper: Wrapper =
        toml::from_str(&text).unwrap_or_else(|err| panic!("valid provider word `{word}`: {err}"));
    wrapper.provider
}

/// Parse a bare effort word through the same deserialize path a config file
/// takes. Test fixtures build entries exactly as production does.
#[cfg(test)]
pub(crate) fn parse_effort(word: &str) -> crate::ai::ReasoningEffort {
    #[derive(serde::Deserialize)]
    struct Wrapper {
        reasoning_effort: crate::ai::ReasoningEffort,
    }
    let text = format!("reasoning_effort = \"{word}\"");
    let wrapper: Wrapper =
        toml::from_str(&text).unwrap_or_else(|err| panic!("valid effort word `{word}`: {err}"));
    wrapper.reasoning_effort
}

#[cfg(test)]
mod provider_tests {
    use super::*;

    fn check(text: &str) -> crate::config::ConfigCheck {
        crate::config::check_config_text(std::path::Path::new("config.toml"), text)
    }

    fn path_of(path: &crate::config::KeyPath) -> Vec<&str> {
        path.0
            .iter()
            .map(|seg| match seg {
                crate::config::Segment::Key(k) => k.as_str(),
                crate::config::Segment::Index(i) => {
                    let _ = i;
                    unreachable!("models paths have no array indexes")
                }
            })
            .collect()
    }

    fn entry_with_provider(provider_toml: &str) -> crate::config::ConfigCheck {
        check(&format!("[models.default]\nprovider = {provider_toml}\n"))
    }

    fn provider_of(text: &str) -> ModelProvider {
        check(text)
            .into_config(std::path::Path::new("config.toml"))
            .and_then(|cfg| {
                cfg.models
                    .get("default")
                    .map(|e| e.provider.clone())
                    .ok_or_else(|| anyhow::anyhow!("no [models.default]"))
            })
            .unwrap_or_else(|err| panic!("valid provider config must load: {err:#}"))
    }

    #[test]
    fn model_provider_forms_parse() {
        for (word, expected) in [
            ("anthropic", ModelProvider::Anthropic),
            ("gemini", ModelProvider::Gemini),
            (
                "openai",
                ModelProvider::Openai(CompatibleProvider::default()),
            ),
            (
                "ollama",
                ModelProvider::Ollama(CompatibleProvider::default()),
            ),
            (
                "lmstudio",
                ModelProvider::Lmstudio(CompatibleProvider::default()),
            ),
        ] {
            assert_eq!(
                provider_of(&format!("[models.default]\nprovider = \"{word}\"\n")),
                expected,
                "bare word `{word}`"
            );
        }

        assert_eq!(
            provider_of(
                "[models.default]\nprovider = { openai = { base_url = \"https://proxy/v1\" } }\n"
            ),
            ModelProvider::Openai(CompatibleProvider {
                base_url: Some("https://proxy/v1".to_string()),
            }),
            "openai table form keeps base_url"
        );
        assert_eq!(
            provider_of("[models.default]\nprovider = { ollama = {} }\n"),
            ModelProvider::Ollama(CompatibleProvider::default()),
            "an empty inner table is valid"
        );
        assert_eq!(
            provider_of(
                "[models.default]\nprovider = { lmstudio = { base_url = \"http://h:1234/v1\" } }\n"
            ),
            ModelProvider::Lmstudio(CompatibleProvider {
                base_url: Some("http://h:1234/v1".to_string()),
            }),
            "lmstudio table form keeps base_url"
        );

        let base = |word: &str, extra: &str| {
            let cfg = check(&format!("[models.default]\nprovider = {word}\n{extra}"))
                .into_config(std::path::Path::new("config.toml"))
                .expect("valid provider config");
            cfg.models["default"].effective_base_url()
        };
        assert_eq!(base("\"anthropic\"", ""), "", "anthropic has no base URL");
        assert_eq!(
            base("\"ollama\"", ""),
            "http://localhost:11434/v1",
            "bare ollama gets its default base URL"
        );
        assert_eq!(
            base("\"lmstudio\"", ""),
            "http://localhost:1234/v1",
            "bare lmstudio gets its default base URL"
        );
        assert_eq!(
            base(
                "{ ollama = { base_url = \"http://gpu-box:11434/v1\" } }",
                ""
            ),
            "http://gpu-box:11434/v1",
            "a configured URL wins over the default"
        );
        assert_eq!(base("\"gemini\"", ""), "", "gemini has no base URL");
    }

    #[test]
    fn model_provider_unknown_word_is_an_error() {
        let check = entry_with_provider("\"claude\"");
        let errors: Vec<_> = check
            .diagnostics
            .iter()
            .filter(|d| d.severity == crate::config::Severity::Error)
            .collect();
        assert_eq!(errors.len(), 1, "exactly one error: {errors:?}");
        let d = errors[0];
        assert_eq!(
            path_of(&d.path),
            ["models", "default", "provider"],
            "the error is at models.default.provider: {:?}",
            d.path
        );
        assert!(
            d.message.contains("anthropic") && d.message.contains("lmstudio"),
            "the message names the valid words: {}",
            d.message
        );
    }

    #[test]
    fn model_provider_table_only_for_compatible() {
        for provider_toml in [
            "{ anthropic = { base_url = \"x\" } }",
            "{ gemini = {} }",
            "{ openai = {}, ollama = {} }",
            "{ ollama = { url = \"x\" } }",
        ] {
            let check = entry_with_provider(provider_toml);
            let errors: Vec<_> = check
                .diagnostics
                .iter()
                .filter(|d| d.severity == crate::config::Severity::Error)
                .collect();
            assert_eq!(errors.len(), 1, "{provider_toml}: one error: {errors:?}");
            let d = errors[0];
            let path = path_of(&d.path);
            assert!(
                path.starts_with(&["models", "default", "provider"]),
                "{provider_toml}: path under models.default.provider: {path:?}"
            );
        }
    }

    #[test]
    fn model_provider_old_base_url_is_refused() {
        let text = "[models.default]\nprovider = \"anthropic\"\nbase_url = \"http://h/v1\"\n";
        let path = std::path::Path::new("config.toml");
        let check = check(text);
        let errors: Vec<_> = check
            .diagnostics
            .iter()
            .filter(|d| d.severity == crate::config::Severity::Error)
            .collect();
        assert_eq!(errors.len(), 1, "exactly one error in total: {errors:?}");
        assert_eq!(
            path_of(&errors[0].path),
            ["models", "default", "base_url"],
            "the error is at models.default.base_url"
        );
        assert!(
            errors[0].message.contains("2.18.0"),
            "the message names the version: {}",
            errors[0].message
        );
        assert!(
            errors[0].message.contains("provider = {"),
            "the message names the new form: {}",
            errors[0].message
        );
        let err = check.into_config(path).expect_err("a removed key refuses");
        assert!(
            err.downcast_ref::<crate::config::RemovedKeysError>()
                .is_some(),
            "into_config returns a RemovedKeysError: {err:#}"
        );
    }

    #[test]
    fn old_base_url_message_names_the_entry_provider() {
        let check = check("[models.default]\nprovider = \"ollama\"\nbase_url = \"http://h/v1\"\n");
        let errors: Vec<_> = check
            .diagnostics
            .iter()
            .filter(|d| d.severity == crate::config::Severity::Error)
            .collect();
        assert_eq!(errors.len(), 1, "exactly one error: {errors:?}");
        assert_eq!(path_of(&errors[0].path), ["models", "default", "base_url"]);
        assert!(
            errors[0].message.contains("provider = { ollama = {")
                && !errors[0].message.contains("openai ="),
            "the message names the entry's own provider: {}",
            errors[0].message
        );
    }

    #[test]
    fn wrong_type_provider_message_reads_once() {
        let check = entry_with_provider("3");
        let errors: Vec<_> = check
            .diagnostics
            .iter()
            .filter(|d| d.severity == crate::config::Severity::Error)
            .collect();
        assert_eq!(errors.len(), 1, "exactly one error: {errors:?}");
        assert_eq!(path_of(&errors[0].path), ["models", "default", "provider"]);
        assert!(
            !errors[0].message.contains("expected expected"),
            "\"expected\" appears once: {}",
            errors[0].message
        );
    }

    #[test]
    fn model_provider_serializes_as_it_parses() {
        let providers = [
            ModelProvider::Anthropic,
            ModelProvider::Gemini,
            ModelProvider::Openai(CompatibleProvider::default()),
            ModelProvider::Openai(CompatibleProvider {
                base_url: Some("https://proxy/v1".to_string()),
            }),
            ModelProvider::Ollama(CompatibleProvider::default()),
            ModelProvider::Ollama(CompatibleProvider {
                base_url: Some("http://h:11434/v1".to_string()),
            }),
            ModelProvider::Lmstudio(CompatibleProvider::default()),
            ModelProvider::Lmstudio(CompatibleProvider {
                base_url: Some("http://h:1234/v1".to_string()),
            }),
        ];
        for provider in providers {
            let entry = ModelEntry {
                provider: provider.clone(),
                ..ModelEntry::default()
            };
            let text = toml::to_string(&entry)
                .unwrap_or_else(|err| panic!("serializing {provider:?}: {err}"));
            let back: ModelEntry = toml::from_str(&text)
                .unwrap_or_else(|err| panic!("the output parses back: {text}: {err}"));
            assert_eq!(
                back.provider, provider,
                "{provider:?} round-trips through toml"
            );
            assert_eq!(back.model, entry.model);
            assert_eq!(back.context_window_tokens, entry.context_window_tokens);

            let has_base_url = match &provider {
                ModelProvider::Openai(c)
                | ModelProvider::Ollama(c)
                | ModelProvider::Lmstudio(c) => c.base_url.is_some(),
                ModelProvider::Anthropic | ModelProvider::Gemini => false,
            };
            if !has_base_url {
                let word_line = format!("provider = \"{}\"", provider.name());
                assert!(
                    text.contains(&word_line),
                    "a bare provider writes the bare word: {text}"
                );
            }
            // base_url may only appear inside the provider table: at most one
            // occurrence, in the `[provider.<word>]` section.
            let base_url_lines: Vec<_> = text.lines().filter(|l| l.contains("base_url")).collect();
            assert!(
                base_url_lines.len() <= 1,
                "base_url appears more than once: {text}"
            );
            assert!(
                !has_base_url || !base_url_lines.is_empty(),
                "a base_url provider must write it: {text}"
            );
            assert_eq!(
                back.provider, provider,
                "{provider:?} round-trips through toml"
            );
        }
    }
}

#[cfg(test)]
mod effort_load_tests {
    use crate::config::diagnostic::Severity;

    fn check(text: &str) -> crate::config::ConfigCheck {
        crate::config::check_config_text(std::path::Path::new("config.toml"), text)
    }

    #[test]
    fn an_effort_the_provider_has_no_word_for_is_refused_at_its_path() {
        let out =
            check("[models.brain]\nprovider = \"anthropic\"\nreasoning_effort = \"minimal\"\n");
        assert!(
            out.config.is_none(),
            "an Error at load means no config: {:?}",
            out.diagnostics
        );
        let error = out
            .diagnostics
            .iter()
            .find(|d| d.severity == Severity::Error)
            .expect("one Error");
        assert_eq!(
            error.path.to_string(),
            "models.brain.reasoning_effort",
            "{error}"
        );
        assert!(
            error.message.contains("`minimal`") && error.message.contains("anthropic"),
            "the message names the level and the provider: {error}"
        );
        assert!(
            error.location.is_some(),
            "the key is located in the file: {error}"
        );
    }

    #[test]
    fn each_refused_level_is_one_error_and_medium_is_refused_by_no_provider() {
        for (provider, effort, refused) in [
            ("anthropic", "minimal", true),
            ("anthropic", "medium", false),
            ("gemini", "none", true),
            ("gemini", "max", true),
            ("gemini", "medium", false),
            ("openai", "none", false),
            ("openai", "max", false),
            ("openai", "medium", false),
            ("ollama", "max", false),
            ("lmstudio", "max", false),
        ] {
            let out = check(&format!(
                "[models.brain]\nprovider = \"{provider}\"\nreasoning_effort = \"{effort}\"\n"
            ));
            let errors: Vec<_> = out
                .diagnostics
                .iter()
                .filter(|d| d.severity == Severity::Error)
                .collect();
            assert_eq!(
                errors.len(),
                usize::from(refused),
                "{provider} `{effort}`: {errors:?}"
            );
            if refused {
                assert_eq!(
                    errors[0].path.to_string(),
                    "models.brain.reasoning_effort",
                    "{errors:?}"
                );
            }
        }
    }
}
