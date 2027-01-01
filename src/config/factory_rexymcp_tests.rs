//! Tests for `factory_rexymcp.rs`.

use crate::config::factory_rexymcp::{
    generate_factory_toml, generate_rexymcp_toml, import_rexymcp_toml,
};
use crate::config::models::ModelEntry;
use crate::config::{Config, RepoConfig, RepoPreset, resolve_factory_repo};

const PROJECT_ID: &str = "28f9c994-9516-4002-ba8c-ca0d42faa8c8";

fn rust_repo() -> RepoConfig {
    resolve_factory_repo("preset = \"rust\"\n").expect("rust resolves")
}

fn entry(provider: &str) -> ModelEntry {
    let text = format!(
        "[models.x]\nprovider = \"{provider}\"\nmodel = \"glm\"\n\
         max_tokens = 65536\ncontext_window_tokens = 1048576\n"
    );
    let config: Config = toml::from_str(&text).expect("the model entry parses");
    config.models["x"].clone()
}

fn compatible_entry(provider: &str) -> ModelEntry {
    let text = format!(
        "[models.x]\nprovider = {{ {provider} = {{ base_url = \"http://h:8000/v1\" }} }}\n\
         model = \"glm\"\nmax_tokens = 65536\ncontext_window_tokens = 1048576\n"
    );
    let config: Config = toml::from_str(&text).expect("the model entry parses");
    config.models["x"].clone()
}

#[test]
fn the_generated_rexymcp_toml_carries_the_executor_and_gates() {
    let model = compatible_entry("lmstudio");
    let text = generate_rexymcp_toml(&rust_repo(), PROJECT_ID, &model).expect("lmstudio generates");
    let table: toml::Table = text.parse().expect("the text is TOML");
    assert_eq!(table.len(), 4, "exactly four tables: {table:?}");

    let project = table["project"].as_table().expect("project");
    assert_eq!(project["id"].as_str(), Some(PROJECT_ID));

    let executor = table["executor"].as_table().expect("executor");
    assert_eq!(executor["provider"].as_str(), Some("lmstudio"));
    assert_eq!(executor["model"].as_str(), Some("glm"));
    assert_eq!(
        executor["base_url"].as_str(),
        Some("http://h:8000/v1"),
        "the entry's base_url wins"
    );
    assert_eq!(executor["max_tokens"].as_integer(), Some(65536));

    let budget = table["budget"].as_table().expect("budget");
    assert_eq!(budget["context_length"].as_integer(), Some(1048576));
    assert_eq!(budget["max_context_pct"].as_integer(), Some(70));
    assert_eq!(budget["max_turns"].as_integer(), Some(1200));

    let commands = table["commands"].as_table().expect("commands");
    assert_eq!(
        commands["format"].as_str(),
        Some("cargo fmt --all -- --check")
    );
    assert_eq!(commands["build"].as_str(), Some("cargo build"));
    assert_eq!(
        commands["lint"].as_str(),
        Some("cargo clippy --all-targets -- -D warnings")
    );
    assert_eq!(commands["test"].as_str(), Some("cargo test"));
}

#[test]
fn the_thinking_level_reaches_rexymcp() {
    let executor = |entry: &ModelEntry| {
        let text = generate_rexymcp_toml(&rust_repo(), PROJECT_ID, entry).expect("generates");
        text.parse::<toml::Table>().expect("TOML")["executor"].clone()
    };
    let mut model = compatible_entry("lmstudio");
    assert!(executor(&model).get("enable_thinking").is_none());
    model.reasoning_effort = Some(crate::ai::ReasoningEffort::Medium);
    let said = executor(&model);
    assert_eq!(said["enable_thinking"].as_bool(), Some(true));
    assert_eq!(said["reasoning_effort"].as_str(), Some("medium"));
    // It refuses a level that it does not have.
    use crate::ai::ReasoningEffort::{High, Low, Max, Minimal, None as Off, Xhigh};
    for (level, sent) in [
        (Minimal, "low"),
        (Low, "low"),
        (High, "xhigh"),
        (Xhigh, "xhigh"),
        (Max, "xhigh"),
    ] {
        model.reasoning_effort = Some(level);
        assert_eq!(
            executor(&model)["reasoning_effort"].as_str(),
            Some(sent),
            "{level:?}"
        );
    }
    model.reasoning_effort = Some(Off);
    let said = executor(&model);
    assert_eq!(said["enable_thinking"].as_bool(), Some(false));
    assert!(said.get("reasoning_effort").is_none());
}

#[test]
fn the_generated_rexymcp_toml_never_holds_a_key() {
    let mut model = compatible_entry("openai");
    model.api_key = Some(crate::config::secret::Secret::Literal(
        "sk-test-literal".into(),
    ));
    let text = generate_rexymcp_toml(&rust_repo(), PROJECT_ID, &model).expect("openai generates");
    assert!(!text.contains("api_key"), "no api_key key: {text}");
    assert!(!text.contains("sk-test-literal"), "no literal: {text}");
}

#[test]
fn an_anthropic_executor_is_refused() {
    let found = generate_rexymcp_toml(&rust_repo(), PROJECT_ID, &entry("anthropic"))
        .expect_err("anthropic is refused");
    assert!(
        found.iter().any(|m| m.contains("anthropic")),
        "the refusal names the provider: {found:?}"
    );

    let found = generate_rexymcp_toml(&rust_repo(), PROJECT_ID, &entry("gemini"))
        .expect_err("gemini is refused");
    assert!(
        found.iter().any(|m| m.contains("gemini")),
        "the refusal names the provider: {found:?}"
    );
}

#[test]
fn a_gate_command_with_quotes_survives_generation() {
    let config = resolve_factory_repo("preset = \"go\"\n").expect("go resolves");
    let text = generate_rexymcp_toml(&config, PROJECT_ID, &compatible_entry("lmstudio"))
        .expect("the text generates");
    let table: toml::Table = text.parse().expect("the text is TOML");
    let commands = table["commands"].as_table().expect("commands");
    assert_eq!(
        commands["format"].as_str(),
        Some("test -z \"$(gofmt -l .)\""),
        "the quoted command survives the round trip"
    );
}

#[test]
fn each_preset_text_resolves_back() {
    for preset in [
        RepoPreset::Rust,
        RepoPreset::Go,
        RepoPreset::Python,
        RepoPreset::TypeScript,
    ] {
        let text = generate_factory_toml(preset, None, Some(PROJECT_ID))
            .expect("a builtin preset resolves");
        let config = resolve_factory_repo(&text)
            .unwrap_or_else(|e| panic!("{:?} resolves back: {e:?}", preset.as_str()));
        assert_eq!(config.preset, preset, "{:?}", preset.as_str());
        assert_eq!(config.project_id, Some(PROJECT_ID.to_string()));
        let expected = resolve_factory_repo(&format!("preset = \"{}\"\n", preset.as_str()))
            .expect("the preset resolves");
        assert_eq!(config.format, expected.format, "{:?}", preset.as_str());
        assert_eq!(config.build, expected.build, "{:?}", preset.as_str());
        assert_eq!(config.lint, expected.lint, "{:?}", preset.as_str());
        assert_eq!(config.test, expected.test, "{:?}", preset.as_str());
    }
}

#[test]
fn imported_gates_win_over_the_preset() {
    let gates = [
        "cargo fmt --all".to_string(),
        "cargo build".to_string(),
        "cargo clippy --all-targets --all-features -- -D warnings".to_string(),
        "cargo test".to_string(),
    ];
    let text =
        generate_factory_toml(RepoPreset::Rust, Some(&gates), None).expect("the text generates");
    let config = resolve_factory_repo(&text).expect("the text resolves");
    assert_eq!(config.format, gates[0]);
    assert_eq!(config.build, gates[1]);
    assert_eq!(config.lint, gates[2]);
    assert_eq!(config.test, gates[3]);
    assert_eq!(config.project_id, None);
}

#[test]
fn an_existing_rexymcp_toml_is_imported() {
    let text = "[project]\nid = \"28f9c994-9516-4002-ba8c-ca0d42faa8c8\"\n\
                [commands]\n\
                format = \"fmt\"\n\
                build = \"build\"\n\
                lint = \"lint\"\n\
                test = \"test\"\n\
                lint_fix = \"lint-f\"\n\
                format_fix = \"fmt-f\"\n";
    let imported = import_rexymcp_toml(text).expect("the text imports");
    assert_eq!(imported.project_id, Some(PROJECT_ID.to_string()));
    assert_eq!(
        imported.commands,
        Some(["fmt".into(), "build".into(), "lint".into(), "test".into()]),
        "exactly the four gates, no fix commands"
    );

    let partial = text.replace("test = \"test\"\n", "");
    let imported = import_rexymcp_toml(&partial).expect("the text imports");
    assert_eq!(
        imported.commands, None,
        "a missing test gate gives no commands"
    );
    assert_eq!(imported.project_id, Some(PROJECT_ID.to_string()));

    let found = import_rexymcp_toml("not toml =\n").expect_err("refused");
    assert!(
        found.iter().any(|m| m.contains("TOML")),
        "the refusal names the parse error: {found:?}"
    );
}
