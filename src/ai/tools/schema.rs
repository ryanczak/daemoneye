use super::defs::TOOLS;
use super::dynamic::{Provider, ToolSelection, append_dynamic};
use serde_json::{Value, json};

// ---------------------------------------------------------------------------
// Unified tool schema
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub enum ParamTy {
    Str,
    Bool,
    Int,
}

impl ParamTy {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            ParamTy::Str => "string",
            ParamTy::Bool => "boolean",
            ParamTy::Int => "integer",
        }
    }

    fn as_gemini_str(self) -> &'static str {
        match self {
            ParamTy::Str => "STRING",
            ParamTy::Bool => "BOOLEAN",
            ParamTy::Int => "INTEGER",
        }
    }
}

/// What a tool does to the world it operates on. Single source of truth for
/// "did this call change anything": the governor's no-progress stall detection
/// asks [`Category::mutates_state`] instead of each caller keeping a private
/// list that can drift from the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    Read,
    Write,
    Search,
    Run,
    Meta,
}

impl Category {
    /// Does a call of this category mutate state?
    ///
    /// `Run` counts, and must: a Run tool executes arbitrary commands on a live
    /// host — restarting a service, spawning an autonomous agent — and so
    /// changes state even though it writes no file the broker knows about. This
    /// is the one place that answers "did anything change"; a second
    /// hand-kept list is exactly what it exists to prevent.
    pub fn mutates_state(self) -> bool {
        matches!(self, Category::Write | Category::Run)
    }
}

pub struct ParamDef {
    pub name: &'static str,
    pub ty: ParamTy,
    pub description: &'static str,
    pub required: bool,
}

pub struct ToolDef {
    pub name: &'static str,
    pub description: &'static str,
    pub params: &'static [ParamDef],
    /// `None` = core (always rendered, prose-documented in the base prompt).
    /// `Some(group)` = deferred: omitted from the default render, loaded on demand
    /// via `load_tools`, and listed in that tool's generated catalog under `group`.
    pub deferred_group: Option<&'static str>,
    /// What the tool does to the system. Required, no default — the compiler
    /// refuses a `ToolDef` that omits it.
    pub category: Category,
}

/// Resolve a tool name to its category by reading the `TOOLS` table. `None` for
/// a name that is not in the table.
pub fn category_of(tool_name: &str) -> Option<Category> {
    TOOLS
        .iter()
        .find(|t| t.name == tool_name)
        .map(|t| t.category)
}

// ---------------------------------------------------------------------------
// Provider renderers
// ---------------------------------------------------------------------------

/// Closed value set for a parameter, keyed by param name. Returned as a JSON
/// `enum` in every provider's schema so the model is constrained to valid values
/// instead of relying on the prose description. Param names are globally unique
/// across `TOOLS` (operation→edit_file, kind→search_repository) or share one set
/// (category→the five memory tools), so name-keying is unambiguous.
pub(super) fn enum_values(param_name: &str) -> Option<&'static [&'static str]> {
    match param_name {
        "operation" => Some(&["edit", "create", "delete", "copy"]),
        "kind" => Some(&["runbooks", "scripts", "skills", "memory", "events", "all"]),
        "category" => Some(&["session", "knowledge", "incident"]),
        _ => None,
    }
}

fn build_properties(params: &[ParamDef]) -> serde_json::Map<String, Value> {
    params
        .iter()
        .map(|p| {
            let mut schema = json!({
                "type": p.ty.as_str(),
                "description": p.description,
            });
            if let Some(values) = enum_values(p.name) {
                schema["enum"] = json!(values);
            }
            (p.name.to_string(), schema)
        })
        .collect()
}

fn build_gemini_properties(params: &[ParamDef]) -> serde_json::Map<String, Value> {
    params
        .iter()
        .map(|p| {
            let mut schema = json!({
                "type": p.ty.as_gemini_str(),
                "description": p.description,
            });
            if let Some(values) = enum_values(p.name) {
                schema["enum"] = json!(values);
            }
            (p.name.to_string(), schema)
        })
        .collect()
}

fn required_names(params: &[ParamDef]) -> Vec<&'static str> {
    params
        .iter()
        .filter(|p| p.required)
        .map(|p| p.name)
        .collect()
}

pub(super) fn render_anthropic(tools: &[&ToolDef]) -> Value {
    let catalog = deferred_catalog_text();
    Value::Array(
        tools
            .iter()
            .map(|t| {
                let props = build_properties(t.params);
                let req = required_names(t.params);
                let mut schema = json!({ "type": "object", "properties": props });
                if !req.is_empty() {
                    schema["required"] = json!(req);
                }
                let desc = if t.name == "load_tools" {
                    format!("{}\n\nAvailable groups:\n{}", t.description, catalog)
                } else {
                    t.description.to_string()
                };
                json!({ "name": t.name, "description": desc, "input_schema": schema })
            })
            .collect(),
    )
}

pub(super) fn render_openai(tools: &[&ToolDef]) -> Value {
    let catalog = deferred_catalog_text();
    Value::Array(
        tools
            .iter()
            .map(|t| {
                let props = build_properties(t.params);
                let req = required_names(t.params);
                let mut params = json!({ "type": "object", "properties": props });
                if !req.is_empty() {
                    params["required"] = json!(req);
                }
                let desc = if t.name == "load_tools" {
                    format!("{}\n\nAvailable groups:\n{}", t.description, catalog)
                } else {
                    t.description.to_string()
                };
                json!({ "type": "function", "function": {
                    "name": t.name, "description": desc, "parameters": params
                }})
            })
            .collect(),
    )
}

pub fn render_gemini(tools: &[&ToolDef]) -> Value {
    let catalog = deferred_catalog_text();
    Value::Array(
        tools
            .iter()
            .map(|t| {
                let props = build_gemini_properties(t.params);
                let req = required_names(t.params);
                let mut params = json!({ "type": "OBJECT", "properties": props });
                if !req.is_empty() {
                    params["required"] = json!(req);
                }
                let desc = if t.name == "load_tools" {
                    format!("{}\n\nAvailable groups:\n{}", t.description, catalog)
                } else {
                    t.description.to_string()
                };
                json!({ "name": t.name, "description": desc, "parameters": params })
            })
            .collect(),
    )
}

/// Return the subset of `TOOLS` that should be rendered for this session.
/// Core tools (deferred_group: None) are always included.
/// Deferred tools are included only if their name appears in `loaded`.
/// A selection's `only` list overrides both: exactly those `TOOLS` entries,
/// in `TOOLS` order.
pub fn select_tools(loaded: &[String]) -> Vec<&'static ToolDef> {
    TOOLS
        .iter()
        .filter(|t| t.deferred_group.is_none() || loaded.iter().any(|n| n == t.name))
        .collect()
}

/// The static tools one `ToolSelection` renders: the selection's `only` list
/// when it narrows the render, the default core-plus-loaded set otherwise.
fn selected_static(sel: &ToolSelection) -> Vec<&'static ToolDef> {
    match &sel.only {
        Some(names) => TOOLS
            .iter()
            .filter(|t| names.iter().any(|n| n == t.name))
            .collect(),
        None => select_tools(&sel.loaded),
    }
}

/// When to load each deferred group, one line per group. Rendered into the
/// `load_tools` catalog so the model knows a group exists before paying for it.
/// A group in `TOOLS` with no entry here, or an entry here with no group, fails
/// `every_deferred_group_says_when_to_use_it`.
pub(crate) const GROUP_USE_WHEN: &[(&str, &str)] = &[
    (
        "agents",
        "use when asked to create, list or delegate to a named agent profile",
    ),
    (
        "fit",
        "use when asked to trial or apply a sandbox profile fit for a workload",
    ),
    (
        "factory",
        "use when asked to build software with the factory: set up a project, start a run, \
         or say how the projects are doing",
    ),
    (
        "history",
        "use when asked to read the recorded command log of a past shell",
    ),
    (
        "kits",
        "use when asked what a kit contains or to read kit files",
    ),
    (
        "memory",
        "use when asked to delete a memory entry (search is core)",
    ),
    (
        "roles",
        "use when asked to see, write or reset the role prompts",
    ),
    (
        "runbooks",
        "use when asked to read or list the runbooks a ghost can follow",
    ),
    (
        "runs",
        "use when asked what a ghost or scheduled run did, turn by turn",
    ),
    (
        "scripts",
        "use when asked to read or list the scripts a runbook can run",
    ),
    (
        "skills",
        "use when asked to install, update, remove or write a skill",
    ),
];

/// Lines describing each deferred group, when to load it, and its members, e.g.
/// "  - agents: use when asked to … (create_agent, read_agent, list_agents, delete_agent)".
pub fn deferred_catalog_text() -> String {
    let mut groups: Vec<(&'static str, Vec<&'static str>)> = Vec::new();
    for t in TOOLS.iter() {
        if let Some(g) = t.deferred_group {
            if let Some(entry) = groups.iter_mut().find(|(grp, _)| *grp == g) {
                entry.1.push(t.name);
            } else {
                groups.push((g, vec![t.name]));
            }
        }
    }
    let when = |g: &str| {
        GROUP_USE_WHEN
            .iter()
            .find(|(grp, _)| *grp == g)
            .map(|(_, line)| *line)
            .unwrap_or("")
    };
    groups
        .iter()
        .map(|(g, names)| format!("  - {}: {} ({})", g, when(g), names.join(", ")))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Resolve a deferred group name to its member tool names.
pub fn tools_in_group(group: &str) -> Vec<&'static str> {
    TOOLS
        .iter()
        .filter(|t| t.deferred_group == Some(group))
        .map(|t| t.name)
        .collect()
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

pub fn get_tool_definition(sel: &ToolSelection) -> Value {
    let mut rendered = render_anthropic(&selected_static(sel));
    append_dynamic(&mut rendered, sel, Provider::Anthropic);
    rendered
}

pub fn get_openai_tool_definition(sel: &ToolSelection) -> Value {
    let mut rendered = render_openai(&selected_static(sel));
    append_dynamic(&mut rendered, sel, Provider::OpenAi);
    rendered
}

pub fn get_gemini_tool_definition(sel: &ToolSelection) -> Value {
    let mut rendered = render_gemini(&selected_static(sel));
    append_dynamic(&mut rendered, sel, Provider::Gemini);
    rendered
}
