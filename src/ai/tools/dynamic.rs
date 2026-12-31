use serde_json::{Map, Value, json};

/// The provider a dynamic-tool render targets: decides where the rendered
/// tool object goes and which field carries its schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Anthropic,
    OpenAi,
    Gemini,
}

/// One runtime-discovered tool (an MCP server tool), carried as plain data
/// into every model request and rendered alongside the static `TOOLS`.
#[derive(Debug, Clone, PartialEq)]
pub struct DynamicTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    /// The `load_tools` group name that loads this tool, e.g. `mcp:rexymcp`.
    pub group: String,
    /// Render on every request, without loading.
    pub always: bool,
}

/// The tool set one model request renders: the statically loaded deferred
/// tool names plus the runtime-discovered tools.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolSelection {
    /// Tool names (not group names) — exactly today's `loaded_tools`.
    pub loaded: Vec<String>,
    pub dynamic: Vec<DynamicTool>,
    /// `None` renders today's full set (every core tool plus `load_tools`).
    /// `Some(names)` renders only the named `TOOLS` entries, in `TOOLS`
    /// order — the role loop's narrow render.
    pub only: Option<Vec<String>>,
}

/// The result tools the factory's roles submit through, one per role. A call
/// to one of these reaches the caller as a `CallKind::Mcp` pending call even
/// though no backend renders them — the role loop dispatches the call itself.
pub const RESULT_TOOL_NAMES: &[&str] = &[
    "submit_milestone",
    "submit_phase_doc",
    "submit_escalation",
    "submit_takeover",
    "submit_review",
    "submit_work",
];

/// The tools of a factory step that are no result and no `TOOLS` entry. A call
/// reaches the step's `RoleTools` as a `CallKind::Mcp` pending call.
pub const STEP_TOOL_NAMES: &[&str] = &["update_tasks", "run_checks"];

impl ToolSelection {
    /// Is this dynamic tool rendered on this request?
    pub fn renders(&self, tool: &DynamicTool) -> bool {
        tool.always || self.loaded.contains(&tool.name)
    }
}

/// Make a dynamic tool's schema provider-safe: top level only, nested
/// keywords left as they are.
pub fn clean_schema(schema: &Value) -> Value {
    let mut v = schema.clone();
    if let Some(obj) = v.as_object_mut() {
        obj.remove("$schema");
    }
    let is_object = v.get("type").and_then(Value::as_str) == Some("object");
    if !v.is_object() || !is_object {
        let mut base = Map::new();
        base.insert("type".to_string(), json!("object"));
        base.insert("properties".to_string(), json!({}));
        if let Some(existing) = v.as_object() {
            for (k, val) in existing {
                base.insert(k.clone(), val.clone());
            }
        }
        return Value::Object(base);
    }
    if let Some(obj) = v.as_object_mut() {
        obj.entry("properties").or_insert_with(|| json!({}));
    }
    v
}

/// One line per non-`always` dynamic group, sorted by group, in the same
/// shape as the static catalog lines. A group's line lists every member,
/// loaded or not, as the static groups do. The `load_tools` description
/// (`append_dynamic`) and the unknown-group message (executor
/// `dispatch_meta`) both render this.
pub fn dynamic_catalog_lines(dynamic: &[DynamicTool]) -> String {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for tool in dynamic {
        if tool.always {
            continue;
        }
        if let Some(entry) = groups.iter_mut().find(|(g, _)| *g == tool.group) {
            entry.1.push(tool.name.clone());
        } else {
            groups.push((tool.group.clone(), vec![tool.name.clone()]));
        }
    }
    if groups.is_empty() {
        return String::new();
    }
    groups.sort_by(|a, b| a.0.cmp(&b.0));
    groups
        .iter()
        .map(|(g, names)| format!("\n  - {g}: {}", names.join(", ")))
        .collect::<String>()
}

/// Append every rendered dynamic tool in `sel` to a provider render, and list
/// the non-`always` dynamic groups in the `load_tools` catalog description.
/// With an empty `dynamic` list this changes nothing.
pub fn append_dynamic(rendered: &mut Value, sel: &ToolSelection, provider: Provider) {
    if sel.dynamic.is_empty() {
        return;
    }
    let Some(arr) = rendered.as_array_mut() else {
        return;
    };
    for tool in &sel.dynamic {
        if !sel.renders(tool) {
            continue;
        }
        arr.push(render_dynamic(tool, provider));
    }
    append_group_catalog(arr, sel, provider);
}

fn render_dynamic(tool: &DynamicTool, provider: Provider) -> Value {
    let schema = clean_schema(&tool.input_schema);
    match provider {
        Provider::Anthropic => json!({
            "name": tool.name,
            "description": tool.description,
            "input_schema": schema,
        }),
        Provider::OpenAi => json!({
            "type": "function",
            "function": {
                "name": tool.name,
                "description": tool.description,
                "parameters": schema,
            }
        }),
        Provider::Gemini => json!({
            "name": tool.name,
            "description": tool.description,
            "parametersJsonSchema": schema,
        }),
    }
}

/// One line per non-`always` dynamic group on the `load_tools` entry, sorted
/// by group, in the same shape as the static catalog lines. A group's line
/// lists every member, loaded or not, as the static groups do.
fn append_group_catalog(arr: &mut [Value], sel: &ToolSelection, provider: Provider) {
    let addition = dynamic_catalog_lines(&sel.dynamic);
    if addition.is_empty() {
        return;
    }
    let load = arr.iter_mut().find(|t| {
        let top = t.get("name").and_then(Value::as_str);
        let nested = t
            .get("function")
            .and_then(|f| f.get("name"))
            .and_then(Value::as_str);
        top == Some("load_tools") || nested == Some("load_tools")
    });
    let Some(load) = load else {
        return;
    };
    let existing = match provider {
        Provider::OpenAi => load["function"]["description"].as_str(),
        _ => load["description"].as_str(),
    };
    if let Some(existing) = existing {
        let mut desc = existing.to_string();
        desc.push_str(&addition);
        match provider {
            Provider::OpenAi => load["function"]["description"] = Value::String(desc),
            _ => load["description"] = Value::String(desc),
        }
    }
}
