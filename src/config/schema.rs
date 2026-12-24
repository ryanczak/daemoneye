//! The JSON Schema derived from the config types (M46 § 3.4). The six types
//! with a hand-written `Deserialize` carry a hand-written `JsonSchema` here,
//! written to accept exactly the forms their `Deserialize` accepts.

use std::borrow::Cow;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde_json::Value;

use super::models::{CompatibleProvider, ModelProvider};
use super::sandbox::{ProxyRules, SandboxNetwork};
use super::secret::Secret;
use super::units::{ByteSize, ConfigDuration};

/// The schema for `Config`, as JSON. Computed once; the reload-class readers
/// below call this on every reload diff.
pub fn config_schema() -> &'static serde_json::Value {
    static SCHEMA: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    SCHEMA.get_or_init(|| {
        let mut root = schemars::schema_for!(super::Config);
        root.insert("title".into(), "DaemonEye config.toml".into());
        root.to_value()
    })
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
            "x-secret": true,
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

/// How a config key reloads: swapped into the running config, or held until
/// the daemon restarts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadClass {
    Live,
    Restart,
}

/// Follow every `$ref` (`#/$defs/Name`) at this node, within `root`.
/// `pub(crate)`: `config explain` walks the same graph.
pub(crate) fn deref_schema<'a>(root: &'a Value, mut node: &'a Value) -> &'a Value {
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

/// The `x-reload` class marked on `node`, if any. `extend` puts the
/// extension in the property's own object beside its `$ref`; read it there
/// first, then fall through the ref into `$defs`.
fn marked_reload(root: &Value, node: &Value) -> Option<ReloadClass> {
    match node.get("x-reload").and_then(Value::as_str) {
        Some("restart") => Some(ReloadClass::Restart),
        Some("live") => Some(ReloadClass::Live),
        _ => match deref_schema(root, node)
            .get("x-reload")
            .and_then(Value::as_str)
        {
            Some("restart") => Some(ReloadClass::Restart),
            Some("live") => Some(ReloadClass::Live),
            _ => None,
        },
    }
}

/// Walk the schema along a dotted config path from the root and return the
/// deepest `x-reload` met on the way. A key steps through `properties`, or
/// through `additionalProperties` for a map key; `$ref` is followed into
/// `$defs`; a combinator (`anyOf`/`oneOf`/`allOf`) branch is the same node
/// written another way, so it is entered with the step not yet taken. A path
/// the walk cannot follow past keeps the deepest class met before that point.
/// A root section with no `x-reload` at all falls back to `Restart` — the
/// test `config_reload_class_every_section_is_classed` holds that never
/// happens.
pub fn reload_class(dotted: &str) -> ReloadClass {
    reload_class_in(config_schema(), dotted)
}

/// `reload_class` over an explicit root: `pub(crate)` so `config explain`
/// can class a key whose segments it already parsed.
pub(crate) fn reload_class_in(root: &Value, dotted: &str) -> ReloadClass {
    let steps: Vec<&str> = dotted.split('.').collect();
    match walk_reload(root, root, &steps, ReloadClass::Restart) {
        Ok(class) | Err((_, class)) => class,
    }
}

/// `Ok` with the class at the path's end, or `Err` with the steps left
/// unfollowed and the deepest class met before the walk stopped.
fn walk_reload(
    root: &Value,
    node: &Value,
    steps: &[&str],
    inherited: ReloadClass,
) -> Result<ReloadClass, (usize, ReloadClass)> {
    let class = marked_reload(root, node).unwrap_or(inherited);
    let Some((key, rest)) = steps.split_first() else {
        return Ok(class);
    };
    let node = deref_schema(root, node);
    let child = node
        .get("properties")
        .and_then(|p| p.get(*key))
        .or_else(|| node.get("additionalProperties").filter(|ap| ap.is_object()));
    if let Some(child) = child {
        return walk_reload(root, child, rest, class);
    }
    let mut stuck = (steps.len(), class);
    for combinator in ["anyOf", "oneOf", "allOf"] {
        for branch in node
            .get(combinator)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            match walk_reload(root, branch, steps, class) {
                Ok(found) => return Ok(found),
                Err(partial) if partial.0 < stuck.0 => stuck = partial,
                Err(_) => {}
            }
        }
    }
    Err(stuck)
}

/// The root sections classed `restart`, sorted.
pub fn restart_sections() -> Vec<&'static str> {
    let root = config_schema();
    let mut out: Vec<&'static str> = root["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, prop)| marked_reload(root, prop) == Some(ReloadClass::Restart))
        .map(|(name, _)| name.as_str())
        .collect();
    out.sort_unstable();
    out
}

/// The dotted paths directly under a restart section whose field carries
/// `x-reload = "live"`, sorted — the overrides a reload applies back after
/// holding their section.
pub fn live_overrides() -> Vec<String> {
    let root = config_schema();
    let mut out = Vec::new();
    for section in restart_sections() {
        let Some(prop) = root["properties"].get(section) else {
            continue;
        };
        let targets: Vec<&Value> = std::iter::once(deref_schema(root, prop))
            .chain(
                ["anyOf", "oneOf", "allOf"]
                    .iter()
                    .filter_map(|c| prop.get(c).and_then(Value::as_array))
                    .flatten(),
            )
            .collect();
        for target in targets {
            if let Some(fields) = target.get("properties").and_then(Value::as_object) {
                for (field, field_schema) in fields {
                    if marked_reload(root, field_schema) == Some(ReloadClass::Live) {
                        out.push(format!("{section}.{field}"));
                    }
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The dotted paths whose schema resolves to a schema marked `x-secret`,
/// with `*` for a map key, sorted. Phase 08a masks these.
pub fn secret_paths() -> Vec<String> {
    let root = config_schema();
    let mut out = Vec::new();
    walk_secrets(root, root, "", &mut out);
    out.sort();
    out.dedup();
    out
}

fn walk_secrets(root: &Value, node: &Value, prefix: &str, out: &mut Vec<String>) {
    let node = deref_schema(root, node);
    if node
        .get("x-secret")
        .is_some_and(|v| v == &Value::Bool(true))
    {
        out.push(prefix.to_string());
        return;
    }
    if let Some(props) = node.get("properties").and_then(Value::as_object) {
        for (key, child) in props {
            walk_secrets(root, child, &join_path(prefix, key), out);
        }
    }
    if let Some(ap) = node.get("additionalProperties")
        && ap.is_object()
    {
        walk_secrets(root, ap, &join_path(prefix, "*"), out);
    }
    for combinator in ["anyOf", "oneOf", "allOf"] {
        if let Some(branches) = node.get(combinator).and_then(Value::as_array) {
            for branch in branches {
                walk_secrets(root, branch, prefix, out);
            }
        }
    }
    if let Some(items) = node.get("items") {
        walk_secrets(root, items, &join_path(prefix, "*"), out);
    }
}

/// Every `(owner, target)` pair the schema's `x-depends-on` marks declare:
/// the owner is the marked key's dotted path and the target one of the
/// keys it names, both with `<name>` for a map key and no array index;
/// sorted and deduplicated. `config explain` reads it both ways (08a2).
pub fn dependency_edges() -> Vec<(String, String)> {
    let root = config_schema();
    let mut out = Vec::new();
    walk_dependencies(root, root, "", &mut out);
    out.sort();
    out.dedup();
    out
}

fn walk_dependencies(root: &Value, node: &Value, prefix: &str, out: &mut Vec<(String, String)>) {
    // The mark sits on the property node, before any `$ref` is followed.
    if let Some(targets) = node.get("x-depends-on").and_then(Value::as_array) {
        for target in targets.iter().filter_map(Value::as_str) {
            out.push((prefix.to_string(), target.to_string()));
        }
    }
    let node = deref_schema(root, node);
    if let Some(props) = node.get("properties").and_then(Value::as_object) {
        for (key, child) in props {
            walk_dependencies(root, child, &join_path(prefix, key), out);
        }
    }
    if let Some(ap) = node.get("additionalProperties")
        && ap.is_object()
    {
        walk_dependencies(root, ap, &join_path(prefix, "<name>"), out);
    }
    for combinator in ["anyOf", "oneOf", "allOf"] {
        if let Some(branches) = node.get(combinator).and_then(Value::as_array) {
            for branch in branches {
                walk_dependencies(root, branch, prefix, out);
            }
        }
    }
    if let Some(items) = node.get("items") {
        walk_dependencies(root, items, prefix, out);
    }
}

fn join_path(prefix: &str, key: &str) -> String {
    if prefix.is_empty() {
        key.to_string()
    } else {
        format!("{prefix}.{key}")
    }
}

#[cfg(test)]
mod tests {
    use super::config_schema;
    use super::{
        ReloadClass, marked_reload, reload_class, reload_class_in, restart_sections, secret_paths,
    };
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
        assert_covered(root, &crate::config::Config::default(), "default");
        let full = crate::config::parse_config_text(std::path::Path::new("config.toml"), FULL)
            .expect("the fixture parses");
        assert_covered(root, &full, "fixture");
        assert!(
            !resolves(root, root, &[Step::Key("ai"), Step::Key("no_such_key")]),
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
                !has(prop) && !has(deref(root, prop))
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
        let secret = branches(def(root, "Secret"));
        assert_eq!(secret.len(), 3);
        assert_eq!(secret[0]["type"], "string");
        assert_eq!(secret[1]["required"], serde_json::json!(["env"]));
        assert_eq!(secret[2]["required"], serde_json::json!(["file"]));
        assert_eq!(branches(def(root, "SecretSource")).len(), 3);
        for name in ["ModelProvider", "SandboxNetwork"] {
            let b = branches(def(root, name));
            assert_eq!(b.len(), 2, "{name}");
            assert!(
                b.iter().any(|x| x.get("enum").is_some()),
                "{name} has an enum"
            );
        }
        let duration = pattern(root, "ConfigDuration");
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
        let size = pattern(root, "ByteSize");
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
            assert_eq!(def(root, name)["additionalProperties"], false, "{name}");
        }
        assert_eq!(root["title"], "DaemonEye config.toml");
    }

    #[test]
    fn config_reload_class_every_section_is_classed() {
        let root = config_schema();
        let props = root["properties"].as_object().expect("the root properties");
        let unclassed: Vec<&String> = props
            .iter()
            .filter(|(_, prop)| marked_reload(root, prop).is_none())
            .map(|(name, _)| name)
            .collect();
        assert!(
            unclassed.is_empty(),
            "every root section carries x-reload: {unclassed:?}"
        );
        assert_eq!(restart_sections(), vec!["daemon", "sandbox", "webhook"]);
    }

    #[test]
    fn config_reload_class_deepest_wins() {
        for key in [
            "sandbox.enabled",
            "webhook.port",
            "webhook.bind_addr",
            "daemon",
            "daemon.log_format",
            "daemon.log_level",
            "daemon.gate",
            "daemon.pid_file",
        ] {
            assert_eq!(
                reload_class(key),
                ReloadClass::Restart,
                "`{key}` must be restart-only"
            );
        }
        for key in [
            "webhook.secret",
            "sandbox.profile",
            "sandbox.profile.ci.network",
            "sandbox.script_profile",
            "sandbox.chat",
            "sandbox.chat_profile",
            "sandbox.max_memory",
            "ai.role",
            "models.default.api_key",
            "limits.total_tool_calls_per_turn",
            "mcp.servers.a.stdio.command",
        ] {
            assert_eq!(reload_class(key), ReloadClass::Live, "`{key}` must be live");
        }
    }

    #[test]
    fn config_reload_class_follows_option_branches() {
        // A restart section holding an optional table (`anyOf` of a `$ref`
        // and null, schemars' shape for `Option<Struct>`) and an optional
        // map whose values are a struct. A branch is another way of writing
        // the same node, never an extra step in the path.
        let root = serde_json::json!({
            "type": "object",
            "properties": {
                "sec": {
                    "x-reload": "restart",
                    "type": "object",
                    "properties": {
                        "opt": { "anyOf": [{ "$ref": "#/$defs/Inner" }, { "type": "null" }] },
                        "map": { "oneOf": [
                            { "type": "object", "additionalProperties": { "$ref": "#/$defs/Inner" } },
                            { "type": "null" }
                        ] },
                        "other": { "type": "string" }
                    }
                }
            },
            "$defs": {
                "Inner": {
                    "type": "object",
                    "properties": {
                        "hot": { "x-reload": "live", "type": "string" },
                        "cold": { "type": "string" }
                    }
                }
            }
        });
        for (key, want) in [
            ("sec.opt.hot", ReloadClass::Live),
            ("sec.map.a.hot", ReloadClass::Live),
            ("sec.opt.cold", ReloadClass::Restart),
            ("sec.map.a.cold", ReloadClass::Restart),
            ("sec.other", ReloadClass::Restart),
            ("sec", ReloadClass::Restart),
        ] {
            assert_eq!(reload_class_in(&root, key), want, "`{key}`");
        }
    }

    #[test]
    fn config_reload_class_secret_paths() {
        assert_eq!(
            secret_paths(),
            vec![
                "mcp.servers.*.http.bearer_token".to_string(),
                "mcp.servers.*.http.headers.*".to_string(),
                "models.*.api_key".to_string(),
                "webhook.secret".to_string(),
            ]
        );
    }
}
