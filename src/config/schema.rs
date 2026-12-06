//! The JSON Schema derived from the config types (M46 § 3.4). The six types
//! with a hand-written `Deserialize` carry a hand-written `JsonSchema` here,
//! written to accept exactly the forms their `Deserialize` accepts.

use std::borrow::Cow;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};

use super::models::{CompatibleProvider, ModelProvider};
use super::sandbox::{ProxyRules, SandboxNetwork};
use super::secret::Secret;
use super::units::{ByteSize, ConfigDuration};

/// The schema for `Config`, as JSON.
pub fn config_schema() -> serde_json::Value {
    let mut root = schemars::schema_for!(super::Config);
    root.insert("title".into(), "DaemonEye config.toml".into());
    root.to_value()
}

/// A string that may not be empty.
fn non_empty_string() -> Schema {
    json_schema!({ "type": "string", "minLength": 1 })
}

/// An object whose only, required key is `key`.
fn one_key_object(key: &str, value: Schema) -> Schema {
    json_schema!({
        "type": "object",
        "properties": { key: value },
        "required": [key],
        "additionalProperties": false
    })
}

impl JsonSchema for Secret {
    fn schema_name() -> Cow<'static, str> {
        "Secret".into()
    }
    fn json_schema(_generator: &mut SchemaGenerator) -> Schema {
        let non_empty = non_empty_string();
        json_schema!({
            "description": "A secret value: the value itself, an environment \
                            variable name read when used, or a file read at load",
            "oneOf": [
                { "type": "string" },
                one_key_object("env", non_empty.clone()),
                one_key_object("file", non_empty)
            ]
        })
    }
}

impl JsonSchema for ModelProvider {
    fn schema_name() -> Cow<'static, str> {
        "ModelProvider".into()
    }
    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let compatible = generator.subschema_for::<CompatibleProvider>();
        json_schema!({
            "description": "The model's provider: the bare word, or for the three \
                            OpenAI-compatible providers a table with their options",
            "oneOf": [
                {
                    "type": "string",
                    "enum": ["anthropic", "gemini", "openai", "ollama", "lmstudio"]
                },
                {
                    "type": "object",
                    "properties": {
                        "openai": compatible.clone(),
                        "ollama": compatible.clone(),
                        "lmstudio": compatible
                    },
                    "additionalProperties": false,
                    "minProperties": 1,
                    "maxProperties": 1
                }
            ]
        })
    }
}

impl JsonSchema for SandboxNetwork {
    fn schema_name() -> Cow<'static, str> {
        "SandboxNetwork".into()
    }
    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let proxy = generator.subschema_for::<ProxyRules>();
        json_schema!({
            "description": "How the sandbox reaches the network: \"none\" (default) \
                            or a proxy with allow and deny host lists",
            "oneOf": [
                { "type": "string", "enum": ["none", "proxy"] },
                {
                    "type": "object",
                    "properties": { "proxy": proxy },
                    "required": ["proxy"],
                    "additionalProperties": false
                }
            ]
        })
    }
}

impl JsonSchema for super::sandbox::SecretSource {
    fn schema_name() -> Cow<'static, str> {
        "SecretSource".into()
    }
    fn json_schema(_generator: &mut SchemaGenerator) -> Schema {
        let non_empty = non_empty_string();
        json_schema!({
            "description": "Where a sandbox secret's value comes from: a daemon \
                            environment variable, a host command, or a reference sbx resolves",
            "oneOf": [
                one_key_object("from_env", non_empty.clone()),
                one_key_object("command", non_empty.clone()),
                one_key_object("ref", non_empty)
            ]
        })
    }
}

impl JsonSchema for ConfigDuration {
    fn schema_name() -> Cow<'static, str> {
        "ConfigDuration".into()
    }
    fn json_schema(_generator: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "A duration such as \"90s\", \"10m\", \"1h30m\" or \"7d\" — \
                            units d, h, m and s, each at most once, largest first; \
                            a bare number is refused",
            "type": "string",
            "pattern": concat!(
                "^([0-9]+d([0-9]+h)?([0-9]+m)?([0-9]+s)?",
                "|[0-9]+h([0-9]+m)?([0-9]+s)?|[0-9]+m([0-9]+s)?|[0-9]+s)$"
            )
        })
    }
}

impl JsonSchema for ByteSize {
    fn schema_name() -> Cow<'static, str> {
        "ByteSize".into()
    }
    fn json_schema(_generator: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "A byte size such as \"5MiB\" or \"1GiB\" — units B, KiB, \
                            MiB, GiB and TiB (powers of 1024, case-sensitive); \
                            a bare number is refused",
            "type": "string",
            "pattern": r"^[0-9]+(B|KiB|MiB|GiB|TiB)$"
        })
    }
}

#[cfg(test)]
mod tests {
    use super::config_schema;
    use serde_json::Value;

    /// One step of a config path: a table key or an array index.
    enum Step<'a> {
        Key(&'a str),
        Index,
    }

    /// Follow a `$ref` (`#/$defs/Name`) from the root, once or more.
    fn deref<'a>(root: &'a Value, mut node: &'a Value) -> &'a Value {
        while let Some(name) = node
            .get("$ref")
            .and_then(Value::as_str)
            .and_then(|r| r.strip_prefix("#/$defs/"))
        {
            match root["$defs"].get(name) {
                Some(next) => node = next,
                None => break,
            }
        }
        node
    }

    /// Does `steps` resolve from `node` through the schema?
    fn resolves(root: &Value, node: &Value, steps: &[Step]) -> bool {
        let node = deref(root, node);
        let Some((first, rest)) = steps.split_first() else {
            return true;
        };
        for combinator in ["anyOf", "oneOf", "allOf"] {
            if let Some(branches) = node.get(combinator).and_then(Value::as_array)
                && branches.iter().any(|b| resolves(root, b, steps))
            {
                return true;
            }
        }
        match first {
            Step::Key(key) => {
                if let Some(child) = node.get("properties").and_then(|p| p.get(*key)) {
                    return resolves(root, child, rest);
                }
                match node.get("additionalProperties") {
                    Some(child) if child.is_object() => resolves(root, child, rest),
                    _ => false,
                }
            }
            Step::Index => node
                .get("items")
                .is_some_and(|items| resolves(root, items, rest)),
        }
    }

    /// Every leaf path of a serialized config, as dotted text and steps.
    fn leaf_paths<'a>(value: &'a Value, prefix: Vec<Step<'a>>, out: &mut Vec<Vec<Step<'a>>>) {
        match value {
            Value::Object(map) if !map.is_empty() => {
                for (key, child) in map {
                    let mut next: Vec<Step> = prefix.iter().map(clone_step).collect();
                    next.push(Step::Key(key));
                    leaf_paths(child, next, out);
                }
            }
            Value::Array(items) if !items.is_empty() => {
                for child in items {
                    let mut next: Vec<Step> = prefix.iter().map(clone_step).collect();
                    next.push(Step::Index);
                    leaf_paths(child, next, out);
                }
            }
            _ => out.push(prefix),
        }
    }

    fn clone_step<'a>(step: &Step<'a>) -> Step<'a> {
        match step {
            Step::Key(k) => Step::Key(k),
            Step::Index => Step::Index,
        }
    }

    fn dotted(steps: &[Step]) -> String {
        steps
            .iter()
            .map(|s| match s {
                Step::Key(k) => (*k).to_string(),
                Step::Index => "[]".to_string(),
            })
            .collect::<Vec<_>>()
            .join(".")
    }

    fn assert_covered(root: &Value, config: &crate::config::Config, what: &str) {
        let value = serde_json::to_value(config).expect("a config serializes");
        let mut paths = Vec::new();
        leaf_paths(&value, Vec::new(), &mut paths);
        assert!(
            paths.len() > 20,
            "{what}: walked only {} paths",
            paths.len()
        );
        for path in &paths {
            assert!(
                resolves(root, root, path),
                "{what}: `{}` is not in the schema",
                dotted(path)
            );
        }
    }

    const FULL: &str = r#"
[models.x]
provider = { openai = { base_url = "http://127.0.0.1:1234/v1" } }
model = "m"
api_key = { env = "DE_SCHEMA_TEST_KEY" }

[hosts.y]
ssh = "db01"
tags = ["db"]

[mcp.servers.a]
stdio = { command = "/bin/true", args = ["x"], env = { K = "v" } }

[mcp.servers.b]
http = { url = "https://example.invalid/mcp", headers = { X-A = { env = "DE_SCHEMA_H" } }, bearer_token = { env = "DE_SCHEMA_T" } }

[sandbox]
script_profile = "z"

[sandbox.profile.z]
network = { proxy = { allow = ["example.com"], deny = ["bad.example"] } }
mixins = ["m"]
kit_args = { k = { a = "b" } }

[[sandbox.profile.z.secrets]]
service = "github"
source = { from_env = "GH_TOKEN" }

[sandbox.profile.z.cloud]
ttl = "2h"

[[notifications.route]]
sink = "history"
min_severity = "warning"
sources = ["webhook"]
names = ["n"]
statuses = ["firing"]

[webhook]
secret = { env = "DE_SCHEMA_W" }
"#;

    #[test]
    fn config_schema_covers_every_key() {
        let root = config_schema();
        assert_covered(&root, &crate::config::Config::default(), "default");
        let full = crate::config::parse_config_text(std::path::Path::new("config.toml"), FULL)
            .expect("the fixture parses");
        assert_covered(&root, &full, "fixture");
        assert!(
            !resolves(&root, &root, &[Step::Key("ai"), Step::Key("no_such_key")]),
            "a made-up key must not resolve"
        );
    }

    #[test]
    fn config_schema_sections_are_documented() {
        let root = config_schema();
        let undocumented: Vec<&String> = root["properties"]
            .as_object()
            .expect("the root has properties")
            .iter()
            .filter(|(_, prop)| {
                let has = |v: &Value| {
                    v.get("description")
                        .and_then(Value::as_str)
                        .is_some_and(|d| !d.trim().is_empty())
                };
                !has(prop) && !has(deref(&root, prop))
            })
            .map(|(name, _)| name)
            .collect();
        assert!(
            undocumented.is_empty(),
            "undocumented sections: {undocumented:?}"
        );
    }

    fn def<'a>(root: &'a Value, name: &str) -> &'a Value {
        root["$defs"]
            .get(name)
            .unwrap_or_else(|| panic!("no $defs entry {name}"))
    }

    fn branches(v: &Value) -> &Vec<Value> {
        v["oneOf"].as_array().expect("a oneOf")
    }

    fn pattern(root: &Value, name: &str) -> regex::Regex {
        regex::Regex::new(def(root, name)["pattern"].as_str().expect("a pattern"))
            .expect("the pattern compiles")
    }

    #[test]
    fn config_schema_hand_written_types() {
        let root = config_schema();
        let secret = branches(def(&root, "Secret"));
        assert_eq!(secret.len(), 3);
        assert_eq!(secret[0]["type"], "string");
        assert_eq!(secret[1]["required"], serde_json::json!(["env"]));
        assert_eq!(secret[2]["required"], serde_json::json!(["file"]));
        assert_eq!(branches(def(&root, "SecretSource")).len(), 3);
        for name in ["ModelProvider", "SandboxNetwork"] {
            let b = branches(def(&root, name));
            assert_eq!(b.len(), 2, "{name}");
            assert!(
                b.iter().any(|x| x.get("enum").is_some()),
                "{name} has an enum"
            );
        }
        let duration = pattern(&root, "ConfigDuration");
        for ok in ["90s", "1h30m", "7d", "1d2h3m4s", "05m"] {
            assert!(duration.is_match(ok), "{ok} is a duration");
            assert!(
                ok.parse::<crate::config::ConfigDuration>().is_ok(),
                "{ok} parses"
            );
        }
        for bad in ["90", "10x", "", "30m1h", "1h1h", "1 h"] {
            assert!(!duration.is_match(bad), "{bad} is not a duration");
            assert!(
                bad.parse::<crate::config::ConfigDuration>().is_err(),
                "{bad} is refused"
            );
        }
        let size = pattern(&root, "ByteSize");
        for ok in ["5MiB", "512B", "1TiB"] {
            assert!(size.is_match(ok), "{ok} is a size");
            assert!(ok.parse::<crate::config::ByteSize>().is_ok(), "{ok} parses");
        }
        for bad in ["5mb", "5", "MiB", ""] {
            assert!(!size.is_match(bad), "{bad} is not a size");
            assert!(
                bad.parse::<crate::config::ByteSize>().is_err(),
                "{bad} is refused"
            );
        }
    }

    #[test]
    fn config_schema_refuses_unknown_keys() {
        let root = config_schema();
        assert_eq!(root["additionalProperties"], false, "the root");
        for name in ["AiConfig", "SandboxConfig", "McpConfig"] {
            assert_eq!(def(&root, name)["additionalProperties"], false, "{name}");
        }
        assert_eq!(root["title"], "DaemonEye config.toml");
    }
}
