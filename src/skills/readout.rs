//! The harness readout: turning the parsed frontmatter mapping into the
//! [`Skill`] DaemonEye carries (design § 2.3). Pure — it reads only the
//! `serde_json::Value` the parse produced.

use serde_json::Value;

use super::readiness::Requirements;

/// The fields DaemonEye ignores (recorded, never acted on), in design § 2.3.
const IGNORED_TOP_LEVEL: &[&str] = &[
    "allowed-tools",
    "disallowed-tools",
    "hooks",
    "model",
    "effort",
    "context",
    "agent",
    "background",
    "paths",
    "shell",
];

/// One skill, read out of the frontmatter. What the catalog, `skill info`,
/// activation and readiness all go through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub when_to_use: Option<String>,
    pub license: Option<String>,
    pub compatibility: Option<String>,
    pub version: Option<String>,
    pub homepage: Option<String>,
    /// Everything after the closing fence, verbatim.
    pub body: String,
    /// False when `disable-model-invocation` is `true`.
    pub model_invocable: bool,
    /// False when `user-invocable` is `false`.
    pub user_invocable: bool,
    pub argument_hint: Option<String>,
    /// The named arguments declared in the frontmatter `arguments` key, in
    /// order; `$name` placeholders map to positions here.
    pub arguments: Vec<String>,
    pub tags: Vec<String>,
    /// The sorted dotted names of the present fields DaemonEye ignores.
    pub ignored: Vec<String>,
    pub requirements: Requirements,
}

/// The OpenClaw metadata namespace, with its legacy names in order of
/// preference: `metadata.openclaw`, then `clawdbot`, then `clawdis`.
const OPENCLAW_NAMESPACES: &[&str] = &["openclaw", "clawdbot", "clawdis"];

/// Build the readout from the top-level frontmatter mapping. `body` is the
/// text after the closing fence, verbatim; `dir` is the directory name the
/// `name` fell back to (already resolved by the caller).
pub fn read_out(mapping: &serde_json::Map<String, Value>, body: &str, dir: &str) -> Skill {
    let name = string_of(mapping, "name").unwrap_or_else(|| dir.to_string());
    let description = string_of(mapping, "description").unwrap_or_default();
    let mut ignored = collect_ignored(mapping);
    ignored.sort();
    ignored.dedup();
    Skill {
        name,
        description,
        when_to_use: string_of(mapping, "when_to_use"),
        license: string_of(mapping, "license"),
        compatibility: string_of(mapping, "compatibility"),
        version: version_of(mapping),
        homepage: string_of(mapping, "homepage"),
        body: body.to_string(),
        model_invocable: !is_true(mapping.get("disable-model-invocation")),
        user_invocable: mapping
            .get("user-invocable")
            .map(|v| v != &Value::Bool(false) && v.as_str() != Some("false"))
            .unwrap_or(true),
        argument_hint: string_of(mapping, "argument-hint"),
        arguments: collect_arguments(mapping),
        tags: collect_tags(mapping),
        ignored,
        requirements: collect_requirements(mapping),
    }
}

fn string_of(mapping: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
    mapping
        .get(key)
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
}

fn version_of(mapping: &serde_json::Map<String, Value>) -> Option<String> {
    match mapping.get("version") {
        Some(Value::String(s)) => Some(s.trim().to_string()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

fn is_true(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::Bool(true))) || value.and_then(Value::as_str) == Some("true")
}

fn as_string_list(value: &Value) -> Vec<String> {
    match value {
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        Value::String(s) if !s.trim().is_empty() => {
            vec![s.trim().to_string()]
        }
        _ => Vec::new(),
    }
}

fn push_unique(list: &mut Vec<String>, value: String) {
    if !list.contains(&value) {
        list.push(value);
    }
}

/// The fields DaemonEye ignores that are present in this frontmatter,
/// as dotted names, unsorted.
fn collect_ignored(mapping: &serde_json::Map<String, Value>) -> Vec<String> {
    let mut out: Vec<String> = IGNORED_TOP_LEVEL
        .iter()
        .filter(|key| mapping.contains_key(**key))
        .map(|key| key.to_string())
        .collect();
    for (key, value) in mapping {
        if key != "metadata" {
            continue;
        }
        let Some(meta) = metadata_object(value) else {
            continue;
        };
        for namespace in OPENCLAW_NAMESPACES {
            let Some(claw) = meta.get(*namespace).and_then(Value::as_object) else {
                continue;
            };
            if let Some(requires) = claw.get("requires").and_then(Value::as_object)
                && requires.contains_key("config")
            {
                out.push(format!("metadata.{namespace}.requires.config"));
            }
            if claw.contains_key("install") {
                out.push(format!("metadata.{namespace}.install"));
            }
        }
        if let Some(hermes) = meta.get("hermes").and_then(Value::as_object) {
            for hermes_key in hermes.keys() {
                if hermes_key != "tags" {
                    out.push(format!("metadata.hermes.{hermes_key}"));
                }
            }
        }
    }
    out
}

/// The `metadata` value, read as an object — including a string that parses
/// as a JSON object.
fn metadata_object(value: &Value) -> Option<serde_json::Map<String, Value>> {
    match value {
        Value::Object(map) => Some(map.clone()),
        Value::String(s) => serde_json::from_str::<Value>(s)
            .ok()
            .and_then(|v| v.as_object().cloned()),
        _ => None,
    }
}

/// The frontmatter `arguments` key: a list of names, or one space-separated
/// string of them. Any other shape is no named arguments.
fn collect_arguments(mapping: &serde_json::Map<String, Value>) -> Vec<String> {
    match mapping.get("arguments") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(s)) => s.split_whitespace().map(str::to_string).collect(),
        _ => Vec::new(),
    }
}

fn collect_tags(mapping: &serde_json::Map<String, Value>) -> Vec<String> {
    let mut out = Vec::new();
    for (key, value) in mapping {
        if key != "metadata" {
            continue;
        }
        let Some(meta) = metadata_object(value) else {
            continue;
        };
        if let Some(hermes_tags) = meta.get("hermes").and_then(|h| h.get("tags")) {
            for tag in as_string_list(hermes_tags) {
                push_unique(&mut out, tag);
            }
        }
    }
    if let Some(top) = mapping.get("tags") {
        for tag in as_string_list(top) {
            push_unique(&mut out, tag);
        }
    }
    out
}

fn collect_requirements(mapping: &serde_json::Map<String, Value>) -> Requirements {
    let mut req = Requirements::default();
    for (key, value) in mapping {
        if key != "metadata" {
            continue;
        }
        let Some(meta) = metadata_object(value) else {
            continue;
        };
        // The legacy names are read only when `openclaw` itself is absent.
        let namespace = OPENCLAW_NAMESPACES
            .iter()
            .find(|name| meta.get(**name).and_then(Value::as_object).is_some());
        let Some(claw) = namespace
            .and_then(|name| meta.get(*name))
            .and_then(Value::as_object)
        else {
            continue;
        };
        {
            if let Some(os_list) = claw.get("os") {
                for os in as_string_list(os_list) {
                    let normalised = match os.as_str() {
                        "darwin" => "macos".to_string(),
                        "win32" => "windows".to_string(),
                        other => other.to_string(),
                    };
                    push_unique(&mut req.os, normalised);
                }
            }
            if let Some(requires) = claw.get("requires").and_then(Value::as_object) {
                for bin in requires.get("bins").map(as_string_list).unwrap_or_default() {
                    push_unique(&mut req.bins, bin);
                }
                if let Some(any_bins) = requires.get("anyBins").and_then(Value::as_array) {
                    for group in any_bins {
                        let group = as_string_list(group);
                        if !group.is_empty() && !req.any_bins.contains(&group) {
                            req.any_bins.push(group);
                        }
                    }
                }
                for name in requires.get("env").map(as_string_list).unwrap_or_default() {
                    push_unique(&mut req.env, name);
                }
            }
            if let Some(primary) = claw.get("primaryEnv").and_then(Value::as_str) {
                let primary = primary.trim().to_string();
                if !primary.is_empty() {
                    push_unique(&mut req.env, primary);
                }
            }
        }
    }
    if let Some(platforms) = mapping.get("platforms") {
        for os in as_string_list(platforms) {
            push_unique(&mut req.os, os);
        }
    }
    if let Some(vars) = mapping
        .get("required_environment_variables")
        .and_then(Value::as_array)
    {
        for entry in vars {
            if let Some(name) = entry.get("name").and_then(Value::as_str) {
                let name = name.trim().to_string();
                if !name.is_empty() {
                    push_unique(&mut req.env, name);
                }
            }
        }
    }
    req
}

#[cfg(test)]
#[path = "readout_tests.rs"]
mod tests;
