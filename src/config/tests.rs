use std::time::Duration;

use super::*;

fn parse_provider(word: &str) -> ModelProvider {
    crate::config::parse_provider(word)
}

// ── Default values ───────────────────────────────────────────────────────

#[test]
fn default_config_values_match_the_shipped_defaults() {
    let cfg = Config::default();
    let entry = cfg.resolve_model(None);
    assert_eq!(entry.provider.name(), "anthropic");
    assert_eq!(entry.model, "claude-sonnet-4-6");
    assert_eq!(cfg.ai.role, "daemoneye");
    assert_eq!(cfg.context.environment.as_str(), "personal");
    assert!(cfg.masking.extra_patterns.is_empty());
}

// ── TOML parsing ─────────────────────────────────────────────────────────

#[test]
fn parse_models_section() {
    let toml = r#"
            [models.default]
            provider = "openai"
            model    = "gpt-4o"

            [models.big]
            provider = "anthropic"
            model    = "claude-opus-4-6"

            [ai]
            role = "custom"
        "#;
    let cfg: Config = toml::from_str(toml).unwrap();
    let def = cfg.resolve_model(None);
    assert_eq!(def.provider.name(), "openai");
    assert_eq!(def.model, "gpt-4o");
    let big = cfg.resolve_model(Some("big"));
    assert_eq!(big.model, "claude-opus-4-6");
    assert_eq!(cfg.ai.role, "custom");
}

#[test]
fn parse_context_section() {
    let toml = r#"
            [context]
            environment = "production"
        "#;
    let cfg: Config = toml::from_str(toml).unwrap();
    assert_eq!(cfg.context.environment.as_str(), "production");
}

#[test]
fn parse_masking_section() {
    let toml = r#"
            [masking]
            extra_patterns = ["MYCO-[A-Z0-9]{8}", "sk_live_\\w+"]
        "#;
    let cfg: Config = toml::from_str(toml).unwrap();
    assert_eq!(cfg.masking.extra_patterns.len(), 2);
    assert_eq!(cfg.masking.extra_patterns[0], "MYCO-[A-Z0-9]{8}");
}

#[test]
fn missing_sections_fall_back_to_defaults() {
    let cfg: Config = toml::from_str("").unwrap();
    let entry = cfg.resolve_model(None);
    assert_eq!(entry.provider.name(), "anthropic");
    assert_eq!(cfg.context.environment.as_str(), "personal");
    assert!(cfg.masking.extra_patterns.is_empty());
}

#[test]
fn ai_timeout_keys_parse_and_default() {
    let toml = r#"
            [ai]
            first_token_timeout = "10s"
        "#;
    let cfg: Config = toml::from_str(toml).unwrap();
    assert_eq!(cfg.ai.first_token_timeout.get(), Duration::from_secs(10));
    assert_eq!(
        cfg.ai.stream_idle_timeout.get(),
        Duration::from_secs(240),
        "stream_idle_timeout must still default to 240 s"
    );
    assert_eq!(
        cfg.ai.connect_timeout.get(),
        Duration::from_secs(30),
        "connect_timeout must still default to 30 s"
    );

    let def = AiConfig::default();
    assert_eq!(def.first_token_timeout.get(), Duration::from_secs(600));
    assert_eq!(def.stream_idle_timeout.get(), Duration::from_secs(240));
    assert_eq!(def.connect_timeout.get(), Duration::from_secs(30));
}

#[test]
fn resolve_model_unknown_name_falls_back_to_default() {
    let cfg = Config::default();
    let entry = cfg.resolve_model(Some("nonexistent"));
    assert_eq!(entry.provider.name(), "anthropic");
}

#[test]
fn resolve_model_key_names_the_fallback() {
    let toml = r#"
            [models.default]
            provider = "anthropic"
            model    = "claude-sonnet-4-6"

            [models.big]
            provider = "anthropic"
            model    = "claude-opus-4-6"
        "#;
    let cfg: Config = toml::from_str(toml).unwrap();
    assert_eq!(cfg.resolve_model_key(Some("big")), "big");
    assert_eq!(cfg.resolve_model_key(Some("badkey")), "default");
    assert_eq!(cfg.resolve_model_key(None), "default");

    let toml = r#"
            [models.alpha]
            provider = "anthropic"
            model    = "claude-opus-4-6"
        "#;
    let cfg: Config = toml::from_str(toml).unwrap();
    assert_eq!(cfg.resolve_model_key(Some("x")), "alpha");
}

#[test]
fn available_models_returns_sorted_keys() {
    let toml = r#"
            [models.default]
            provider = "anthropic"
            model    = "claude-sonnet-4-6"
            [models.opus]
            provider = "anthropic"
            model    = "claude-opus-4-6"
            [models.local]
            provider = "ollama"
            model    = "llama3.2"
        "#;
    let cfg: Config = toml::from_str(toml).unwrap();
    let names = cfg.available_models();
    assert_eq!(names, vec!["default", "local", "opus"]);
}

// ── ModelEntry methods ───────────────────────────────────────────────────

#[test]
fn model_entry_context_window_claude() {
    let entry = ModelEntry {
        model: "claude-sonnet-4-6".to_string(),
        ..ModelEntry::default()
    };
    assert_eq!(entry.context_window(), 200_000);
}

#[test]
fn model_entry_context_window_override() {
    let entry = ModelEntry {
        context_window_tokens: Some(8192),
        ..ModelEntry::default()
    };
    assert_eq!(entry.context_window(), 8192);
}

#[test]
fn context_window_knows_current_openai_families() {
    let window = |model: &str| ModelEntry {
        model: model.to_string(),
        ..ModelEntry::default()
    };
    assert_eq!(
        window("gpt-5").context_window(),
        400_000,
        "gpt-5 should have a 400k window"
    );
    assert_eq!(
        window("gpt-5.2").context_window(),
        400_000,
        "gpt-5.2 should have a 400k window"
    );
    assert_eq!(
        window("gpt-5-mini").context_window(),
        400_000,
        "gpt-5-mini should have a 400k window"
    );
    assert_eq!(
        window("gpt-4.1").context_window(),
        1_047_576,
        "gpt-4.1 should have its 1 047 576 window"
    );
    assert_eq!(
        window("gpt-4.1-mini").context_window(),
        1_047_576,
        "gpt-4.1-mini should have its 1 047 576 window"
    );
    assert_eq!(
        window("o1").context_window(),
        200_000,
        "o1 should have a 200k window"
    );
    assert_eq!(
        window("o1-mini").context_window(),
        128_000,
        "o1-mini should have a 128k window"
    );
    assert_eq!(
        window("o3").context_window(),
        200_000,
        "o3 should have a 200k window"
    );
    assert_eq!(
        window("o3-mini").context_window(),
        200_000,
        "o3-mini should have a 200k window"
    );
    assert_eq!(
        window("o4-mini").context_window(),
        200_000,
        "o4-mini should have a 200k window"
    );
    assert_eq!(
        window("gpt-4o").context_window(),
        128_000,
        "gpt-4o keeps its 128k window"
    );
    assert_eq!(
        window("olmo-2").context_window(),
        32_768,
        "olmo-2 is not an OpenAI o-series and keeps the default"
    );
    assert_eq!(
        window("ollama-x").context_window(),
        32_768,
        "ollama-x is not an OpenAI o-series and keeps the default"
    );
}

// ── Built-in roles ───────────────────────────────────────────────────────

#[test]
fn builtin_roles_have_nonempty_text_and_the_base_carries_them() {
    for name in crate::config::BUILTIN_ROLES {
        let text = crate::config::role_text(name);
        assert!(
            text.is_some_and(|t| !t.is_empty()),
            "built-in role '{name}' has non-empty text"
        );
        let prompt = crate::config::system_prompt(name);
        assert!(
            prompt.ends_with(crate::config::BASE_PROMPT),
            "'{name}'s system prompt carries the base"
        );
    }
    assert!(!crate::config::BASE_PROMPT.is_empty());
}

// ── role_text fallback chain ─────────────────────────────────────────────

#[test]
fn role_text_falls_back_to_the_builtin_for_an_unknown_name() {
    let (_guard, _home) = crate::test_home();
    assert!(
        crate::config::role_text("sre").is_some(),
        "a built-in role has text without a file"
    );
    assert!(
        crate::config::role_text("__nonexistent_prompt_xyz__").is_none(),
        "a name with neither a file nor a built-in has no text"
    );
}

// ── LimitsConfig ─────────────────────────────────────────────────────────

#[test]
fn default_limits_match_current_hardcoded_constants() {
    let limits = LimitsConfig::default();
    assert_eq!(
        limits.per_tool_batch, 100,
        "must match MAX_SAME_TOOL_BATCH in server.rs"
    );
    assert_eq!(
        limits.tool_result_chars, 16_000,
        "must match MAX_TOOL_RESULT_CHARS in server.rs"
    );
    assert_eq!(
        limits.total_tool_calls_per_turn, 0,
        "new field defaults to uncapped"
    );
    assert_eq!(limits.max_turns, 0, "new field defaults to uncapped");
    assert_eq!(
        limits.max_tool_calls_per_session, 0,
        "new field defaults to uncapped"
    );
    assert!(limits.per_tool.is_empty());
}

#[test]
fn missing_limits_section_uses_defaults() {
    let cfg: Config = toml::from_str("").unwrap();
    assert_eq!(cfg.limits.per_tool_batch, 100);
    assert_eq!(cfg.limits.tool_result_chars, 16_000);
    assert_eq!(cfg.limits.total_tool_calls_per_turn, 0);
    assert_eq!(cfg.limits.max_turns, 0);
    assert_eq!(cfg.limits.max_tool_calls_per_session, 0);
}

#[test]
fn limits_section_parses_all_fields() {
    let toml = r#"
            [limits]
            per_tool_batch            = 200
            total_tool_calls_per_turn = 50
            tool_result_chars         = 8000
            max_turns                 = 100
            max_tool_calls_per_session = 500

            [limits.per_tool]
            read_file         = 300
            search_repository = 25
        "#;
    let cfg: Config = toml::from_str(toml).unwrap();
    let l = &cfg.limits;
    assert_eq!(l.per_tool_batch, 200);
    assert_eq!(l.total_tool_calls_per_turn, 50);
    assert_eq!(l.tool_result_chars, 8000);
    assert_eq!(l.max_turns, 100);
    assert_eq!(l.max_tool_calls_per_session, 500);
    assert_eq!(l.per_tool.get("read_file").copied(), Some(300));
    assert_eq!(l.per_tool.get("search_repository").copied(), Some(25));
}

#[test]
fn partial_limits_section_fills_remaining_defaults() {
    let toml = r#"
            [limits]
            max_turns = 40
        "#;
    let cfg: Config = toml::from_str(toml).unwrap();
    assert_eq!(cfg.limits.max_turns, 40);
    assert_eq!(cfg.limits.per_tool_batch, 100, "should still default");
    assert_eq!(cfg.limits.tool_result_chars, 16_000, "should still default");
}

#[test]
fn limits_zero_means_uncapped() {
    let toml = r#"
            [limits]
            per_tool_batch    = 0
            tool_result_chars = 0
        "#;
    let cfg: Config = toml::from_str(toml).unwrap();
    assert!(LimitsConfig::cap_u32(cfg.limits.per_tool_batch).is_none());
    assert!(LimitsConfig::cap_usize(cfg.limits.tool_result_chars).is_none());
}

#[test]
fn turn_timeout_parses_and_defaults_to_zero() {
    let toml = "[limits]\nturn_timeout = \"10s\"\n";
    let cfg: Config = toml::from_str(toml).unwrap();
    assert_eq!(cfg.limits.turn_timeout.get(), Duration::from_secs(10));

    let cfg: Config = toml::from_str("").unwrap();
    assert_eq!(
        cfg.limits.turn_timeout.get(),
        Duration::from_secs(0),
        "0s = no deadline"
    );
}

#[test]
fn cap_sentinels_map_zero_to_uncapped() {
    assert_eq!(LimitsConfig::cap_u32(0), None);
    assert_eq!(LimitsConfig::cap_u32(1), Some(1));
    assert_eq!(LimitsConfig::cap_u32(100), Some(100));
    assert_eq!(LimitsConfig::cap_usize(0), None);
    assert_eq!(LimitsConfig::cap_usize(1), Some(1));
    assert_eq!(LimitsConfig::cap_usize(80), Some(80));
}

#[test]
fn per_tool_cap_uses_override_over_global() {
    let mut limits = LimitsConfig::default(); // per_tool_batch = 100
    limits.per_tool.insert("read_file".to_string(), 200);
    assert_eq!(limits.per_tool_cap("read_file"), Some(200));
    assert_eq!(limits.per_tool_cap("search_repository"), Some(100)); // falls back to global
}

#[test]
fn per_tool_cap_zero_means_uncapped() {
    let mut limits = LimitsConfig::default();
    limits.per_tool.insert("read_file".to_string(), 0);
    assert_eq!(limits.per_tool_cap("read_file"), None);

    let limits = LimitsConfig {
        per_tool_batch: 0,
        ..LimitsConfig::default()
    };
    assert_eq!(limits.per_tool_cap("read_file"), None);
    assert_eq!(limits.per_tool_cap("get_shell_context"), None);
}

#[test]
fn approval_gated_per_tool_entry_is_a_warning_diagnostic() {
    let mut limits = LimitsConfig::default();
    limits
        .per_tool
        .insert("run_terminal_command".to_string(), 5);
    let diagnostics = limits.diagnostics("config.toml");
    assert_eq!(diagnostics.len(), 1, "one diagnostic: {diagnostics:?}");
    assert_eq!(
        diagnostics[0].path.to_string(),
        "limits.per_tool.run_terminal_command"
    );
    assert!(
        diagnostics[0]
            .message
            .contains("approval-gated and exempt from per-tool caps"),
        "the message names the exemption: {diagnostics:?}"
    );
    assert!(
        LimitsConfig::default()
            .diagnostics("config.toml")
            .is_empty(),
        "a clean [limits] gives no diagnostics"
    );
}

#[test]
fn compaction_config_defaults_and_validation() {
    // A partial [compaction] section: only compact_at_pct set; the rest
    // must default.
    let toml_src = r#"
            [models.default]
            provider = "anthropic"
            api_key  = "sk-ant-test"
            model    = "claude-sonnet-4-6"

            [compaction]
            compact_at_pct = 70
        "#;
    let cfg: Config = toml::from_str(toml_src).unwrap();
    assert_eq!(cfg.compaction.compact_at_pct, 70);
    assert_eq!(cfg.compaction.elide_at_pct, 50);
    assert_eq!(cfg.compaction.target_pct, 40);
    assert_eq!(cfg.compaction.emergency_pct, 85);

    // An invalid pair (target_pct >= compact_at_pct) must warn (as a
    // diagnostic) and fall back to defaults so hysteresis is preserved.
    let text = "[models.default]\nprovider = \"anthropic\"\nmodel = \"m\"\n\
                [compaction]\ncompact_at_pct = 60\ntarget_pct = 80\n";
    let check = check_config_text(std::path::Path::new("config.toml"), text);
    let d = CompactionConfig::default();
    let corrected = check.config.expect("a compaction warning does not refuse");
    assert_eq!(corrected.compaction.target_pct, d.target_pct);
    assert_eq!(corrected.compaction.compact_at_pct, d.compact_at_pct);
    assert!(
        check
            .diagnostics
            .iter()
            .any(|diag| diag.message.contains("hysteresis is lost")),
        "the correction is reported: {:?}",
        check.diagnostics
    );
}

#[test]
fn config_migration_old_toml_without_limits_section_matches_constants() {
    // A config.toml that predates [limits] must parse cleanly and produce
    // exactly the same numeric constants that were previously hardcoded.
    let old_config = r#"
            [models.default]
            provider = "anthropic"
            api_key  = "sk-ant-test"
            model    = "claude-sonnet-4-6"
        "#;
    let cfg: Config = toml::from_str(old_config).unwrap();
    assert_eq!(
        cfg.limits.per_tool_batch, 100,
        "must match legacy MAX_SAME_TOOL_BATCH = 100"
    );
    assert_eq!(
        cfg.limits.tool_result_chars, 16_000,
        "must match legacy MAX_TOOL_RESULT_CHARS = 16_000"
    );
    assert_eq!(
        cfg.limits.total_tool_calls_per_turn, 0,
        "new — default uncapped"
    );
    assert_eq!(cfg.limits.max_turns, 0, "new — default uncapped");
    assert_eq!(
        cfg.limits.max_tool_calls_per_session, 0,
        "new — default uncapped"
    );
    assert!(
        cfg.limits.per_tool.is_empty(),
        "new — no overrides by default"
    );
}

// ── Pricing schema (Phase 1) ─────────────────────────────────────────────

#[test]
fn model_entry_with_explicit_pricing_overrides_defaults() {
    let entry = ModelEntry {
        provider: parse_provider("anthropic"),
        model: "claude-sonnet-4-6".to_string(),
        input_cost_per_mtok: Some(5.0),
        output_cost_per_mtok: Some(20.0),
        cache_read_cost_per_mtok: Some(0.50),
        cache_write_cost_per_mtok: Some(6.25),
        ..ModelEntry::default()
    };
    let pricing = entry.pricing().expect("pricing must resolve");
    assert_eq!(pricing.input_per_mtok, 5.0);
    assert_eq!(pricing.output_per_mtok, 20.0);
    assert_eq!(pricing.cache_read_per_mtok, 0.50);
    assert_eq!(pricing.cache_write_per_mtok, 6.25);
    assert_eq!(pricing.source, PricingSource::UserConfig);
}

#[test]
fn model_entry_without_pricing_returns_none() {
    // No cost fields in config → Unknown pricing; cost accounting reports $0+.
    let entry = ModelEntry {
        provider: parse_provider("anthropic"),
        model: "claude-sonnet-4-6".to_string(),
        ..ModelEntry::default()
    };
    assert!(entry.pricing().is_none());
}

#[test]
fn model_entry_no_cost_fields_returns_none() {
    // Any model without cost fields in config returns None regardless of name.
    for model in &["claude-unknown-future-model", "claude-sonnet-4-6", "gpt-4o"] {
        let entry = ModelEntry {
            provider: parse_provider("anthropic"),
            model: model.to_string(),
            ..ModelEntry::default()
        };
        assert!(entry.pricing().is_none(), "expected None for {model}");
    }
}

#[test]
fn local_provider_pricing_is_zero() {
    for provider in &["ollama", "lmstudio"] {
        let entry = ModelEntry {
            provider: parse_provider(provider),
            model: "some-local-model".to_string(),
            ..ModelEntry::default()
        };
        let pricing = entry.pricing().expect("local pricing must resolve");
        assert_eq!(pricing.input_per_mtok, 0.0);
        assert_eq!(pricing.output_per_mtok, 0.0);
        assert_eq!(pricing.cache_read_per_mtok, 0.0);
        assert_eq!(pricing.cache_write_per_mtok, 0.0);
        assert_eq!(pricing.source, PricingSource::Local);
    }
}

#[test]
fn local_provider_with_user_rates_uses_them() {
    for provider in &["ollama", "lmstudio"] {
        let entry = ModelEntry {
            provider: parse_provider(provider),
            model: "some-local-model".to_string(),
            input_cost_per_mtok: Some(1.0),
            output_cost_per_mtok: Some(2.0),
            cache_read_cost_per_mtok: Some(0.1),
            cache_write_cost_per_mtok: Some(0.2),
            ..ModelEntry::default()
        };
        let pricing = entry.pricing().expect("user rates must resolve pricing");
        assert_eq!(pricing.input_per_mtok, 1.0, "{provider}: input rate");
        assert_eq!(pricing.output_per_mtok, 2.0, "{provider}: output rate");
        assert_eq!(
            pricing.cache_read_per_mtok, 0.1,
            "{provider}: cache-read rate"
        );
        assert_eq!(
            pricing.cache_write_per_mtok, 0.2,
            "{provider}: cache-write rate"
        );
        assert_eq!(pricing.source, PricingSource::UserConfig);
    }
}

#[test]
fn local_provider_partial_rates_price_unset_buckets_at_zero() {
    let entry = ModelEntry {
        provider: parse_provider("ollama"),
        model: "some-local-model".to_string(),
        output_cost_per_mtok: Some(3.0),
        ..ModelEntry::default()
    };
    let pricing = entry.pricing().expect("one set rate must resolve pricing");
    assert_eq!(pricing.input_per_mtok, 0.0); // unset → zero
    assert_eq!(pricing.output_per_mtok, 3.0); // user value
    assert_eq!(pricing.cache_read_per_mtok, 0.0); // unset → zero
    assert_eq!(pricing.cache_write_per_mtok, 0.0); // unset → zero
    assert_eq!(pricing.source, PricingSource::UserConfig);
}

#[test]
fn pricing_partial_override_unset_fields_are_zero() {
    // User sets input rate only; unset fields default to 0.0.
    let entry = ModelEntry {
        provider: parse_provider("anthropic"),
        model: "claude-sonnet-4-6".to_string(),
        input_cost_per_mtok: Some(4.0),
        ..ModelEntry::default()
    };
    let pricing = entry.pricing().expect("pricing must resolve");
    assert_eq!(pricing.input_per_mtok, 4.0); // user value
    assert_eq!(pricing.output_per_mtok, 0.0); // unset → zero
    assert_eq!(pricing.cache_read_per_mtok, 0.0); // unset → zero
    assert_eq!(pricing.cache_write_per_mtok, 0.0); // unset → zero
    assert_eq!(pricing.source, PricingSource::UserConfig);
}

#[test]
fn pricing_user_override_on_unknown_model_uses_zero_for_unset_rates() {
    // User sets input rate only on a model with no builtin entry.
    // Missing rates fall back to 0.0 (no builtin to merge with).
    let entry = ModelEntry {
        provider: parse_provider("anthropic"),
        model: "claude-unknown-future-model".to_string(),
        input_cost_per_mtok: Some(6.0),
        ..ModelEntry::default()
    };
    let pricing = entry
        .pricing()
        .expect("pricing must resolve when user sets a rate");
    assert_eq!(pricing.input_per_mtok, 6.0); // user override
    assert_eq!(pricing.output_per_mtok, 0.0); // zero fallback (no builtin)
    assert_eq!(pricing.cache_read_per_mtok, 0.0); // zero fallback
    assert_eq!(pricing.cache_write_per_mtok, 0.0); // zero fallback
    assert_eq!(pricing.source, PricingSource::UserConfig);
}

// ── SandboxConfig ────────────────────────────────────────────────────────

#[test]
fn sandbox_defaults_are_disabled() {
    let sbx = SandboxConfig::default();
    assert!(!sbx.enabled);
    assert!(!sbx.limits.cpus.is_nan());
}

#[test]
fn sandbox_limits_defaults_match_documented_values() {
    let l = SandboxLimits::default();
    assert_eq!(l.memory.get(), 1024 * 1024 * 1024);
    assert_eq!(l.cpus, 2.0);
}

#[test]
fn missing_sandbox_section_uses_defaults() {
    let toml_src = r#"
            [models.default]
            provider = "anthropic"
            api_key  = "sk-ant-test"
            model    = "claude-sonnet-4-6"
        "#;
    let cfg: Config = toml::from_str(toml_src).unwrap();
    let sbx = &cfg.sandbox;
    assert!(!sbx.enabled);
    assert_eq!(sbx.limits.memory.get(), 1024 * 1024 * 1024);
    assert_eq!(sbx.limits.cpus, 2.0);
    assert!(sbx.profile.is_empty());
    assert!(sbx.script_profile.is_none());
}

#[test]
fn sandbox_section_parses_surviving_fields() {
    let toml_src = r#"
            [models.default]
            provider = "anthropic"
            api_key  = "sk-ant-test"
            model    = "claude-sonnet-4-6"

            [sandbox]
            enabled        = true
            script_profile = "researcher"

            [sandbox.limits]
            memory = "2GiB"
            cpus   = 4.0
        "#;
    let cfg: Config = toml::from_str(toml_src).unwrap();
    let sbx = &cfg.sandbox;
    assert!(sbx.enabled);
    assert_eq!(sbx.limits.memory.get(), 2 * 1024 * 1024 * 1024);
    assert_eq!(sbx.limits.cpus, 4.0);
    assert_eq!(sbx.script_profile.as_deref(), Some("researcher"));
}

#[test]
fn partial_sandbox_section_fills_remaining_defaults() {
    let toml_src = r#"
            [models.default]
            provider = "anthropic"
            api_key  = "sk-ant-test"
            model    = "claude-sonnet-4-6"

            [sandbox]
            enabled = true
        "#;
    let cfg: Config = toml::from_str(toml_src).unwrap();
    let sbx = &cfg.sandbox;
    assert!(sbx.enabled);
    assert_eq!(sbx.limits.memory.get(), 1024 * 1024 * 1024);
    assert_eq!(sbx.limits.cpus, 2.0);
}

#[test]
fn sandbox_profile_table_parses_named_profiles() {
    let toml_src = r#"
            [models.default]
            provider = "anthropic"
            api_key  = "sk-ant-test"
            model    = "claude-sonnet-4-6"

            [sandbox.profile.researcher]
            network      = { proxy = { allow = ["crates.io"] } }
        "#;
    let cfg: Config = toml::from_str(toml_src).unwrap();
    let prof = cfg
        .sandbox
        .profile
        .get("researcher")
        .expect("profile present");
    assert_eq!(
        prof.network,
        SandboxNetwork::Proxy(ProxyRules {
            allow: vec!["crates.io".to_string()],
            deny: Vec::new(),
        })
    );
    assert!(
        !cfg.sandbox.profile.contains_key("analyst"),
        "absent profile must not materialize"
    );
}

#[test]
fn sandbox_proxy_without_allow_is_a_warning_diagnostic() {
    let profile = SandboxProfile {
        network: SandboxNetwork::Proxy(ProxyRules::default()),
        ..SandboxProfile::default()
    };
    let mut sbx = SandboxConfig::default();
    sbx.profile.insert("researcher".to_string(), profile);
    let diagnostics = sbx.diagnostics("config.toml");
    assert!(
        diagnostics
            .iter()
            .any(|d| d.message.contains("network.proxy.allow")),
        "the proxy-without-allow warning is a diagnostic: {diagnostics:?}"
    );
}

#[test]
fn sandbox_warnings_default_is_empty() {
    let sbx = SandboxConfig::default();
    assert!(sbx.warnings().is_empty());
}

#[test]
fn sandbox_warnings_never_flag_shared_keys() {
    let sbx = SandboxConfig {
        enabled: true,
        limits: SandboxLimits {
            memory: crate::config::ByteSize::from_bytes(4 * 1024 * 1024 * 1024),
            cpus: 8.0,
        },
        ..SandboxConfig::default()
    };
    assert!(
        sbx.warnings().is_empty(),
        "shared keys must not warn: {:?}",
        sbx.warnings()
    );
}

#[test]
fn sandbox_warnings_sbx_proxy_profile_is_additive() {
    let sbx = SandboxConfig {
        profile: std::collections::HashMap::from([(
            "researcher".to_string(),
            SandboxProfile {
                network: SandboxNetwork::Proxy(ProxyRules::default()),
                ..SandboxProfile::default()
            },
        )]),
        ..SandboxConfig::default()
    };
    let warnings = sbx.warnings();
    assert_eq!(warnings.len(), 1, "got {warnings:#?}");
    assert!(
        warnings[0].contains("profile.researcher"),
        "got {warnings:#?}"
    );
    assert!(
        warnings[0].contains("global sbx network policy"),
        "got {warnings:#?}"
    );
    assert!(
        !warnings[0].contains("equivalent to"),
        "an empty proxy_allow is not equivalent to none under sbx: {warnings:#?}"
    );
}

#[test]
fn sandbox_warnings_list_profiles_in_name_order() {
    let sbx = SandboxConfig {
        profile: std::collections::HashMap::from([
            (
                "zeta".to_string(),
                SandboxProfile {
                    network: SandboxNetwork::Proxy(ProxyRules::default()),
                    ..SandboxProfile::default()
                },
            ),
            (
                "alpha".to_string(),
                SandboxProfile {
                    network: SandboxNetwork::Proxy(ProxyRules::default()),
                    ..SandboxProfile::default()
                },
            ),
        ]),
        ..SandboxConfig::default()
    };
    let warnings = sbx.warnings();
    assert_eq!(warnings.len(), 2, "got {warnings:#?}");
    assert!(warnings[0].contains("profile.alpha"), "got {warnings:#?}");
    assert!(warnings[1].contains("profile.zeta"), "got {warnings:#?}");
}

// ── ShellsConfig (M20 phase-01) ─────────────────────────────────────────

#[test]
fn shells_config_defaults_to_40_by_120() {
    let empty: Config = toml::from_str("[shells]\n").unwrap();
    assert_eq!(empty.shells.rows, 40, "rows must default to 40");
    assert_eq!(empty.shells.cols, 120, "cols must default to 120");
    assert_eq!(empty.shells.size(), (40, 120));

    let sized: Config = toml::from_str("[shells]\nrows = 50\ncols = 200\n").unwrap();
    assert_eq!((sized.shells.rows, sized.shells.cols), (50, 200));

    let shells = ShellsConfig::default();
    assert_eq!(shells.size(), (40, 120), "default().size() is (40, 120)");
}

#[test]
fn shells_size_clamps_nonsense() {
    let zero: Config = toml::from_str("[shells]\nrows = 0\ncols = 0\n").unwrap();
    assert_eq!(zero.shells.size(), (10, 40), "0 clamps to the floor");
    let huge: Config = toml::from_str("[shells]\nrows = 9999\ncols = 9999\n").unwrap();
    assert_eq!(huge.shells.size(), (200, 500), "9999 clamps to the ceiling");
    let sane: Config = toml::from_str("[shells]\nrows = 50\ncols = 200\n").unwrap();
    assert_eq!(sane.shells.size(), (50, 200), "a sane size passes through");
}

#[test]
fn shells_config_defaults() {
    let shells = ShellsConfig::default();
    assert_eq!(shells.max_per_owner, 5);
    assert_eq!(shells.exited_retention.get(), Duration::from_secs(300));
    assert_eq!(
        shells.log_retention.get(),
        Duration::from_secs(7 * 86_400),
        "the default is 7 days"
    );
    assert_eq!(shells.scrollback_lines, 5000);
}

#[test]
fn detach_close_defaults_to_60_and_zero_is_allowed() {
    let no_shells_table: Config = toml::from_str("[models.default]\n").unwrap();
    assert_eq!(
        no_shells_table.shells.detach_close.get(),
        Duration::from_secs(60),
        "a config with no [shells] table defaults detach_close to 60 s"
    );
    let zero: Config = toml::from_str("[shells]\ndetach_close = \"0s\"\n").unwrap();
    assert_eq!(
        zero.shells.detach_close.get(),
        Duration::from_secs(0),
        "detach_close = \"0s\" parses as 0 (never close on detach)"
    );
    let set: Config = toml::from_str("[shells]\ndetach_close = \"42s\"\n").unwrap();
    assert_eq!(
        set.shells.detach_close.get(),
        Duration::from_secs(42),
        "an explicit value passes through"
    );
}

#[test]
fn idle_reap_defaults_to_3600_and_zero_is_allowed() {
    let no_shells_table: Config = toml::from_str("[models.default]\n").unwrap();
    assert_eq!(
        no_shells_table.shells.idle_reap.get(),
        Duration::from_secs(3600),
        "a config with no [shells] table defaults idle_reap to 3600 s"
    );
    let zero: Config = toml::from_str("[shells]\nidle_reap = \"0s\"\n").unwrap();
    assert_eq!(
        zero.shells.idle_reap.get(),
        Duration::from_secs(0),
        "idle_reap = \"0s\" parses as 0 (never reap)"
    );
    let set: Config = toml::from_str("[shells]\nidle_reap = \"42s\"\n").unwrap();
    assert_eq!(
        set.shells.idle_reap.get(),
        Duration::from_secs(42),
        "an explicit value passes through"
    );
}

#[test]
fn shells_config_parses_from_toml() {
    let all: Config = toml::from_str(
        "[shells]\nmax_per_owner = 12\nexited_retention = \"999s\"\n\
             log_retention = \"30d\"\nscrollback_lines = 8000\n",
    )
    .unwrap();
    assert_eq!(all.shells.max_per_owner, 12);
    assert_eq!(all.shells.exited_retention.get(), Duration::from_secs(999));
    assert_eq!(
        all.shells.log_retention.get(),
        Duration::from_secs(30 * 86_400)
    );
    assert_eq!(all.shells.scrollback_lines, 8000);

    let partial: Config = toml::from_str("[shells]\nmax_per_owner = 12\n").unwrap();
    assert_eq!(partial.shells.max_per_owner, 12);
    assert_eq!(
        partial.shells.exited_retention.get(),
        Duration::from_secs(300),
        "exited_retention must still default"
    );
    assert_eq!(
        partial.shells.log_retention.get(),
        Duration::from_secs(7 * 86_400),
        "log_retention must still default"
    );
    assert_eq!(
        partial.shells.scrollback_lines, 5000,
        "scrollback_lines must still default"
    );
}

#[test]
fn shell_paths_are_under_the_runtime_tree() {
    let _guard = crate::test_home_guard();
    let shells = shells_dir();
    let logs = shell_logs_dir();
    let base = config_dir();
    assert!(
        shells.ends_with("var/run/shells"),
        "shells_dir() = {shells:?}"
    );
    assert!(
        logs.ends_with("var/log/shells"),
        "shell_logs_dir() = {logs:?}"
    );
    assert!(
        shells.starts_with(&base),
        "{shells:?} must start with {base:?}"
    );
    assert!(logs.starts_with(&base), "{logs:?} must start with {base:?}");
}

// ── [hosts] ──────────────────────────────────────────────────────────────

#[test]
fn hosts_default_to_empty() {
    let cfg = Config::default();
    assert!(
        cfg.hosts.is_empty(),
        "no [hosts] section must mean no hosts, got {:?}",
        cfg.hosts
    );
    let parsed: Config = toml::from_str("[models.default]\nprovider = \"ollama\"\n").unwrap();
    assert!(
        parsed.hosts.is_empty(),
        "a config with no [hosts] section parses and stays empty"
    );
}

#[test]
fn hosts_parse_from_toml() {
    let cfg: Config = toml::from_str(
        "[hosts.web01]\n\
             ssh = \"matt@web01.lan\"\n\
             tags = [\"web\", \"prod\"]\n\
             \n\
             [hosts.db01]\n\
             ssh = \"db01\"\n\
             sudo_scripts = [\"pg-failover\"]\n",
    )
    .unwrap();
    assert_eq!(cfg.hosts.len(), 2);
    let web01 = cfg.hosts.get("web01").expect("web01 must parse");
    assert_eq!(web01.ssh, "matt@web01.lan");
    assert_eq!(web01.tags, vec!["web".to_string(), "prod".to_string()]);
    let db01 = cfg.hosts.get("db01").expect("db01 must parse");
    assert_eq!(db01.ssh, "db01");
    assert_eq!(db01.sudo_scripts, vec!["pg-failover".to_string()]);
    assert!(db01.tags.is_empty(), "unset tags must default to empty");
    assert_eq!(
        db01.sandbox_profile, None,
        "unset sandbox_profile must default to None"
    );
}

#[test]
fn validate_hosts_reports_empty_ssh_and_reserved_local() {
    let cfg: Config = toml::from_str(
        "[models.default]\n\
             provider = \"ollama\"\n\
             \n\
             [hosts.nokey]\n\
             \n\
             [hosts.local]\n\
             ssh = \"matt@localhost\"\n",
    )
    .unwrap();
    let problems = cfg.validate_hosts();
    assert_eq!(
        problems.len(),
        2,
        "exactly two problems expected (empty ssh, reserved local), got {problems:?}"
    );
    assert!(
        problems.iter().any(|p| p.contains("nokey")),
        "the empty-ssh problem must name its host: {problems:?}"
    );
    assert!(
        problems.iter().any(|p| p.contains("local")),
        "the reserved-key problem must name its host: {problems:?}"
    );
}

#[test]
fn validate_hosts_rejects_a_name_host_id_parse_rejects() {
    let cfg: Config = toml::from_str(
        "[models.default]\n\
             provider = \"ollama\"\n\
             \n\
             [hosts.\"../etc\"]\n\
             ssh = \"matt@escape\"\n",
    )
    .unwrap();
    let problems = cfg.validate_hosts();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains(".."),
        "the problem must echo parse's rejected name: {problems:?}"
    );
}

#[test]
fn validate_hosts_stays_silent_on_clean_entries() {
    let cfg: Config = toml::from_str(
        "[models.default]\n\
             provider = \"ollama\"\n\
             \n\
             [hosts.web01]\n\
             ssh = \"matt@web01.lan\"\n",
    )
    .unwrap();
    assert!(
        cfg.validate_hosts().is_empty(),
        "a clean entry yields no problems"
    );
}

// ── M37 phase 06: the self-host load warning ────────────────────────────────

/// One entry whose `ssh` names the daemon host produces exactly one problem,
/// naming the `[hosts.<name>]` key, the `ssh` value and the hostname; a
/// genuinely remote entry alongside it stays silent.
#[test]
fn self_host_problems_names_the_entry_that_is_this_machine() {
    let cfg: Config = toml::from_str(
        "[models.default]\n\
             provider = \"ollama\"\n\
             \n\
             [hosts.selfish]\n\
             ssh = \"pinky\"\n\
             \n\
             [hosts.remote]\n\
             ssh = \"zoidberg\"\n",
    )
    .unwrap();
    let problems = cfg.self_host_problems("pinky");
    assert_eq!(
        problems.len(),
        1,
        "exactly one self-host problem expected, got {problems:?}"
    );
    let p = &problems[0];
    assert!(p.contains("[hosts.selfish]"), "names the entry: {p}");
    assert!(p.contains("pinky"), "names the ssh value and the host: {p}");
    assert!(p.contains("open_shell opens"), "open_shell opens it: {p}");
    assert!(
        p.contains("refuse it"),
        "the other host tools refuse it: {p}"
    );
}

/// No entry naming the daemon host: no warning at all.
#[test]
fn self_host_problems_is_empty_when_no_entry_is_this_machine() {
    let cfg: Config = toml::from_str(
        "[models.default]\n\
             provider = \"ollama\"\n\
             \n\
             [hosts.web01]\n\
             ssh = \"matt@web01.lan\"\n\
             \n\
             [hosts.gpu]\n\
             ssh = \"zoidberg\"\n",
    )
    .unwrap();
    assert!(
        cfg.self_host_problems("pinky").is_empty(),
        "remote-only hosts yield no self-host problems"
    );
}

/// The full hostname and its first dot-separated label are both caught, any
/// case, and so are the loopback spellings — the same predicate the gate uses.
#[test]
fn self_host_problems_catches_the_label_and_loopback_spellings() {
    let cfg: Config = toml::from_str(
        "[hosts.a]\nssh = \"matt@PINKY.example.org\"\n\
             [hosts.b]\nssh = \"ssh://matt@pinky:2222\"\n\
             [hosts.c]\nssh = \"localhost\"\n\
             [hosts.d]\nssh = \"[::1]\"\n",
    )
    .unwrap();
    let problems = cfg.self_host_problems("pinky.example.org");
    assert_eq!(problems.len(), 4, "all four entries are self: {problems:?}");
    assert!(
        cfg.self_host_problems("zoidberg").len() == 2,
        "against another hostname only the loopback entries (c, d) remain: {:?}",
        cfg.self_host_problems("zoidberg")
    );
}

// ── M38 phase 07a: [[notifications.route]] ──────────────────────────────

/// The switch defaults on, from an empty file and from `Config::default()`.
#[test]
fn notifications_default_routes_is_on_by_default() {
    let parsed: Config = toml::from_str("").unwrap();
    assert!(
        parsed.notifications.default_routes,
        "an empty file parses default_routes to true"
    );
    assert!(
        Config::default().notifications.default_routes,
        "Config::default() has default_routes on"
    );
    assert!(
        parsed.notifications.route.is_empty(),
        "an empty file has no routes"
    );
}

/// Two `[[notifications.route]]` tables parse into filters carrying
/// min_severity, sources and names, with the right sinks.
#[test]
fn route_tables_parse_into_filters() {
    let toml = r#"
            [[notifications.route]]
            sink = "command"
            command = "echo hi"
            min_severity = "warning"
            sources = ["scheduler", "watchdog"]
            names = ["nightly-backup"]

            [[notifications.route]]
            sink = "history"
            sources = ["shell"]
        "#;
    let cfg: Config = toml::from_str(toml).unwrap();
    assert_eq!(cfg.notifications.route.len(), 2);

    let first = &cfg.notifications.route[0];
    assert_eq!(first.sink, crate::config::RouteSink::Command);
    assert_eq!(first.command.as_deref(), Some("echo hi"));
    let f = first.filter();
    assert_eq!(f.min_severity, Some(crate::bus::Severity::Warning));
    assert_eq!(
        f.sources,
        vec![crate::bus::Source::Scheduler, crate::bus::Source::Watchdog]
    );
    assert_eq!(f.names, vec!["nightly-backup".to_string()]);

    let second = &cfg.notifications.route[1];
    assert_eq!(second.sink, crate::config::RouteSink::History);
    assert_eq!(
        second.filter().sources,
        vec![crate::bus::Source::Shell],
        "the second route's filter carries its source"
    );
}

/// A typo'd key inside a route table is refused at parse, not ignored.
#[test]
fn route_with_an_unknown_key_is_refused() {
    let toml = r#"
            [[notifications.route]]
            sink = "history"
            severity = "warning"
        "#;
    let path = std::path::Path::new("config.toml");
    let err = parse_config_text(path, toml).expect_err("an unknown key must fail");
    let text = format!("{err:#}");
    assert!(
        text.contains("unknown key `severity`"),
        "the error names the unknown key: {text}"
    );
    assert!(
        text.contains("notifications.route[0].severity"),
        "the error names the key's path: {text}"
    );
}

/// An empty `[models]` table is a config error, not a later panic in
/// `resolve_model`.
#[test]
fn empty_models_table_is_a_config_error() {
    let path = std::path::Path::new("config.toml");
    let err = parse_config_text(path, "[models]\n").expect_err("an empty models map must fail");
    let text = format!("{err:#}");
    assert!(
        text.contains("[models]"),
        "the error names the empty table: {text}"
    );
}

/// A config that still sets the removed `[webhook] severity_threshold` fails
/// to load, and the error shows the equivalent route table.
#[test]
fn removed_severity_threshold_is_a_load_error() {
    let toml = r#"
            [webhook]
            severity_threshold = "critical"
        "#;
    let path = std::path::Path::new("config.toml");
    let err = parse_config_text(path, toml).expect_err("a removed key must fail");
    let text = format!("{err:#}");
    assert!(
        text.contains("removed in 2.10.0"),
        "the error names the removal: {text}"
    );
    assert!(
        text.contains("[[notifications.route]]")
            && text.contains("sources = [\"webhook\"]")
            && text.contains("min_severity = \"critical\""),
        "the error shows the equivalent route: {text}"
    );
}

/// A config that still sets the removed `[notifications] on_alert` fails to
/// load. The error shows the two routes that reproduce it, with a literal
/// placeholder — never the configured command, which may carry a secret.
#[test]
fn removed_on_alert_is_a_load_error() {
    let toml = r#"
            [notifications]
            on_alert = "curl -H 'Authorization: Bearer token-s3cr3t' https://hooks.example"
        "#;
    let path = std::path::Path::new("config.toml");
    let err = parse_config_text(path, toml).expect_err("a removed key must fail");
    let text = format!("{err:#}");
    assert!(
        text.contains("removed in 2.10.0"),
        "the error names the removal: {text}"
    );
    assert!(
        text.contains("sink = \"command\"")
            && text.contains("[\"scheduler\", \"watchdog\"]")
            && text.contains("<your on_alert command>"),
        "the error shows the two reproducing routes: {text}"
    );
    assert!(
        !text.contains("token-s3cr3t"),
        "the configured command is never echoed: {text}"
    );
}

/// Both removed keys are reported in one error, typed as
/// `RemovedKeysError` so the daemon refuses to start on it rather than
/// falling back to the defaults.
#[test]
fn both_removed_keys_are_one_typed_error() {
    let toml = r#"
            [webhook]
            severity_threshold = "warning"

            [notifications]
            on_alert = "notify-send x"
        "#;
    let path = std::path::Path::new("config.toml");
    let err = parse_config_text(path, toml).expect_err("removed keys must fail");
    assert!(
        err.downcast_ref::<crate::config::RemovedKeysError>()
            .is_some(),
        "a removed key is the typed error: {err:#}"
    );
    let text = format!("{err:#}");
    assert!(
        text.contains("severity_threshold was removed") && text.contains("on_alert was removed"),
        "one error names both removed keys: {text}"
    );

    let other = parse_config_text(path, "[webhook]\nport = \"nope\"\n")
        .expect_err("a type error fails too");
    assert!(
        other
            .downcast_ref::<crate::config::RemovedKeysError>()
            .is_none(),
        "any other load error is not the removed-key error: {other:#}"
    );
}

/// A config using only the surviving keys parses.
#[test]
fn config_without_removed_keys_still_loads() {
    let toml = r#"
            [webhook]
            enabled = true

            [notifications]
            default_routes = false

            [[notifications.route]]
            sink = "command"
            command = "echo hi"
            sources = ["watchdog"]
        "#;
    let path = std::path::Path::new("config.toml");
    let cfg = parse_config_text(path, toml).expect("the surviving keys parse");
    assert!(cfg.webhook.enabled);
    assert!(!cfg.notifications.default_routes);
    assert_eq!(cfg.notifications.route.len(), 1);
}

/// Each retired docker-era `[sandbox]` key alone refuses the load, and the
/// error is the typed `RemovedKeysError` naming that key and 2.17.0. An
/// empty `[sandbox.ghost_defaults]` table refuses too.
#[test]
fn retired_sandbox_keys_refuse_the_load() {
    let cases: Vec<(&str, &str, &str)> = vec![
        (
            "[sandbox] runtime",
            "[sandbox]\nruntime = \"sbx\"",
            "[sandbox] runtime",
        ),
        (
            "[sandbox] image",
            "[sandbox]\nimage = \"x\"",
            "[sandbox] image",
        ),
        (
            "[sandbox] proxy_image",
            "[sandbox]\nproxy_image = \"x\"",
            "[sandbox] proxy_image",
        ),
        (
            "[sandbox] workdir",
            "[sandbox]\nworkdir = \"/w\"",
            "[sandbox] workdir",
        ),
        (
            "[sandbox] run_as",
            "[sandbox]\nrun_as = \"0:0\"",
            "[sandbox] run_as",
        ),
        (
            "[sandbox] docker_host",
            "[sandbox]\ndocker_host = \"unix:///d\"",
            "[sandbox] docker_host",
        ),
        (
            "[sandbox.limits] pids",
            "[sandbox.limits]\npids = 10",
            "[sandbox.limits] pids",
        ),
        (
            "[sandbox.limits] scratch",
            "[sandbox.limits]\nscratch = \"2g\"",
            "[sandbox.limits] scratch",
        ),
        (
            "[sandbox.ghost_defaults] with keys",
            "[sandbox.ghost_defaults]\ndestroy_on_exit = false\nmount_scripts = \"rw\"",
            "[sandbox.ghost_defaults]",
        ),
        (
            "[sandbox.ghost_defaults] empty",
            "[sandbox.ghost_defaults]\n",
            "[sandbox.ghost_defaults]",
        ),
    ];
    for (label, body, needle) in cases {
        let toml = format!(
            "[models.default]\nprovider = \"anthropic\"\napi_key = \"k\"\nmodel = \"m\"\n\n{body}"
        );
        let path = std::path::Path::new("config.toml");
        let err =
            parse_config_text(path, &toml).expect_err("a retired sandbox key must refuse the load");
        let typed = err
            .downcast_ref::<RemovedKeysError>()
            .expect("the refusal is the typed removed-keys error");
        let text = format!("{typed}");
        assert!(
            text.contains("removed in 2.17.0"),
            "{label}: the error names 2.17.0: {text}"
        );
        assert!(
            text.contains("docker runtime"),
            "{label}: the error says it was docker-only: {text}"
        );
        assert!(
            text.contains("delete the"),
            "{label}: the error says to delete it: {text}"
        );
        assert!(
            text.contains(needle),
            "{label}: the error names the key as written: {text}"
        );
        if needle.ends_with("runtime") {
            assert!(
                text.contains("always runs on sbx"),
                "{label}: the runtime entry says sbx is the only runtime: {text}"
            );
        }
    }
}

/// Several retired keys, or a mix with a 2.10.0 removed key, produce one
/// `RemovedKeysError` that names all of them.
#[test]
fn retired_sandbox_keys_are_one_error() {
    let toml = r#"
            [models.default]
            provider = "anthropic"
            api_key  = "k"
            model    = "m"

            [sandbox]
            runtime = "docker"
            image   = "my-image"
            workdir = "/de/work"

            [sandbox.limits]
            pids = 10

            [webhook]
            severity_threshold = "warning"
        "#;
    let path = std::path::Path::new("config.toml");
    let err = parse_config_text(path, toml).expect_err("removed keys must fail");
    assert!(
        err.downcast_ref::<RemovedKeysError>().is_some(),
        "one typed error: {err:#}"
    );
    let text = format!("{err:#}");
    for needle in [
        "runtime",
        "image",
        "workdir",
        "pids",
        "severity_threshold",
        "2.17.0",
        "2.10.0",
    ] {
        assert!(text.contains(needle), "one error names {needle}: {text}");
    }
}

/// The surviving `[sandbox]` keys load, in every shape the check must not
/// touch: a key named like a retired one inside a profile, a retired-named
/// key under another section, and no `[sandbox]` at all.
#[test]
fn surviving_sandbox_keys_still_load() {
    let path = std::path::Path::new("config.toml");

    let surviving = r#"
            [models.default]
            provider = "anthropic"
            api_key  = "k"
            model    = "m"

            [sandbox]
            enabled        = true
            script_profile = "nightly"

            [sandbox.limits]
            memory = "2GiB"
            cpus   = 4.0

            [sandbox.profile.nightly]
            network = "proxy"
        "#;
    let cfg = parse_config_text(path, surviving).expect("the surviving keys parse");
    assert!(cfg.sandbox.enabled);
    assert_eq!(cfg.sandbox.limits.memory.get(), 2 * 1024 * 1024 * 1024);
    assert_eq!(cfg.sandbox.script_profile.as_deref(), Some("nightly"));

    let profile_key_named_like_retired = r#"
            [models.default]
            provider = "anthropic"
            api_key  = "k"
            model    = "m"

            [sandbox]
            enabled = true

            [sandbox.profile.x]
            network = "proxy"
        "#;
    parse_config_text(path, profile_key_named_like_retired)
        .expect("a profile table is never checked for retired keys");

    let other_section = r#"
            [models.default]
            provider = "anthropic"
            api_key  = "k"
            model    = "m"

            [hosts.runtime]
            ssh = "ops@runtime"
        "#;
    parse_config_text(path, other_section).expect("only the sandbox section is checked");

    let no_sandbox = r#"
            [models.default]
            provider = "anthropic"
            api_key  = "k"
            model    = "m"
        "#;
    let cfg = parse_config_text(path, no_sandbox).expect("no sandbox section loads");
    assert!(!cfg.sandbox.enabled);
}

/// A `command` sink route with no command — missing and blank — is refused,
/// and the error names the route's position.
#[test]
fn command_route_without_a_command_is_refused() {
    let missing = r#"
            [[notifications.route]]
            sink = "command"
        "#;
    let path = std::path::Path::new("config.toml");
    let err = parse_config_text(path, missing).expect_err("a missing command must fail");
    assert!(
        err.to_string().contains("#1"),
        "the error names route #1: {err:#}"
    );

    let blank = r#"
            [[notifications.route]]
            sink = "command"
            command = "   "
        "#;
    let err = parse_config_text(path, blank).expect_err("a blank command must fail");
    assert!(
        err.to_string().contains("#1"),
        "the blank command also names route #1: {err:#}"
    );
}

/// A `command` on a `history` or `chat_notice` route is refused.
#[test]
fn command_on_a_non_command_route_is_refused() {
    let path = std::path::Path::new("config.toml");
    for sink in ["history", "chat_notice"] {
        let toml = format!(
            r#"
            [[notifications.route]]
            sink = "{sink}"
            command = "echo hi"
        "#
        );
        let err =
            parse_config_text(path, &toml).expect_err("a command on a non-command route must fail");
        assert!(
            err.to_string().contains("#1"),
            "the error names the route: {err:#}"
        );
    }
}

/// `sink = "analyze"` parses into `RouteSink::Analyze` and carries its
/// filter.
#[test]
fn analyze_route_parses() {
    let toml = r#"
            [[notifications.route]]
            sink = "analyze"
            names = ["HighCPU"]
        "#;
    let cfg: Config = toml::from_str(toml).unwrap();
    assert_eq!(cfg.notifications.route.len(), 1);
    assert_eq!(
        cfg.notifications.route[0].sink,
        crate::config::RouteSink::Analyze
    );
    assert_eq!(
        cfg.notifications.route[0].filter().names,
        vec!["HighCPU".to_string()]
    );
}

/// A `command` on an `analyze` route is refused, like on `history`.
#[test]
fn analyze_route_refuses_a_command() {
    let path = std::path::Path::new("config.toml");
    let toml = r#"
            [[notifications.route]]
            sink = "analyze"
            command = "echo hi"
        "#;
    let err = parse_config_text(path, toml).expect_err("a command on an analyze route must fail");
    assert!(
        err.to_string().contains("#1"),
        "the error names the route: {err:#}"
    );
}

/// Every provider `api_key_env_var` names must appear in
/// `PROVIDER_KEY_VARS` with a non-empty name: a provider added without its
/// env-var name in the removal list would leak its key to model-run
/// children (M40 phase 02).
#[test]
fn provider_key_vars_cover_every_provider() {
    let providers = ["anthropic", "openai", "gemini", "ollama", "lmstudio"];
    for provider in providers {
        let entry = ModelEntry {
            provider: parse_provider(provider),
            ..ModelEntry::default()
        };
        let env_var = entry.api_key_env_var();
        if env_var.is_empty() {
            continue;
        }
        assert!(
            crate::config::PROVIDER_KEY_VARS.contains(&env_var),
            "{provider}'s {env_var} must be in PROVIDER_KEY_VARS"
        );
    }
}

#[test]
fn role_text_ignores_a_traversing_name() {
    // `test_home()`, never the bare guard: the guard alone leaves HOME at
    // the real home, and this test plants a file under etc/.
    let (_guard, _home) = crate::test_home();
    let dir = prompts_dir();
    std::fs::create_dir_all(&dir).unwrap();
    // "../../evil" from etc/prompts/ resolves to etc/evil.md, so plant the
    // file beside prompts/, not inside it.
    std::fs::write(
        dir.parent()
            .expect("prompts_dir always has a parent")
            .join("evil.md"),
        "EVIL ROLE TEXT\n",
    )
    .unwrap();

    assert_eq!(
        crate::config::role_text("../evil"),
        None,
        "a traversing role name must not read etc/evil.md"
    );

    std::fs::write(dir.join("evil.md"), "EVIL ROLE TEXT\n").unwrap();
    assert_eq!(
        crate::config::role_text("evil").as_deref(),
        Some("EVIL ROLE TEXT\n"),
        "positive control: the file is readable by a valid name"
    );
}

// ── Redacted Debug (phase 10, S14) ───────────────────────────────────────

/// A `ModelEntry` or `WebhookConfig` holding a secret, and the `Config`
/// holding both, must never print the secret in `Debug` — while still
/// showing the ordinary fields.
#[test]
fn model_entry_and_webhook_debug_hide_their_secrets() {
    let model = ModelEntry {
        model: "claude-sonnet-4-6".to_string(),
        api_key: Some(Secret::literal("sk-xyz")),
        ..ModelEntry::default()
    };
    let model_text = format!("{model:?}");
    assert!(
        !model_text.contains("sk-xyz"),
        "ModelEntry Debug must not print the api key: {model_text}"
    );
    assert!(
        model_text.contains("<redacted>"),
        "ModelEntry Debug shows the api key as <redacted>: {model_text}"
    );
    assert!(
        model_text.contains(r#"model: "claude-sonnet-4-6""#),
        "ModelEntry Debug still shows the model field: {model_text}"
    );

    let webhook = WebhookConfig {
        secret: Some(Secret::literal("s3cret")),
        ..WebhookConfig::default()
    };
    let webhook_text = format!("{webhook:?}");
    assert!(
        !webhook_text.contains("s3cret"),
        "WebhookConfig Debug must not print the secret: {webhook_text}"
    );
    assert!(
        webhook_text.contains("<redacted>"),
        "WebhookConfig Debug shows the secret as <redacted>: {webhook_text}"
    );
    assert!(
        webhook_text.contains("port: 9393"),
        "WebhookConfig Debug still shows the port field: {webhook_text}"
    );

    let mut cfg = Config::default();
    cfg.models.insert("default".to_string(), model.clone());
    cfg.webhook = webhook.clone();
    let cfg_text = format!("{cfg:?}");
    assert!(
        !cfg_text.contains("sk-xyz") && !cfg_text.contains("s3cret"),
        "Config Debug must not print either secret: {cfg_text}"
    );
    assert!(
        cfg_text.contains("port: 9393"),
        "Config Debug still shows the webhook port: {cfg_text}"
    );

    // An empty secret shows as "", not as the placeholder.
    let model_text = format!("{:?}", ModelEntry::default());
    assert!(
        !model_text.contains("<redacted>"),
        "an empty api key shows as \"\", not the placeholder: {model_text}"
    );
}

// ── Kit profiles (M45 02a) ────────────────────────────────────────────────

#[test]
fn sandbox_profile_reads_kit_mixins_and_kit_args() {
    let toml = r#"
[sandbox]
enabled = true

[sandbox.profile.researcher]
kit = "argkit"
mixins = ["./extra", "org/kit:tag"]

[sandbox.profile.researcher.kit_args.argkit]
verbose = "true"
"#;
    let cfg: Config = toml::from_str(toml).unwrap();
    let profile = cfg.sandbox.profile.get("researcher").expect("profile");
    assert_eq!(profile.kit, "argkit");
    assert_eq!(profile.mixins, vec!["./extra", "org/kit:tag"]);
    assert_eq!(
        profile
            .kit_args
            .get("argkit")
            .and_then(|a| a.get("verbose"))
            .map(String::as_str),
        Some("true")
    );
    let defaults = crate::config::SandboxProfile::default();
    assert_eq!(defaults.kit, "shell");
    assert!(defaults.mixins.is_empty());
    assert!(defaults.kit_args.is_empty());
}

#[test]
fn sandbox_warns_about_kit_args_for_a_kit_outside_the_profile() {
    let mut cfg = crate::config::SandboxConfig::default();
    let mut kit_args = std::collections::BTreeMap::new();
    let mut args = std::collections::BTreeMap::new();
    args.insert("nosuch".to_string(), "x".to_string());
    kit_args.insert("nosuchkit".to_string(), args);
    cfg.profile.insert(
        "researcher".to_string(),
        crate::config::SandboxProfile {
            kit_args,
            ..Default::default()
        },
    );
    let warnings = cfg.warnings();
    assert_eq!(
        warnings.len(),
        1,
        "only the undeclared kit arg warns: {warnings:#?}"
    );
    assert!(
        warnings[0].contains("nosuchkit"),
        "the warning names the kit: {warnings:#?}"
    );
    assert!(
        warnings[0].contains("profile.researcher"),
        "the warning names the profile: {warnings:#?}"
    );

    // An arg for a kit in the composition — the daemoneye mixin — does not warn.
    let mut declared = std::collections::BTreeMap::new();
    declared.insert("level".to_string(), "debug".to_string());
    let mut kit_args = std::collections::BTreeMap::new();
    kit_args.insert("daemoneye".to_string(), declared);
    let mut cfg = crate::config::SandboxConfig::default();
    cfg.profile.insert(
        "researcher".to_string(),
        crate::config::SandboxProfile {
            kit_args,
            ..Default::default()
        },
    );
    assert!(
        cfg.warnings().is_empty(),
        "a declared kit arg does not warn: {:#?}",
        cfg.warnings()
    );
}

/// A removed `[mcp.servers.<name>]` key at the entry's own level is one
/// typed `Error`; so is `bearer_token_env` inside `http = { … }`, at its
/// deeper path, naming the replacement with the configured variable.
#[test]
fn mcp_secret_bearer_token_env_is_removed() {
    let path = std::path::Path::new("config.toml");
    let check = check_config_text(
        path,
        "[mcp.servers.remote]\nhttp = { url = \"https://x\", bearer_token_env = \"TOK\" }\n",
    );
    let errors: Vec<_> = check
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert_eq!(
        errors.len(),
        1,
        "exactly one error, no unknown-key copy beside it: {check:#?}"
    );
    assert_eq!(
        errors[0].path.to_string(),
        "mcp.servers.remote.http.bearer_token_env",
        "the error names the key's path"
    );
    let text = errors[0].message.clone();
    assert!(
        text.contains("was removed in 2.18.0"),
        "the message names the removal: {text}"
    );
    assert!(
        text.contains("bearer_token = { env = \"TOK\" }"),
        "the message names the replacement with the variable: {text}"
    );
    let err = parse_config_text(
        path,
        "[mcp.servers.remote]\n\
         http = { url = \"https://x\", bearer_token_env = \"TOK\" }\n",
    )
    .expect_err("the removed key must fail");
    assert!(
        err.downcast_ref::<crate::config::RemovedKeysError>()
            .is_some(),
        "the removed key is the typed error: {err:#}"
    );
}

// ── [ai] role and the removed [ai] prompt (M52 05b2) ─────────────────────

#[test]
fn the_ai_role_key_names_the_role() {
    let cfg: Config = toml::from_str("[ai]\nrole = \"sre\"\n").expect("role parses");
    assert_eq!(cfg.ai.role, "sre");
    let cfg: Config = toml::from_str("").expect("an empty config parses");
    assert_eq!(cfg.ai.role, "daemoneye");
}

#[test]
fn an_old_prompt_key_warns_and_loads() {
    let text = "[ai]\nprompt = \"sre\"\nfirst_token_timeout = \"5m\"\n";
    let check = super::check_config_text(std::path::Path::new("config.toml"), text);
    let at_prompt: Vec<_> = check
        .diagnostics
        .iter()
        .filter(|d| d.path.to_string() == "ai.prompt")
        .collect();
    assert_eq!(
        at_prompt.len(),
        1,
        "one report at the removed key: {:#?}",
        check.diagnostics
    );
    assert!(
        check
            .diagnostics
            .iter()
            .all(|d| d.severity == super::Severity::Warning),
        "nothing refuses the load: {:#?}",
        check.diagnostics
    );
    let d = at_prompt[0];
    assert_eq!(d.severity, super::Severity::Warning, "{d}");
    assert_eq!(d.path.to_string(), "ai.prompt");
    assert!(d.message.contains("was removed in"), "{d}");
    let cfg: Config = toml::from_str(text).expect("the old key still loads");
    assert_eq!(cfg.ai.role, "daemoneye", "its value is ignored");
    assert_eq!(
        cfg.ai.first_token_timeout.get(),
        std::time::Duration::from_secs(300),
        "the other key keeps its value"
    );
}

#[test]
fn profile_limits_load_from_toml() {
    let toml_src = r#"
            [models.default]
            provider = "anthropic"
            api_key  = "sk-ant-test"
            model    = "claude-sonnet-4-6"

            [sandbox.profile.build]
            memory = "8GiB"
            cpus   = 6
        "#;
    let cfg: Config = toml::from_str(toml_src).unwrap();
    let prof = cfg.sandbox.profile.get("build").expect("profile present");
    assert_eq!(
        prof.memory,
        Some(crate::config::ByteSize::from_bytes(8 * 1024 * 1024 * 1024)),
        "memory = \"8GiB\" loads as 8 GiB"
    );
    assert_eq!(prof.cpus, Some(6.0), "cpus = 6 loads as 6.0");
}

// ── [hosts.local] / [hosts.localhost] are load errors (M52 11d) ─────────

/// The reserved daemon-host names refuse the load: each gives one `Error`
/// diagnostic at `hosts.<name>` and `into_config` bails. A merely bad host
/// (empty ssh) stays a `Warning`, which never refuses.
#[test]
fn a_localhost_host_entry_is_a_load_error() {
    let path = std::path::Path::new("config.toml");
    for name in ["localhost", "LocalHost", "local", "LOCAL"] {
        let text = format!(
            "[models.default]\nprovider = \"ollama\"\n\n[hosts.{name}]\n\
             ssh = \"matt@{name}\"\n"
        );
        let check = check_config_text(path, &text);
        let at_host: Vec<_> = check
            .diagnostics
            .iter()
            .filter(|d| d.path.to_string() == format!("hosts.{name}"))
            .collect();
        assert_eq!(
            at_host.len(),
            1,
            "one diagnostic at hosts.{name}: {:#?}",
            check.diagnostics
        );
        assert_eq!(
            at_host[0].severity,
            Severity::Error,
            "a reserved name refuses the load: {:#?}",
            check.diagnostics
        );
        assert!(
            at_host[0].message.contains("reserved"),
            "the message names the reservation: {}",
            at_host[0].message
        );
        let err = parse_config_text(path, &text)
            .expect_err("the config report must refuse a reserved [hosts] name");
        assert!(
            err.to_string().contains("reserved"),
            "the refusal carries the reserved-name message: {err:#}"
        );
    }

    let warn = check_config_text(
        path,
        "[models.default]\nprovider = \"ollama\"\n\n[hosts.pinky]\nssh = \"\"\n",
    );
    assert!(
        warn.diagnostics
            .iter()
            .all(|d| d.severity == Severity::Warning),
        "a bad ssh destination stays a warning: {:#?}",
        warn.diagnostics
    );
    assert!(
        parse_config_text(
            path,
            "[models.default]\nprovider = \"ollama\"\n\n[hosts.pinky]\nssh = \"\"\n"
        )
        .is_ok(),
        "a warning never refuses a load"
    );
}
